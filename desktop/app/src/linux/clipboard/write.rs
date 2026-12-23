// SPDX-License-Identifier: GPL-3.0-or-later
//! Putting text and pictures on the clipboard, private ones marked so.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

use super::read::{is_gnome_wayland, wayland_helpers};
use super::{
    Clip, Fingerprint, Image, Kind, LAST_CLIP, LAST_PRIVATE_TEXT, LAST_REPORTED, LAST_WRITTEN_RICH,
    MAYBE_STALE, OWN_PRIVATE_AT, SHELL_PRIVATE, fingerprint, fnv, has_display_server,
};
use crate::sys::image::{self, Bitmap};

pub fn write(text: &str) -> Result<(), String> {
    write_text(text, None, None, Kind::Plain)
}

pub fn write_rich(text: &str, html: Option<&str>, rtf: Option<&str>) -> Result<(), String> {
    write_text(text, html, rtf, Kind::Plain)
}

pub fn write_private(text: &str) -> Result<(), String> {
    write_text(text, None, None, Kind::Private)
}

/// Puts a one-time code on the clipboard, privately where the desktop allows
/// it. On GNOME without the G7 Linux extension's private write, the code
/// takes its ordinary one, which clipboard histories see. An error when
/// nothing could reach the clipboard.
pub fn write_code(text: &str) -> Result<(), String> {
    write_text(text, None, None, Kind::Code)
}

/// Why a write didn't land on GNOME's Wayland, where Qt reaches the
/// clipboard only while a G7 Link window has the focus.
const NO_SHELL: &str =
    "GNOME's clipboard needs the G7 Linux extension, which is off while the screen is locked";

