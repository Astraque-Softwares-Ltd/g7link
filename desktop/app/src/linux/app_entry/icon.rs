// SPDX-License-Identifier: GPL-3.0-or-later
//! An entry's icon as the PNG a phone takes.

use std::{fmt::Write as _, fs, path::Path, sync::Arc};

use g7link_core::remote_limits;

use super::{AppIcon, MAX_ICON_VALUE};

/// Largest icon file drawn from an absolute path.
const MAX_ICON_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// The icon's edge in pixels; the second when the first makes too big a PNG.
const ICON_EDGES: [u32; 2] = [96, 64];
pub(super) const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Rendered {
    Icon(AppIcon),
    /// No usable icon: none that can be drawn, or none small enough.
    Missing,
    /// Nothing was drawn, which may change: say, the GUI wasn't running yet.
    Failed,
}

/// An entry's `Icon` drawn as a PNG the phone takes.
pub(super) fn make_icon(render: fn(&str, u32) -> Vec<u8>, value: &str) -> Rendered {
    let Some(source) = icon_source(value) else { return Rendered::Missing };
    for edge in ICON_EDGES {
        let png = render(&source, edge);
        if png.is_empty() {
            return Rendered::Failed;
        }
        if png.len() <= remote_limits::MAX_ICON_BYTES {
            if !png.starts_with(PNG_SIGNATURE) {
                return Rendered::Missing;
            }
            return Rendered::Icon(AppIcon { key: icon_key(&png), png: Arc::new(png) });
        }
    }
    Rendered::Missing
}

/// What to draw for an `Icon` value: an absolute path to a regular file, or
/// a theme name (without the extension some entries give it).
fn icon_source(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_ICON_VALUE || value.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(value);
    if path.is_absolute() {
        let metadata = fs::metadata(path).ok()?;
        return (metadata.is_file() && metadata.len() <= MAX_ICON_FILE_BYTES).then(|| value.to_owned());
    }
    if value.starts_with('.') || value.contains(['/', '\\']) {
        return None;
    }
    let name = [".png", ".svg", ".xpm"].into_iter().find_map(|ext| value.strip_suffix(ext)).unwrap_or(value);
    (!name.is_empty()).then(|| name.to_owned())
}

/// The first 8 bytes of the PNG's BLAKE3 hash, in lowercase hex.
pub(super) fn icon_key(png: &[u8]) -> String {
    let hash = blake3::hash(png);
    let mut key = String::with_capacity(remote_limits::ICON_KEY_LEN);
    for byte in &hash.as_bytes()[..remote_limits::ICON_KEY_LEN / 2] {
        let _ = write!(key, "{byte:02x}");
    }
    key
}
