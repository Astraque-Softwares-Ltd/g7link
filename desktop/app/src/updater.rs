// SPDX-License-Identifier: GPL-3.0-or-later
//! Updates for an installed copy: the channel's feed (or the latest GitHub
//! release) is checked soon after startup and then on the channel's schedule
//! (unless turned off). "Update" downloads the file for this kind of install
//! (AppImage, .deb, .rpm or tarball), checks it against the build's SHA-256,
//! and installs it: an AppImage replaces itself, a package or a tarball in
//! /opt installs through `pkexec`, which asks for the administrator password.
//!
//! The app downloads the file first, as the user, showing progress and
//! resuming after a dropped connection ([`stage`]), into a folder only the
//! user can write. A privileged install copies it somewhere only root can
//! write and checks it again there before installing. Once it's in place the
//! app starts a small relauncher and quits; the relauncher opens the new
//! version.

use std::{
    path::Path,
    sync::{
        Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    core_host,
    i18n::tr,
    state::Changes,
    sys::{autostart, toast},
    version::{self, Channel, is_newer},
};

mod install;
mod releases;
#[cfg(test)]
mod tests;

pub use install::install;
use releases::latest;

const LATEST: &str = "https://api.github.com/repos/Astraque-Softwares-Ltd/g7link/releases/latest";
const FIRST_CHECK: Duration = Duration::from_secs(30);
/// How often a nightly install checks: nightlies are built at most every two
/// hours. A check is a conditional GET, a few hundred bytes when unchanged.
const NIGHTLY_EVERY: Duration = Duration::from_secs(2 * 3600);
const STABLE_EVERY: Duration = Duration::from_secs(12 * 3600);
/// A check asked for early (a phone heard of a new build, the channel
/// changed) waits at least this long after the last one.
const MIN_BETWEEN: Duration = Duration::from_secs(5 * 60);
/// The toast "device" for update notices.
pub const TOAST_GROUP: &str = "update";
pub const ACTION_UPDATE: &str = "update";

/// A newer build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// A nightly's name ("Amber Clover"), when its feed gave one.
    pub name: Option<String>,
    pub notes_url: String,
    installer_url: String,
    installer_name: String,
    /// Where the build's SHA-256 sums are, for a release found through
    /// GitHub's API; a feed lists the installer's own hash instead.
    sums_url: Option<String>,
    sha256: Option<String>,
}

impl Update {
    /// How to name it to people: "0.1.5" or "Nightly 7 (Amber Clover)".
    pub fn title(&self) -> String {
        match (crate::version::nightly_build(&self.version), &self.name) {
            (Some(n), Some(name)) => tr!("Updater", "Nightly %1 (%2)", n, name),
            (Some(n), None) => tr!("Updater", "Nightly %1", n),
            (None, _) => self.version.clone(),
        }
    }
}

static AUTO: AtomicBool = AtomicBool::new(true);
static CHECKING: AtomicBool = AtomicBool::new(false);
static FOUND: Mutex<Option<Update>> = Mutex::new(None);
/// The channel picked in Settings; `None` follows the build's own.
static CHANNEL: Mutex<Option<Channel>> = Mutex::new(None);
/// Set by [`check_soon`]; the checking thread waits on it.
static SOON: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn found() -> MutexGuard<'static, Option<Update>> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner())
}

/// The update found, if any.
pub fn available() -> Option<Update> {
    found().clone()
}

/// The channel this install follows: from Settings, where it's kept from the
/// first run, or until then the one its build came from.
pub fn channel() -> Channel {
    CHANNEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or_else(|| version::channel_of(env!("CARGO_PKG_VERSION")))
}

/// Follows `channel` from now on, and checks it soon.
pub fn set_channel(channel: Channel) {
    let changed = CHANNEL.lock().unwrap_or_else(|e| e.into_inner()).replace(channel) != Some(channel);
    if changed {
        check_soon();
    }
}

/// Checks soon (at most every [`MIN_BETWEEN`]), not waiting for the next turn.
pub fn check_soon() {
    let (soon, wake) = &SOON;
    *soon.lock().unwrap_or_else(|e| e.into_inner()) = true;
    wake.notify_all();
}

/// Waits up to `limit`; true when [`check_soon`] asked meanwhile.
fn wait_for_soon(limit: Duration) -> bool {
    let (soon, wake) = &SOON;
    let guard = soon.lock().unwrap_or_else(|e| e.into_inner());
    let (mut guard, _) =
        wake.wait_timeout_while(guard, limit, |asked| !*asked).unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *guard)
}

/// How long until the next check: by channel, and twice as long on battery.
fn check_every() -> Duration {
    let every = match channel() {
        Channel::Nightly => NIGHTLY_EVERY,
        Channel::Stable => STABLE_EVERY,
    };
    if crate::sys::on_battery() { every * 2 } else { every }
}

pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
}

/// Whether this copy updates itself (an installed one, not a build run
/// from its folder).
pub fn can_update() -> bool {
    std::env::current_exe().is_ok_and(|exe| autostart::is_installed(&exe))
}

/// Checks soon after startup, then on the channel's schedule ([`check_every`])
/// or sooner when asked ([`check_soon`]), while automatic checks are on.
pub fn start() {
    if !can_update() {
        return;
    }
    let spawned = std::thread::Builder::new().name("updates".into()).spawn(|| {
        std::thread::sleep(FIRST_CHECK);
        loop {
            let checked = Instant::now();
            if AUTO.load(Ordering::Relaxed) {
                check_now(false);
            }
            let next_check = checked + check_every();
            while let Some(left) = next_check.checked_duration_since(Instant::now()) {
                if wait_for_soon(left) {
                    // Asked early: check now, or once the minimum gap is over.
                    if let Some(wait) = (checked + MIN_BETWEEN).checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                    break;
                }
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "won't check for updates");
    }
}

/// Checks now (blocking). `told`: the user asked, so say "up to date" too.
/// Returns what to tell the user.
pub fn check_now(told: bool) -> Option<String> {
    if CHECKING.swap(true, Ordering::AcqRel) {
        return None;
    }
    let result = latest();
    CHECKING.store(false, Ordering::Release);
    match result {
        Ok(Some(update)) => {
            let new = found().as_ref() != Some(&update);
            *found() = Some(update.clone());
            core_host::host().hub.update(|_| Changes::UPDATE);
            if new {
                announce(&update);
            }
            Some(tr!("Updater", "G7 Link %1 is available.", update.title()))
        }
        Ok(None) => {
            // Nothing newer on this channel now (it may have just changed):
            // what was found before isn't for this install anymore.
            if found().take().is_some() {
                core_host::host().hub.update(|_| Changes::UPDATE);
            }
            told.then(|| tr!("Updater", "G7 Link is up to date."))
        }
        Err(e) => {
            tracing::info!(error = %e, "couldn't check for updates");
            told.then(|| tr!("Updater", "Couldn't check for updates. Check your internet connection."))
        }
    }
}

fn announce(update: &Update) {
    toast::show(toast::Toast {
        device: TOAST_GROUP.into(),
        key: update.version.clone(),
        title: tr!("Updater", "G7 Link %1 is available", update.title()),
        body: tr!("Updater", "Update now, or later from Settings."),
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: vec![(ACTION_UPDATE.into(), "Update".into())],
        reply: None,
        silent: true,
        progress: None,
        call: false,
    });
}

/// The flag the relauncher passes to the new version.
pub const UPDATED_ARG: &str = "--updated";

/// The file that remembers which version last ran, to notice an update
/// however it was installed (the updater, a package manager, or by hand).
const LAST_VERSION_FILE: &str = "last-version";

/// Records this version as the one that ran, and returns the one before it
/// when this one is newer: the app was just updated.
pub fn note_running_version(data_dir: &Path) -> Option<String> {
    let path = data_dir.join(LAST_VERSION_FILE);
    let previous = std::fs::read_to_string(&path).ok().map(|v| v.trim().to_owned());
    let current = env!("CARGO_PKG_VERSION");
    if previous.as_deref() != Some(current)
        && let Err(e) = std::fs::write(&path, current)
    {
        tracing::warn!(error = %e, "can't note the running version");
    }
    previous.filter(|p| is_newer(current, p))
}

/// Just updated: says so, and when the window was asked for, brings it to
/// the front. Started from the background, the new window would otherwise
/// open behind whatever the user has open.
pub fn announce_update(previous: String, shown: bool) {
    let current = env!("CARGO_PKG_VERSION");
    tracing::info!(from = previous, to = current, "updated");
    after_start(
        shown,
        tr!("Updater", "G7 Link is updated to %1", current),
        tr!("Updater", "Your phone reconnects on its own."),
    );
}

/// The relauncher opened this version again because the update didn't
/// install (the log says why).
pub fn announce_update_failed(shown: bool) {
    tracing::warn!("the update didn't install");
    after_start(
        shown,
        tr!("Updater", "The update didn't install"),
        tr!("Updater", "G7 Link is still on the version you had. Try again from Settings."),
    );
}

fn after_start(shown: bool, title: String, body: String) {
    std::thread::spawn(move || {
        // Once the window exists.
        std::thread::sleep(Duration::from_millis(1500));
        if shown {
            crate::bridge::app::request_activation();
        }
        toast::show(toast::Toast {
            device: TOAST_GROUP.into(),
            key: "updated".into(),
            title,
            body,
            attribution: "G7 Link".into(),
            icon: None,
            image: None,
            actions: Vec::new(),
            reply: None,
            silent: true,
            progress: None,
            call: false,
        });
    });
}
