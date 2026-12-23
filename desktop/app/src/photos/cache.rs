// SPDX-License-Identifier: GPL-3.0-or-later
//! The gallery's thumbnails: asked for as tiles come into view, kept on disk per
//! phone, and trimmed by age and size.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use g7link_core::{DeviceId, PhotoThumb};

use super::{
    THUMB_BATCH, fingerprint,
    gallery::{gallery_changed, gallery_state},
};
use crate::core_host;

fn photos_cache_root() -> PathBuf {
    core_host::host().data_dir.join("cache").join("photos-thumbs")
}

pub(super) fn photos_drag_dir() -> PathBuf {
    core_host::host().data_dir.join("cache").join("photos").join("drag")
}

pub(super) fn thumbs_dir(device: DeviceId) -> PathBuf {
    photos_cache_root().join(device.to_string())
}

/// How much the gallery keeps on disk per phone: thumbnails, and full
/// photos opened in the viewer. The least recently written go first.
const THUMBS_BUDGET: u64 = 64 << 20;
const FULL_BUDGET: u64 = 512 << 20;

/// Retention limits for cached photo thumbnails (30 days, max 500 files).
pub const MAX_PHOTO_CACHE_AGE_SECS: u64 = 30 * 86_400;
pub const MAX_PHOTO_CACHE_FILES: usize = 500;

fn collect_cache_files(dir: &Path, out: &mut Vec<(std::time::SystemTime, u64, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            collect_cache_files(&path, out);
        } else if meta.is_file() {
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            out.push((modified, meta.len(), path));
        }
    }
}

