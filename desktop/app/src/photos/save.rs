// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking photos out of the gallery: saving them to a folder, dragging them to
//! another app, and deleting them from the phone.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use g7link_core::Error;

use super::{
    Intent, asked,
    cache::{photos_drag_dir, thumb_path, thumbs_dir},
    fingerprint,
    full::ensure_full,
    gallery::{gallery_changed, gallery_state, reload_quiet},
};
use crate::{
    bridge::app::{describe, show_message},
    core_host,
    i18n::tr,
};

/// Sets the preferred destination folder for saving gallery items (`None`
/// resets to `Downloads/G7Link`).
pub fn set_save_folder(folder: Option<PathBuf>) {
    gallery_state(|s| s.save_folder = folder);
    gallery_changed();
}

/// Downloads and saves `ids` to `folder` (or the remembered `save_folder`, or
/// default `Downloads/G7Link`).
/// Moves photos and videos to the phone's trash.
pub fn delete_items(ids: Vec<String>) {
    let asked = ids.len();
    let Some(device) = gallery_state(|s| s.device) else { return };
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        match node.photos_delete(device, ids).await {
            Ok(count) if count as usize >= asked => {}
            Ok(0) => show_message(tr!(
                "Photos",
                "The phone kept them. Deleting from the PC needs All files access on the phone (Android 11 or later)."
            )),
            Ok(count) => show_message(tr!("Photos", "Deleted %1 of %2.", count, asked)),
            Err(Error::Denied) => {
                show_message(tr!("Photos", "The phone doesn't share photos or files with this PC."))
            }
            Err(e) => show_message(describe(&e)),
        }
        reload_quiet();
    });
}

pub fn save_items(ids: Vec<String>, folder: Option<PathBuf>) {
    let ids: Vec<String> = ids.into_iter().filter(|id| !id.is_empty()).collect();
    if ids.is_empty() {
        return;
    }
    let Some((device, target_folder)) = gallery_state(|s| {
        if folder.is_some() {
            s.save_folder = folder.clone();
        }
        s.saving = true;
        s.device.map(|d| (d, folder.or_else(|| s.save_folder.clone())))
    }) else {
        return;
    };
    gallery_changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        match node.fetch_photos(device, ids.clone()).await {
            Ok(transfer) => asked(transfer, Intent::GallerySave { ids, folder: target_folder }),
            Err(e) => {
                gallery_state(|s| {
                    s.saving = false;
                    s.busy_item = None;
                });
                gallery_changed();
                show_photo_error(&e);
            }
        }
    });
}

pub(super) fn show_photo_error(error: &Error) {
    match error {
        Error::NotFound => show_message(tr!("Photos", "That photo isn't on the phone anymore.")),
        Error::Denied => show_message(tr!("Photos", "The phone doesn't share photos or files with this PC.")),
        other => show_message(describe(other)),
    }
}

/// Sanitizes a photo's display name into a safe filename for drag-and-drop.
pub(crate) fn sanitize_drag_filename(raw_name: &str, fallback_ext: &str) -> String {
    let leaf = raw_name.rsplit(['/', '\\']).next().unwrap_or(raw_name);
    let cleaned: String =
        leaf.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_matches(['.', ' ']).chars().take(120).collect();
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if name.is_empty() {
        name = "photo".into();
    } else if reserved {
        name = format!("_{name}");
    }
    let ext = fallback_ext.trim_start_matches('.');
    let ext = if ext.is_empty() { "jpg" } else { ext };
    if Path::new(&name).extension().is_none() { format!("{name}.{ext}") } else { name }
}

pub(super) fn stage_for_drag_in(id: &str, drag_dir: &Path) -> Option<PathBuf> {
    if id.is_empty() {
        return None;
    }
    let (device, name, is_video, full_now) = gallery_state(|s| {
        let item = s.items.iter().find(|i| i.id == id);
        let name = item
            .map(|i| i.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("photo-{:016x}.jpg", fingerprint(id)));
        let is_video = id.starts_with("video:") || item.is_some_and(|i| i.duration.is_some());
        let mut full = s.full_files.get(id).filter(|p| p.exists()).cloned();
        if full.is_none()
            && let Some(dev) = s.device
        {
            let dir = thumbs_dir(dev);
            for ext in ["jpg", "jpeg", "png", "webp", "heic"] {
                let candidate = dir.join(format!("full-{:016x}.{ext}", fingerprint(id)));
                if candidate.exists() {
                    s.full_files.insert(id.to_owned(), candidate.clone());
                    full = Some(candidate);
                    break;
                }
            }
        }
        (s.device, name, is_video, full)
    });

    let mut source = full_now;
    if source.is_none() && !is_video && device.is_some() {
        ensure_full(id.to_owned());
        let deadline = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
            if let Some(full) = gallery_state(|s| s.full_files.get(id).filter(|p| p.exists()).cloned()) {
                source = Some(full);
                break;
            }
        }
    }

    let preview = source.is_none();
    if preview {
        source = gallery_state(|s| {
            s.thumbs.get(id).filter(|p| p.exists()).cloned().or_else(|| {
                let dev = s.device.or(device)?;
                let path = thumb_path(dev, id);
                path.exists().then_some(path)
            })
        });
    }

    let src = source?;
    if !src.exists() {
        return None;
    }
    let fallback_ext = src.extension().and_then(|e| e.to_str()).unwrap_or("jpg");
    let mut file_name = sanitize_drag_filename(&name, fallback_ext);
    // The thumbnail, when the photo itself didn't come in time: named so,
    // not as if it were the full photo.
    if preview {
        file_name = match file_name.rsplit_once('.') {
            Some((stem, ext)) => format!("{stem} (preview).{ext}"),
            None => format!("{file_name} (preview)"),
        };
    }
    std::fs::create_dir_all(drag_dir).ok()?;
    let dst = drag_dir.join(file_name);
    if dst != src {
        let _ = std::fs::remove_file(&dst);
        if std::fs::hard_link(&src, &dst).is_err() {
            std::fs::copy(&src, &dst).ok()?;
        }
    }
    Some(dst)
}

/// Stages a gallery photo on disk under `<data_dir>/cache/photos/drag/<name>`
/// so dragging a tile out to the Desktop or the file manager drops the photo with
/// its real filename. Prefers the full-resolution image (waiting up to ~2.5s
/// if it is still arriving), falling back to the cached thumbnail.
pub fn stage_for_drag(id: &str) -> Option<PathBuf> {
    stage_for_drag_in(id, &photos_drag_dir())
}