fn write_text(text: &str, html: Option<&str>, rtf: Option<&str>, kind: Kind) -> Result<(), String> {
    let private = kind != Kind::Plain;
    let mut html_owned = html.filter(|s| !s.trim().is_empty()).map(str::to_owned);
    let mut rtf_owned = rtf.filter(|s| !s.trim().is_empty()).map(str::to_owned);

    if !private
        && html_owned.is_none()
        && rtf_owned.is_none()
        && let Some((prev_text, prev_h, prev_r)) =
            LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && prev_text == text
    {
        html_owned = prev_h.clone();
        rtf_owned = prev_r.clone();
    }

    let text_clip = Clip::Text { text: text.to_owned(), html: html_owned.clone(), rtf: rtf_owned.clone() };

    // Update LAST_REPORTED and LAST_WRITTEN_RICH BEFORE touching the OS
    // clipboard so the background watcher never echoes our own write back.
    let previous = std::mem::replace(
        &mut *LAST_REPORTED.lock().unwrap_or_else(|e| e.into_inner()),
        fingerprint(&text_clip),
    );
    // Everywhere else a write lands, so copying the old text again is a real copy.
    if !cfg!(test) && is_gnome_wayland() && !super::super::data_control::active() {
        *MAYBE_STALE.lock().unwrap_or_else(|e| e.into_inner()) = previous;
    }

    if private {
        *OWN_PRIVATE_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        *LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *LAST_PRIVATE_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_owned());
        *LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = Clip::Private;
    } else {
        *LAST_PRIVATE_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()) =
            if html_owned.is_some() || rtf_owned.is_some() {
                Some((text.to_owned(), html_owned.clone(), rtf_owned.clone()))
            } else {
                None
            };
        *LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = text_clip;
    }

    if !cfg!(test) {
        crate::mirror::note_remote_clipboard(text);
    }

    if !cfg!(test)
        && super::super::data_control::active()
        && super::super::data_control::write(text_offers(
            text,
            html_owned.as_deref(),
            rtf_owned.as_deref(),
            private,
        ))
    {
        return Ok(());
    }

    // GNOME's Wayland: through the shell, which reaches the clipboard whatever
    // has the focus. A private text only with the extension's private write,
    // which tells clipboard histories that something private was copied and
    // nothing more; the ordinary one would have them keep it.
    if !cfg!(test) && is_gnome_wayland() {
        let written = match kind {
            Kind::Plain => super::super::shell_clipboard::write_text(text),
            Kind::Private => super::super::shell_clipboard::write_private_text(text),
            Kind::Code => {
                super::super::shell_clipboard::write_private_text(text)
                    || super::super::shell_clipboard::write_text(text)
            }
        };
        if written {
            *MAYBE_STALE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if private {
                *SHELL_PRIVATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_owned());
            }
            return Ok(());
        }
        // Without focus a write through Qt goes nowhere: a code isn't claimed
        // copied when it can't be.
        if kind == Kind::Code {
            return Err(NO_SHELL.into());
        }
    }

    if !cfg!(test) && wayland_helpers() {
        let args: &[&str] = if private { &["--sensitive"] } else { &[] };
        if pipe_to_cmd("wl-copy", args, text.as_bytes()).is_ok() {
            return Ok(());
        }
    }

    if !cfg!(test) && has_display_server() {
        let html_str = html_owned.as_deref().unwrap_or("");
        let rtf_str = rtf_owned.as_deref().unwrap_or("");
        if !crate::bridge::native::ffi::linux_clipboard_write_text(text, html_str, rtf_str, private) {
            if private {
                let _ = pipe_to_cmd("wl-copy", &["--sensitive"], text.as_bytes())
                    .or_else(|_| pipe_to_cmd("wl-copy", &[], text.as_bytes()))
                    .or_else(|_| pipe_to_cmd("xclip", &["-selection", "clipboard"], text.as_bytes()))
                    .or_else(|_| pipe_to_cmd("xsel", &["--clipboard", "--input"], text.as_bytes()));
            } else {
                let _ = pipe_to_cmd("wl-copy", &[], text.as_bytes())
                    .or_else(|_| pipe_to_cmd("xclip", &["-selection", "clipboard"], text.as_bytes()))
                    .or_else(|_| pipe_to_cmd("xsel", &["--clipboard", "--input"], text.as_bytes()));
            }
        }
        // As for an image below: the phone isn't told its copy arrived when
        // a paste here would give the one before it.
        if is_gnome_wayland() && !crate::bridge::native::ffi::app_window_active() {
            return Err(NO_SHELL.into());
        }
    }
    Ok(())
}

/// The PNG `bytes` go onto the clipboard as, and the fingerprint of the
/// pixels reading it back gives. A PNG goes as it is. Anything else is
/// decoded once, by Qt where it can (`qt`): this module's own encoder stores
/// pixels as they are, and a photo then outgrows what GNOME Shell's
/// clipboard takes. Quickly first; fully only when that's what gets it under
/// the Shell's limit and the Shell is the only way in (Qt's needs one of our
/// windows to have the focus).
pub(super) fn clipboard_png(mime: &str, bytes: &[u8], qt: bool) -> Result<(Vec<u8>, u64), String> {
    if mime == "image/png" && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let bitmap = image::decode(bytes).map_err(|e| e.to_string())?;
        return Ok((bytes.to_vec(), fnv(&bitmap.bgra)));
    }
    if qt && let Some((png, pixels)) = qt_png(bytes, true) {
        let limit = super::super::shell_clipboard::MAX_BYTES;
        let near_limit = png.len() > limit && png.len() <= limit / 4 * 5;
        let png = if near_limit
            && is_gnome_wayland()
            && !super::super::data_control::active()
            && !crate::bridge::native::ffi::app_window_active()
        {
            qt_png(bytes, false).map_or(png, |(full, _)| full)
        } else {
            png
        };
        return Ok((png, pixels));
    }
    let bitmap: Bitmap = image::decode(bytes).map_err(|e| e.to_string())?;
    let png = image::encode_png(&bitmap).map_err(|e| e.to_string())?;
    Ok((png, fnv(&bitmap.bgra)))
}

