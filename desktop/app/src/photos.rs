// SPDX-License-Identifier: GPL-3.0-or-later
//! Photos and videos from a phone (docs/protocol/photos.md):
//! - Desktop notification with preview when a new photo or screenshot is taken,
//!   to open, save, or copy it.
//! - The Photos gallery page: albums, paged items newest-first, on-demand
//!   batched thumbnails cached on disk, in-app viewer, Save (to a chosen
//!   folder or `Downloads/G7Link`), Copy to clipboard, and Open in the
//!   default image viewer or video player.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use g7link_core::{
    DeviceId, Direction, Error, FeatureState, LinkState, NodeEvent, Photo, Transfer, TransferState,
};

use crate::{
    bridge::app::{describe, show_message},
    copy::ImageCopy,
    core_host,
    i18n::tr,
    messages::Status,
    sys::toast::{self, Toast},
};

mod cache;
mod full;
mod gallery;
mod save;
#[cfg(test)]
mod tests;

use cache::thumbs_dir;
pub use cache::{cache_stats, clear_cache, drop_thumb, need_thumb};
pub(crate) use cache::{thumb_path, write_thumb};
pub use full::{copy_item, ensure_full, open_item, open_latest_photo};
use full::{copy_to_clipboard, full_failed};
use gallery::{GalleryState, folder_display_name, gallery_changed, gallery_state, reload_quiet};
pub use gallery::{ItemRow, load_older, open_device, release_idle_resources, reload, select_album, view};
pub(crate) use save::sanitize_drag_filename;
pub use save::{delete_items, save_items, set_save_folder, stage_for_drag};

/// The toast "device" for photos; their key is `<device ID> <photo ID>`.
pub const TOAST_GROUP: &str = "photos";
pub const ACTION_SAVE: &str = "save";
pub const ACTION_COPY: &str = "copy";

/// Items requested per gallery page, and thumbnails requested per batch.
const PAGE: u32 = 80;
const THUMB_BATCH: usize = 24;

/// What the user wants done with a transfer bringing one or more photos/videos.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Intent {
    /// Kept in Downloads from a toast (the usual "saved" notification says so).
    ToastSave,
    /// Opened in its default app (an image viewer or video player).
    Open { item_id: Option<String> },
    /// Put on the clipboard from a notification; not kept in Downloads.
    Copy { item_id: Option<String> },
    /// Downloaded for the in-app viewer (moved into the gallery cache).
    View { device: DeviceId, item_id: String },
    /// Saved from the gallery to `Downloads/G7Link` or a user-chosen folder.
    GallerySave { ids: Vec<String>, folder: Option<PathBuf> },
}

#[derive(Debug, Default)]
struct State {
    /// Transfers bringing photos the user asked for.
    pending: HashMap<String, Intent>,
    /// Transfers whose completion is handled here (so `transfers.rs` suppresses
    /// its generic "saved in Downloads" toast).
    handled: HashMap<String, Instant>,
    /// Transfers that bring a file the user doesn't keep (the viewer's, or
    /// one only for the clipboard): not listed with the others.
    private: HashMap<String, Instant>,
    /// Incoming transfers that finished lately, in case one finishes
    /// before the phone's answer says which it was.
    finished: HashMap<String, (Instant, Vec<PathBuf>)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
const KEEP_FINISHED: Duration = Duration::from_secs(60);
/// How long a private transfer stays out of the list (longer than any
/// photo or video takes to arrive).
const KEEP_PRIVATE: Duration = Duration::from_secs(6 * 60 * 60);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

pub fn on_event(event: &NodeEvent) {
    let page_device = gallery_state(|s| s.device);
    match event {
        NodeEvent::PhotoAdded { device, photo } => {
            show(*device, photo);
            // As a screenshot taken here is: ready to paste.
            if photo.screenshot && crate::settings::copy_phone_screenshots() {
                fetch(*device, photo.id.clone(), Intent::Copy { item_id: Some(photo.id.clone()) });
            }
            if !photo.thumb.is_empty() {
                let _ = write_thumb(*device, &photo.id, &photo.thumb);
            }
            if Some(*device) == page_device {
                reload_quiet();
            }
        }
        NodeEvent::PhotosChanged { device } if Some(*device) == page_device => {
            reload_quiet();
        }
        NodeEvent::LinkChanged { device, link: LinkState::Online { .. } } if Some(*device) == page_device => {
            if gallery_state(|s| s.status != Status::Ready) {
                reload();
            }
        }
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } }
            if Some(*device) == page_device =>
        {
            gallery_state(|s| {
                s.status = Status::Offline;
                s.loading_older = false;
            });
            gallery_changed();
        }
        NodeEvent::Capabilities(matrix) if Some(matrix.device) == page_device => {
            match matrix.state("files.recent_photos") {
                Some(FeatureState::Available)
                    if gallery_state(|s| !matches!(s.status, Status::Ready | Status::Loading)) =>
                {
                    reload();
                }
                Some(FeatureState::Locked { .. } | FeatureState::Unsupported { .. })
                    if gallery_state(|s| s.status == Status::Ready) =>
                {
                    reload();
                }
                _ => {}
            }
        }
        NodeEvent::DeviceRemoved(device) => {
            if Some(*device) == page_device {
                gallery_state(|g| {
                    let save_folder = g.save_folder.take();
                    let generation = g.generation.wrapping_add(1);
                    *g = GalleryState { save_folder, generation, ..GalleryState::default() };
                });
                gallery_changed();
            }
            let dir = thumbs_dir(*device);
            let _ = std::thread::Builder::new().name("photos-forget".into()).spawn(move || {
                let _ = std::fs::remove_dir_all(dir);
            });
        }
        // A photo backup's downloads are its own (crate::photo_backup).
        NodeEvent::Transfer(t) if t.direction == Direction::Incoming && !crate::photo_backup::claims(t) => {
            finished(t)
        }
        _ => {}
    }
}

