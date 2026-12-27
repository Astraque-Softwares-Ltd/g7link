// SPDX-License-Identifier: GPL-3.0-or-later
//! Do not disturb for a while: whichever switch this desktop has for its
//! notifications, put back as it was, also when the app or the computer
//! doesn't get to do so.

use std::{
    io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use zbus::blocking::Connection;

use crate::atomic_file;

use super::{run_cmd_timeout, with_session_bus};

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// Says which switch was used, until it's put back.
const MARKER: &str = "quiet.json";
const PATIENCE: Duration = Duration::from_secs(2);

/// Waits until its input ends, which it also does with the app that holds it,
/// and then runs the rest of its arguments.
const GUARD: &str = r#"marker="$1"; shift; cat >/dev/null; "$@"; rm -f -- "$marker""#;

/// A program that says whether notifications are off, and switches them.
#[derive(Debug, Clone, Copy)]
struct Switch<'a> {
    /// The notification service it belongs to, as that calls itself.
    server: &'a str,
    ask: &'a [&'a str],
    /// The answer when they're shown.
    shown: &'a str,
    hide: &'a [&'a str],
    show: &'a [&'a str],
}

/// One that's kept in GSettings.
macro_rules! setting {
    ($server:literal, $schema:literal, $key:literal, $shown:literal, $hidden:literal) => {
        Switch {
            server: $server,
            ask: &["gsettings", "get", $schema, $key],
            shown: $shown,
            hide: &["gsettings", "set", $schema, $key, $hidden],
            show: &["gsettings", "set", $schema, $key, $shown],
        }
    };
}

const SWITCHES: [Switch<'static>; 6] = [
    setting!("gnome-shell", "org.gnome.desktop.notifications", "show-banners", "true", "false"),
    setting!("cinnamon", "org.cinnamon.desktop.notifications", "display-notifications", "true", "false"),
    setting!("Notification Daemon", "org.mate.NotificationDaemon", "do-not-disturb", "false", "true"),
    Switch {
        server: "Xfce Notify Daemon",
        ask: &["xfconf-query", "-c", "xfce4-notifyd", "-p", "/do-not-disturb"],
        shown: "false",
        hide: &[
            "xfconf-query",
            "-c",
            "xfce4-notifyd",
            "-p",
            "/do-not-disturb",
            "-n",
            "-t",
            "bool",
            "-s",
            "true",
        ],
        show: &[
            "xfconf-query",
            "-c",
            "xfce4-notifyd",
            "-p",
            "/do-not-disturb",
            "-n",
            "-t",
            "bool",
            "-s",
            "false",
        ],
    },
    Switch {
        server: "dunst",
        ask: &["dunstctl", "is-paused"],
        shown: "false",
        hide: &["dunstctl", "set-paused", "true"],
        show: &["dunstctl", "set-paused", "false"],
    },
    Switch {
        server: "SwayNotificationCenter",
        ask: &["swaync-client", "--get-dnd", "--skip-wait"],
        shown: "false",
        hide: &["swaync-client", "--dnd-on", "--skip-wait"],
        show: &["swaync-client", "--dnd-off", "--skip-wait"],
    },
];

/// Runs a command, for what it says.
fn run(command: &[&str]) -> Option<String> {
    let (program, arguments) = command.split_first()?;
    let output = run_cmd_timeout(program, arguments, PATIENCE)?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

impl Switch<'_> {
    fn named(server: &str) -> Option<&'static Switch<'static>> {
        SWITCHES.iter().find(|switch| switch.server.eq_ignore_ascii_case(server))
    }

    /// Hides them until the guard's input ends. `None` if they're hidden
    /// already, or can't be.
    fn hold(&self, folder: &Path) -> Option<Child> {
        if run(self.ask)? != self.shown {
            return None;
        }
        let marker = folder.join(MARKER);
        let guard = || -> io::Result<Child> {
            // Noted first: the computer may go off at any moment.
            atomic_file::write_json(&marker, &self.server)?;
            Command::new("sh")
                .args(["-c", GUARD, "sh"])
                .arg(&marker)
                .args(self.show)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                // Not ended with the app by whatever ends that.
                .process_group(0)
                .spawn()
        };
        let guard = match guard() {
            Ok(guard) => guard,
            Err(error) => {
                tracing::warn!(%error, "can't hide notifications");
                let _ = std::fs::remove_file(&marker);
                return None;
            }
        };
        run(self.hide);
        Some(guard)
    }
}

/// Notifications don't show until it's dropped.
pub(crate) struct Quiet(Held);

