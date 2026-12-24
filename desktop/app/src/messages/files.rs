// SPDX-License-Identifier: GPL-3.0-or-later
//! What's kept on disk for the Messages page: how far each conversation was read, and the
//! pictures of contacts, chats and apps.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
};

use g7link_core::{ChatThreadRecord, DeviceId, SmsThread};

use super::{State, changed, loading::forget_open_chat, state};
use crate::core_host;

pub(super) fn files_dir() -> PathBuf {
    crate::notifications::images_dir()
}

fn is_message_cache_file(name: &str) -> bool {
    name.starts_with("sms-") || name.starts_with("mms-") || name.starts_with("chat-")
}

/// Clears cached SMS/MMS threads, messages, and downloaded attachment/avatar files on disk.
pub fn clear_cache() {
    if let Ok(entries) = std::fs::read_dir(files_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().and_then(|n| n.to_str()).is_some_and(is_message_cache_file) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    state(|s| {
        s.generation = s.generation.wrapping_add(1);
        s.threads.clear();
        s.chat_threads.clear();
        s.messages.clear();
        s.chat_messages.clear();
        s.pictures.clear();
        s.photos.clear();
        s.app_icons.clear();
        s.sms_app_icon = None;
        s.staged_attachment = None;
        s.more = false;
        s.loading_older = false;
        s.recent.clear();
        s.seen.clear();
        forget_open_chat(s);
    });
    changed();
}

fn seen_file(device: DeviceId) -> PathBuf {
    // Named like the rest of this cache, so clearing it clears this too.
    files_dir().join(format!("sms-seen-{device}.json"))
}

pub(super) fn load_seen(device: DeviceId) -> HashMap<String, i64> {
    std::fs::read(seen_file(device)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Remembers reading `thread`'s messages up to `date`.
pub(super) fn note_seen(s: &mut State, thread: &str, date: i64) -> Option<(DeviceId, HashMap<String, i64>)> {
    if s.seen.get(thread).is_some_and(|seen| *seen >= date) {
        return None;
    }
    s.seen.insert(thread.to_owned(), date);
    Some((s.device?, s.seen.clone()))
}

pub(super) fn save_seen(device: DeviceId, seen: &HashMap<String, i64>) {
    let Ok(bytes) = serde_json::to_vec(seen) else { return };
    let _ = std::fs::create_dir_all(files_dir());
    if let Err(e) = std::fs::write(seen_file(device), bytes) {
        tracing::debug!(error = %e, "can't save which texts were read");
    }
}

/// Returns `(cached_sms_threads, cached_sms_messages, attachment_bytes)` for the
/// Data & storage summary in Settings.
pub fn cache_stats() -> (usize, usize, u64) {
    let (threads, messages) = state(|s| (s.threads.len(), s.messages.len()));
    let bytes: u64 = std::fs::read_dir(files_dir())
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name_str = name.to_str()?;
            if !is_message_cache_file(name_str) {
                return None;
            }
            let meta = e.metadata().ok()?;
            meta.is_file().then_some(meta.len())
        })
        .sum();
    (threads, messages, bytes)
}

/// The icon of the phone's SMS app, when its notifications brought one.
pub(super) fn sms_app_icon(app: &str) -> Option<PathBuf> {
    core_host::host()
        .hub
        .read(|s| s.app_icons.get(app).cloned())
        .or_else(|| crate::icons::existing(&core_host::host().data_dir, app))
}

/// Contact photos as files, for QML.
pub(super) fn save_photos(device: DeviceId, threads: &[SmsThread]) -> HashMap<String, PathBuf> {
    let dir = files_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return HashMap::new();
    }
    threads
        .iter()
        .filter_map(|t| {
            let photo = t.photo.as_ref()?;
            let path = dir.join(format!(
                "sms-{:016x}.jpg",
                crate::photos::fingerprint(&format!("{device} {}", t.id))
                    ^ crate::photos::fingerprint_bytes(photo)
            ));
            if !path.exists() {
                std::fs::write(&path, photo).ok()?;
            }
            Some((t.id.clone(), path))
        })
        .collect()
}

/// Held while chat pictures are saved, shown and pruned.
pub(super) static CHAT_ASSETS: Mutex<()> = Mutex::new(());

/// Deletes the saved chat pictures (`chat-avatar-*`, `chat-app-*`) that
/// nothing shows: a chat's picture outlives the chat otherwise, and every
/// chat's ID, which names its picture, changed with the store's schema v11.
pub(super) fn prune_chat_assets(dir: &Path, shown: &HashSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let chat_picture = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("chat-avatar-") || n.starts_with("chat-app-"));
        if chat_picture && !shown.contains(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Saves chat conversation avatars and app icons to disk for QML `RoundedImage`.
pub(super) fn save_chat_assets<'a>(
    device: DeviceId,
    threads: impl IntoIterator<Item = &'a ChatThreadRecord>,
) -> (HashMap<String, PathBuf>, HashMap<String, PathBuf>) {
    let dir = files_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return (HashMap::new(), HashMap::new());
    }
    let mut photos = HashMap::new();
    let mut app_icons = HashMap::new();
    for t in threads {
        if let Some(avatar) = t.avatar.as_ref().filter(|b| !b.is_empty()) {
            let ext = if avatar.starts_with(b"\x89PNG") { "png" } else { "jpg" };
            let path = dir.join(format!(
                "chat-avatar-{:016x}.{ext}",
                crate::photos::fingerprint(&format!("{device} {}", t.thread_id))
                    ^ crate::photos::fingerprint_bytes(avatar)
            ));
            let already_valid =
                path.is_file() && std::fs::metadata(&path).is_ok_and(|m| m.len() == avatar.len() as u64);
            if already_valid || std::fs::write(&path, avatar).is_ok() {
                photos.insert(t.thread_id.clone(), path);
            }
        }
        if !app_icons.contains_key(&t.app)
            && let Some(icon) = t.app_icon.as_ref().filter(|b| !b.is_empty())
        {
            let path = dir.join(format!(
                "chat-app-{:016x}.png",
                crate::photos::fingerprint(&format!("{device} {}", t.app))
                    ^ crate::photos::fingerprint_bytes(icon)
            ));
            let already_valid =
                path.is_file() && std::fs::metadata(&path).is_ok_and(|m| m.len() == icon.len() as u64);
            if already_valid || std::fs::write(&path, icon).is_ok() {
                app_icons.insert(t.app.clone(), path);
            }
        }
    }
    (photos, app_icons)
}