/// Whether this transfer brings a photo the user asked to open, copy, view, or
/// save from the gallery, so the usual "saved" toast notification isn't wanted.
/// Whether this transfer brings a file the user doesn't keep, so it isn't
/// listed with the other transfers.
pub fn is_private(transfer_id: &str) -> bool {
    state(|s| s.private.contains_key(transfer_id))
}

pub fn handles(transfer_id: &str) -> bool {
    state(|s| {
        s.handled.contains_key(transfer_id)
            || s.pending.get(transfer_id).is_some_and(|intent| *intent != Intent::ToastSave)
    })
}

fn show(device: DeviceId, photo: &Photo) {
    tracing::debug!(
        screenshot = photo.screenshot,
        preview = !photo.thumb.is_empty(),
        "a phone has a new photo"
    );
    let preview = save_preview(device, photo);
    let name = core_host::host().hub.read(|s| s.name_of(&device)).unwrap_or_else(|| "your phone".into());
    toast::show(Toast {
        device: TOAST_GROUP.into(),
        key: format!("{device} {}", photo.id),
        title: if photo.screenshot { tr!("Photos", "New screenshot") } else { tr!("Photos", "New photo") },
        body: tr!("Photos", "From %1", name),
        attribution: "G7 Link".into(),
        icon: None,
        image: preview,
        actions: vec![(ACTION_SAVE.into(), "Save".into()), (ACTION_COPY.into(), "Copy".into())],
        reply: None,
        silent: true,
        progress: None,
        call: false,
    });
}

/// The preview as a file, for the notification.
fn save_preview(device: DeviceId, photo: &Photo) -> Option<PathBuf> {
    if photo.thumb.is_empty() {
        return None;
    }
    let dir = crate::notifications::images_dir();
    let path = dir.join(format!("photo-{:016x}.jpg", fingerprint(&format!("{device} {}", photo.id))));
    let written = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &photo.thumb));
    match written {
        Ok(()) => Some(path),
        Err(e) => {
            tracing::warn!(error = %e, "can't keep a photo preview");
            None
        }
    }
}

pub(crate) fn fingerprint(text: &str) -> u64 {
    fingerprint_bytes(text.as_bytes())
}

/// FNV-1a: a stable name for cached files.
pub(crate) fn fingerprint_bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// The user clicked the notification (`action` None) or one of its buttons.
pub fn on_toast(key: &str, action: Option<&str>) {
    let Some((device, photo_id)) = key.split_once(' ') else { return };
    let Ok(device) = device.parse::<DeviceId>() else { return };
    let intent = match action {
        None => Intent::Open { item_id: Some(photo_id.to_owned()) },
        Some(ACTION_SAVE) => Intent::ToastSave,
        Some(ACTION_COPY) => Intent::Copy { item_id: Some(photo_id.to_owned()) },
        Some(_) => return,
    };
    fetch(device, photo_id.to_owned(), intent);
}

