// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading conversations and messages: texts from the phone, chats from this PC's store.

use std::collections::{HashMap, HashSet};

use g7link_core::{ChatMessageRecord, ChatThreadRecord, DeviceId, Node, SmsMessage};

use super::{
    State, Status, THREADS, changed,
    files::{CHAT_ASSETS, files_dir, prune_chat_assets, save_chat_assets, save_photos, sms_app_icon},
    opening::open_pending,
    page::{SMS_TAB, is_chat, is_listed, now_ms},
    phone_online, state,
};
use crate::core_host;

pub(super) const PAGE: u32 = 100;

/// The open chat from the store, read: its row (`None` once the store has
/// let it go) and its latest messages.
type OpenChatRead = (String, Option<ChatThreadRecord>, Vec<ChatMessageRecord>);

fn read_open_chat(node: &Node, device: DeviceId, thread: String) -> OpenChatRead {
    let _ = node.mark_chat_thread_read(device, &thread);
    let chat = node.chat_thread(device, &thread);
    let messages = if chat.is_some() { node.chat_messages(device, &thread, PAGE) } else { Vec::new() };
    (thread, chat, messages)
}

/// Shows what the store has of the open chat now. One the store no longer
/// has stays as last seen, with its messages, until it's closed.
pub(super) fn apply_open_chat(s: &mut State, (thread, chat, messages): OpenChatRead) {
    if s.thread.as_deref() != Some(&thread) {
        return;
    }
    match chat {
        Some(chat) => {
            s.open_chat = Some(chat);
            s.open_chat_stored = true;
            s.chat_messages = messages;
        }
        None => {
            s.open_chat_stored = false;
            // Deleted while open: it can't be replied to or kept now.
            if let Some(chat) = s.open_chat.as_mut() {
                chat.active = false;
                chat.kept = false;
                chat.unread = 0;
                if chat.retired_ms.is_none() {
                    chat.retired_ms = Some(now_ms());
                }
            }
        }
    }
}

/// The open chat and what's known of it, as for none open.
pub(super) fn forget_open_chat(s: &mut State) {
    s.open_chat = None;
    s.open_chat_stored = false;
    s.open_chat_new = 0;
}

/// Synchronously refreshes persisted `MessagingStyle` chat threads from
/// SQLite, and the open chat, which the list may no longer have.
pub fn load_chat_threads() {
    let Some(device) = state(|s| s.device) else { return };
    let Some(node) = core_host::node() else { return };
    let online = phone_online(device);
    // Read before listing, so the list has no badge for what's on screen.
    let open = state(|s| s.thread.clone().filter(|t| is_chat(t))).map(|t| read_open_chat(&node, device, t));
    let chat_threads = node.chat_threads(device);
    let open_record = open.as_ref().and_then(|(_, chat, _)| chat.as_ref());
    // Saved, shown and pruned in turn, so no file is pruned between being
    // saved and being shown.
    let assets = CHAT_ASSETS.lock().unwrap_or_else(|e| e.into_inner());
    let (photos, app_icons) = save_chat_assets(device, chat_threads.iter().chain(open_record));
    let shown = state(|s| {
        s.online = online;
        s.chat_threads = chat_threads;
        s.photos.extend(photos);
        s.app_icons.extend(app_icons);
        if !s.chat_threads.is_empty() && matches!(s.status, Status::Idle | Status::Loading) {
            s.status = Status::Ready;
        }
        if !s.app_filter.is_empty()
            && s.app_filter != SMS_TAB
            && !s.chat_threads.iter().any(|ct| is_listed(ct) && ct.app == s.app_filter)
        {
            s.app_filter.clear();
        }
        if let Some(open) = open {
            apply_open_chat(s, open);
        }
        s.photos.values().chain(s.app_icons.values()).cloned().collect::<HashSet<_>>()
    });
    prune_chat_assets(&files_dir(), &shown);
    drop(assets);
    changed();
}

pub fn load_threads() {
    load_chat_threads();
    let Some((device, generation)) = state(|s| {
        if s.threads.is_empty() && s.chat_threads.is_empty() {
            s.status = Status::Loading;
        }
        s.device.map(|d| (d, s.generation))
    }) else {
        return;
    };
    changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let result = node.sms_threads_and_app(device, THREADS).await;
        let photos = match &result {
            Ok((threads, _)) => save_photos(device, threads),
            Err(_) => HashMap::new(),
        };
        let sms_app_icon = match &result {
            Ok((_, Some(app))) => sms_app_icon(app),
            _ => None,
        };
        state(|s| {
            if s.generation != generation {
                return;
            }
            match result {
                Ok((threads, app)) => {
                    crate::bridge::app::update_home_sms(device, &threads);
                    s.threads = threads;
                    s.photos.extend(photos);
                    if app.is_some() {
                        s.sms_app = app;
                        s.sms_app_icon = sms_app_icon;
                    }
                    s.status = Status::Ready;
                }
                Err(e) => {
                    tracing::debug!(error = %e, "can't list conversations");
                    if s.chat_threads.is_empty() {
                        s.status = Status::of(&e);
                    } else {
                        s.status = Status::Ready;
                    }
                }
            }
        });
        changed();
        open_pending();
    });
}

