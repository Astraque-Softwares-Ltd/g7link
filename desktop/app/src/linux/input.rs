// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthesizes mouse and keyboard input on Linux for a paired phone acting as
//! a touchpad, keyboard, or presentation remote (`docs/protocol/remote.md`),
//! as well as reverse PC mirror touch injection.
//!
//! Input backends are tried in order of lowest overhead and broadest display-server
//! support:
//! 1. In-process `/dev/uinput` virtual input device (works on both X11 and Wayland).
//! 2. On Wayland: in-process `org.freedesktop.portal.RemoteDesktop` D-Bus session.
//! 3. On X11 / XWayland: in-process `libX11.so.6` + `libXtst.so.6` (`XTest`).
//! 4. Subprocess fallbacks (`ydotool`, `wtype`, `xdotool`), piping text via stdin
//!    so typed strings never appear in `/proc/<pid>/cmdline`.

use std::{
    io::Write,
    process::{Command, Stdio},
};

mod idle;
mod keys;
mod lock;
mod motion;
mod pointer;
mod portal;
mod reply;
#[cfg(test)]
mod tests;
mod typing;
mod uinput;
mod xtest;

pub(crate) use idle::idle_ms;
pub use idle::is_user_active_within_ms;
pub use keys::{edit, press_key, press_key_checked, slide};
pub(crate) use lock::lock_state;
pub use pointer::{mirror_touch, mouse_button, move_absolute, move_relative, release_held_buttons, scroll};
use portal::has_remote_desktop_portal;
pub use reply::{ReplyKey, press_reply, reply_keyboard, reply_keyboard_possible};
pub use typing::{type_text, type_text_checked};
pub use uinput::prepare;
use uinput::uinput_writable;
use xtest::x11_test_api;

/// Returns `true` when input synthesis is supported in the current desktop session.
pub fn is_available() -> bool {
    if uinput_writable() {
        return true;
    }
    if has_x11_display() && (x11_test_api().is_some() || has_executable_in_path("xdotool")) {
        return true;
    }
    if has_wayland_display()
        && (has_executable_in_path("ydotool")
            || has_executable_in_path("wtype")
            || has_remote_desktop_portal())
    {
        return true;
    }
    false
}

fn has_executable_in_path(binary: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(binary).is_file()))
}

fn has_display_env() -> bool {
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn has_wayland_display() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn has_x11_display() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
}

fn run_quiet(program: &str, args: &[&str]) -> bool {
    if !has_display_env() {
        return false;
    }
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn run_with_stdin(program: &str, args: &[&str], input: &[u8]) -> bool {
    if !has_display_env() {
        return false;
    }
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(input).is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    child.wait().is_ok_and(|s| s.success())
}