enum Held {
    /// The desktop forgets it with the connection.
    Asked(#[expect(dead_code, reason = "held open")] Connection),
    Switched(Child),
}

/// The notification service's name, and whether apps can ask it to be quiet.
fn service() -> Option<(String, bool)> {
    with_session_bus(|bus| {
        let call = |method| bus.call_method(Some(NOTIFICATIONS), PATH, Some(NOTIFICATIONS), method, &());
        let (name, ..): (String, String, String, String) =
            call("GetServerInformation")?.body().deserialize()?;
        let can: Vec<String> = call("GetCapabilities")?.body().deserialize()?;
        Ok((name, can.iter().any(|can| can == "inhibitions")))
    })
}

fn ask_for_quiet(reason: &str) -> zbus::Result<Connection> {
    let bus = Connection::session()?;
    let hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> = Default::default();
    let body = ("app.g7link.G7Link", reason, hints);
    bus.call_method(Some(NOTIFICATIONS), PATH, Some(NOTIFICATIONS), "Inhibit", &body)?;
    Ok(bus)
}

/// Whether this desktop has a switch for them that an app can use.
pub(crate) fn possible() -> bool {
    service().is_some_and(|(name, asks)| asks || Switch::named(&name).is_some_and(|s| run(s.ask).is_some()))
}

impl Quiet {
    /// Hides notifications for `reason`. `None` if they're hidden already, or
    /// this desktop has no way to. `folder` is for a note, should the computer
    /// go off meanwhile.
    pub(crate) fn begin(reason: &str, folder: &Path) -> Option<Self> {
        let (name, asks) = service()?;
        if asks {
            return match ask_for_quiet(reason) {
                Ok(bus) => Some(Self(Held::Asked(bus))),
                Err(error) => {
                    tracing::warn!(%error, "can't hide notifications");
                    None
                }
            };
        }
        Some(Self(Held::Switched(Switch::named(&name)?.hold(folder)?)))
    }
}

/// Lets go of the guard, which shows them again.
fn release(guard: &mut Child) {
    guard.stdin = None;
    let began = Instant::now();
    while began.elapsed() < PATIENCE {
        if !matches!(guard.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        if let Held::Switched(guard) = &mut self.0 {
            release(guard);
        }
    }
}

/// Shows notifications again if the computer went off while they were hidden.
pub(crate) fn put_back(folder: &Path) {
    let marker = folder.join(MARKER);
    if !marker.exists() {
        return;
    }
    let server: String = atomic_file::read_json(&marker);
    if let Some(switch) = Switch::named(&server) {
        run(switch.show);
    }
    let _ = std::fs::remove_file(&marker);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_come_back_when_its_let_go_of_and_when_the_app_dies() {
        let folder = tempfile::tempdir().expect("a folder");
        let setting = folder.path().join("setting");
        let marker = folder.path().join(MARKER);
        let write = |value: &str| format!("echo {value} > '{}'", setting.display());
        let (hide, show) = (write("false"), write("true"));
        let file = setting.to_string_lossy().into_owned();
        let switch = Switch {
            server: "a test's",
            ask: &["cat", &file],
            shown: "true",
            hide: &["sh", "-c", &hide],
            show: &["sh", "-c", &show],
        };
        let now = || std::fs::read_to_string(&setting).unwrap_or_default().trim().to_owned();

        assert!(switch.hold(folder.path()).is_none(), "there's no such setting");
        std::fs::write(&setting, "false").expect("written");
        assert!(switch.hold(folder.path()).is_none(), "the user hides them already");
        assert!(!marker.exists());

        std::fs::write(&setting, "true").expect("written");
        let guard = switch.hold(folder.path()).expect("they can be hidden");
        assert_eq!((now().as_str(), marker.exists()), ("false", true));
        drop(Quiet(Held::Switched(guard)));
        assert_eq!((now().as_str(), marker.exists()), ("true", false));

        let mut guard = switch.hold(folder.path()).expect("again");
        assert_eq!(now(), "false");
        // As when the app is killed: nobody waits, its end of the pipe is gone.
        drop(guard.stdin.take());
        guard.wait().expect("it ends by itself");
        assert_eq!((now().as_str(), marker.exists()), ("true", false));
    }

    #[test]
    fn every_switch_is_whole() {
        for switch in &SWITCHES {
            assert_eq!(switch.ask[0], switch.hide[0]);
            assert_eq!(switch.hide[0], switch.show[0]);
            assert_ne!(switch.hide, switch.show);
            assert!(Switch::named(&switch.server.to_uppercase()).is_some());
        }
        assert!(Switch::named("").is_none());
    }

    #[test]
    fn a_note_of_an_unknown_service_goes_away() {
        let folder = tempfile::tempdir().expect("a folder");
        put_back(folder.path());
        atomic_file::write_json(&folder.path().join(MARKER), &"nobody's").expect("noted");
        put_back(folder.path());
        assert!(!folder.path().join(MARKER).exists());
    }
}
