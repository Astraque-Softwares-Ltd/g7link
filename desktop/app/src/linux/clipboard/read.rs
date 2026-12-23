// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading the clipboard, in whichever way the desktop allows.

use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use super::files::from_file_uri;
use super::windows_formats::{decode_cf_html, decode_cf_rtf};
use super::write::write_private;
use super::{
    Clip, Image, LAST_CLIP, LAST_PRIVATE_TEXT, LAST_REPORTED, LAST_WRITTEN_RICH, SHELL_PRIVATE, fingerprint,
    has_display_server, has_gnome_privacy_hint, has_kde_password_hint, has_mime_target, is_kde_secret_value,
    is_wayland,
};
use crate::sys::image;

pub(super) fn is_gnome_wayland() -> bool {
    is_wayland()
        && std::env::var("XDG_CURRENT_DESKTOP").ok().is_some_and(|d| d.to_ascii_lowercase().contains("gnome"))
}

pub(super) static NO_DATA_CONTROL: AtomicBool = AtomicBool::new(false);

/// Whether wl-clipboard handles the clipboard. On Wayland only the focused
/// window can use it through Qt, which still reports success for a write from
/// the background that goes nowhere. wl-clipboard works from the background
/// where the compositor has the older data-control protocol; GNOME has none,
/// and `wl-paste` there maps a surface that steals focus.
pub(super) fn wayland_helpers() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    is_wayland()
        && !is_gnome_wayland()
        && !super::super::data_control::active()
        && !NO_DATA_CONTROL.load(Ordering::Acquire)
        && *INSTALLED.get_or_init(|| {
            ["wl-copy", "wl-paste"].iter().all(|tool| {
                Command::new(tool)
                    .arg("--version")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            })
        })
}

fn query_os_targets() -> Option<(bool, String)> {
    if let Some(targets) = super::super::data_control::targets() {
        return Some((true, targets));
    }
    // Never spawn `wl-paste` on GNOME Wayland where Mutter lacks data-control
    // and `wl-paste` maps a transient surface that steals window focus.
    if is_wayland()
        && !is_gnome_wayland()
        && let Ok(out) = Command::new("wl-paste").arg("--list-types").output()
        && out.status.success()
    {
        return Some((true, String::from_utf8_lossy(&out.stdout).into_owned()));
    }
    if std::env::var_os("DISPLAY").is_some()
        && let Ok(out) =
            Command::new("xclip").args(["-selection", "clipboard", "-t", "TARGETS", "-o"]).output()
        && out.status.success()
    {
        return Some((false, String::from_utf8_lossy(&out.stdout).into_owned()));
    }
    None
}

pub(super) fn read_os_mime(wayland: bool, mime: &str) -> Option<Vec<u8>> {
    if super::super::data_control::active() {
        return super::super::data_control::read(mime);
    }
    if wayland {
        let out = Command::new("wl-paste").args(["--no-newline", "--type", mime]).output().ok()?;
        out.status.success().then_some(out.stdout)
    } else {
        let out = Command::new("xclip").args(["-selection", "clipboard", "-t", mime, "-o"]).output().ok()?;
        out.status.success().then_some(out.stdout)
    }
}

fn clean_valid_utf8_text(bytes: Vec<u8>) -> Option<String> {
    if bytes.is_empty()
        || bytes.starts_with(b"\xFF\xD8\xFF")
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || bytes.starts_with(b"RIFF")
        || bytes.starts_with(b"BM")
    {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let trimmed = text.trim_matches('\0');
    if trimmed.trim().is_empty() {
        return None;
    }
    Some(trimmed.to_owned())
}

pub(super) fn read_os_plain_text(wayland: bool) -> Option<String> {
    if super::super::data_control::active() {
        return ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"]
            .into_iter()
            .find_map(|mime| clean_valid_utf8_text(super::super::data_control::read(mime)?));
    }
    if wayland {
        for mime in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] {
            if let Ok(out) = Command::new("wl-paste").args(["--no-newline", "--type", mime]).output()
                && out.status.success()
                && let Some(text) = clean_valid_utf8_text(out.stdout)
            {
                return Some(text);
            }
        }
    } else {
        for mime in ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "STRING"] {
            if let Ok(out) =
                Command::new("xclip").args(["-selection", "clipboard", "-t", mime, "-o"]).output()
                && out.status.success()
                && let Some(text) = clean_valid_utf8_text(out.stdout)
            {
                return Some(text);
            }
        }
        if let Ok(out) = Command::new("xsel").args(["--clipboard", "--output"]).output()
            && out.status.success()
            && let Some(text) = clean_valid_utf8_text(out.stdout)
        {
            return Some(text);
        }
    }
    None
}

