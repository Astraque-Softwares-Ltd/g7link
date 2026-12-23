// SPDX-License-Identifier: GPL-3.0-or-later
//! Full-resolution photos for the viewer, a copy or a drag: brought into the cache
//! once, opened in the default app, and put on the clipboard.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, Error};

use super::{
    Intent, asked,
    cache::thumbs_dir,
    fingerprint,
    gallery::{GalleryState, gallery_changed, gallery_state},
    save::show_photo_error,
};
use crate::{bridge::app::show_message, copy::ImageCopy, core_host, i18n::tr};

/// Where a full-resolution photo stands for the viewer, a copy or a drag.
#[derive(Debug, PartialEq)]
pub(super) enum Full {
    /// In the cache.
    Here(PathBuf),
    /// On its way; [`deliver`] takes it from there.
    Coming,
    /// To fetch from this phone now.
    Fetch(DeviceId),
    /// A video, or no phone.
    Unavailable,
}

/// A full photo asked for longer ago than this is asked for again: its
/// transfer may have failed before its answer came.
pub(super) const FULL_PATIENCE: Duration = Duration::from_secs(120);

/// Finds the full photo `id` in the cache (`on_disk` looks for one kept from
/// an earlier run), or takes on fetching it. One already on its way isn't
/// fetched a second time: pressing a tile starts it, and Copy waits for it.
pub(super) fn claim_full(
    s: &mut GalleryState,
    id: &str,
    on_disk: impl FnOnce(DeviceId) -> Option<PathBuf>,
) -> Full {
    if let Some(path) = s.full_files.get(id).filter(|p| p.exists()) {
        return Full::Here(path.clone());
    }
    if id.starts_with("video:") || s.items.iter().any(|i| i.id == id && i.duration.is_some()) {
        return Full::Unavailable;
    }
    let Some(device) = s.device else { return Full::Unavailable };
    if let Some(path) = on_disk(device) {
        s.full_files.insert(id.to_owned(), path.clone());
        return Full::Here(path);
    }
    s.busy_item = Some(id.to_owned());
    let now = Instant::now();
    match s.fetching_full.insert(id.to_owned(), now) {
        Some(asked) if now.duration_since(asked) < FULL_PATIENCE => {
            s.fetching_full.insert(id.to_owned(), asked);
            Full::Coming
        }
        _ => Full::Fetch(device),
    }
}

/// The full photo `id` kept in the cache by an earlier run.
fn full_on_disk(device: DeviceId, id: &str) -> Option<PathBuf> {
    let dir = thumbs_dir(device);
    ["jpg", "jpeg", "png", "webp", "heic"]
        .into_iter()
        .map(|ext| dir.join(format!("full-{:016x}.{ext}", fingerprint(id))))
        .find(|candidate| candidate.exists())
}

/// Brings the full photo `id` from `device` into the cache.
fn fetch_full(device: DeviceId, id: String) {
    let Some(node) = core_host::node() else {
        full_failed(&id, None);
        return;
    };
    core_host::spawn(async move {
        match node.fetch_photo(device, id.clone()).await {
            Ok(transfer) => asked(transfer, Intent::View { device, item_id: id }),
            Err(e) => {
                tracing::debug!(error = %e, "can't fetch a full photo");
                full_failed(&id, Some(&e));
            }
        }
    });
}

/// The full photo `id` didn't come: the viewer keeps the thumbnail, and a
/// copy waiting for it says it didn't work.
pub(super) fn full_failed(id: &str, error: Option<&Error>) {
    let was_copying = gallery_state(|s| {
        s.fetching_full.remove(id);
        if s.busy_item.as_deref() == Some(id) {
            s.busy_item = None;
        }
        let copying = s.copying.as_deref() == Some(id);
        if copying {
            s.copying = None;
        }
        copying
    });
    gallery_changed();
    if was_copying {
        match error {
            Some(e) => show_photo_error(e),
            None => show_message(tr!("Photos", "The photo couldn't be copied to the clipboard.")),
        }
    }
}

/// Ensures the full-resolution image for `id` is downloaded for the in-app
/// viewer (for still photos; videos are opened in the default player on click).
pub fn ensure_full(id: String) {
    if id.is_empty() {
        return;
    }
    let claim = gallery_state(|s| claim_full(s, &id, |device| full_on_disk(device, &id)));
    if claim == Full::Unavailable {
        return;
    }
    gallery_changed();
    if let Full::Fetch(device) = claim {
        fetch_full(device, id);
    }
}