/// `bytes` as a compressed PNG through Qt, and the fingerprint of its pixels.
pub(super) fn qt_png(bytes: &[u8], fast: bool) -> Option<(Vec<u8>, u64)> {
    let mut pixels = cxx::CxxVector::new();
    let png = crate::bridge::native::ffi::encode_png(bytes, fast, pixels.pin_mut());
    let png = png.as_ref().filter(|png| !png.is_empty())?;
    Some((png.as_slice().to_vec(), fnv(pixels.as_slice())))
}

pub fn write_image(mime: &str, bytes: &[u8]) -> Result<(), String> {
    let (png, pixels) = clipboard_png(mime, bytes, !cfg!(test))?;

    // Record fingerprint BEFORE updating the system clipboard.
    *LAST_REPORTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Fingerprint::Image(pixels));
    *LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *LAST_PRIVATE_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = Clip::Image(Image::Png(png.clone()));

    if !cfg!(test)
        && super::super::data_control::active()
        && super::super::data_control::write(vec![("image/png".to_owned(), png.clone())])
    {
        return Ok(());
    }

    if !cfg!(test) && is_gnome_wayland() && super::super::shell_clipboard::write_png(&png) {
        return Ok(());
    }

    if !cfg!(test) && wayland_helpers() && pipe_to_cmd("wl-copy", &["--type", "image/png"], &png).is_ok() {
        return Ok(());
    }

    if !cfg!(test) && has_display_server() {
        let written = crate::bridge::native::ffi::linux_clipboard_write_image_png(&png)
            || pipe_to_cmd("wl-copy", &["--type", "image/png"], &png).is_ok()
            || pipe_to_cmd("xclip", &["-selection", "clipboard", "-t", "image/png"], &png).is_ok();
        // On GNOME's Wayland, Qt reaches the clipboard only while a G7 Link
        // window has the focus: without the Shell extension, a phone pasting
        // there would paste what was on the clipboard before.
        if is_gnome_wayland() && !crate::bridge::native::ffi::app_window_active() {
            let too_large = png.len() > super::super::shell_clipboard::MAX_BYTES;
            return Err(if too_large { "the image is over GNOME Shell's 10 MiB" } else { NO_SHELL }.into());
        }
        if !written {
            return Err("the clipboard didn't take the image".into());
        }
    }
    Ok(())
}

/// A text clip as the types other apps ask for, with the same privacy hints as
/// a write through Qt.
pub(super) fn text_offers(
    text: &str,
    html: Option<&str>,
    rtf: Option<&str>,
    private: bool,
) -> Vec<(String, Vec<u8>)> {
    let mut offers: Vec<(String, Vec<u8>)> = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"]
        .into_iter()
        .map(|mime| (mime.to_owned(), text.as_bytes().to_vec()))
        .collect();
    if private {
        offers.extend([
            ("x-kde-passwordManagerHint".to_owned(), b"secret".to_vec()),
            ("x-gnome-privacy-hint".to_owned(), b"1".to_vec()),
            ("ExcludeClipboardContentFromMonitorProcessing".to_owned(), b"1".to_vec()),
            ("Clipboard Viewer Ignore".to_owned(), b"1".to_vec()),
        ]);
        return offers;
    }
    if let Some(html) = html.filter(|h| !h.is_empty()) {
        offers.push(("text/html".to_owned(), html.as_bytes().to_vec()));
    }
    if let Some(rtf) = rtf.filter(|r| !r.is_empty()) {
        offers.push(("text/rtf".to_owned(), rtf.as_bytes().to_vec()));
        offers.push(("application/rtf".to_owned(), rtf.as_bytes().to_vec()));
    }
    offers
}

pub(super) fn pipe_to_cmd(program: &str, args: &[&str], bytes: &[u8]) -> std::io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes)?;
    }
    let status = child.wait()?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other("clipboard helper exited with error")) }
}
