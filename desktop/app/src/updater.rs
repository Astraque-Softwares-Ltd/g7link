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
//! version. A newer version installed any other way (apt, the install script)
//! is noticed too ([`on_disk`]), and only needs the relaunch.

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
    own_exe,
    state::Changes,
    sys::{autostart, toast},
    version::{self, Channel, is_newer},
};

mod dialog;
mod install;
pub(crate) mod news;
mod on_disk;
mod releases;
#[cfg(test)]
mod tests;

pub use dialog::{offer_json, seen, updated_json};
pub use install::install;
use releases::latest;

const LATEST: &str = "https://api.github.com/repos/Astraque-Softwares-Ltd/g7link/releases/latest";
const FIRST_CHECK: Duration = Duration::from_secs(30);
/// How often a nightly install checks: nightlies are built at most every two
/// hours. A check is a conditional GET, a few hundred bytes when unchanged.
const NIGHTLY_EVERY: Duration = Duration::from_secs(2 * 3600);
const STABLE_EVERY: Duration = Duration::from_secs(12 * 3600);
/// A check asked for early (the window was opened, a phone heard of a new
/// build, the channel changed) waits at least this long after the last one.
const MIN_BETWEEN: Duration = Duration::from_secs(5 * 60);
/// How often the installed program's file is looked at (one `stat`).
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// The toast "device" for update notices.
pub const TOAST_GROUP: &str = "update";
pub const ACTION_OPEN: &str = "open";
/// The key of the notice that an update didn't install, which has nothing new to show.
pub const KEY_FAILED: &str = "failed";

/// A newer build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// A nightly's name ("Amber Clover"), when its feed gave one.
    pub name: Option<String>,
    pub notes_url: String,
    /// What's new in it, in a few short lines.
    pub news: Vec<news::Line>,
    /// How large the installer is, in bytes (0 when that isn't known).
    pub size: u64,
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

/// The update to offer, if any, and whether it's installed already: then only
/// a relaunch is left, so it goes before a build that's still to be downloaded.
pub fn offered() -> Option<(Update, bool)> {
    let found = found().clone();
    match on_disk::newer() {
        Some(version) => Some((installed(version, found), true)),
        None => found.map(|update| (update, false)),
    }
}

/// The installed `version` as an update, with what's known of it when it's the one found.
fn installed(version: String, found: Option<Update>) -> Update {
    found.filter(|update| update.version == version).unwrap_or_else(|| Update {
        name: None,
        notes_url: format!("https://github.com/Astraque-Softwares-Ltd/g7link/releases/tag/v{version}"),
        news: Vec::new(),
        size: 0,
        installer_url: String::new(),
        installer_name: String::new(),
        sums_url: None,
        sha256: None,
        version,
    })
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

/// Looks at what's installed at once, and checks for an update soon (at most
/// every [`MIN_BETWEEN`]), not waiting for the next turn.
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
    own_exe::path().is_ok_and(|exe| autostart::is_installed(&exe))
}

/// Checks soon after startup, then on the channel's schedule ([`check_every`])
/// or sooner when asked ([`check_soon`]), while automatic checks are on.
/// Whether a newer version is installed already is looked at either way.
pub fn start() {
    if !can_update() {
        return;
    }
    on_disk::start();
    let spawned = std::thread::Builder::new().name("updates".into()).spawn(|| {
        let mut last = None;
        let mut next = Instant::now() + FIRST_CHECK;
        loop {
            if on_disk::look() {
                core_host::host().hub.update(|_| Changes::UPDATE);
            }
            if Instant::now() >= next {
                let checked = Instant::now();
                if AUTO.load(Ordering::Relaxed) {
                    check_now(false);
                }
                last = Some(checked);
                next = checked + check_every();
            }
            if wait_for_soon(next.saturating_duration_since(Instant::now()).min(LOOK_EVERY)) {
                next = sooner(next, last);
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "won't check for updates");
    }
}

/// When to check after being asked to early: once the gap since the `last` check
/// is over. The first check after startup keeps its time.
fn sooner(next: Instant, last: Option<Instant>) -> Instant {
    last.map_or(next, |last| next.min(last + MIN_BETWEEN))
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
            *found() = Some(update.clone());
            let host = core_host::host();
            host.hub.update(|_| Changes::UPDATE);
            if first_time(&host.data_dir, &update.version) {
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

/// The file that remembers which update was last announced, so that a
/// version is announced once, not each time the app starts.
const ANNOUNCED_FILE: &str = "announced-version";

fn first_time(data_dir: &Path, version: &str) -> bool {
    let path = data_dir.join(ANNOUNCED_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|announced| announced.trim() == version) {
        return false;
    }
    if let Err(e) = std::fs::write(&path, version) {
        tracing::warn!(error = %e, "can't note the update announced");
    }
    true
}

/// Says there's an update. A click opens its dialog; nothing installs yet.
fn announce(update: &Update) {
    toast::show(toast::Toast {
        device: TOAST_GROUP.into(),
        key: update.version.clone(),
        title: tr!("Updater", "G7 Link %1 is available", update.title()),
        body: tr!("Updater", "Click to see what's new and update."),
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: vec![(ACTION_OPEN.into(), tr!("Updater", "What's new"))],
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
    dialog::updated(previous);
    after_start(
        shown,
        "updated",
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
        KEY_FAILED,
        tr!("Updater", "The update didn't install"),
        tr!("Updater", "G7 Link is still on the version you had. Try again from Settings."),
    );
}

fn after_start(shown: bool, key: &'static str, title: String, body: String) {
    std::thread::spawn(move || {
        // Once the window exists.
        std::thread::sleep(Duration::from_millis(1500));
        if shown {
            crate::bridge::app::request_activation();
        }
        toast::show(toast::Toast {
            device: TOAST_GROUP.into(),
            key: key.into(),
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