/// Trims the photo thumbnail and viewer cache to the 30-day age limit,
/// 500-file cap, and per-phone byte budgets.
pub fn prune_cache() {
    let root = photos_cache_root();
    let now = std::time::SystemTime::now();
    let max_age = Duration::from_secs(MAX_PHOTO_CACHE_AGE_SECS);

    let mut all_files = Vec::new();
    collect_cache_files(&root, &mut all_files);

    // 1. Remove any cached file older than 30 days.
    all_files.retain(|(modified, _, path)| {
        let expired = now.duration_since(*modified).unwrap_or_default() > max_age;
        if expired {
            let _ = std::fs::remove_file(path);
        }
        !expired
    });

    // 2. Enforce the 500-file cap across the thumbnail cache (newest first).
    if all_files.len() > MAX_PHOTO_CACHE_FILES {
        all_files.sort_by_key(|f| std::cmp::Reverse(f.0));
        for (_, _, path) in all_files.drain(MAX_PHOTO_CACHE_FILES..) {
            let _ = std::fs::remove_file(path);
        }
    }

    // 3. Enforce per-device byte budgets for thumbnails and full-res viewer files.
    let Ok(device_dirs) = std::fs::read_dir(&root) else { return };
    for dev_entry in device_dirs.flatten() {
        if !dev_entry.metadata().is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dev_entry.path()) else { continue };
        let (mut thumbs, mut full): (Vec<_>, Vec<_>) = entries
            .filter_map(|e| {
                let e = e.ok()?;
                let meta = e.metadata().ok().filter(|m| m.is_file())?;
                Some((meta.modified().ok()?, meta.len(), e.path()))
            })
            .partition(|(_, _, path)| {
                path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("thumb-"))
            });
        for (files, budget) in [(&mut thumbs, THUMBS_BUDGET), (&mut full, FULL_BUDGET)] {
            files.sort_by_key(|f| std::cmp::Reverse(f.0));
            let mut kept = 0u64;
            for (_, len, path) in files.iter() {
                kept += len;
                if kept > budget {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

/// Immediately deletes all cached photo thumbnails and viewer files on disk
/// and resets in-memory thumbnail state.
pub fn clear_cache() {
    let _ = std::fs::remove_dir_all(photos_cache_root());
    let _ = std::fs::remove_dir_all(photos_drag_dir());
    if let Ok(entries) = std::fs::read_dir(crate::notifications::images_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("photo-")) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    gallery_state(|s| {
        s.generation = s.generation.wrapping_add(1);
        s.thumbs.clear();
        s.failed_thumbs.clear();
        s.full_files.clear();
        s.wanted_thumbs.clear();
    });
    gallery_changed();
}

/// Returns `(file_count, total_bytes)` for cached photo thumbnails and previews.
pub fn cache_stats() -> (usize, u64) {
    let mut files = Vec::new();
    collect_cache_files(&photos_cache_root(), &mut files);
    let mut count = files.len();
    let mut bytes: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if let Ok(entries) = std::fs::read_dir(crate::notifications::images_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("photo-"))
                && let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    (count, bytes)
}

pub(crate) fn thumb_path(device: DeviceId, id: &str) -> PathBuf {
    thumbs_dir(device).join(format!("thumb-{:016x}.jpg", fingerprint(id)))
}

pub(crate) fn write_thumb(device: DeviceId, id: &str, jpeg: &[u8]) -> Option<PathBuf> {
    if jpeg.is_empty() {
        return None;
    }
    let dir = thumbs_dir(device);
    let path = thumb_path(device, id);
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&path, jpeg).ok()?;
    gallery_state(|s| {
        if s.device == Some(device) {
            s.thumbs.insert(id.to_owned(), path.clone());
        }
    });
    Some(path)
}

pub(super) fn populate_disk_thumbs(device: DeviceId, ids: impl IntoIterator<Item = String>) {
    let mut found = Vec::new();
    for id in ids {
        let already = gallery_state(|s| s.thumbs.contains_key(&id));
        if already {
            continue;
        }
        let path = thumb_path(device, &id);
        if path.exists() {
            found.push((id, path));
        }
    }
    if !found.is_empty() {
        gallery_state(|s| {
            if s.device == Some(device) {
                for (id, path) in found {
                    s.thumbs.insert(id, path);
                }
            }
        });
    }
}

/// Requests a thumbnail for `id` (called by visible tiles in `GridView`).
pub fn need_thumb(id: String) {
    if id.is_empty() {
        return;
    }
    let Some(device) = gallery_state(|s| s.device) else { return };
    if gallery_state(|s| s.thumbs.contains_key(&id) || s.failed_thumbs.contains(&id)) {
        return;
    }
    let disk_path = thumb_path(device, &id);
    if disk_path.exists() {
        gallery_state(|s| {
            if s.device == Some(device) {
                s.thumbs.insert(id, disk_path);
            }
        });
        gallery_changed();
        return;
    }
    let start_pump = gallery_state(|s| {
        if s.device != Some(device) {
            return None;
        }
        if !s.wanted_thumbs.contains(&id) {
            s.wanted_thumbs.push(id);
        }
        if !s.fetching_thumbs {
            s.fetching_thumbs = true;
            Some((device, s.generation))
        } else {
            None
        }
    });
    if let Some((device, generation)) = start_pump {
        pump_thumbs(device, generation);
    }
}

/// Drops a pending thumbnail request when a tile scrolls off-screen before
/// being fetched.
pub fn drop_thumb(id: &str) {
    if id.is_empty() {
        return;
    }
    gallery_state(|s| {
        s.wanted_thumbs.retain(|wanted| wanted != id);
    });
}

fn pump_thumbs(device: DeviceId, generation: u64) {
    let Some(node) = core_host::node() else {
        gallery_state(|s| s.fetching_thumbs = false);
        return;
    };
    core_host::spawn(async move {
        loop {
            // Brief coalesce window so all tiles becoming visible in the same
            // frame are requested in one batch, and tiles scrolled past are
            // dropped before network I/O.
            tokio::time::sleep(Duration::from_millis(25)).await;
            let batch: Vec<String> = gallery_state(|s| {
                if s.device != Some(device) || s.generation != generation || s.wanted_thumbs.is_empty() {
                    s.fetching_thumbs = false;
                    return Vec::new();
                }
                let take = s.wanted_thumbs.len().min(THUMB_BATCH);
                s.wanted_thumbs.drain(..take).collect()
            });
            if batch.is_empty() {
                return;
            }
            match node.photo_thumbs(device, batch.clone()).await {
                Ok(thumbs) => {
                    save_thumb_batch(device, generation, &batch, thumbs);
                    gallery_changed();
                }
                Err(e) => {
                    tracing::debug!(error = %e, "can't fetch photo thumbnails");
                    gallery_state(|s| {
                        for id in &batch {
                            s.failed_thumbs.insert(id.clone());
                        }
                        s.fetching_thumbs = false;
                    });
                    return;
                }
            }
        }
    });
}

fn save_thumb_batch(device: DeviceId, generation: u64, requested: &[String], thumbs: Vec<PhotoThumb>) {
    let dir = thumbs_dir(device);
    let _ = std::fs::create_dir_all(&dir);
    let mut saved = HashMap::new();
    for t in thumbs {
        if t.data.is_empty() {
            continue;
        }
        let path = thumb_path(device, &t.id);
        if std::fs::write(&path, &t.data).is_ok() {
            saved.insert(t.id, path);
        }
    }
    gallery_state(|s| {
        if s.device != Some(device) || s.generation != generation {
            return;
        }
        for id in requested {
            if !saved.contains_key(id) {
                s.failed_thumbs.insert(id.clone());
            }
        }
        s.thumbs.extend(saved);
    });
}
