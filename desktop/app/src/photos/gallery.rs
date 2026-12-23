// SPDX-License-Identifier: GPL-3.0-or-later
//! The Photos gallery page: its state, and loading the phone's albums and items
//! page by page.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};

use g7link_core::{DeviceId, PhotoAlbum, PhotoItem};
use serde_json::{Value, json};

use super::{
    PAGE,
    cache::{need_thumb, populate_disk_thumbs, prune_cache},
};
use crate::{core_host, messages::Status, state::Changes};

// ---- Photos gallery page ----

#[derive(Debug, Clone, PartialEq)]
pub struct ItemRow {
    pub id: String,
    pub name: String,
    pub date: i64,
    pub prev_date: i64,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub duration: u32,
    pub is_video: bool,
    pub album: String,
    pub thumb: String,
    pub full_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub device: Option<DeviceId>,
    pub status: Status,
    pub albums: Value,
    pub album: String,
    pub rows: Vec<ItemRow>,
    pub more: bool,
    pub loading_older: bool,
    pub saving: bool,
    pub busy_item: String,
    pub copying: String,
    pub copied: String,
    pub save_folder: String,
}

#[derive(Debug, Default)]
pub(super) struct GalleryState {
    pub(super) device: Option<DeviceId>,
    pub(super) status: Status,
    pub(super) albums: Vec<PhotoAlbum>,
    pub(super) album: String,
    pub(super) items: Vec<PhotoItem>,
    pub(super) more: bool,
    pub(super) loading_older: bool,
    pub(super) thumbs: HashMap<String, PathBuf>,
    pub(super) failed_thumbs: HashSet<String>,
    pub(super) full_files: HashMap<String, PathBuf>,
    pub(super) wanted_thumbs: Vec<String>,
    pub(super) fetching_thumbs: bool,
    pub(super) saving: bool,
    pub(super) busy_item: Option<String>,
    /// Full photos asked of the phone and when, so one isn't fetched twice.
    pub(super) fetching_full: HashMap<String, Instant>,
    /// The photo on its way to the clipboard.
    pub(super) copying: Option<String>,
    /// The last photo that reached the clipboard, until another copy starts.
    pub(super) copied: Option<String>,
    pub(super) save_folder: Option<PathBuf>,
    pub(super) generation: u64,
}

static GALLERY: Mutex<Option<GalleryState>> = Mutex::new(None);

