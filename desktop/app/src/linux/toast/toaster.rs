// SPDX-License-Identifier: GPL-3.0-or-later
//! The notifications on screen: which ID stands for which phone and key, and what a
//! signal about one of them means.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use super::ToastEvent;
use super::signals::{MonitorSignal, is_activation_token};

#[derive(Clone)]
pub(super) struct ToastSnapshot {
    pub(super) title: String,
    pub(super) body: String,
    pub(super) attribution: String,
    pub(super) icon_path: String,
    pub(super) image_path: Option<String>,
    pub(super) actions: Vec<(String, String)>,
    pub(super) reply: Option<(String, String)>,
    pub(super) silent: bool,
    pub(super) call: bool,
}

impl fmt::Debug for ToastSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToastSnapshot")
            .field("title", &"<redacted>")
            .field("title_len", &self.title.len())
            .field("body", &"<redacted>")
            .field("body_len", &self.body.len())
            .field("attribution", &self.attribution)
            .field("icon_path", &self.icon_path)
            .field("image_path", &self.image_path)
            .field("actions", &self.actions.len())
            .field("reply", &self.reply.is_some())
            .field("silent", &self.silent)
            .field("call", &self.call)
            .finish()
    }
}

pub(super) type EventCallback = Arc<dyn Fn(ToastEvent) + Send + Sync + 'static>;

pub(super) struct Toaster {
    pub(super) icon: PathBuf,
    pub(super) on_event: Option<EventCallback>,
    pub(super) active_ids: HashMap<(String, String), u32>,
    pub(super) id_to_target: HashMap<u32, (String, String)>,
    reply_actions: HashMap<u32, String>,
    pub(super) snapshots: HashMap<(String, String), ToastSnapshot>,
    pub(super) next_fallback_id: u32,
    /// The activation token the desktop gave for a click, and the notification clicked.
    pub(super) activation: Option<(u32, String)>,
    /// The token of a notification that was just opened, for the window that opens.
    pub(super) window_token: Option<String>,
    /// The token of a click that opens no window: the desktop is told the
    /// click is done, or it shows a busy pointer until it gives up.
    pub(super) done_token: Option<String>,
    /// Whether what a click does shows a window of ours, which takes its token.
    opens_window: fn(&ToastEvent) -> bool,
}

impl Toaster {
    pub(super) fn new(icon: PathBuf, on_event: Option<EventCallback>) -> Self {
        Self {
            icon,
            on_event,
            active_ids: HashMap::new(),
            id_to_target: HashMap::new(),
            reply_actions: HashMap::new(),
            snapshots: HashMap::new(),
            next_fallback_id: 100_000,
            activation: None,
            window_token: None,
            done_token: None,
            opens_window: crate::notifications::opens_window,
        }
    }

    pub(super) fn record_shown(&mut self, device: String, key: String, id: u32, snapshot: ToastSnapshot) {
        let target = (device, key);
        if let Some(old_id) = self.active_ids.insert(target.clone(), id)
            && old_id != id
        {
            self.id_to_target.remove(&old_id);
            self.reply_actions.remove(&old_id);
        }
        self.id_to_target.insert(id, target.clone());
        if let Some((reply_action, _)) = &snapshot.reply {
            self.reply_actions.insert(id, reply_action.clone());
        } else {
            self.reply_actions.remove(&id);
        }
        self.snapshots.insert(target, snapshot);
    }

    pub(super) fn take_by_target(&mut self, device: &str, key: &str) -> Option<u32> {
        let target = (device.to_string(), key.to_string());
        self.snapshots.remove(&target);
        if let Some(id) = self.active_ids.remove(&target) {
            self.id_to_target.remove(&id);
            self.reply_actions.remove(&id);
            Some(id)
        } else {
            None
        }
    }

    pub(super) fn take_by_device(&mut self, device: &str) -> Vec<u32> {
        let keys: Vec<(String, String)> =
            self.active_ids.keys().filter(|(d, _)| d == device).cloned().collect();
        let mut ids = Vec::new();
        for target in keys {
            if let Some(id) = self.active_ids.remove(&target) {
                self.id_to_target.remove(&id);
                self.reply_actions.remove(&id);
                ids.push(id);
            }
            self.snapshots.remove(&target);
        }
        ids
    }

    pub(super) fn clear_all(&mut self) -> Vec<u32> {
        let ids: Vec<u32> = self.active_ids.values().copied().collect();
        self.active_ids.clear();
        self.id_to_target.clear();
        self.reply_actions.clear();
        self.snapshots.clear();
        ids
    }

    /// The activation token the desktop gave for a click on notification `id`.
    /// A token is used once.
    fn clicked(&mut self, id: u32) -> Option<String> {
        self.activation.take().filter(|(clicked, _)| *clicked == id).map(|(_, t)| t)
    }

    pub(super) fn handle_signal(&mut self, signal: MonitorSignal) -> Option<ToastEvent> {
        match signal {
            MonitorSignal::ActivationToken { id, token } => {
                self.activation = (self.id_to_target.contains_key(&id) && is_activation_token(&token))
                    .then_some((id, token));
                None
            }
            MonitorSignal::ActionInvoked { id, action_key } => {
                let token = self.clicked(id);
                let event = self.id_to_target.get(&id).cloned().map(|(device, key)| {
                    if action_key == "default" || action_key.is_empty() {
                        ToastEvent::Opened { device, key }
                    } else {
                        ToastEvent::Action { device, key, action: action_key }
                    }
                });
                // Opening shows a window, which takes the token. A button
                // (Mark as read...) shows none: the desktop hears the click
                // is done instead.
                if event.as_ref().is_some_and(self.opens_window) {
                    self.window_token = token;
                } else {
                    self.done_token = token;
                }
                event
            }
            MonitorSignal::NotificationReplied { id, text } => {
                self.done_token = self.clicked(id);
                let (device, key) = self.id_to_target.get(&id)?.clone();
                let action =
                    self.reply_actions.get(&id).cloned().unwrap_or_else(|| "inline-reply".to_string());
                Some(ToastEvent::Reply { device, key, action, text })
            }
            MonitorSignal::NotificationClosed { id, reason } => {
                let (device, key) = self.id_to_target.remove(&id)?;
                self.active_ids.remove(&(device.clone(), key.clone()));
                self.reply_actions.remove(&id);
                self.snapshots.remove(&(device.clone(), key.clone()));
                // Freedesktop NotificationClosed reasons:
                // 1 = expired, 2 = dismissed by user, 3 = closed by CloseNotification, 4 = undefined
                if reason == 2 { Some(ToastEvent::Dismissed { device, key }) } else { None }
            }
        }
    }
}
