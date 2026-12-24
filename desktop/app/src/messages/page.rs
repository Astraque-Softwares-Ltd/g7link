// SPDX-License-Identifier: GPL-3.0-or-later
//! What the page shows: the conversations under their tabs, and the open one's messages.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use g7link_core::{
    ChatMessageRecord, ChatThreadRecord, DeviceId, SmsMessage, SmsReplyKind, SmsThread, sms_reply_kind,
};
use serde_json::{Value, json};

use super::{State, Status, attachments::format_attachment_size, opening::match_key, state};
use crate::i18n::tr;

// ---- What the page shows ----

/// Everything the page shows, for QML.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub device: Option<DeviceId>,
    pub status: Status,
    /// The list: chats on the phone now (`section` "live"), then texts and
    /// kept chats ("kept"), each newest first.
    pub threads: Value,
    /// Rows in the list's "live" section.
    pub live_count: usize,
    /// Unread messages in the list.
    pub unread_count: u64,
    /// The phone is connected.
    pub online: bool,
    pub thread: Option<String>,
    /// The open conversation's row (`null` for none), also for a chat the
    /// list no longer has: it's `cleared` then.
    pub current: Value,
    pub messages: Value,
    pub more: bool,
    pub loading_older: bool,
    pub sending: bool,
    pub compose_to: Option<String>,
    pub compose_name: Option<String>,
    pub app_filter: String,
    pub available_apps: Value,
    pub has_chat_threads: bool,
    pub current_is_chat: bool,
    pub current_app_name: String,
    pub current_can_reply: bool,
    pub current_is_group: bool,
    pub has_attachment: bool,
    pub attachment_preview: String,
    pub attachment_name: String,
    pub attachment_size: String,
    pub attachment_error: String,
}

pub fn view() -> View {
    state(|s| view_of(s))
}

/// The tab for texts (`State::app_filter`); a chat app's is its package name.
pub(super) const SMS_TAB: &str = "sms";

/// Whether a conversation shows under the `filter` tab: texts (`app` is
/// `None`) under All and SMS, a chat app's under All and its own tab.
fn in_tab(filter: &str, app: Option<&str>) -> bool {
    match app {
        None => filter.is_empty() || filter == SMS_TAB,
        Some(app) => filter.is_empty() || filter == app,
    }
}

/// The conversation list's tabs: All, SMS, then each chat app that has
/// conversations, the most recently active first, with their icons.
fn app_tabs(s: &State) -> Value {
    let icon = |path: Option<&PathBuf>| path.map(|p| crate::icons::file_url(p)).unwrap_or_default();
    let mut tabs = vec![
        json!({ "key": "", "label": tr!("Messages", "All"), "icon": "" }),
        json!({ "key": SMS_TAB, "label": "SMS", "icon": icon(s.sms_app_icon.as_ref()) }),
    ];
    let mut listed = HashSet::new();
    for ct in s.chat_threads.iter().filter(|ct| is_listed(ct)) {
        if !ct.app.is_empty() && listed.insert(ct.app.as_str()) {
            let label = if ct.app_name.trim().is_empty() { ct.app.clone() } else { ct.app_name.clone() };
            tabs.push(json!({ "key": ct.app, "label": label, "icon": icon(s.app_icons.get(&ct.app)) }));
        }
    }
    Value::Array(tabs)
}

/// The list's sections: chats whose notification is on the phone now, then
/// texts and the chats kept on this PC.
const LIVE: &str = "live";
const KEPT: &str = "kept";

/// A mirrored app chat's ID (`chat:<app>:...`), not a text conversation's.
pub(super) fn is_chat(thread: &str) -> bool {
    thread.starts_with("chat:")
}

/// A chat the list shows: on the phone now, or kept on this PC.
pub(super) fn is_listed(chat: &ChatThreadRecord) -> bool {
    chat.active || chat.kept
}

/// The open chat: as last read, or from the list until then.
fn open_chat_record(s: &State) -> Option<&ChatThreadRecord> {
    let id = s.thread.as_deref().filter(|id| is_chat(id))?;
    s.open_chat
        .as_ref()
        .filter(|c| c.thread_id == id)
        .or_else(|| s.chat_threads.iter().find(|c| c.thread_id == id))
}

