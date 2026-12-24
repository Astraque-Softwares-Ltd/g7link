// SPDX-License-Identifier: GPL-3.0-or-later
//! Text and chat messages on the PC (docs/protocol/sms.md,
//! docs/protocol/notifications.md §2.3): a phone's SMS conversations and
//! mirrored MessagingStyle chat conversations, read on demand and unified in
//! one inbox. Texts, MMS image attachments, and inline chat replies sent from
//! here go out through the phone.

use std::{collections::HashMap, path::PathBuf, sync::Mutex};

use g7link_core::{
    ChatMessageRecord, ChatThreadRecord, DeviceId, Error, LinkState, NodeEvent, SmsMessage, SmsThread,
};

use crate::{core_host, state::Changes};

mod attachments;
mod files;
mod loading;
mod opening;
mod page;
mod sending;
#[cfg(test)]
mod tests;

use attachments::StagedAttachment;
pub use attachments::{attach_file, clear_attachment, paste_clipboard_image};
pub use files::{cache_stats, clear_cache};
pub use loading::load_older;
use loading::{load_chat_threads, load_messages, load_threads};
use opening::close;
pub(crate) use opening::digits;
pub use opening::{
    close_thread, open_device, open_thread, open_thread_from_palette, palette_recipients, reload, start_chat,
};
pub use page::{View, title_of, view};
use page::{now_ms, one_time_code};
pub use sending::{send, send_to};

/// Conversations listed, and messages read at a time.
const THREADS: u32 = 60;

/// What the Messages page can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    /// No phone chosen yet.
    #[default]
    Idle,
    Loading,
    Ready,
    /// The phone isn't connected.
    Offline,
    /// Messages are off for this phone (here or there).
    Off,
    /// The phone doesn't share messages (no permission, or an old app).
    Unsupported,
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Loading => "loading",
            Status::Ready => "ready",
            Status::Offline => "offline",
            Status::Off => "off",
            Status::Unsupported => "unsupported",
            Status::Failed => "failed",
        }
    }

    pub(crate) fn of(error: &Error) -> Status {
        match error {
            Error::Denied => Status::Off,
            Error::Unsupported => Status::Unsupported,
            Error::Offline | Error::NotPaired | Error::Timeout => Status::Offline,
            _ => Status::Failed,
        }
    }
}

#[derive(Debug, Default)]
struct State {
    device: Option<DeviceId>,
    status: Status,
    threads: Vec<SmsThread>,
    chat_threads: Vec<ChatThreadRecord>,
    /// The open conversation (`chat:...` for MessagingStyle chats, or SMS thread ID).
    thread: Option<String>,
    /// Its SMS messages, newest first.
    messages: Vec<SmsMessage>,
    /// Its MessagingStyle chat messages, when `thread` starts with `"chat:"`.
    chat_messages: Vec<ChatMessageRecord>,
    /// Older messages may exist (SMS threads only).
    more: bool,
    loading_older: bool,
    sending: bool,
    /// Pictures fetched, by part ID.
    pictures: HashMap<String, PathBuf>,
    /// Contact/conversation photos saved, by thread ID.
    photos: HashMap<String, PathBuf>,
    /// App icons saved, by Android package name.
    app_icons: HashMap<String, PathBuf>,
    /// The phone's default SMS app (package name), and its icon when this PC
    /// has it (saved with that app's notifications).
    sms_app: Option<String>,
    sms_app_icon: Option<PathBuf>,
    /// A number pre-filled in the new-message box (from Calls / Contacts).
    compose_to: Option<String>,
    compose_name: Option<String>,
    /// Active app filter (`""` = All, `"sms"` = SMS only, or package name).
    app_filter: String,
    /// Staged MMS image attachment for the current SMS composer.
    staged_attachment: Option<StagedAttachment>,
    /// Conversations read lately, so opening one again is instant while the
    /// phone is asked for what's new. The most recent is last.
    recent: Vec<(String, Vec<SmsMessage>)>,
    /// When each conversation was last read here, by thread ID. Android lets only
    /// the default SMS app mark texts read, so the phone keeps counting them.
    seen: HashMap<String, i64>,
    /// The open chat as the store last had it. It stays shown after the list
    /// drops it (cleared on the phone and not kept) until it's closed.
    open_chat: Option<ChatThreadRecord>,
    /// The store still has [`State::open_chat`], so it can still be kept.
    open_chat_stored: bool,
    /// How many of the open chat's messages were new when it was opened.
    open_chat_new: u32,
    /// The phone is connected: live chats take replies, and removing one
    /// can clear its notification there.
    online: bool,
    /// Bumped when the phone changes, so late answers are dropped.
    generation: u64,
}

/// How many conversations [`State::recent`] keeps.
const RECENT_CONVERSATIONS: usize = 16;

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

fn changed() {
    core_host::host().hub.changed(Changes::MESSAGES);
}

