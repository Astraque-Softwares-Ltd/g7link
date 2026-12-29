// SPDX-License-Identifier: GPL-3.0-or-later
//! Updating the app, and Doctor's checks and fixes.

use std::pin::Pin;

use cxx_qt::Threading;
use cxx_qt_lib::QString;

use super::{any_thread::controller, qobject};
use crate::{core_host, i18n::tr};

/// Downloads and starts the update, showing how far the download is. The app
/// quits for the installer only once the download is checked; until then it
/// keeps working.
fn install_update_in_background() {
    let Some(qt) = controller() else { return };
    let started = qt.queue(|mut object| {
        if object.update_busy {
            return;
        }
        object.as_mut().set_update_busy(true);
        object.as_mut().set_update_progress(-1.0);
        object.as_mut().set_update_problem(QString::default());
        // Installed already, it only relaunches: there's nothing to follow.
        if !object.update_installed {
            object.as_mut().set_update_status(QString::from(&tr!("App", "Downloading the update…")));
        }
        let qt = object.qt_thread();
        std::thread::spawn(move || {
            let progress_qt = qt.clone();
            let downloaded_qt = qt.clone();
            // A panic would leave the update busy until a restart: it's a failure.
            let result = std::panic::catch_unwind(move || {
                let progress = move |done, total| {
                    let fraction =
                        if total > 0 { (done as f64 / total as f64).clamp(0.0, 1.0) } else { -1.0 };
                    let text = if total > 0 {
                        tr!("App", "Downloading the update · %1 of %2", megabytes(done), megabytes(total))
                    } else {
                        tr!("App", "Downloading the update…")
                    };
                    let _ = progress_qt.queue(move |mut object| {
                        object.as_mut().set_update_progress(fraction);
                        object.as_mut().set_update_status(QString::from(&text));
                    });
                };
                let downloaded = move || {
                    let text = tr!("App", "Installing. G7 Link reopens by itself.");
                    let _ = downloaded_qt.queue(move |mut object| {
                        object.as_mut().set_update_progress(-1.0);
                        object.as_mut().set_update_status(QString::from(&text));
                    });
                };
                crate::updater::install(progress, downloaded)
            })
            .unwrap_or_else(|_| Err(tr!("App", "The update couldn't be installed. Try again.")));
            // Installed: the app is about to quit for the new version.
            let Err(message) = result else { return };
            let _ = qt.queue(move |mut object| {
                object.as_mut().set_update_busy(false);
                object.as_mut().set_update_progress(-1.0);
                object.as_mut().set_update_status(QString::default());
                object.as_mut().set_update_problem(QString::from(&message));
                object.toast(QString::from(&message));
            });
        });
    });
    if started.is_err() {
        tracing::warn!("can't start the update");
    }
}

/// `12.3 MB`, for download progress.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// Runs a Doctor fix (if any), then the checks, off the UI thread; the
/// findings land in `doctor_checks`.
fn diagnose_in_background(mut object: Pin<&mut qobject::AppController>, fix: Option<String>) {
    if object.doctor_busy {
        return;
    }
    object.as_mut().set_doctor_busy(true);
    let qt = object.qt_thread();
    let spawned = std::thread::Builder::new().name("doctor".into()).spawn(move || {
        if let Some(fix) = fix {
            crate::doctor::fix(&fix);
            // A reconnect needs a moment to show.
            if fix == "reconnect" {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let (checks, drops) = std::panic::catch_unwind(|| {
            let facts = crate::doctor::gather();
            let drops = facts.drops.as_deref().map(crate::why_offline::drops_json);
            (crate::doctor::diagnose(&facts, now), drops.unwrap_or_default())
        })
        .unwrap_or_default();
        let json = serde_json::to_string(&checks).unwrap_or_else(|_| "[]".into());
        let _ = qt.queue(move |mut object| {
            object.as_mut().set_doctor_checks(QString::from(&json));
            object.as_mut().set_doctor_drops(QString::from(&drops));
            object.set_doctor_busy(false);
        });
    });
    if spawned.is_err() {
        object.set_doctor_busy(false);
    }
}

impl qobject::AppController {
    pub fn check_for_updates(mut self: Pin<&mut Self>) {
        if self.update_busy {
            return;
        }
        self.as_mut().set_update_busy(true);
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let message = std::panic::catch_unwind(|| crate::updater::check_now(true))
                .unwrap_or_else(|_| Some(tr!("App", "Couldn't check for updates. Try again.")));
            let _ = qt.queue(move |mut object| {
                object.as_mut().set_update_busy(false);
                if let Some(message) = message {
                    object.toast(QString::from(&message));
                }
            });
        });
    }

    pub fn install_update(self: Pin<&mut Self>) {
        install_update_in_background();
    }

    pub fn seen_updated(&self) {
        crate::updater::seen();
    }

    /// The window is in front: what's installed is looked at now, and an update
    /// looked for if that wasn't just done.
    pub fn look_for_update(&self) {
        crate::updater::check_soon();
    }

    /// The update to offer, and what came with this version if it's new here.
    pub(super) fn refresh_update(mut self: Pin<&mut Self>) {
        let offered = crate::updater::offered();
        // Its name for people: "0.1.5", or "Nightly 7 (Amber Clover)".
        let version = offered.as_ref().map(|(update, _)| update.title()).unwrap_or_default();
        let installed = offered.as_ref().is_some_and(|(_, installed)| *installed);
        let offer = offered
            .map(|(update, installed)| crate::updater::offer_json(&update, installed))
            .unwrap_or_default();
        // Why the updater couldn't install it no longer matters.
        if installed && !self.update_installed {
            self.as_mut().set_update_problem(QString::default());
        }
        self.as_mut().set_update_installed(installed);
        self.as_mut().set_update_details(QString::from(&offer));
        self.as_mut().set_update_version(QString::from(&version));
        self.set_updated(QString::from(&crate::updater::updated_json().unwrap_or_default()));
    }

    pub fn run_doctor(mut self: Pin<&mut Self>) {
        self.as_mut().doctor_requested();
        diagnose_in_background(self, None);
    }

    pub fn recheck_doctor(self: Pin<&mut Self>) {
        diagnose_in_background(self, None);
    }

    pub fn doctor_fix(self: Pin<&mut Self>, fix: &QString) {
        diagnose_in_background(self, Some(String::from(fix)));
    }

    pub fn logs_url(&self) -> QString {
        let dir = crate::logging::logs_dir(&core_host::host().data_dir);
        QString::from(&crate::icons::file_url(&dir))
    }
}
