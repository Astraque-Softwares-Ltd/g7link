// SPDX-License-Identifier: GPL-3.0-or-later
//! The window in use before one of G7 Link's own, so that a paste goes back to it.

use std::{
    collections::HashMap,
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
};

use super::{
    has_wayland_display, has_x11_display,
    x11::{x11_focus_window, x11_is_window_alive_and_visible, x11_query_active_window},
};

pub(super) static LAST_EXTERNAL_WINDOW: Mutex<Option<(isize, String)>> = Mutex::new(None);
static WINDOW_ID_MAP: OnceLock<Mutex<HashMap<isize, String>>> = OnceLock::new();

pub(super) fn window_id_map() -> &'static Mutex<HashMap<isize, String>> {
    WINDOW_ID_MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn is_g7link_title(title: &str) -> bool {
    let trimmed = title.trim();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.is_empty() || lower.starts_with("g7link") || lower.starts_with("g7 link")
}

fn parse_window_handle(raw: &str) -> Option<isize> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let handle = if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        isize::from_str_radix(hex, 16).ok()?
    } else if let Ok(num) = trimmed.parse::<isize>() {
        num
    } else {
        // Deterministic non-zero hash for non-numeric window identifiers (e.g. KWin UUIDs).
        let mut hash: usize = 0xcbf2_9ce4_8422_2325;
        for b in trimmed.as_bytes() {
            hash ^= usize::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        let h = (hash as isize).wrapping_abs();
        if h == 0 { 1 } else { h }
    };
    if handle == 0 {
        return None;
    }
    if let Ok(mut map) = window_id_map().lock() {
        map.insert(handle, trimmed.to_owned());
    }
    Some(handle)
}

fn raw_window_id(xwin: isize) -> String {
    if let Ok(map) = window_id_map().lock()
        && let Some(raw) = map.get(&xwin)
    {
        return raw.clone();
    }
    xwin.to_string()
}

fn run_command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

pub(super) fn is_numeric_window_id(xwin: isize) -> bool {
    if xwin <= 0 {
        return false;
    }
    if let Ok(map) = window_id_map().lock()
        && let Some(raw) = map.get(&xwin)
    {
        let trimmed = raw.trim();
        return trimmed.starts_with("0x")
            || trimmed.starts_with("0X")
            || trimmed.bytes().all(|b| b.is_ascii_digit());
    }
    true
}

/// Queries the currently active external window via X11 `_NET_ACTIVE_WINDOW`
/// (in-process), `kdotool` (KDE Wayland), or `xdotool`, ignoring G7 Link's own windows.
pub fn query_active_window() -> Option<(isize, String)> {
    if has_x11_display()
        && let Some((xwin, title)) = x11_query_active_window()
    {
        return Some((xwin, title));
    }
    if has_wayland_display()
        && let Some(raw_id) = run_command_stdout("kdotool", &["getactivewindow"])
        && let Some(xwin) = parse_window_handle(&raw_id)
        && let Some(title) = run_command_stdout("kdotool", &["getwindowname", &raw_id])
        && !is_g7link_title(&title)
    {
        return Some((xwin, title));
    }
    if has_x11_display()
        && let Some(raw_id) = run_command_stdout("xdotool", &["getactivewindow"])
        && let Some(xwin) = parse_window_handle(&raw_id)
        && let Some(title) = run_command_stdout("xdotool", &["getwindowname", &raw_id])
        && !is_g7link_title(&title)
    {
        return Some((xwin, title));
    }
    None
}

/// Records the current foreground window if it belongs to an external
/// user-facing application (not G7 Link itself).
pub fn record_foreground_window() {
    if let Some((xwin, title)) = query_active_window() {
        let mut guard = LAST_EXTERNAL_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((xwin, title));
    }
}

/// Captures the last active external foreground window `(xwin, title)` at the
/// moment a Continuity Camera request begins. Returns `None` honestly when no
/// live external window can be inspected.
pub fn snapshot_target_window() -> Option<(isize, String)> {
    if let Some((xwin, title)) = query_active_window() {
        let mut guard = LAST_EXTERNAL_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((xwin, title.clone()));
        return Some((xwin, title));
    }
    let cached = LAST_EXTERNAL_WINDOW.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    if is_window_alive_and_visible(cached.0) { Some(cached) } else { None }
}

/// Returns true if `xwin` still refers to an existing, visible top-level window.
pub fn is_window_alive_and_visible(xwin: isize) -> bool {
    if xwin == 0 {
        return false;
    }
    if has_x11_display() && x11_is_window_alive_and_visible(xwin) {
        return true;
    }
    let raw_id = raw_window_id(xwin);
    if has_wayland_display()
        && let Some(title) = run_command_stdout("kdotool", &["getwindowname", &raw_id])
        && !title.is_empty()
    {
        return true;
    }
    if has_x11_display()
        && let Some(title) = run_command_stdout("xdotool", &["getwindowname", &raw_id])
        && !title.is_empty()
    {
        return true;
    }
    false
}

/// Restores and brings `xwin` to the foreground so a paste shortcut can be
/// synthesized into it. Returns false if the window is gone or cannot be focused.
pub fn focus_window(xwin: isize) -> bool {
    if !is_window_alive_and_visible(xwin) {
        return false;
    }
    if has_x11_display() && x11_focus_window(xwin) {
        return true;
    }
    let raw_id = raw_window_id(xwin);
    if has_wayland_display()
        && Command::new("kdotool")
            .args(["windowactivate", &raw_id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        return true;
    }
    if has_x11_display() {
        if Command::new("xdotool")
            .args(["windowactivate", &raw_id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return true;
        }
        if Command::new("wmctrl")
            .args(["-i", "-a", &raw_id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return true;
        }
    }
    false
}

/// If the window manager prevented `focus_window` from making `xwin` the
/// active window on X11, sends `Ctrl+V` directly to `xwin`.
pub fn send_paste_fallback_if_not_foreground(xwin: isize) {
    if xwin == 0 || !has_x11_display() {
        return;
    }
    if query_active_window().is_some_and(|(active, _)| active == xwin) {
        return;
    }
    let raw_id = raw_window_id(xwin);
    let _ = Command::new("xdotool")
        .args(["key", "--window", &raw_id, "--clearmodifiers", "ctrl+v"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Applies `_NET_WM_STATE_ABOVE` and `_NET_WM_STATE_SKIP_TASKBAR` to a
/// top-level window matching `title` on X11 so the Shelf stays above normal
/// windows and off the taskbar without blocking or panicking.
pub fn apply_no_activate_style_by_title(title: &str) {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || !has_x11_display() {
        return;
    }
    let Some(ids) = run_command_stdout("xdotool", &["search", "--name", trimmed]) else {
        return;
    };
    for id in ids.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let _ = Command::new("xprop")
            .args([
                "-id",
                id,
                "-f",
                "_NET_WM_STATE",
                "32a",
                "-set",
                "_NET_WM_STATE",
                "_NET_WM_STATE_ABOVE,_NET_WM_STATE_SKIP_TASKBAR",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