pub(super) fn gallery_state<T>(f: impl FnOnce(&mut GalleryState) -> T) -> T {
    f(GALLERY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

pub(super) fn gallery_changed() {
    core_host::host().hub.changed(Changes::PHOTOS);
}

/// Drops in-memory gallery items, album lists, and thumbnail path maps while
/// the window is closed to the tray; reopening the Photos page reloads them.
pub fn release_idle_resources() {
    let mut released = false;
    gallery_state(|g| {
        if !g.saving
            && g.copying.is_none()
            && (g.device.is_some() || !g.items.is_empty() || !g.albums.is_empty())
        {
            let save_folder = g.save_folder.take();
            let generation = g.generation.wrapping_add(1);
            *g = GalleryState { save_folder, generation, ..GalleryState::default() };
            released = true;
        }
    });
    if released {
        gallery_changed();
    }
}

pub(super) fn folder_display_name(dir: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rel) = dir.strip_prefix(&home)
        && !rel.as_os_str().is_empty()
    {
        return rel.to_string_lossy().into_owned();
    }
    dir.to_string_lossy().into_owned()
}

pub fn view() -> View {
    gallery_state(|s| {
        let mut prev_date = 0i64;
        let rows: Vec<ItemRow> = s
            .items
            .iter()
            .map(|item| {
                let thumb = s.thumbs.get(&item.id).map(|p| crate::icons::file_url(p)).unwrap_or_default();
                let full_url = s
                    .full_files
                    .get(&item.id)
                    .filter(|p| p.exists())
                    .map(|p| crate::icons::file_url(p))
                    .unwrap_or_default();
                let row = ItemRow {
                    id: item.id.clone(),
                    name: item.name.clone(),
                    date: item.date,
                    prev_date,
                    size: item.size,
                    width: item.width,
                    height: item.height,
                    duration: item.duration.unwrap_or(0),
                    is_video: item.duration.is_some() || item.id.starts_with("video:"),
                    album: item.album.clone().unwrap_or_default(),
                    thumb,
                    full_url,
                };
                prev_date = item.date;
                row
            })
            .collect();
        let albums = Value::Array(
            s.albums
                .iter()
                .map(|a| {
                    let cover = a.cover.clone().unwrap_or_default();
                    let thumb = (!cover.is_empty())
                        .then(|| s.thumbs.get(&cover))
                        .flatten()
                        .map(|p| crate::icons::file_url(p))
                        .unwrap_or_default();
                    json!({
                        "id": a.id,
                        "name": a.name,
                        "count": a.count,
                        "cover": cover,
                        "thumb": thumb,
                    })
                })
                .collect(),
        );
        const DEFAULT_SAVE_FOLDER: &str = "Downloads/G7Link";
        let save_folder = s
            .save_folder
            .as_deref()
            .map(folder_display_name)
            .unwrap_or_else(|| DEFAULT_SAVE_FOLDER.to_owned());
        View {
            device: s.device,
            status: s.status,
            albums,
            album: s.album.clone(),
            rows,
            more: s.more,
            loading_older: s.loading_older,
            saving: s.saving,
            busy_item: s.busy_item.clone().unwrap_or_default(),
            copying: s.copying.clone().unwrap_or_default(),
            copied: s.copied.clone().unwrap_or_default(),
            save_folder,
        }
    })
}

/// Opens the gallery for `device` (reloads albums and items).
pub fn open_device(device: DeviceId) {
    let same = gallery_state(|s| {
        let same = s.device == Some(device);
        if !same {
            let save_folder = s.save_folder.take();
            *s = GalleryState {
                device: Some(device),
                save_folder,
                generation: s.generation + 1,
                ..GalleryState::default()
            };
        }
        same
    });
    if !same {
        gallery_changed();
        core_host::spawn(async move {
            let _ = tokio::task::spawn_blocking(prune_cache).await;
        });
    }
    reload();
}

/// Switches to `album` (`""` for All photos) and loads its items.
pub fn select_album(album: String) {
    let changed_album = gallery_state(|s| {
        if s.album == album && !s.items.is_empty() {
            return false;
        }
        s.album = album;
        s.items.clear();
        s.more = false;
        s.loading_older = false;
        s.wanted_thumbs.clear();
        s.generation += 1;
        true
    });
    if changed_album {
        gallery_changed();
        load_items(None);
    }
}

pub fn reload() {
    load_albums();
    load_items(None);
}

pub(super) fn reload_quiet() {
    load_albums();
    load_items(None);
}

pub fn load_older() {
    let before = gallery_state(|s| {
        if s.loading_older || !s.more {
            return None;
        }
        s.loading_older = true;
        s.items.last().map(|i| (i.date, i.id.clone()))
    });
    if before.is_some() {
        gallery_changed();
        load_items(before);
    }
}

fn load_albums() {
    let Some((device, generation)) = gallery_state(|s| s.device.map(|d| (d, s.generation))) else {
        return;
    };
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let Ok(albums) = node.photo_albums(device).await else {
            return;
        };
        let covers: Vec<String> =
            albums.iter().filter_map(|a| a.cover.clone()).filter(|c| !c.is_empty()).collect();
        populate_disk_thumbs(device, covers.clone());
        gallery_state(|s| {
            if s.device != Some(device) || s.generation != generation {
                return;
            }
            s.albums = albums;
        });
        gallery_changed();
        // Queue missing cover thumbnails so album covers appear promptly.
        for cover in covers {
            need_thumb(cover);
        }
    });
}

fn load_items(before: Option<(i64, String)>) {
    let Some((device, album, generation)) = gallery_state(|s| {
        if before.is_none() && s.items.is_empty() {
            s.status = Status::Loading;
        }
        let album = (!s.album.is_empty()).then(|| s.album.clone());
        s.device.map(|d| (d, album, s.generation))
    }) else {
        return;
    };
    gallery_changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let first_page = before.is_none();
        let result = node.photo_list(device, album, before, PAGE).await;
        if let Ok(ref page) = result {
            populate_disk_thumbs(device, page.iter().map(|i| i.id.clone()));
        }
        gallery_state(|s| {
            s.loading_older = false;
            if s.device != Some(device) || s.generation != generation {
                return;
            }
            match result {
                Ok(page) => {
                    let full = page.len() as u32 >= PAGE;
                    if first_page {
                        // A refresh: keep the older pages already loaded
                        // beyond this one.
                        let oldest = page.last().map(|i| i.date).unwrap_or(i64::MAX);
                        let fresh: HashSet<&str> = page.iter().map(|i| i.id.as_str()).collect();
                        let older: Vec<PhotoItem> = s
                            .items
                            .drain(..)
                            .filter(|i| full && i.date <= oldest && !fresh.contains(i.id.as_str()))
                            .collect();
                        s.items = page;
                        s.items.extend(older);
                        s.more = full;
                    } else {
                        let existing: HashSet<String> = s.items.iter().map(|i| i.id.clone()).collect();
                        s.items.extend(page.into_iter().filter(|i| !existing.contains(&i.id)));
                        s.more = full;
                    }
                    s.status = Status::Ready;
                }
                Err(e) => {
                    tracing::debug!(error = %e, "can't list photos");
                    s.status = Status::of(&e);
                }
            }
        });
        gallery_changed();
    });
}