/// Asks `device` for photo `photo_id`, for `intent` once it's here.
fn fetch(device: DeviceId, photo_id: String, intent: Intent) {
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        match node.fetch_photo(device, photo_id).await {
            Ok(transfer) => asked(transfer, intent),
            Err(Error::NotFound) => show_message(tr!("Photos", "That photo isn't on the phone anymore.")),
            Err(Error::Denied) => {
                show_message(tr!("Photos", "The phone doesn't share photos or files with this PC."))
            }
            Err(e) => show_message(describe(&e)),
        }
    });
}

fn asked(transfer: String, intent: Intent) {
    let private = matches!(intent, Intent::View { .. } | Intent::Copy { .. });
    let id = transfer.clone();
    let done = state(|s| {
        let now = Instant::now();
        s.finished.retain(|_, (at, _)| now.duration_since(*at) < KEEP_FINISHED);
        s.handled.retain(|_, at| now.duration_since(*at) < KEEP_FINISHED);
        s.private.retain(|_, at| now.duration_since(*at) < KEEP_PRIVATE);
        if intent != Intent::ToastSave {
            s.handled.insert(transfer.clone(), now);
        }
        if private {
            s.private.insert(transfer.clone(), now);
        }
        match s.finished.remove(&transfer) {
            Some((_, saved)) => Some(saved),
            None => {
                s.pending.insert(transfer, intent.clone());
                None
            }
        }
    });
    if private {
        // It may have started before the phone said which transfer it was.
        core_host::host().hub.update(|s| s.forget_transfer(&id));
        if let Some(node) = core_host::node() {
            node.delete_timeline_by_ref(&id);
        }
    }
    // Already here: the usual notification came first.
    if let Some(saved) = done {
        if let (true, Some(first)) = (intent != Intent::ToastSave, saved.first()) {
            toast::remove(crate::transfers::TOAST_GROUP, &first.to_string_lossy());
        }
        deliver(&id, intent, &saved);
    }
}

fn finished(t: &Transfer) {
    let saved = match &t.state {
        TransferState::Done { saved } => saved.clone(),
        TransferState::Failed(_) | TransferState::Cancelled => {
            let removed = state(|s| s.pending.remove(&t.id));
            if let Some(intent) = removed {
                gallery_state(|g| {
                    g.saving = false;
                    g.busy_item = None;
                });
                gallery_changed();
                if let Intent::View { item_id, .. } = intent {
                    full_failed(&item_id, None);
                }
            }
            return;
        }
        _ => return,
    };
    let intent = state(|s| {
        let now = Instant::now();
        s.handled.retain(|_, at| now.duration_since(*at) < KEEP_FINISHED);
        match s.pending.remove(&t.id) {
            Some(intent) => {
                if intent != Intent::ToastSave {
                    s.handled.insert(t.id.clone(), now);
                }
                Some(intent)
            }
            None => {
                s.finished.insert(t.id.clone(), (now, saved.clone()));
                None
            }
        }
    });
    if let Some(intent) = intent {
        deliver(&t.id, intent, &saved);
    }
}

