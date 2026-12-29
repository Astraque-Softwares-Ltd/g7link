// SPDX-License-Identifier: GPL-3.0-or-later
//! Notices that a newer G7 Link has been installed while this one runs, whoever
//! installed it: apt or dnf, the install script, a new AppImage, or the updater when
//! the new version couldn't be opened. This one goes on from the files it has open;
//! the window then offers to relaunch.

use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock},
    time::Duration,
};

use crate::{own_exe, sys, version::is_newer};

/// A new version answers `--version` at once; one that's still being unpacked doesn't.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// A file that doesn't say its version is asked again on later looks, this often.
const TRIES: u8 = 5;

/// What tells a file from the one that takes its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
}

impl Identity {
    fn of(file: &Path) -> Option<Identity> {
        let meta = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
        Some(Identity {
            device: meta.dev(),
            inode: meta.ino(),
            size: meta.size(),
            modified: (meta.mtime(), meta.mtime_nsec()),
        })
    }
}

/// The program's file, and what's known of the one there now.
struct Watched {
    file: PathBuf,
    /// The file this copy was started from.
    running: Identity,
    /// The one last asked for its version, and how often it was.
    asked: Option<(Identity, u8)>,
    /// The version there, when it's newer than this one.
    newer: Option<String>,
}

impl Watched {
    fn new(file: PathBuf) -> Option<Watched> {
        let running = Identity::of(&file)?;
        Some(Watched { file, running, asked: None, newer: None })
    }

    /// Looks at the file again; true when what there is to offer changed.
    fn look(&mut self, current: &str, version_of: impl FnOnce(&Path) -> Option<String>) -> bool {
        // Gone: it's being replaced right now, or was uninstalled.
        let Some(now) = Identity::of(&self.file) else { return self.newer.take().is_some() };
        if now == self.running {
            return self.newer.take().is_some();
        }
        let tries = match self.asked {
            Some((file, tries)) if file == now => tries,
            _ => 0,
        };
        if tries >= TRIES {
            return false;
        }
        let version = version_of(&self.file);
        self.asked = Some((now, if version.is_some() { TRIES } else { tries + 1 }));
        let newer = version.filter(|v| is_newer(v, current));
        let changed = newer != self.newer;
        self.newer = newer;
        changed
    }
}

static WATCHED: OnceLock<Option<Mutex<Watched>>> = OnceLock::new();
/// `Watched::newer`, for the window: it never waits for a look, which can take a while.
static NEWER: Mutex<Option<String>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The file that starts G7 Link: the AppImage, or the program itself.
pub(super) fn file() -> std::io::Result<PathBuf> {
    std::env::var_os("APPIMAGE").map_or_else(own_exe::path, |image| Ok(image.into()))
}

/// Remembers the file this copy runs from. Called as the app starts, before
/// anything can have replaced it.
pub(super) fn start() {
    WATCHED.get_or_init(|| file().ok().and_then(Watched::new).map(Mutex::new));
}

/// Looks at what's installed; true when what there is to offer changed. Mostly one
/// `stat`; a file not seen before is run once for its version (blocking).
pub(super) fn look() -> bool {
    let Some(watched) = WATCHED.get().and_then(Option::as_ref) else { return false };
    let mut watched = lock(watched);
    let changed = watched.look(env!("CARGO_PKG_VERSION"), version_of);
    if changed {
        if let Some(version) = &watched.newer {
            tracing::info!(version, "a newer version is installed; this one is still running");
        }
        lock(&NEWER).clone_from(&watched.newer);
    }
    changed
}

/// The newer version that's installed already, if there is one.
pub(super) fn newer() -> Option<String> {
    lock(&NEWER).clone()
}

fn version_of(file: &Path) -> Option<String> {
    let output = sys::run_cmd_timeout(file.to_str()?, &["--version"], ANSWER_WITHIN)?;
    output.status.success().then(|| version_in(&String::from_utf8_lossy(&output.stdout))).flatten()
}

/// The version in `g7link-desktop 0.1.47`.
fn version_in(said: &str) -> Option<String> {
    let version = said.lines().next()?.trim().strip_prefix("g7link-desktop ")?;
    let plain = version.len() <= 40
        && version.starts_with(|c: char| c.is_ascii_digit())
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    plain.then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that says its version, put in place as a package manager does. The
    /// shell writes it: a file this process had open for writing may count as busy.
    fn install(file: &Path, says: &str) {
        const SCRIPT: &str = "printf '#!/bin/sh\\necho g7link-desktop %s\\n' \"$2\" > \"$1.new\" \
                              && chmod 755 \"$1.new\" && mv \"$1.new\" \"$1\"";
        let done = std::process::Command::new("sh").args(["-c", SCRIPT, "sh"]).arg(file).arg(says).status();
        assert!(done.unwrap().success());
    }

    #[test]
    fn a_newer_version_put_in_its_place_is_noticed_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("g7link-desktop");
        install(&file, "0.1.47");
        let mut watched = Watched::new(file.clone()).unwrap();
        assert!(!watched.look("0.1.47", |_| panic!("the same file isn't asked")));

        install(&file, "0.1.48");
        assert!(watched.look("0.1.47", version_of));
        assert_eq!(watched.newer.as_deref(), Some("0.1.48"));
        assert!(!watched.look("0.1.47", |_| panic!("asked once")));
        assert_eq!(watched.newer.as_deref(), Some("0.1.48"));

        // Another update before the relaunch.
        install(&file, "0.1.49");
        assert!(watched.look("0.1.47", version_of));
        assert_eq!(watched.newer.as_deref(), Some("0.1.49"));

        // Uninstalled: nothing to relaunch into.
        std::fs::remove_file(&file).unwrap();
        assert!(watched.look("0.1.47", version_of));
        assert_eq!(watched.newer, None);
    }

    #[test]
    fn the_same_or_an_older_version_is_no_update() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("g7link-desktop");
        install(&file, "0.1.47");
        let mut watched = Watched::new(file.clone()).unwrap();
        for says in ["0.1.47", "0.1.46"] {
            install(&file, says);
            assert!(!watched.look("0.1.47", version_of), "{says}");
            assert_eq!(watched.newer, None);
        }
    }

    #[test]
    fn a_file_still_being_unpacked_is_asked_again_but_not_forever() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("g7link-desktop");
        install(&file, "0.1.47");
        let mut watched = Watched::new(file.clone()).unwrap();
        install(&file, "0.1.48");
        assert!(!watched.look("0.1.47", |_| None));
        assert!(watched.look("0.1.47", version_of), "its libraries are there now");

        install(&file, "0.1.49");
        let mut asked = 0;
        for _ in 0..20 {
            watched.look("0.1.47", |_| {
                asked += 1;
                None
            });
        }
        assert_eq!(asked, TRIES);
    }

    #[test]
    fn only_our_own_answer_is_a_version() {
        assert_eq!(version_in("g7link-desktop 0.1.48\n").as_deref(), Some("0.1.48"));
        assert_eq!(version_in("g7link-desktop 0.2.0-nightly.7\n").as_deref(), Some("0.2.0-nightly.7"));
        for said in
            ["", "0.1.48", "other 0.1.48", "g7link-desktop ", "g7link-desktop 0.1'; x", "g7link-desktop -x"]
        {
            assert_eq!(version_in(said), None, "{said}");
        }
    }
}
