// SPDX-License-Identifier: GPL-3.0-or-later
//! How long since anyone used this PC's mouse or keyboard.

use std::process::{Command, Stdio};

use super::{has_display_env, has_wayland_display, has_x11_display};

/// Parses idle milliseconds from `xprintidle` output (`"8801\n"`) or D-Bus
/// `GetIdletime` / `GetSessionIdleTime` output (`"(uint64 8801,)"` or `"(uint32 8,)"`).
pub(crate) fn parse_idle_output_ms(raw: &str, is_seconds: bool) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = trimmed.parse::<u64>() {
        return Some(if is_seconds { val.saturating_mul(1000) } else { val });
    }
    for token in trimmed.split(|c: char| !c.is_ascii_digit()) {
        if !token.is_empty()
            && token != "64"
            && token != "32"
            && let Ok(val) = token.parse::<u64>()
        {
            return Some(if is_seconds { val.saturating_mul(1000) } else { val });
        }
    }
    None
}

/// Idle milliseconds from the desktop's idle monitor, if it has one.
fn bus_idle_ms(conn: &zbus::blocking::Connection) -> zbus::Result<Option<u64>> {
    // GNOME Mutter IdleMonitor returns u64 milliseconds.
    if super::super::name_has_owner(conn, "org.gnome.Mutter.IdleMonitor")? {
        match conn.call_method(
            Some("org.gnome.Mutter.IdleMonitor"),
            "/org/gnome/Mutter/IdleMonitor/Core",
            Some("org.gnome.Mutter.IdleMonitor"),
            "GetIdletime",
            &(),
        ) {
            Ok(reply) => {
                let body = reply.body();
                if let Ok(ms) =
                    body.deserialize::<u64>().or_else(|_| body.deserialize::<(u64,)>().map(|(v,)| v))
                {
                    return Ok(Some(ms));
                }
            }
            Err(error) if super::super::bus_died(&error) => return Err(error),
            Err(_) => {}
        }
    }

    // Freedesktop ScreenSaver (`GetSessionIdleTime` returns u32).
    if super::super::name_has_owner(conn, "org.freedesktop.ScreenSaver")? {
        for path in ["/org/freedesktop/ScreenSaver", "/ScreenSaver"] {
            match conn.call_method(
                Some("org.freedesktop.ScreenSaver"),
                path,
                Some("org.freedesktop.ScreenSaver"),
                "GetSessionIdleTime",
                &(),
            ) {
                Ok(reply) => {
                    let body = reply.body();
                    if let Ok(val) =
                        body.deserialize::<u32>().or_else(|_| body.deserialize::<(u32,)>().map(|(v,)| v))
                    {
                        return Ok(Some(u64::from(val)));
                    }
                }
                Err(error) if super::super::bus_died(&error) => return Err(error),
                Err(_) => {}
            }
        }
    }
    Ok(None)
}

fn query_idle_ms() -> Option<u64> {
    if !has_display_env() {
        return None;
    }

    // 1. On X11, prefer `xprintidle` first (always returns milliseconds). Under
    // Wayland it would ask XWayland, which sees no input from native windows.
    if has_x11_display()
        && !has_wayland_display()
        && let Ok(out) = Command::new("xprintidle").stdin(Stdio::null()).stderr(Stdio::null()).output()
        && out.status.success()
        && let Some(ms) = parse_idle_output_ms(&String::from_utf8_lossy(&out.stdout), false)
    {
        return Some(ms);
    }

    // 2. Query D-Bus idle monitors in-process, on the kept session-bus connection.
    if let Some(ms) = super::super::with_session_bus(bus_idle_ms).flatten() {
        return Some(ms);
    }

    // 3. Fallback to `xprintidle` on Wayland with XWayland if D-Bus idle monitors were unavailable.
    if !has_x11_display()
        && let Ok(out) = Command::new("xprintidle").stdin(Stdio::null()).stderr(Stdio::null()).output()
        && out.status.success()
        && let Some(ms) = parse_idle_output_ms(&String::from_utf8_lossy(&out.stdout), false)
    {
        return Some(ms);
    }

    None
}

/// How long since anyone (a phone's input included) used this PC's
/// keyboard or mouse, when the desktop says.
pub(crate) fn idle_ms() -> Option<u64> {
    query_idle_ms()
}

/// Returns `true` when the user has moved the mouse or pressed a key on this PC
/// within the last `max_idle_ms` milliseconds.
pub fn is_user_active_within_ms(max_idle_ms: u32) -> bool {
    match query_idle_ms() {
        Some(idle_ms) => idle_ms <= u64::from(max_idle_ms),
        None => true,
    }
}