fn deliver(transfer_id: &str, intent: Intent, saved: &[PathBuf]) {
    let Some(first) = saved.first() else {
        if let Intent::View { item_id, .. } = &intent {
            full_failed(item_id, None);
        }
        gallery_state(|g| {
            g.saving = false;
            g.busy_item = None;
        });
        gallery_changed();
        return;
    };
    match intent {
        Intent::ToastSave => {}
        Intent::Open { item_id } => {
            if let Some(id) = item_id {
                gallery_state(|g| {
                    g.full_files.insert(id, first.clone());
                    if g.busy_item.is_some() {
                        g.busy_item = None;
                    }
                    g.saving = false;
                });
                gallery_changed();
            }
            crate::transfers::open(first);
        }
        Intent::Copy { item_id: _ } => {
            if let Some(node) = core_host::node() {
                node.delete_timeline_by_ref(transfer_id);
            }
            gallery_state(|g| {
                g.saving = false;
                g.busy_item = None;
            });
            gallery_changed();
            copy_file_to_clipboard(first);
        }
        Intent::View { device, item_id } => {
            if let Some(node) = core_host::node() {
                node.delete_timeline_by_ref(transfer_id);
            }
            let ext = first.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()).unwrap_or("jpg");
            let dir = thumbs_dir(device);
            let cached = dir.join(format!("full-{:016x}.{ext}", fingerprint(&item_id)));
            let final_path =
                if std::fs::create_dir_all(&dir).and_then(|()| move_or_copy(first, &cached)).is_ok() {
                    cached
                } else {
                    first.clone()
                };
            let copy = gallery_state(|g| {
                g.full_files.insert(item_id.clone(), final_path.clone());
                g.fetching_full.remove(&item_id);
                if g.busy_item.as_deref() == Some(item_id.as_str()) {
                    g.busy_item = None;
                }
                g.copying.as_deref() == Some(item_id.as_str())
            });
            gallery_changed();
            if copy {
                copy_to_clipboard(item_id, final_path);
            }
        }
        Intent::GallerySave { ids, folder } => {
            let mut final_paths = Vec::with_capacity(saved.len());
            // Ones that couldn't be moved to the chosen folder stay in Downloads.
            let mut not_moved = 0usize;
            let dest_label = match &folder {
                Some(dir) => {
                    let _ = std::fs::create_dir_all(dir);
                    for src in saved {
                        let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("photo.jpg");
                        let dst = free_path(dir, name);
                        if dst == *src || move_or_copy(src, &dst).is_ok() {
                            final_paths.push(dst);
                        } else {
                            not_moved += 1;
                            final_paths.push(src.clone());
                        }
                    }
                    folder_display_name(dir)
                }
                None => {
                    final_paths.extend(saved.iter().cloned());
                    "Downloads/G7Link".to_owned()
                }
            };
            if let Some(node) = core_host::node() {
                let target = final_paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\n");
                let title = match final_paths.as_slice() {
                    [one] => one.file_name().and_then(|n| n.to_str()).unwrap_or("Photo").to_owned(),
                    many => format!("{} photos", many.len()),
                };
                let size: u64 =
                    final_paths.iter().filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len())).sum();
                node.update_timeline_by_ref(
                    transfer_id,
                    g7link_core::TimelineKind::Photo,
                    &title,
                    &dest_label,
                    &target,
                    size,
                );
            }
            gallery_state(|g| {
                if ids.len() == final_paths.len() {
                    for (id, path) in ids.into_iter().zip(final_paths.iter().cloned()) {
                        g.full_files.insert(id, path);
                    }
                }
                g.saving = false;
                g.busy_item = None;
            });
            gallery_changed();
            match final_paths.as_slice() {
                _ if not_moved > 0 => show_message(tr!(
                    "Photos",
                    "%1 of %2 couldn't be moved to %3. They're in Downloads/G7Link.",
                    not_moved,
                    final_paths.len(),
                    dest_label
                )),
                [one] => {
                    let name = one.file_name().and_then(|n| n.to_str()).unwrap_or("Photo");
                    show_message(tr!("Photos", "Saved %1 to %2.", name, dest_label));
                }
                many if !many.is_empty() => {
                    show_message(tr!("Photos", "Saved %1 items to %2.", many.len(), dest_label));
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn move_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src == dst {
        return Ok(());
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)?;
    let _ = std::fs::remove_file(src);
    Ok(())
}

pub(crate) fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = path.extension().and_then(|e| e.to_str());
    for n in 2..10_000u32 {
        let candidate = match ext {
            Some(ext) => dir.join(format!("{stem} ({n}).{ext}")),
            None => dir.join(format!("{stem} ({n})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    // Never the existing file: the caller writes over what it gets.
    let nanos =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    match ext {
        Some(ext) => dir.join(format!("{stem} ({nanos}).{ext}")),
        None => dir.join(format!("{stem} ({nanos})")),
    }
}

/// Puts a photo a notification's Copy brought on the clipboard, then drops
/// the file from Downloads; it stays there if the copy didn't work.
fn copy_file_to_clipboard(path: &Path) {
    let say =
        ImageCopy::new(tr!("Photos", "The photo couldn't be copied. It's in Downloads/G7Link.")).quiet();
    let copied_file = path.to_path_buf();
    crate::copy::copy_image_file(path.to_path_buf(), say, move |copied| {
        if copied {
            let _ = std::fs::remove_file(&copied_file);
        }
    });
}
