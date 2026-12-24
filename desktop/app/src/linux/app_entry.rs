// SPDX-License-Identifier: GPL-3.0-or-later
//! Which installed app a window belongs to, from its desktop entry: the app's
//! name, and its icon as a small PNG for a phone to show over its typing box.
//!
//! A window is matched by its WM class (or Wayland app id): to the entry of
//! that id, then to an entry whose `StartupWMClass` is that class, then by
//! the systemd unit its process runs in, which desktops name after the app.
//! Entries and `/proc` are read as untrusted files: regular files only, never
//! more than a bound, and never by an id that could leave its folder.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

mod cache;
mod entry;
mod icon;
#[cfg(test)]
mod tests;
mod unit;

use cache::{CACHE, Cache};
use entry::{application_dirs, languages};
use unit::process_app_id;

/// Most bytes of a desktop id or a WM class.
const MAX_ID_LEN: usize = 255;
/// Most bytes of an entry's `Icon`.
const MAX_ICON_VALUE: usize = 1024;

/// An installed app, as its desktop entry describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    /// The desktop entry's id, without ".desktop" ("com.anthropic.Claude").
    pub id: String,
    /// Its `Name`, in the user's language where the entry has one.
    pub name: String,
    pub icon: Option<AppIcon>,
}

/// An app's icon as the phone gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIcon {
    /// 16 lowercase hex characters: the first 8 bytes of the PNG's BLAKE3 hash.
    pub key: String,
    /// At most `g7link_core::remote_limits::MAX_ICON_BYTES` (16 KiB).
    pub png: Arc<Vec<u8>>,
}

/// The app a window belongs to, by its WM class (or Wayland app id) and the
/// pid of its process. Cached; may read files and render an icon the first
/// time for an app, so call it off the GUI thread. `None` when nothing matches.
pub fn identify(class: &str, pid: u32) -> Option<Arc<AppIdentity>> {
    let dirs = application_dirs();
    let languages = languages();
    let src =
        Sources { dirs: &dirs, proc: Path::new("/proc"), languages: &languages, render: render_with_qt };
    identify_in(&CACHE, &src, class, pid, Instant::now())
}

/// The icon of the app a media player's MPRIS `DesktopEntry` names (its
/// desktop id, with or without ".desktop"): its key and PNG, as
/// [`AppIcon`]. Cached with the rest; may draw the icon the first time, so
/// call it off the GUI thread.
pub(crate) fn icon_for_desktop_entry(entry: &str) -> Option<(String, Vec<u8>)> {
    let dirs = application_dirs();
    let languages = languages();
    let src =
        Sources { dirs: &dirs, proc: Path::new("/proc"), languages: &languages, render: render_with_qt };
    icon_for_entry_in(&CACHE, &src, entry, Instant::now())
}

fn icon_for_entry_in(
    cache: &Cache,
    src: &Sources<'_>,
    entry: &str,
    now: Instant,
) -> Option<(String, Vec<u8>)> {
    let entry = entry.trim();
    let id = entry.strip_suffix(".desktop").unwrap_or(entry);
    let app = identify_in(cache, src, id, 0, now)?;
    let icon = app.icon.as_ref()?;
    Some((icon.key.clone(), icon.png.to_vec()))
}

fn render_with_qt(icon: &str, edge: u32) -> Vec<u8> {
    crate::bridge::native::ffi::app_icon_png(icon, edge)
}

/// Where lookups read from: the system, or a test's folders.
struct Sources<'a> {
    /// Application folders, the first holding an id winning.
    dirs: &'a [PathBuf],
    /// Where `<pid>/cgroup` is read.
    proc: &'a Path,
    /// Locales for `Name[...]`, best first.
    languages: &'a [String],
    /// Draws an icon (a theme name or an absolute path) as a PNG of at most
    /// `edge` pixels a side; empty when it can't.
    render: fn(&str, u32) -> Vec<u8>,
}

fn identify_in(
    cache: &Cache,
    src: &Sources<'_>,
    class: &str,
    pid: u32,
    now: Instant,
) -> Option<Arc<AppIdentity>> {
    let class = class.trim();
    let class = if class.len() <= MAX_ID_LEN { class } else { "" };
    if class.is_empty() && pid == 0 {
        return None;
    }
    let missed = cache.lock().missed(class, pid, now);
    if missed {
        return None;
    }
    let found = find(cache, src, class, pid, now);
    if found.is_none() {
        cache.lock().miss(class, pid, now);
    }
    found
}

fn find(cache: &Cache, src: &Sources<'_>, class: &str, pid: u32, now: Instant) -> Option<Arc<AppIdentity>> {
    if !class.is_empty() {
        if let Some(found) = cache.by_id(src, class, class, now) {
            return Some(found);
        }
        let lower = class.to_lowercase();
        if lower != class
            && let Some(found) = cache.by_id(src, class, &lower, now)
        {
            return Some(found);
        }
        if let Some(found) = cache.by_wm_class(src, class, &lower, now) {
            return Some(found);
        }
    }
    if pid == 0 {
        return None;
    }
    let id = process_app_id(src.proc, pid)?;
    cache.by_id(src, class, &id, now)
}