pub(super) fn view_of(s: &State) -> View {
    // (live, date, ID, row)
    let mut rows: Vec<(bool, i64, &str, Value)> = Vec::new();
    if in_tab(&s.app_filter, None) {
        for t in &s.threads {
            rows.push((false, t.date, &t.id, sms_row(s, t)));
        }
    }
    for ct in s.chat_threads.iter().filter(|ct| is_listed(ct)) {
        if in_tab(&s.app_filter, Some(ct.app.as_str())) {
            rows.push((ct.active, ct.updated_ms, &ct.thread_id, chat_row(s, ct)));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(b.2)));
    let live_count = rows.iter().filter(|r| r.0).count();
    let unread_count = rows.iter().filter_map(|r| r.3["unread"].as_u64()).sum();
    let threads = Value::Array(rows.into_iter().map(|(_, _, _, v)| v).collect());
    let available_apps = app_tabs(s);

    let open_id = s.thread.as_deref();
    let current_is_chat = open_id.is_some_and(is_chat);
    let (current_app_name, current_can_reply, current_is_group) = if current_is_chat {
        let ct = open_chat_record(s);
        (
            ct.map(|c| if c.app_name.trim().is_empty() { "Chat".into() } else { c.app_name.clone() })
                .unwrap_or_else(|| "Chat".into()),
            ct.is_some_and(|c| takes_chat_replies(c, s.online)),
            ct.is_some_and(|c| c.is_group),
        )
    } else {
        let sms_thread = open_id.and_then(|id| s.threads.iter().find(|t| t.id == id));
        (
            "SMS".into(),
            sms_thread.is_none_or(|t| takes_replies(&t.addresses)),
            sms_thread.is_some_and(|t| t.addresses.len() > 1),
        )
    };

    let messages = if current_is_chat {
        let mut ordered = s.chat_messages.clone();
        ordered.sort_by(|a, b| a.time_ms.cmp(&b.time_ms).then_with(|| a.id.cmp(&b.id)));
        Value::Array(ordered.iter().map(chat_message_json).collect())
    } else {
        // In a group, who sent each message (by contact name when known).
        let thread = s.thread.as_ref().and_then(|id| s.threads.iter().find(|t| &t.id == id));
        let group = thread.filter(|t| t.addresses.len() > 1);
        Value::Array(
            s.messages
                .iter()
                .rev()
                .map(|m| message_json(m, &s.pictures, group.map(|t| sender_of(t, &m.address))))
                .collect(),
        )
    };

    let (has_attachment, attachment_preview, attachment_name, attachment_size, attachment_error) =
        match &s.staged_attachment {
            Some(att) => {
                (true, att.preview_url.clone(), att.name.clone(), att.size_text.clone(), att.error.clone())
            }
            None => (false, String::new(), String::new(), String::new(), String::new()),
        };

    View {
        device: s.device,
        status: s.status,
        threads,
        live_count,
        unread_count,
        online: s.online,
        thread: s.thread.clone(),
        current: current_of(s),
        messages,
        more: if current_is_chat { false } else { s.more },
        loading_older: if current_is_chat { false } else { s.loading_older },
        sending: s.sending,
        compose_to: s.compose_to.clone(),
        compose_name: s.compose_name.clone(),
        app_filter: s.app_filter.clone(),
        available_apps,
        has_chat_threads: !s.chat_threads.is_empty(),
        current_is_chat,
        current_app_name,
        current_can_reply,
        current_is_group,
        has_attachment,
        attachment_preview,
        attachment_name,
        attachment_size,
        attachment_error,
    }
}

