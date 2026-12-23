// SPDX-License-Identifier: GPL-3.0-or-later
//! The Linux clipboard (`wl-copy`/`wl-paste` on Wayland, `xclip`/`xsel` on X11,
//! with an in-memory fallback for headless test environments): watching for
//! copied text and images, reading them, and writing what a phone sent
//! (docs/protocol/clipboard.md). On GNOME's Wayland, copies in other apps are
//! seen through G7 Linux's companion extension (`shell_clipboard`).
//!
//! Content that password managers mark as private (`x-kde-passwordManagerHint`
//! set to `"secret"`, or `x-gnome-privacy-hint`) is never read for sending.
//! Writes from G7 Link record their [`Fingerprint`] in [`LAST_REPORTED`]
//! before updating the system clipboard so the watcher thread never echoes
//! phone clipboard writes back to the phone.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::image;

mod files;
mod read;
#[cfg(test)]
mod tests;
mod watch;
mod windows_formats;
mod write;

pub use files::{read_files, write_files};
pub(crate) use read::is_copied_file_uri_text;
pub use read::{clear_private, read, read_for_paste, read_image_png, read_private_text};
pub use watch::start;
pub use write::{write, write_code, write_image, write_private, write_rich};

/// Content fingerprint used to deduplicate clipboard updates and suppress
/// echoing G7 Link's own writes back to connected phones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fingerprint {
    Text(u64),
    Image(u64),
}

type OnCopy = Box<dyn Fn(Clip) + Send + Sync>;
type WrittenRich = (String, Option<String>, Option<String>);

static ON_COPY: OnceLock<OnCopy> = OnceLock::new();

/// Told when something marked private by its app is copied. Nothing of it is read.
static ON_PRIVATE: OnceLock<fn()> = OnceLock::new();

/// When G7 Link last put private text on the clipboard: seeing it there soon
/// after isn't the user copying something.
static OWN_PRIVATE_AT: Mutex<Option<Instant>> = Mutex::new(None);
const OWN_PRIVATE_ECHO: Duration = Duration::from_secs(3);

/// Fingerprint of the most recently reported or locally-written clipboard
/// item so the watcher thread never echoes our own writes back to the phone.
static LAST_REPORTED: Mutex<Option<Fingerprint>> = Mutex::new(None);

/// What the PC's clipboard held before a write that may not have reached it. Without
/// focus on GNOME's Wayland, Qt reports success for a write that goes nowhere, so the
/// old text is still there, and seeing it again isn't the user copying it.
static MAYBE_STALE: Mutex<Option<Fingerprint>> = Mutex::new(None);

/// What to do with what's on the clipboard now.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// What we last reported or wrote: our write reached the clipboard.
    Same,
    /// What was there before a write that went nowhere.
    Stale,
    New,
}

fn classify(now: &Fingerprint, last: Option<&Fingerprint>, stale: Option<&Fingerprint>) -> Seen {
    if last == Some(now) {
        Seen::Same
    } else if stale == Some(now) {
        Seen::Stale
    } else {
        Seen::New
    }
}

/// Most recent rich-text payload (`(plain_text, html, rtf)`) written by
/// G7 Link so rich formats survive round-trips through plain-text bridges.
static LAST_WRITTEN_RICH: Mutex<Option<WrittenRich>> = Mutex::new(None);

/// In-memory clipboard fallback for headless environments without a live
/// Wayland/X11 clipboard server.
static LAST_CLIP: Mutex<Clip> = Mutex::new(Clip::Empty);

/// Plain text of the most recent `write_private` call so an explicit
/// `read_for_paste` (Ctrl+V in a mirror window) can read it even when
/// `read()` treats it as `Clip::Private`.
static LAST_PRIVATE_TEXT: Mutex<Option<String>> = Mutex::new(None);

/// Private text G7 Link put on GNOME's clipboard through the shell, until
/// anything else is copied: GNOME gives no way to read the clipboard back, so
/// this is how a wipe knows the text is still there.
static SHELL_PRIVATE: Mutex<Option<String>> = Mutex::new(None);

/// What a write is for. A one-time code may take a way that isn't private
/// when there's no other: it's wiped soon after, and not reaching the
/// clipboard at all would leave the user pasting something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Private,
    Code,
}

/// In-memory file-list fallback for headless environments.
static LAST_FILES: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Image {
    Png(Vec<u8>),
}

impl Image {
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        match self {
            Image::Png(bytes) => Ok(bytes.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clip {
    Text { text: String, html: Option<String>, rtf: Option<String> },
    Image(Image),
    Private,
    Empty,
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

pub(crate) fn fingerprint(clip: &Clip) -> Option<Fingerprint> {
    match clip {
        Clip::Text { text, .. } => {
            let normalized = text.replace("\r\n", "\n");
            let stripped = normalized.trim_end_matches('\n');
            if stripped.trim().is_empty() { None } else { Some(Fingerprint::Text(fnv(stripped.as_bytes()))) }
        }
        Clip::Image(Image::Png(bytes)) => {
            if let Ok(bitmap) = image::decode(bytes) {
                Some(Fingerprint::Image(fnv(&bitmap.bgra)))
            } else if !bytes.is_empty() {
                Some(Fingerprint::Image(fnv(bytes)))
            } else {
                None
            }
        }
        Clip::Private | Clip::Empty => None,
    }
}

fn has_display_server() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some()
}

fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn has_gnome_privacy_hint(targets: &str) -> bool {
    targets.lines().any(|line| {
        let t = line.trim();
        t.eq_ignore_ascii_case("x-gnome-privacy-hint")
            || t.eq_ignore_ascii_case("ExcludeClipboardContentFromMonitorProcessing")
            || t.eq_ignore_ascii_case("Clipboard Viewer Ignore")
    })
}

fn has_kde_password_hint(targets: &str) -> bool {
    targets.lines().any(|line| line.trim().eq_ignore_ascii_case("x-kde-passwordManagerHint"))
}

fn has_mime_target(targets: &str, wanted: &str) -> bool {
    targets.lines().any(|line| {
        let t = line.trim();
        t.eq_ignore_ascii_case(wanted)
            || t.split(';').next().is_some_and(|base| base.trim().eq_ignore_ascii_case(wanted))
    })
}

pub(crate) fn is_kde_secret_value(bytes: &[u8]) -> bool {
    let trimmed = match bytes.iter().position(|&b| b == 0) {
        Some(end) => &bytes[..end],
        None => bytes,
    };
    std::str::from_utf8(trimmed).ok().is_some_and(|s| s.trim().eq_ignore_ascii_case("secret"))
}