/// The open conversation's older messages.
pub fn load_older() {
    let before = state(|s| {
        if s.loading_older || !s.more || s.thread.as_deref().is_some_and(|t| t.starts_with("chat:")) {
            return None;
        }
        s.loading_older = true;
        s.messages.last().map(|m| m.date)
    });
    if before.is_some() {
        changed();
        load_messages(before);
    }
}

pub(super) fn load_messages(before: Option<i64>) {
    let Some((device, thread, generation)) = state(|s| Some((s.device?, s.thread.clone()?, s.generation)))
    else {
        return;
    };
    if thread.starts_with("chat:") {
        load_chat_threads();
        return;
    }
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let result = node.sms_messages(device, thread.clone(), before, PAGE).await;
        let wanted = state(|s| {
            // Only the older page's own load ends it: a refresh can finish first.
            if before.is_some() {
                s.loading_older = false;
            }
            if s.generation != generation || s.thread.as_deref() != Some(&thread) {
                return Vec::new();
            }
            match result {
                Ok(page) => {
                    let full = page.len() as u32 >= PAGE;
                    if before.is_none() {
                        // The latest page replaces what was there, keeping
                        // older pages already read.
                        let oldest = page.last().map(|m| m.date).unwrap_or(i64::MAX);
                        // A text that failed to send is on no phone's list:
                        // it stays, marked, rather than vanish.
                        let failed: Vec<SmsMessage> = s
                            .messages
                            .iter()
                            .filter(|m| m.id.starts_with("local:") && m.status.as_deref() == Some("failed"))
                            .cloned()
                            .collect();
                        let older: Vec<SmsMessage> = s
                            .messages
                            .drain(..)
                            .filter(|m| m.date < oldest && !m.id.starts_with("local:"))
                            .collect();
                        let had_older = !older.is_empty();
                        s.messages = page;
                        s.messages.extend(older);
                        if !failed.is_empty() {
                            s.messages.extend(failed);
                            s.messages.sort_by_key(|m| std::cmp::Reverse(m.date));
                        }
                        s.more = full || had_older && s.more;
                    } else {
                        s.messages.extend(page);
                        s.more = full;
                    }
                    s.messages
                        .iter()
                        .flat_map(|m| m.parts.iter())
                        .filter(|p| {
                            (p.mime.starts_with("image/") || p.mime.starts_with("audio/"))
                                && !s.pictures.contains_key(&p.id)
                        })
                        .map(|p| p.id.clone())
                        .collect()
                }
                Err(e) => {
                    tracing::debug!(error = %e, "can't read a conversation");
                    if s.chat_threads.is_empty() {
                        s.status = Status::of(&e);
                    }
                    Vec::new()
                }
            }
        });
        changed();
        fetch_pictures(device, generation, wanted).await;
    });
}

async fn fetch_pictures(device: DeviceId, generation: u64, parts: Vec<String>) {
    let Some(node) = core_host::node() else { return };
    let dir = files_dir();
    for id in parts {
        let Ok((mime, data)) = node.sms_part(device, id.clone()).await else { continue };
        let ext = if mime.contains("png") {
            "png"
        } else if mime.contains("gif") {
            "gif"
        } else if mime.contains("webp") {
            "webp"
        } else if mime.contains("mp4") || mime.contains("m4a") || mime.contains("aac") {
            "m4a"
        } else if mime.contains("mpeg") || mime.contains("mp3") {
            "mp3"
        } else if mime.contains("ogg") {
            "ogg"
        } else if mime.contains("wav") {
            "wav"
        } else if mime.contains("amr") {
            "amr"
        } else if mime.contains("3gp") {
            "3gp"
        } else {
            "jpg"
        };
        let path = dir
            .join(format!("sms-part-{:016x}.{ext}", crate::photos::fingerprint(&format!("{device} {id}"))));
        if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &data)).is_err() {
            continue;
        }
        let current = state(|s| {
            let current = s.generation == generation;
            if current {
                s.pictures.insert(id, path);
            }
            current
        });
        if !current {
            return;
        }
        changed();
    }
}