/// Opens `id` in the default image viewer (or video player), downloading
/// it first if needed.
pub fn open_item(id: String) {
    if id.is_empty() {
        return;
    }
    if let Some(existing) = gallery_state(|s| s.full_files.get(&id).filter(|p| p.exists()).cloned()) {
        crate::transfers::open(&existing);
        return;
    }
    let Some(device) = gallery_state(|s| {
        s.saving = true;
        s.busy_item = Some(id.clone());
        s.device
    }) else {
        return;
    };
    gallery_changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        match node.fetch_photo(device, id.clone()).await {
            Ok(transfer) => asked(transfer, Intent::Open { item_id: Some(id) }),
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

/// Opens the most recent photo from `device` in the default viewer, using a
/// cached local copy when available or fetching it from the phone.
pub fn open_latest_photo(device: DeviceId) {
    let cached_or_first = gallery_state(|s| {
        if s.device != Some(device) {
            return None;
        }
        let first = s.items.first()?;
        if let Some(existing) = s.full_files.get(&first.id).filter(|p| p.exists()).cloned() {
            return Some((first.id.clone(), Some(existing)));
        }
        let dir = thumbs_dir(device);
        for ext in ["jpg", "jpeg", "png", "webp", "heic"] {
            let candidate = dir.join(format!("full-{:016x}.{ext}", fingerprint(&first.id)));
            if candidate.exists() {
                s.full_files.insert(first.id.clone(), candidate.clone());
                return Some((first.id.clone(), Some(candidate)));
            }
        }
        Some((first.id.clone(), None))
    });

    if let Some((id, Some(path))) = cached_or_first {
        let _ = id;
        crate::transfers::open(&path);
        return;
    }

    let Some(node) = core_host::node() else { return };

    if let Some((id, None)) = cached_or_first {
        show_message(tr!("Photos", "Opening latest photo…"));
        core_host::spawn(async move {
            match node.fetch_photo(device, id.clone()).await {
                Ok(transfer) => asked(transfer, Intent::Open { item_id: Some(id) }),
                Err(e) => show_photo_error(&e),
            }
        });
        return;
    }

    // Check if the timeline already has a local saved photo for this phone while we also query the phone.
    let timeline_fallback = node
        .timeline_page(&g7link_core::TimelineQuery {
            kind: Some(g7link_core::TimelineKind::Photo),
            device: Some(device),
            limit: 10,
            ..g7link_core::TimelineQuery::default()
        })
        .map(|p| p.entries)
        .unwrap_or_default()
        .into_iter()
        .find_map(|entry| {
            let first_target = entry.target.lines().next().unwrap_or("").trim();
            let p = PathBuf::from(first_target);
            (!first_target.is_empty() && p.exists()).then_some(p)
        });

    let online = core_host::host().hub.read(|s| {
        s.devices.iter().any(|d| d.id == device && matches!(d.link, g7link_core::LinkState::Online { .. }))
    });
    if !online {
        if let Some(path) = timeline_fallback {
            crate::transfers::open(&path);
        } else {
            show_message(tr!("Photos", "The phone isn't connected right now."));
        }
        return;
    }

    show_message(tr!("Photos", "Opening latest photo…"));
    core_host::spawn(async move {
        match node.photo_list(device, None, None, 1).await {
            Ok(items) => {
                let Some(item) = items.into_iter().next() else {
                    if let Some(path) = timeline_fallback {
                        crate::transfers::open(&path);
                    } else {
                        show_message(tr!("Photos", "No recent photos found on the phone."));
                    }
                    return;
                };
                let dir = thumbs_dir(device);
                for ext in ["jpg", "jpeg", "png", "webp", "heic"] {
                    let candidate = dir.join(format!("full-{:016x}.{ext}", fingerprint(&item.id)));
                    if candidate.exists() {
                        crate::transfers::open(&candidate);
                        return;
                    }
                }
                match node.fetch_photo(device, item.id.clone()).await {
                    Ok(transfer) => asked(transfer, Intent::Open { item_id: Some(item.id) }),
                    Err(e) => {
                        if let Some(path) = timeline_fallback {
                            crate::transfers::open(&path);
                        } else {
                            show_photo_error(&e);
                        }
                    }
                }
            }
            Err(e) => {
                if let Some(path) = timeline_fallback {
                    crate::transfers::open(&path);
                } else {
                    show_photo_error(&e);
                }
            }
        }
    });
}

/// Copies one image `id` to the PC clipboard. The full photo comes into the
/// cache first, unless it's there or on its way already, and stays there for
/// the viewer and the next copy. `copying` and `copied` tell the Copy button.
pub fn copy_item(id: String) {
    if id.is_empty() {
        return;
    }
    let claim = gallery_state(|s| {
        let claim = claim_full(s, &id, |device| full_on_disk(device, &id));
        if claim != Full::Unavailable {
            s.copying = Some(id.clone());
            s.copied = None;
        }
        claim
    });
    gallery_changed();
    match claim {
        Full::Here(path) => copy_to_clipboard(id, path),
        Full::Fetch(device) => fetch_full(device, id),
        Full::Coming | Full::Unavailable => {}
    }
}

/// Puts the cached full photo `id` on the clipboard. Only a failure is said
/// here; the Copy button shows the rest.
pub(super) fn copy_to_clipboard(id: String, path: PathBuf) {
    let say = ImageCopy::new(tr!("Photos", "The photo couldn't be copied to the clipboard.")).quiet();
    crate::copy::copy_image_file(path, say, move |copied| {
        gallery_state(|s| {
            if s.copying.as_deref() == Some(id.as_str()) {
                s.copying = None;
                if copied {
                    s.copied = Some(id);
                }
            }
        });
        gallery_changed();
    });
}
