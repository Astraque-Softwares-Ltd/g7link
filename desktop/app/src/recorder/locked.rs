// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether this PC is locked, for a recording that must not go on then.
//!
//! GNOME, KDE and most desktops tell logind. The lockers used with window
//! managers often don't, so those are looked for too: a desktop's own screen
//! saver is asked, and a locker that runs only while the screen is locked is
//! found among the programs.

use std::fs;

use crate::sys;

/// Programs that run for as long as the screen is locked.
const LOCKERS: [&str; 10] = [
    "gtklock",
    "hyprlock",
    "i3lock",
    "physlock",
    "slock",
    "swaylock",
    "waylock",
    "wlock",
    "xsecurelock",
    "xtrlock",
];

/// Screen savers that say whether they are on, and where.
const SAVERS: [(&str, &str); 4] = [
    ("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver"),
    ("org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver"),
    ("org.mate.ScreenSaver", "/org/mate/ScreenSaver"),
    ("org.xfce.ScreenSaver", "/org/xfce/ScreenSaver"),
];

/// Who can tell on this desktop.
#[derive(Debug, Default)]
pub(super) struct Lock {
    savers: Vec<(&'static str, &'static str)>,
}

impl Lock {
    pub(super) fn find() -> Lock {
        let answers = |&(name, path): &(&'static str, &'static str)| is_on(name, path).is_some();
        Lock { savers: SAVERS.into_iter().filter(answers).collect() }
    }

    pub(super) fn is_locked(&self) -> bool {
        sys::still_locked()
            || self.savers.iter().any(|&(name, path)| is_on(name, path) == Some(true))
            || locker_runs()
    }
}

/// `None` when that screen saver isn't here or doesn't say.
fn is_on(name: &str, path: &str) -> Option<bool> {
    sys::with_session_bus(|conn| {
        // Asking one that isn't running would start it.
        let bus = zbus::blocking::fdo::DBusProxy::new(conn)?;
        if !bus.name_has_owner(name.try_into()?)? {
            return Ok(None);
        }
        let reply = conn.call_method(Some(name), path, Some(name), "GetActive", &())?;
        reply.body().deserialize::<bool>().map(Some)
    })
    .flatten()
}

/// Whether one of [`LOCKERS`] runs for this user.
fn locker_runs() -> bool {
    let Ok(programs) = fs::read_dir("/proc") else { return false };
    let user = login_user("self");
    programs.flatten().any(|program| {
        let id = program.file_name();
        let Some(id) = id.to_str().filter(|id| id.bytes().all(|b| b.is_ascii_digit())) else { return false };
        let Ok(name) = fs::read(format!("/proc/{id}/comm")) else { return false };
        // Another user's locker locks another screen. Not every PC keeps count
        // of who logged in.
        LOCKERS.iter().any(|locker| locker.as_bytes() == name.trim_ascii_end())
            && (user.is_none() || login_user(id).is_none_or(|other| Some(other) == user))
    })
}

/// The user who logged in to start a program. Lockers may run as another one.
fn login_user(id: &str) -> Option<u32> {
    let user = fs::read_to_string(format!("/proc/{id}/loginuid")).ok()?;
    user.trim().parse().ok().filter(|&user| user != u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    #[test]
    fn a_locker_that_tells_nobody_is_found_while_it_runs() {
        if locker_runs() {
            return; // Tested on a locked PC.
        }
        let folder = tempfile::tempdir().expect("a folder");
        let locker = folder.path().join("swaylock");
        std::os::unix::fs::symlink("/bin/sh", &locker).expect("linked");
        // It waits for a line that never comes.
        let mut child = Command::new(&locker)
            .args(["-c", "read line; exit"])
            .stdin(Stdio::piped())
            .spawn()
            .expect("started");
        let began = Instant::now();
        while !locker_runs() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let found = locker_runs();
        let _ = child.kill();
        let _ = child.wait();
        assert!(found);
        assert!(!locker_runs(), "it's gone again");
    }
}