fn enrich_with_last_written_rich(text: String, mut html: Option<String>, mut rtf: Option<String>) -> Clip {
    if html.is_none()
        && rtf.is_none()
        && let Some((prev_text, saved_html, saved_rtf)) =
            LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()).clone()
        && prev_text == text
    {
        html = saved_html;
        rtf = saved_rtf;
    }
    Clip::Text { text, html, rtf }
}

pub(crate) fn has_copied_files_mime(targets: &str) -> bool {
    has_mime_target(targets, "text/uri-list")
        || has_mime_target(targets, "x-special/gnome-copied-files")
        || has_mime_target(targets, "x-special/mate-copied-files")
        || has_mime_target(targets, "application/x-kde-cutselection")
}

pub(crate) fn is_copied_file_uri_text(text: &str) -> bool {
    let mut found_file_uri = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || matches!(trimmed, "copy" | "cut") {
            continue;
        }
        if from_file_uri(trimmed).is_some() {
            found_file_uri = true;
        } else {
            return false;
        }
    }
    found_file_uri
}

fn read_from_os(check_privacy: bool) -> Option<Clip> {
    if cfg!(test) || !has_display_server() {
        return None;
    }

    // Primary path: read directly from Qt's in-process `QClipboard`/`QMimeData`
    // without spawning external helper processes.
    let mut is_private = false;
    let mut has_files = false;
    let mut qt_text = String::new();
    let mut qt_html = String::new();
    let mut qt_rtf = String::new();
    let mut qt_png = Vec::new();
    if !super::super::data_control::active()
        && !wayland_helpers()
        && crate::bridge::native::ffi::linux_clipboard_read(
            check_privacy,
            &mut is_private,
            &mut has_files,
            &mut qt_text,
            &mut qt_html,
            &mut qt_rtf,
            &mut qt_png,
        )
    {
        if is_private {
            return Some(Clip::Private);
        }
        if !qt_png.is_empty() {
            return Some(Clip::Image(Image::Png(qt_png)));
        }
        if has_files {
            return Some(Clip::Empty);
        }
        if let Some(text) = clean_valid_utf8_text(qt_text.into_bytes()) {
            if is_copied_file_uri_text(&text) {
                return Some(Clip::Empty);
            }
            let html = {
                let trimmed = qt_html.trim_matches('\0').trim();
                if trimmed.is_empty() {
                    None
                } else {
                    decode_cf_html(trimmed.as_bytes()).or_else(|| Some(trimmed.to_owned()))
                }
            };
            let rtf = decode_cf_rtf(qt_rtf.as_bytes());
            return Some(enrich_with_last_written_rich(text, html, rtf));
        }
        return Some(Clip::Empty);
    }

    if let Some((wayland, targets)) = query_os_targets() {
        if check_privacy {
            if has_gnome_privacy_hint(&targets) {
                return Some(Clip::Private);
            }
            if has_kde_password_hint(&targets) {
                match read_os_mime(wayland, "x-kde-passwordManagerHint") {
                    Some(val) if is_kde_secret_value(&val) => return Some(Clip::Private),
                    None => return Some(Clip::Private),
                    _ => {}
                }
            }
        }

        if has_mime_target(&targets, "image/png")
            && let Some(bytes) = read_os_mime(wayland, "image/png")
            && !bytes.is_empty()
        {
            return Some(Clip::Image(Image::Png(bytes)));
        }
        for img_mime in
            ["image/jpeg", "image/jpg", "image/webp", "image/bmp", "image/x-bmp", "image/x-MS-bmp"]
        {
            if has_mime_target(&targets, img_mime)
                && let Some(bytes) = read_os_mime(wayland, img_mime)
                && let Ok(bitmap) = image::decode(&bytes)
                && let Ok(png) = image::encode_png(&bitmap)
            {
                return Some(Clip::Image(Image::Png(png)));
            }
        }

        if has_copied_files_mime(&targets) {
            return Some(Clip::Empty);
        }

        if let Some(text) = read_os_plain_text(wayland) {
            if is_copied_file_uri_text(&text) {
                return Some(Clip::Empty);
            }
            let html = if has_mime_target(&targets, "text/html") {
                read_os_mime(wayland, "text/html").and_then(|b| {
                    decode_cf_html(&b).or_else(|| {
                        let s = String::from_utf8(b).ok()?;
                        let trimmed = s.trim_matches('\0').trim();
                        (!trimmed.is_empty()).then(|| trimmed.to_owned())
                    })
                })
            } else {
                None
            };
            let rtf = if has_mime_target(&targets, "text/rtf") {
                read_os_mime(wayland, "text/rtf").and_then(|b| decode_cf_rtf(&b))
            } else if has_mime_target(&targets, "application/rtf") {
                read_os_mime(wayland, "application/rtf").and_then(|b| decode_cf_rtf(&b))
            } else {
                None
            };
            return Some(enrich_with_last_written_rich(text, html, rtf));
        }
        return Some(Clip::Empty);
    }

    if !is_gnome_wayland()
        && let Some(text) = read_os_plain_text(is_wayland())
    {
        if is_copied_file_uri_text(&text) {
            return Some(Clip::Empty);
        }
        return Some(enrich_with_last_written_rich(text, None, None));
    }
    None
}

