// SPDX-License-Identifier: GPL-3.0-or-later
//! The session bus connection notifications go over, what the notification server
//! can show, and whether notifications are on.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static DBUS_SESSION: OnceLock<Mutex<Option<zbus::blocking::Connection>>> = OnceLock::new();

/// Returns the shared D-Bus session connection so `Notify`, `CloseNotification`,
/// and `monitor_loop()` all share the same unique bus name (`:1.x`).
pub(super) fn dbus_session() -> Option<zbus::blocking::Connection> {
    let mutex = DBUS_SESSION.get_or_init(|| Mutex::new(None));
    let mut guard = mutex.lock().ok()?;
    if guard.is_none() {
        *guard = zbus::blocking::Connection::session().ok();
    }
    guard.clone()
}

pub(super) fn reset_dbus_session() -> Option<zbus::blocking::Connection> {
    let mutex = DBUS_SESSION.get_or_init(|| Mutex::new(None));
    let mut guard = mutex.lock().ok()?;
    *guard = zbus::blocking::Connection::session().ok();
    // A new connection may reach a different notification server.
    *CAPABILITIES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    guard.clone()
}

/// What the notification server says it can show (`GetCapabilities`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Capabilities {
    /// Bold, italics and entities in the body; without it, markup shows as text.
    pub body_markup: bool,
    /// Buttons, including the default action when the notification is clicked.
    pub actions: bool,
    /// A reply field in the notification (KDE Plasma).
    pub inline_reply: bool,
}

impl Capabilities {
    pub(crate) fn from_list(list: &[String]) -> Self {
        let has = |name: &str| list.iter().any(|c| c == name);
        Capabilities {
            body_markup: has("body-markup"),
            actions: has("actions"),
            inline_reply: has("inline-reply"),
        }
    }
}

static CAPABILITIES: Mutex<Option<Capabilities>> = Mutex::new(None);

/// The server's capabilities, asked once per connection. When there is no
/// server to ask, plain text and no buttons.
pub(super) fn capabilities() -> Capabilities {
    if let Some(caps) = *CAPABILITIES.lock().unwrap_or_else(|e| e.into_inner()) {
        return caps;
    }
    let Some(list) = with_session_connection(|conn| {
        let msg = conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "GetCapabilities",
            &(),
        )?;
        msg.body().deserialize::<Vec<String>>()
    }) else {
        return Capabilities::default();
    };
    let caps = Capabilities::from_list(&list);
    *CAPABILITIES.lock().unwrap_or_else(|e| e.into_inner()) = Some(caps);
    caps
}

pub(super) fn with_session_connection<T, F>(mut op: F) -> Option<T>
where
    T: Send,
    F: FnMut(&zbus::blocking::Connection) -> zbus::Result<T> + Send,
{
    super::super::non_tokio(|| {
        let conn = dbus_session()?;
        if !super::super::dbus_name_has_owner(&conn, "org.freedesktop.Notifications") {
            return None;
        }
        match op(&conn) {
            Ok(val) => Some(val),
            Err(zbus::Error::InputOutput(_) | zbus::Error::Handshake(_)) => {
                let retry_conn = reset_dbus_session()?;
                if !super::super::dbus_name_has_owner(&retry_conn, "org.freedesktop.Notifications") {
                    return None;
                }
                op(&retry_conn).ok()
            }
            Err(_) => None,
        }
    })
}

/// Checks whether desktop notifications are currently enabled (not inhibited via
/// `org.freedesktop.Notifications` `Inhibited` property and not disabled in GNOME's
/// `org.gnome.desktop.notifications` `show-banners`).
pub fn enabled() -> bool {
    if cfg!(test) {
        return true;
    }
    // Asked each time the window comes to the front, on the GUI thread: keep
    // the answer for a while instead of asking D-Bus and gsettings every time.
    static CACHED: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);
    const KEEP: Duration = Duration::from_secs(30);
    if let Some((at, value)) = *CACHED.lock().unwrap_or_else(|e| e.into_inner())
        && at.elapsed() < KEEP
    {
        return value;
    }
    let value = query_enabled();
    *CACHED.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), value));
    value
}

fn query_enabled() -> bool {
    if let Some(inhibited) = with_session_connection(|conn| {
        let msg = conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.Notifications", "Inhibited"),
        )?;
        let body = msg.body();
        if let Ok(val) = body.deserialize::<zbus::zvariant::OwnedValue>()
            && let Ok(b) = bool::try_from(val)
        {
            return Ok(b);
        }
        if let Ok((val,)) = body.deserialize::<(zbus::zvariant::OwnedValue,)>()
            && let Ok(b) = bool::try_from(val)
        {
            return Ok(b);
        }
        Ok(false)
    }) && inhibited
    {
        return false;
    }

    let is_gnome = std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .map(|d| d.to_ascii_lowercase().contains("gnome"))
        .unwrap_or(false);
    if is_gnome
        && let Ok(output) = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.notifications", "show-banners"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        && output.status.success()
        && String::from_utf8_lossy(&output.stdout).trim() == "false"
    {
        return false;
    }

    true
}
