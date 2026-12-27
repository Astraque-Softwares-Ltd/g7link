// SPDX-License-Identifier: GPL-3.0-or-later
//! The notification server's signals: clicks, replies and closed notifications.

use std::time::Duration;

use super::TOASTER;
use super::session::{dbus_session, reset_dbus_session};

/// What the notification service says about a notification of ours.
/// `ActivationToken` comes just before the `ActionInvoked` of a click: it is
/// what lets a window of ours take the focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MonitorSignal {
    ActivationToken { id: u32, token: String },
    ActionInvoked { id: u32, action_key: String },
    NotificationReplied { id: u32, text: String },
    NotificationClosed { id: u32, reason: u32 },
}

pub(super) fn monitor_loop() {
    loop {
        // Use the SAME shared D-Bus session connection as `send_notification()` so
        // unicast `ActionInvoked`, `NotificationReplied`, and `NotificationClosed`
        // signals sent to our caller unique name (`:1.x`) are received here.
        let Some(conn) = dbus_session() else {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };
        let Ok(rule) = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.Notifications")
            .and_then(|b| b.path("/org/freedesktop/Notifications"))
            .map(|b| b.build())
        else {
            return;
        };
        let Ok(iter) = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None) else {
            let _ = reset_dbus_session();
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };

        for msg in iter {
            let Ok(msg) = msg else {
                let _ = reset_dbus_session();
                break;
            };
            if let Some(signal) = parse_dbus_signal(&msg) {
                let (event, token, done, callback) = TOASTER
                    .get()
                    .and_then(|mutex| {
                        let mut guard = mutex.lock().ok()?;
                        let ev = guard.handle_signal(signal);
                        let token = guard.window_token.take();
                        let done = guard.done_token.take();
                        let cb = guard.on_event.clone();
                        Some((ev, token, done, cb))
                    })
                    .unwrap_or((None, None, None, None));
                // Before the event: the window it opens is then shown with the
                // token, so it gets the focus and the desktop stops waiting for
                // one (GNOME shows a busy pointer until then, or for 15 seconds).
                if let Some(token) = token {
                    crate::bridge::native::ffi::linux_set_activation_token(&token);
                }
                // A click that opens no window ends the wait at once, with no
                // window raised.
                if let Some(token) = done {
                    super::super::launch_feedback::done(token);
                }
                if let (Some(event), Some(cb)) = (event, callback) {
                    cb(event);
                }
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Whether `token` can be an activation token: short, and without control
/// characters (it goes into an environment variable).
pub(in crate::sys) fn is_activation_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 256 && !token.chars().any(char::is_control)
}

/// Deserializes a D-Bus signal from `org.freedesktop.Notifications` into a [`MonitorSignal`].
pub fn parse_dbus_signal(msg: &zbus::message::Message) -> Option<MonitorSignal> {
    let header = msg.header();
    if header.message_type() != zbus::message::Type::Signal {
        return None;
    }
    if header.interface().map(|i| i.as_str()) != Some("org.freedesktop.Notifications") {
        return None;
    }
    let member = header.member()?.as_str();
    match member {
        "ActivationToken" => {
            let (id, token) = msg.body().deserialize::<(u32, String)>().ok()?;
            Some(MonitorSignal::ActivationToken { id, token })
        }
        "ActionInvoked" => {
            let (id, action_key) = msg.body().deserialize::<(u32, String)>().ok()?;
            Some(MonitorSignal::ActionInvoked { id, action_key })
        }
        "NotificationReplied" => {
            let (id, text) = msg.body().deserialize::<(u32, String)>().ok()?;
            Some(MonitorSignal::NotificationReplied { id, text })
        }
        "NotificationClosed" => {
            let (id, reason) = msg.body().deserialize::<(u32, u32)>().ok()?;
            Some(MonitorSignal::NotificationClosed { id, reason })
        }
        _ => None,
    }
}
