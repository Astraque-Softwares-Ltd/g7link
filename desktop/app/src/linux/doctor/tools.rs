// SPDX-License-Identifier: GPL-3.0-or-later
//! The helper programs and libraries some features need.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::process::{Command, Stdio};

pub(super) fn has_command(cmd: &str) -> bool {
    if cmd.is_empty() || cmd.contains('/') || cmd.contains('\0') {
        return false;
    }
    use std::os::unix::fs::MetadataExt;
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let extra = [Path::new("/usr/sbin"), Path::new("/sbin"), Path::new("/usr/bin"), Path::new("/bin")];
    std::env::split_paths(&path_var).chain(extra.into_iter().map(Path::to_path_buf)).any(|dir| {
        let candidate = dir.join(cmd);
        fs::metadata(&candidate).is_ok_and(|m| {
            if !m.is_file() {
                return false;
            }
            m.mode() & 0o111 != 0
        })
    })
}

/// Returns the names of optional session-relevant helper commands that are not
/// currently installed on `PATH` (`wl-copy`/`wl-paste` on Wayland, `xclip` on
/// X11, and `xdg-open`).
pub fn missing_tools() -> Vec<&'static str> {
    let mut missing = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        for tool in ["wl-copy", "wl-paste"] {
            if !has_command(tool) {
                missing.push(tool);
            }
        }
    }
    if std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) && !has_command("xclip") {
        missing.push("xclip");
    }
    if !has_command("xdg-open") {
        missing.push("xdg-open");
    }
    missing
}

fn session_dbus_has_owner(bus_name: &str) -> bool {
    super::super::non_tokio(|| {
        let Ok(conn) = zbus::blocking::Connection::session() else {
            return false;
        };
        super::super::dbus_name_has_owner(&conn, bus_name)
    })
}

fn has_libxtst() -> bool {
    const CANDIDATES: &[&str] = &[
        "/usr/lib/x86_64-linux-gnu/libXtst.so.6",
        "/lib/x86_64-linux-gnu/libXtst.so.6",
        "/usr/lib64/libXtst.so.6",
        "/usr/lib/libXtst.so.6",
        "/usr/lib/aarch64-linux-gnu/libXtst.so.6",
    ];
    CANDIDATES.iter().any(|p| Path::new(p).exists()) || has_command("xdotool")
}

fn has_v4l2loopback() -> bool {
    if Path::new("/sys/module/v4l2loopback").exists() {
        return true;
    }
    for bin in ["modinfo", "/sbin/modinfo", "/usr/sbin/modinfo"] {
        if Command::new(bin)
            .arg("v4l2loopback")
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

/// Linux-specific checks for features that need something installed or
/// allowed first: `(id, title, ok, detail, fix)`. These don't stop the phone
/// from connecting; the Doctor lists them after the connection checks.
pub fn linux_checks() -> Vec<(String, String, bool, String, Option<&'static str>)> {
    use crate::i18n::tr;
    let mut out = Vec::new();
    let mut check = |id: &str, ok: bool, ready: String, needs: String, how: String| {
        out.push((
            id.to_owned(),
            if ok { ready } else { needs },
            ok,
            if ok { String::new() } else { how },
            None,
        ));
    };

    // GNOME hides tray icons unless the AppIndicator extension is on.
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop.to_ascii_uppercase().contains("GNOME") {
        check(
            "linux-appindicator",
            session_dbus_has_owner("org.kde.StatusNotifierWatcher"),
            tr!("Doctor", "G7 Link is in the top bar"),
            tr!("Doctor", "G7 Link can't show its icon in the top bar"),
            tr!(
                "Doctor",
                "GNOME shows app icons there only with the AppIndicator extension. Install it (gnome-shell-extension-appindicator) and turn it on in Extensions."
            ),
        );
    }

    let uinput_writable = OpenOptions::new().write(true).open("/dev/uinput").is_ok();
    let portal_available = session_dbus_has_owner("org.freedesktop.portal.Desktop");
    let x11_xtst = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) && has_libxtst();
    check(
        "linux-remote-input",
        uinput_writable || portal_available || x11_xtst,
        tr!("Doctor", "Your phone can control this PC"),
        tr!("Doctor", "Your phone can't control this PC yet"),
        tr!(
            "Doctor",
            "The touchpad and keyboard on your phone need the desktop portal (xdg-desktop-portal) or access to /dev/uinput."
        ),
    );

    check(
        "linux-fuse",
        Path::new("/dev/fuse").exists() && (has_command("fusermount3") || has_command("fusermount")),
        tr!("Doctor", "Phone storage can open in your file manager"),
        tr!("Doctor", "Phone storage needs one more step"),
        tr!("Doctor", "Install fuse3 to browse your phone's files in your file manager."),
    );

    check(
        "linux-audio",
        has_command("pactl") || has_command("wpctl") || has_command("pw-play") || has_command("aplay"),
        tr!("Doctor", "Sound is ready"),
        tr!("Doctor", "Calls and alerts can't play sound yet"),
        tr!("Doctor", "Install pipewire-pulse (or pulseaudio-utils) for call audio and Find my PC."),
    );

    // Sharing this PC's screen on Wayland goes through the ScreenCast portal
    // and GStreamer's PipeWire source; on X11 it reads the screen directly.
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        check(
            "linux-screencast",
            portal_available && crate::pc_mirror::pipewire_capture_installed(),
            tr!("Doctor", "Your phone can show this PC's screen"),
            tr!("Doctor", "Showing this PC's screen needs one more step"),
            tr!(
                "Doctor",
                "Install gstreamer1.0-pipewire and gstreamer1.0-tools, and the desktop portal (xdg-desktop-portal) if it's missing."
            ),
        );
    }

    check(
        "linux-v4l2loopback",
        has_v4l2loopback(),
        tr!("Doctor", "Phone as webcam is ready"),
        tr!("Doctor", "Phone as webcam needs one more step"),
        tr!("Doctor", "Install v4l2loopback-dkms, then restart, so apps can use your phone as a camera."),
    );

    out
}