/// Who a conversation is with: contact names, or numbers.
pub fn title_of(thread: &SmsThread) -> String {
    thread
        .addresses
        .iter()
        .enumerate()
        .map(|(i, address)| thread.names.get(i).filter(|n| !n.trim().is_empty()).unwrap_or(address).clone())
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn thread_json(t: &SmsThread, photo: Option<&PathBuf>) -> Value {
    json!({
        "id": t.id,
        "title": title_of(t),
        "addresses": t.addresses.join(", "),
        "snippet": t.snippet,
        "date": t.date,
        "unread": t.unread,
        "group": t.addresses.len() > 1,
        "photo": photo.map(|p| crate::icons::file_url(p)).unwrap_or_default(),
        "isChat": false,
        "app": "",
        "appName": "SMS",
        "appIcon": "",
        "canReply": takes_replies(&t.addresses),
        "shortCode": t.addresses.iter().any(|a| sms_reply_kind(a) == SmsReplyKind::ShortCode),
        "lastSender": "",
        "active": true,
        "section": KEPT,
        "live": false,
        "kept": false,
        "line": t.snippet,
    })
}

/// A text conversation's row: with the phone's SMS app, and read when it was
/// read here.
fn sms_row(s: &State, t: &SmsThread) -> Value {
    let mut json = thread_json(t, s.photos.get(&t.id));
    json["app"] = json!(s.sms_app.clone().unwrap_or_default());
    json["appIcon"] = json!(s.sms_app_icon.as_ref().map(|p| crate::icons::file_url(p)).unwrap_or_default());
    if s.seen.get(&t.id).is_some_and(|seen| *seen >= t.date) {
        json["unread"] = json!(0);
    }
    json
}

fn chat_row(s: &State, t: &ChatThreadRecord) -> Value {
    chat_thread_json(t, s.photos.get(&t.thread_id), s.app_icons.get(&t.app), s.online)
}

/// Whether a reply typed here can go: through the notification on a
/// connected phone.
fn takes_chat_replies(t: &ChatThreadRecord, online: bool) -> bool {
    t.active && t.reply_action_id.is_some() && online
}

/// A chat's second line in the list: the latest message, by whom in a group,
/// and for a kept chat whose notification is gone, that it is.
fn chat_line(t: &ChatThreadRecord) -> String {
    let sender = t.last_sender.as_deref().unwrap_or_default();
    let line = if t.is_group && !sender.is_empty() && !t.snippet.starts_with(&format!("{sender}:")) {
        format!("{sender}: {}", t.snippet)
    } else {
        t.snippet.clone()
    };
    if t.active { line } else { tr!("Messages", "%1 · Not on the phone now", line) }
}

/// The open conversation as the page shows it (`null` for none). A chat
/// carries where it stands: `cleared` when its notification left the phone
/// and it isn't kept, so it goes when closed, unless it's kept (`canKeep`
/// while the store still has it).
fn current_of(s: &State) -> Value {
    let Some(id) = s.thread.as_deref() else { return Value::Null };
    if !is_chat(id) {
        return s.threads.iter().find(|t| t.id == id).map_or(Value::Null, |t| sms_row(s, t));
    }
    let Some(chat) = open_chat_record(s) else { return Value::Null };
    let cleared = !is_listed(chat);
    let mut json = chat_row(s, chat);
    json["cleared"] = json!(cleared);
    json["canKeep"] = json!(cleared && s.open_chat_stored);
    json["retiredMs"] = json!(chat.retired_ms.unwrap_or_default());
    json["newCount"] = json!(s.open_chat_new);
    // Removing a live chat clears it on the phone too; done here alone, the
    // phone's next list would bring it back.
    json["canRemove"] = json!(!chat.active || s.online);
    json
}

/// Whether a text can reach everyone in a conversation: not a sender name like "M-PESA".
pub(crate) fn takes_replies(addresses: &[String]) -> bool {
    addresses.iter().all(|a| sms_reply_kind(a) != SmsReplyKind::NoReply)
}

fn chat_thread_json(
    t: &ChatThreadRecord,
    photo: Option<&PathBuf>,
    app_icon: Option<&PathBuf>,
    online: bool,
) -> Value {
    json!({
        "id": t.thread_id,
        "title": t.title,
        "addresses": "",
        "snippet": t.snippet,
        "date": t.updated_ms,
        "unread": t.unread,
        "group": t.is_group,
        "photo": photo.map(|p| crate::icons::file_url(p)).unwrap_or_default(),
        "isChat": true,
        "app": t.app,
        "appName": if t.app_name.trim().is_empty() { &t.app } else { &t.app_name },
        "appIcon": app_icon.map(|p| crate::icons::file_url(p)).unwrap_or_default(),
        "canReply": takes_chat_replies(t, online),
        "lastSender": t.last_sender.clone().unwrap_or_default(),
        "active": t.active,
        "section": if t.active { LIVE } else { KEPT },
        "live": t.active,
        "kept": t.kept,
        "line": chat_line(t),
    })
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// A group member's name, or their number.
fn sender_of(thread: &SmsThread, address: &str) -> String {
    let wanted = match_key(address);
    thread
        .addresses
        .iter()
        .position(|a| match_key(a) == wanted)
        .and_then(|i| thread.names.get(i))
        .filter(|n| !n.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| address.to_owned())
}

/// A one-time code in a text ("243928 is your OTP"): 4 to 8 digits (or
/// common alphanumeric formats like "G-123456") near an OTP keyword.
pub fn one_time_code(body: &str) -> Option<String> {
    g7link_core::otp::one_time_code(body)
}

fn message_json(m: &SmsMessage, pictures: &HashMap<String, PathBuf>, sender: Option<String>) -> Value {
    let images: Vec<Value> = m
        .parts
        .iter()
        .filter(|p| p.mime.starts_with("image/"))
        .map(|p| json!(pictures.get(&p.id).map(|f| crate::icons::file_url(f)).unwrap_or_default()))
        .collect();
    let audios: Vec<Value> = m
        .parts
        .iter()
        .filter(|p| p.mime.starts_with("audio/"))
        .map(|p| {
            json!({
                "url": pictures.get(&p.id).map(|f| crate::icons::file_url(f)).unwrap_or_default(),
                "mime": p.mime,
                "size": format_attachment_size(p.size as usize),
            })
        })
        .collect();
    let others =
        m.parts.iter().filter(|p| !p.mime.starts_with("image/") && !p.mime.starts_with("audio/")).count();
    json!({
        "id": m.id,
        "body": m.body,
        "date": m.date,
        "outgoing": m.outgoing,
        "status": m.status.clone().unwrap_or_default(),
        "images": images,
        "audios": audios,
        "attachments": others,
        "sender": if m.outgoing { None } else { sender },
        "code": if m.outgoing { None } else { one_time_code(&m.body) },
    })
}

fn chat_message_json(m: &ChatMessageRecord) -> Value {
    let sender = if m.self_sent {
        None
    } else {
        m.sender.as_ref().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    };
    json!({
        "id": m.id.to_string(),
        "body": m.text,
        "date": m.time_ms,
        "outgoing": m.self_sent,
        "status": if m.id < 0 { "pending" } else { "" },
        "images": [],
        "audios": [],
        "attachments": 0,
        "sender": sender,
        "code": if m.self_sent { None } else { one_time_code(&m.text) },
    })
}