/// Empties the clipboard if `text` is still what's on it.
pub fn clear_private(text: &str) {
    if !cfg!(test) && is_gnome_wayland() && !super::super::data_control::active() {
        let ours = SHELL_PRIVATE.lock().unwrap_or_else(|e| e.into_inner()).take_if(|t| t.as_str() == text);
        if ours.is_some() && !super::super::shell_clipboard::clear() {
            tracing::warn!("can't clear a private text from GNOME's clipboard");
        }
        return;
    }
    if read_private_text().is_some_and(|now| now == text)
        && let Err(reason) = write_private("")
    {
        tracing::warn!(reason, "can't clear a password from the clipboard");
    }
}

/// The text a password manager marked private, for sending it when the user
/// allows that.
pub fn read_private_text() -> Option<String> {
    match read_from_os(false) {
        Some(Clip::Text { text, .. }) => Some(text),
        _ => None,
    }
}

/// Reads the current clipboard contents.
pub fn read() -> Clip {
    if let Some(os_clip) = read_from_os(true) {
        // If we wrote a private clip whose fingerprint matches what's still on
        // the OS clipboard, keep treating it as `Clip::Private`.
        if let Some(fp) = fingerprint(&os_clip)
            && *LAST_REPORTED.lock().unwrap_or_else(|e| e.into_inner()) == Some(fp)
            && matches!(*LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()), Clip::Private)
        {
            return Clip::Private;
        }
        return os_clip;
    }

    let fallback = LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match fallback {
        Clip::Text { text, html, rtf } => enrich_with_last_written_rich(text, html, rtf),
        other => other,
    }
}

/// Like [`read`], but for an explicit paste (Ctrl+V in a mirror window),
/// where the user asked to send whatever is on the clipboard right now,
/// including items marked excluded from automatic clipboard monitoring.
pub fn read_for_paste() -> Clip {
    if let Some(os_clip) = read_from_os(false) {
        return os_clip;
    }
    let fallback = read();
    if matches!(fallback, Clip::Private)
        && let Some(text) = LAST_PRIVATE_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone()
    {
        return Clip::Text { text, html: None, rtf: None };
    }
    fallback
}

pub fn read_image_png() -> Option<Vec<u8>> {
    match read() {
        Clip::Image(img) => img.to_png().ok(),
        _ => None,
    }
}
