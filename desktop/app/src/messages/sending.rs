// SPDX-License-Identifier: GPL-3.0-or-later
//! Sending a text, or a reply in a chat, and why one didn't go.

use g7link_core::{ChatMessageRecord, Error, SmsAttachment, SmsMessage, SmsPart};

use super::{
    changed,
    loading::{PAGE, load_messages, load_threads},
    opening::{PENDING_OPEN, match_key},
    page::{now_ms, takes_replies},
    state,
};
use crate::{core_host, i18n::tr};

/// Why a text to `to` wasn't sent, for the page.
pub fn send_problem(error: &Error, to: &[String]) -> String {
    match error {
        // Busy: the phone's limit on texts a minute, which always read as off.
        Error::Denied | Error::Busy => "Messages are turned off for this phone.".into(),
        Error::Unsupported => {
            "The phone doesn't send texts for this PC. Allow it in the G7 Link app on the phone.".into()
        }
        Error::Offline | Error::NotPaired | Error::Timeout => "The phone isn't connected.".into(),
        Error::TooLarge => "That attachment or message is too large (MMS supports up to 900 KB).".into(),
        Error::Protocol(_) if !takes_replies(to) => tr!("Messages", "This sender doesn't accept replies."),
        _ => "The phone couldn't send it.".into(),
    }
}

fn chat_reply_problem(error: &Error) -> &'static str {
    match error {
        Error::Denied => "Notifications are turned off for this phone.",
        Error::Offline | Error::NotPaired | Error::Timeout => "The phone isn't connected.",
        _ => "Couldn't send that reply. The notification may have been dismissed on your phone.",
    }
}

/// Sends a text or inline chat reply in the open conversation.
pub fn send(body: String) {
    let open = state(|s| s.thread.clone());
    if let Some(thread) = open.as_deref()
        && thread.starts_with("chat:")
    {
        send_chat_reply(thread.to_owned(), body);
        return;
    }
    let to = state(|s| {
        let thread = s.thread.as_ref()?;
        s.threads.iter().find(|t| &t.id == thread).map(|t| t.addresses.clone())
    });
    match to {
        Some(to) if to.len() == 1 => send_to(to, body),
        Some(_) => {
            crate::bridge::app::show_message(tr!("Messages", "Group texts can't be sent from the PC yet."))
        }
        // The box is already cleared: say so rather than lose it quietly.
        None => crate::bridge::app::show_message(tr!(
            "Messages",
            "The text wasn't sent: this conversation isn't loaded yet. Try again in a moment."
        )),
    }
}

fn send_chat_reply(thread_id: String, body: String) {
    let text = body.trim().to_owned();
    if text.is_empty() {
        return;
    }
    let now = now_ms();
    let local_id = -now.max(1);
    let Some(device) = state(|s| {
        s.sending = true;
        s.chat_messages.push(ChatMessageRecord {
            id: local_id,
            peer: s.device?,
            thread_id: thread_id.clone(),
            sender: None,
            text: text.clone(),
            time_ms: now,
            self_sent: true,
            avatar: None,
        });
        s.device
    }) else {
        return;
    };
    changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let result = node.reply_chat_thread(device, &thread_id, text).await;
        let refreshed_threads = node.chat_threads(device);
        let refreshed_messages = node.chat_messages(device, &thread_id, PAGE);
        // A reply keeps the chat: its pin shows it.
        let refreshed_chat = node.chat_thread(device, &thread_id);
        state(|s| {
            s.sending = false;
            // Only for the phone still shown; and a reply that failed stays,
            // with the message saying so, rather than vanish.
            if s.device == Some(device) {
                s.chat_threads = refreshed_threads;
                if result.is_ok() && s.thread.as_deref() == Some(&thread_id) {
                    s.chat_messages = refreshed_messages;
                    if let Some(chat) = refreshed_chat {
                        s.open_chat = Some(chat);
                        s.open_chat_stored = true;
                    }
                }
            }
        });
        changed();
        if let Err(e) = result {
            crate::bridge::app::show_message(chat_reply_problem(&e));
        }
    });
}

/// Sends a text (and optional staged MMS image attachment) to a number, then opens it.
pub fn send_to(to: Vec<String>, body: String) {
    static NEXT_LOCAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let now = now_ms();
    let seq = NEXT_LOCAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let local_id = format!("local:{now}:{seq}");
    let Some((device, attachments)) = state(|s| {
        let valid_att =
            s.staged_attachment.as_ref().filter(|a| a.error.is_empty() && !a.data.is_empty()).cloned();
        if body.trim().is_empty() && valid_att.is_none() {
            return None;
        }
        s.staged_attachment = None;
        s.sending = true;
        s.compose_to = None;
        s.compose_name = None;
        let mut parts = Vec::new();
        let mut attachments = Vec::new();
        if let Some(att) = valid_att {
            let part_id = format!("local-part:{now}:{seq}");
            if let Some(path) = att.preview_path {
                s.pictures.insert(part_id.clone(), path);
            }
            parts.push(SmsPart { id: part_id, mime: att.mime.clone(), size: att.data.len() as u64 });
            attachments.push(SmsAttachment { mime: att.mime, data: att.data });
        }
        // Shown at once as "Sending…"; the phone's copy replaces it.
        if let Some(thread) = s.thread.clone() {
            s.messages.insert(
                0,
                SmsMessage {
                    id: local_id.clone(),
                    thread,
                    address: to.join(", "),
                    body: body.clone(),
                    date: now,
                    outgoing: true,
                    status: Some("pending".into()),
                    parts,
                },
            );
        }
        Some((s.device?, attachments))
    }) else {
        return;
    };
    changed();
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        let result = if attachments.is_empty() {
            node.sms_send(device, to.clone(), body).await
        } else {
            node.send_sms_with_attachments(device, to.clone(), body, attachments).await
        };
        state(|s| {
            s.sending = false;
            if result.is_err() {
                // Not sent: say so on it.
                if let Some(m) = s.messages.iter_mut().find(|m| m.id == local_id) {
                    m.status = Some("failed".into());
                }
            }
        });
        changed();
        match result {
            Ok(()) => {
                // The phone also says so when it has stored it; this is sooner.
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                reload_after_send(&to);
            }
            Err(e) => crate::bridge::app::show_message(send_problem(&e, &to)),
        }
    });
}

fn reload_after_send(to: &[String]) {
    let open = state(|s| s.thread.clone());
    if open.is_none() {
        // A new conversation: open it once the phone lists it.
        let wanted: Vec<String> = to.iter().map(|a| match_key(a)).collect();
        PENDING_OPEN.lock().unwrap_or_else(|e| e.into_inner()).replace(wanted);
    }
    load_threads();
    if open.is_some() {
        load_messages(None);
    }
}
