// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening and closing a conversation: from the list, the command palette, or a number.

use std::sync::Mutex;

use g7link_core::DeviceId;

use super::{
    State, Status, changed,
    files::{load_seen, note_seen, save_seen},
    loading::{forget_open_chat, load_chat_threads, load_messages, load_threads},
    page::{is_chat, title_of},
    phone_online, remember_recent, state,
};
use crate::core_host;

/// Shows `device`'s messages (again: reloads).
pub fn open_device(device: DeviceId) {
    let online = phone_online(device);
    let same = state(|s| {
        let same = s.device == Some(device);
        if !same {
            *s = State {
                device: Some(device),
                generation: s.generation + 1,
                seen: load_seen(device),
                ..State::default()
            };
        }
        s.online = online;
        same
    });
    if !same {
        changed();
    }
    load_threads();
}

/// Makes `thread` the open conversation, the one left going among the recent
/// ones (a chat the list no longer has goes for good). False when it
/// already was open.
pub(super) fn switch_to(s: &mut State, thread: &str) -> bool {
    if s.thread.as_deref() == Some(thread) {
        return false;
    }
    let left = s.thread.replace(thread.to_owned());
    let messages = std::mem::take(&mut s.messages);
    if let Some(left) = left.filter(|t| !is_chat(t)) {
        remember_recent(s, left, messages);
    }
    if let Some(at) = s.recent.iter().position(|(t, _)| t == thread) {
        s.messages = s.recent.remove(at).1;
    }
    s.chat_messages.clear();
    forget_open_chat(s);
    s.more = false;
    s.staged_attachment = None;
    true
}

/// Opens a conversation: its latest messages.
pub fn open_thread(thread: String) {
    let (device, switched, seen) = state(|s| {
        s.compose_to = None;
        s.compose_name = None;
        let switched = switch_to(s, &thread);
        let date = s.threads.iter().find(|t| t.id == thread).map(|t| t.date);
        (s.device, switched, date.and_then(|date| note_seen(s, &thread, date)))
    });
    if let Some((device, seen)) = seen {
        std::thread::spawn(move || save_seen(device, &seen));
    }
    if is_chat(&thread) {
        // What was new when it was opened, for its header.
        if switched && let (Some(device), Some(node)) = (device, core_host::node()) {
            let new = node.chat_thread(device, &thread).map_or(0, |c| c.unread);
            state(|s| {
                if s.thread.as_deref() == Some(&thread) {
                    s.open_chat_new = new;
                }
            });
        }
        load_chat_threads();
        changed();
    } else {
        changed();
        load_messages(None);
    }
}

/// Opens an existing 1-on-1 conversation with `number` on `device`, or starts
/// a new one with `number` pre-filled.
pub fn start_chat(device: DeviceId, number: String, name: String) {
    let number = number.trim().to_owned();
    if number.is_empty() {
        return;
    }
    let name = name.trim().to_owned();
    let wanted = match_key(&number);
    let existing = state(|s| {
        if s.device != Some(device) {
            *s = State { device: Some(device), generation: s.generation + 1, ..State::default() };
        }
        let found = (!wanted.is_empty()).then(|| {
            s.threads
                .iter()
                .find(|t| t.addresses.len() == 1 && match_key(&t.addresses[0]) == wanted)
                .map(|t| t.id.clone())
        })?;
        if found.is_none() {
            s.thread = None;
            s.messages.clear();
            s.chat_messages.clear();
            forget_open_chat(s);
            s.more = false;
            s.compose_to = Some(number.clone());
            s.compose_name = (!name.is_empty() && name != number).then_some(name);
        } else {
            s.compose_to = None;
            s.compose_name = None;
        }
        found
    });
    if let Some(thread) = existing {
        PENDING_OPEN.lock().unwrap_or_else(|e| e.into_inner()).take();
        open_thread(thread);
        load_threads();
    } else {
        if !wanted.is_empty() {
            PENDING_OPEN.lock().unwrap_or_else(|e| e.into_inner()).replace(vec![wanted]);
        }
        changed();
        load_threads();
    }
}

/// Returns cached `(display_name, address_or_app, thread_id)` triples for
/// `device` synchronously (0 ms) for the Command Palette, and triggers
/// background thread loading if not yet cached.
pub fn palette_recipients(device: DeviceId) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let should_load_sms = state(|s| {
        if s.device == Some(device) {
            for t in &s.threads {
                let title = title_of(t);
                let addr = t.addresses.first().cloned().unwrap_or_default();
                out.push((title, addr, t.id.clone()));
            }
            s.threads.is_empty() && s.status != Status::Loading
        } else if s.device.is_none() {
            *s = State { device: Some(device), generation: s.generation + 1, ..State::default() };
            true
        } else {
            false
        }
    });
    if let Some(node) = core_host::node() {
        for ct in node.chat_threads(device) {
            let app_label = if ct.app_name.trim().is_empty() { ct.app } else { ct.app_name };
            out.push((ct.title, app_label, ct.thread_id));
        }
    }
    if should_load_sms {
        load_threads();
    }
    out
}

/// Opens a specific SMS or chat thread on `device` from the Command Palette.
pub fn open_thread_from_palette(device: DeviceId, thread_id: &str) {
    let thread_id = thread_id.trim();
    if thread_id.is_empty() {
        return;
    }
    open_device(device);
    open_thread(thread_id.to_owned());
}

/// A new conversation to open once it shows up, by its addresses' [`match_key`]s.
pub(super) static PENDING_OPEN: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// The last digits of a number, to match "+1 555-0100" with "5550100".
pub(crate) fn digits(number: &str) -> String {
    let all: String = number.chars().filter(char::is_ascii_digit).collect();
    all[all.len().saturating_sub(9)..].to_owned()
}

/// What finds an address's conversation: a number's last digits, or a
/// sender name ("M-PESA") without its case and punctuation.
pub(super) fn match_key(address: &str) -> String {
    if address.chars().any(char::is_alphabetic) {
        address.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    } else {
        digits(address)
    }
}

/// Reads the conversations and the open one again.
pub fn reload() {
    load_threads();
    if state(|s| s.thread.is_some()) {
        load_messages(None);
    }
}

/// Closes the open conversation (for writing a new one).
pub fn close_thread() {
    PENDING_OPEN.lock().unwrap_or_else(|e| e.into_inner()).take();
    state(close);
    changed();
}

/// Nothing open. A chat the list no longer has goes with it.
pub(super) fn close(s: &mut State) {
    s.thread = None;
    s.compose_to = None;
    s.compose_name = None;
    s.messages.clear();
    s.chat_messages.clear();
    forget_open_chat(s);
    s.more = false;
    s.staged_attachment = None;
}

/// Opens a conversation just started from the PC, once it's listed.
pub(super) fn open_pending() {
    let Some(wanted) = PENDING_OPEN.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let found = state(|s| {
        s.threads
            .iter()
            .find(|t| {
                let have: Vec<String> = t.addresses.iter().map(|a| match_key(a)).collect();
                have == wanted
            })
            .map(|t| t.id.clone())
    });
    if let Some(thread) = found {
        PENDING_OPEN.lock().unwrap_or_else(|e| e.into_inner()).take();
        open_thread(thread);
    }
}