/// Drops in-memory SMS threads and messages while the window is closed to the
/// tray; reopening the Messages page reloads them.
pub fn release_idle_resources() {
    let mut released = false;
    state(|s| {
        if !s.sending
            && (s.device.is_some()
                || !s.threads.is_empty()
                || !s.chat_threads.is_empty()
                || !s.messages.is_empty()
                || !s.chat_messages.is_empty())
        {
            let generation = s.generation.wrapping_add(1);
            *s = State { generation, ..State::default() };
            released = true;
        }
    });
    if released {
        changed();
    }
}

/// Puts `messages`, the conversation being left, among the recent ones.
fn remember_recent(s: &mut State, thread: String, messages: Vec<SmsMessage>) {
    s.recent.retain(|(t, _)| *t != thread);
    if !messages.is_empty() {
        s.recent.push((thread, messages));
    }
    if s.recent.len() > RECENT_CONVERSATIONS {
        s.recent.remove(0);
    }
}

// ---- What the page asks ----

/// The default SMS app (package name) of the phone Messages shows, when it said.
pub fn sms_app() -> Option<String> {
    state(|s| s.sms_app.clone())
}

/// Sets the active app filter (`""` for all, `"sms"` for SMS only, or package name).
pub fn set_app_filter(app: String) {
    let app = app.trim().to_owned();
    let updated = state(|s| {
        if s.app_filter == app {
            false
        } else {
            s.app_filter = app;
            true
        }
    });
    if updated {
        changed();
    }
}

/// "Remove conversation": deletes a chat from this PC at once and, while its
/// notification is on the phone, clears it there too. A live chat waits for
/// the phone: removed here alone, the phone's next list would bring it back.
pub fn delete_chat_thread(thread_id: String) {
    let Some(node) = core_host::node() else { return };
    let Some(device) = state(|s| {
        let chat = s.open_chat.iter().chain(&s.chat_threads).find(|c| c.thread_id == thread_id);
        if chat.is_some_and(|c| c.active) && !s.online {
            return None;
        }
        s.chat_threads.retain(|t| t.thread_id != thread_id);
        if s.thread.as_deref() == Some(&thread_id) {
            close(s);
        }
        s.device
    }) else {
        return;
    };
    changed();
    core_host::spawn(async move {
        if let Err(e) = node.remove_chat_thread(device, &thread_id).await {
            crate::notifications::report(&e);
        }
    });
}

/// Keeps a chat on this PC after its notification leaves the phone (the
/// pin), or stops keeping it.
pub fn set_chat_kept(thread_id: String, kept: bool) {
    let Some(device) = state(|s| s.device) else { return };
    let Some(node) = core_host::node() else { return };
    if node.set_chat_kept(device, &thread_id, kept) {
        load_chat_threads();
    }
}

/// Whether `device` is connected now.
fn phone_online(device: DeviceId) -> bool {
    core_host::host()
        .hub
        .read(|s| s.device(&device).is_some_and(|d| matches!(d.link, LinkState::Online { .. })))
}

pub fn on_event(event: &NodeEvent) {
    let device = state(|s| s.device);
    match event {
        NodeEvent::SmsChanged { device: d, .. } => {
            if Some(*d) == device {
                load_threads();
                if state(|s| s.thread.is_some()) {
                    load_messages(None);
                }
            }
            if crate::notifications::auto_copy_otp_enabled()
                && let Some(node) = core_host::node()
            {
                let dev = *d;
                core_host::spawn(async move {
                    if let Ok(threads) = node.sms_threads(dev, 1).await
                        && let Some(top) = threads.first()
                        && top.unread > 0
                        && now_ms().saturating_sub(top.date) < 60_000
                        && let Some(code) = one_time_code(&top.snippet)
                    {
                        let _ = crate::notifications::maybe_auto_copy_otp(&code);
                    }
                });
            }
        }
        NodeEvent::NotificationPosted { device: d, .. }
        | NodeEvent::NotificationRemoved { device: d, .. }
        | NodeEvent::NotificationsReset { device: d, .. } => {
            if Some(*d) == device {
                load_chat_threads();
            }
        }
        NodeEvent::LinkChanged { device: d, link: LinkState::Online { .. } } if Some(*d) == device => {
            load_threads();
        }
        NodeEvent::DeviceRemoved(d) => {
            // The files don't say which phone they came from, so all of them go
            // and another open phone fetches its own again.
            clear_cache();
            if Some(*d) == device {
                state(|s| *s = State { generation: s.generation.wrapping_add(1), ..State::default() });
                changed();
            } else if device.is_some() {
                load_threads();
                if state(|s| s.thread.is_some()) {
                    load_messages(None);
                }
            }
        }
        NodeEvent::LinkChanged { device: d, link: LinkState::Offline { .. } } if Some(*d) == device => {
            load_chat_threads();
            state(|s| {
                if s.threads.is_empty() && s.chat_threads.is_empty() {
                    s.status = Status::Offline;
                }
            });
            changed();
        }
        _ => {}
    }
}
