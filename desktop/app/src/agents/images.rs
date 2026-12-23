// SPDX-License-Identifier: GPL-3.0-or-later
//! Images to send with a message.

use g7_agents::api::{self, ErrorCode, ImageRef};

use super::{BridgeState, OpenKind, THUMB_PX, THUMBS_KEPT, changed, control, lock};
use crate::core_host;

// ---- Images ----

/// The composer can take an image now: a thread is open, the host takes
/// them and the chosen model reads them; else why not.
pub(super) fn image_room(s: &BridgeState) -> Result<(u64, usize), &'static str> {
    let open = s.open.as_ref().filter(|o| o.kind == OpenKind::Thread).ok_or("failed")?;
    let info = s.threads.get(&open.id).ok_or("failed")?;
    let agent = s.agents.iter().find(|a| a.id == info.agent).ok_or("failed")?;
    if !s.control || !control::takes_images(agent, info.model.as_deref()) {
        return Err("model");
    }
    let used = open.composer.images.len() + open.composer.adding as usize;
    Ok((open.generation, api::MAX_IMAGES.saturating_sub(used)))
}

pub(super) fn image_failed(generation: u64, why: &'static str) {
    if let Some(open) = lock().open.as_mut().filter(|o| o.generation == generation) {
        open.composer.image_error = why;
    }
    changed();
}

/// Adds pictures on this PC (picked or dropped) to the next message: up to
/// four, each read by the host's bounded decoder, never here.
pub fn add_images(paths: Vec<String>) {
    let (generation, room) = {
        let mut s = lock();
        match image_room(&s) {
            Ok((generation, room)) => {
                let n = paths.len().min(room);
                if let Some(open) = s.open.as_mut() {
                    open.composer.adding += u32::try_from(n).unwrap_or(0);
                    open.composer.image_error = if paths.len() > room { "count" } else { "" };
                }
                (generation, room)
            }
            Err(why) => {
                if let Some(open) = s.open.as_mut() {
                    open.composer.image_error = why;
                }
                drop(s);
                changed();
                return;
            }
        }
    };
    changed();
    for path in paths.into_iter().take(room) {
        core_host::spawn(async move {
            add_image(generation, path).await;
        });
    }
}

/// Add image's Paste: the clipboard's image, or why it can't go.
pub fn paste_from_menu() {
    if paste_image() {
        return;
    }
    let room = image_room(&lock());
    if let Ok((generation, _)) = room {
        image_failed(generation, "type");
    }
}

/// An image on the clipboard goes with the next message; true when there
/// was one (the composer then doesn't paste text). Read on the GUI thread,
/// as the clipboard must be; the bytes reach the host through a file only
/// this user can read, removed once the host has them.
pub fn paste_image() -> bool {
    let room = image_room(&lock());
    let Ok((generation, room)) = room else { return false };
    let Some(png) = crate::sys::clipboard::read_image_png() else { return false };
    if room == 0 {
        image_failed(generation, "count");
        return true;
    }
    if png.len() as u64 > api::MAX_IMAGE_FILE {
        image_failed(generation, "size");
        return true;
    }
    if let Some(open) = lock().open.as_mut() {
        open.composer.adding += 1;
        open.composer.image_error = "";
    }
    changed();
    core_host::spawn(async move {
        let written = tokio::task::spawn_blocking(move || {
            let dir = control::paste_dir().ok_or_else(|| std::io::Error::other("no runtime directory"))?;
            control::PastedImage::write(&dir, &png)
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        match written {
            Ok(file) => {
                add_image(generation, file.path().to_string_lossy().into_owned()).await;
                // The file goes now that the host has read it (or refused it).
                drop(file);
            }
            Err(error) => {
                tracing::warn!(%error, "a pasted image couldn't be passed on");
                finish_adding(generation, Err("failed"));
            }
        }
    });
    true
}

pub(super) async fn add_image(generation: u64, path: String) {
    let too_big = tokio::fs::metadata(&path).await.is_ok_and(|m| m.len() > api::MAX_IMAGE_FILE);
    if too_big {
        finish_adding(generation, Err("size"));
        return;
    }
    let Some(client) = lock().client.clone() else {
        finish_adding(generation, Err("failed"));
        return;
    };
    let added = match client.image_add_path(path).await {
        Ok(image) => Ok(image),
        Err(e) => Err(match e.code() {
            Some(ErrorCode::BadRequest) => "type",
            Some(ErrorCode::Limit) => "size",
            _ => "failed",
        }),
    };
    if let Ok(image) = &added {
        core_host::spawn(read_thumb(image.id.clone()));
    }
    finish_adding(generation, added);
}

pub(super) fn finish_adding(generation: u64, added: Result<ImageRef, &'static str>) {
    let dropped = {
        let mut s = lock();
        match s.open.as_mut().filter(|o| o.generation == generation) {
            Some(open) => {
                open.composer.adding = open.composer.adding.saturating_sub(1);
                match added {
                    Ok(image) if open.composer.images.len() < api::MAX_IMAGES => {
                        open.composer.images.push(image);
                        None
                    }
                    Ok(image) => Some(image.id),
                    Err(why) => {
                        open.composer.image_error = why;
                        None
                    }
                }
            }
            // The thread was closed meanwhile: the host needn't keep it.
            None => added.ok().map(|i| i.id),
        }
    };
    if let Some(id) = dropped {
        drop_image_on_host(id);
    }
    changed();
}

pub(super) fn drop_image_on_host(id: String) {
    let Some(client) = lock().client.clone() else { return };
    core_host::spawn(async move {
        let _ = client.image_drop(id).await;
    });
}

/// Takes an image off the next message.
pub fn remove_image(id: String) {
    let removed = {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        let before = open.composer.images.len();
        open.composer.images.retain(|i| i.id != id);
        open.composer.image_error = "";
        open.composer.images.len() != before
    };
    if removed {
        drop_image_on_host(id);
    }
    changed();
}

/// Reads an image's thumbnail (a JPEG the host made, at most 150 KiB).
pub(super) async fn read_thumb(id: String) {
    if lock().thumbs.contains_key(&id) {
        return;
    }
    let Some(client) = lock().client.clone() else { return };
    let Ok(thumb) = client.image_read(id.clone(), THUMB_PX).await else { return };
    let mime_ok = matches!(thumb.mime.as_str(), "image/jpeg" | "image/png");
    let data_ok = thumb.data.len() <= api::MAX_THUMB_BYTES * 4 / 3 + 4
        && thumb.data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if !mime_ok || !data_ok {
        return;
    }
    {
        let mut s = lock();
        if s.thumbs.len() >= THUMBS_KEPT {
            let keep: Vec<String> =
                s.open.iter().flat_map(|o| o.composer.images.iter().map(|i| i.id.clone())).collect();
            s.thumbs.retain(|k, _| keep.contains(k));
        }
        s.thumbs.insert(id, format!("data:{};base64,{}", thumb.mime, thumb.data));
    }
    changed();
}
