// SPDX-License-Identifier: GPL-3.0-or-later
//! The phones' notifications: live, answered, cleared here and gone, with their apps'
//! rules and pictures.

use std::{path::PathBuf, time::SystemTime};

use g7link_core::{DeviceId, NodeEvent, Notification};

use super::{
    AppRule, AppState, Changes, HISTORY_MS, HistoryEntry, MAX_HISTORY, MAX_NOTIFICATIONS, NotificationView,
    SentReply, unix_ms,
};

impl AppState {
    /// Records a reply on its way to the phone.
    pub fn reply_sending(&mut self, device: DeviceId, key: &str, text: &str) -> Changes {
        let reply = SentReply { text: text.to_owned(), pending: true };
        self.replies.entry((device, key.to_owned())).or_default().push(reply);
        Changes::NOTIFICATIONS
    }

    /// The phone took the reply (`delivered`), or it failed and is dropped.
    pub fn reply_done(&mut self, device: DeviceId, key: &str, text: &str, delivered: bool) -> Changes {
        let id = (device, key.to_owned());
        let Some(replies) = self.replies.get_mut(&id) else { return Changes::NONE };
        let Some(at) = replies.iter().position(|r| r.pending && r.text == text) else { return Changes::NONE };
        if delivered {
            replies[at].pending = false;
        } else {
            replies.remove(at);
        }
        Changes::NOTIFICATIONS
    }

    /// Forgets replies to notifications that are gone.
    pub(super) fn prune_replies(&mut self) {
        let notifications = &self.notifications;
        self.replies.retain(|(device, key), _| {
            notifications.iter().any(|n| n.device == *device && n.notification.key == *key)
        });
    }

    /// Updates an existing live notification in place (so `ListView.add` animations
    /// don't re-run on progress updates) or inserts at its sorted position.
    pub(super) fn upsert_notification(
        &mut self,
        device: DeviceId,
        mut notification: Notification,
    ) -> Changes {
        notification.icon = None;
        notification.image = None;
        let mut changes = Changes::NONE;
        if self.app_names.get(&notification.app) != Some(&notification.app_name) {
            self.app_names.insert(notification.app.clone(), notification.app_name.clone());
            changes |= Changes::APPS;
        }
        if notification.live.is_some()
            && let Some(existing) = self.notifications.iter_mut().find(|n| {
                n.device == device && n.notification.key == notification.key && n.notification.live.is_some()
            })
        {
            existing.notification = notification;
            return changes;
        }
        self.notifications.retain(|n| !(n.device == device && n.notification.key == notification.key));
        changes | self.insert_notification(device, notification)
    }

    /// Adds a notification (live items first, then newest first), without its icon.
    pub(super) fn insert_notification(
        &mut self,
        device: DeviceId,
        mut notification: Notification,
    ) -> Changes {
        // Icons and pictures live on disk (see crate::notifications).
        notification.icon = None;
        notification.image = None;
        let mut changes = Changes::NONE;
        if self.app_names.get(&notification.app) != Some(&notification.app_name) {
            self.app_names.insert(notification.app.clone(), notification.app_name.clone());
            changes |= Changes::APPS;
        }
        let is_live = notification.live.is_some();
        let at = self.notifications.partition_point(|n| {
            let existing_live = n.notification.live.is_some();
            match (existing_live, is_live) {
                (true, false) => true,
                (false, true) => false,
                _ => n.notification.when >= notification.when,
            }
        });
        self.notifications.insert(at, NotificationView { device, notification });
        self.notifications.truncate(MAX_NOTIFICATIONS);
        changes
    }

    /// The rule for an app's notifications.
    pub fn app_rule(&self, app: &str) -> AppRule {
        self.app_rules.get(app).copied().unwrap_or_default()
    }

    pub fn set_app_rule(&mut self, app: &str, rule: AppRule) -> Changes {
        let changed = match rule {
            AppRule::Show => self.app_rules.remove(app).is_some(),
            rule => self.app_rules.insert(app.to_owned(), rule) != Some(rule),
        };
        if changed { Changes::APPS | Changes::NOTIFICATIONS | Changes::HISTORY } else { Changes::NONE }
    }

    /// Whether an app's notification group is expanded in the PC feed.
    pub fn is_app_expanded(&self, app: &str) -> bool {
        self.expanded_apps.contains(app)
    }

    pub fn set_app_expanded(&mut self, app: &str, expanded: bool) -> Changes {
        let changed =
            if expanded { self.expanded_apps.insert(app.to_owned()) } else { self.expanded_apps.remove(app) };
        if changed { Changes::APPS | Changes::NOTIFICATIONS } else { Changes::NONE }
    }

    pub fn toggle_app_expanded(&mut self, app: &str) -> Changes {
        let next = !self.is_app_expanded(app);
        self.set_app_expanded(app, next)
    }

    /// Records a user-initiated dismissal so the feed can offer Undo.
    /// Whether `n` is a post the user cleared here.
    pub fn is_cleared(&self, device: DeviceId, n: &Notification) -> bool {
        self.cleared.get(&(device, n.key.clone())).is_some_and(|&when| when == n.when)
    }

    /// Remembers that the user cleared a notification here (before it's removed).
    pub fn mark_cleared(&mut self, device: DeviceId, key: &str) {
        if let Some(n) = self.notifications.iter().find(|n| n.device == device && n.notification.key == key) {
            self.cleared.insert((device, key.to_owned()), n.notification.when);
        }
    }

    pub fn record_dismissed(&mut self, views: Vec<NotificationView>, label: String) -> Changes {
        if views.is_empty() {
            return Changes::NONE;
        }
        self.last_dismissed = views;
        self.last_dismissed_label = label;
        Changes::NOTIFICATIONS
    }

    /// Restores the most recently dismissed notification(s) to the PC feed.
    pub fn undo_dismiss(&mut self) -> Changes {
        let views = std::mem::take(&mut self.last_dismissed);
        self.last_dismissed_label.clear();
        if views.is_empty() {
            return Changes::NONE;
        }
        let mut changes = Changes::NOTIFICATIONS;
        for view in views {
            let before = self.history.len();
            self.history
                .retain(|h| !(h.device == view.device && h.notification.key == view.notification.key));
            if self.history.len() != before {
                changes |= Changes::HISTORY;
            }
            self.notifications
                .retain(|n| !(n.device == view.device && n.notification.key == view.notification.key));
            self.cleared.remove(&(view.device, view.notification.key.clone()));
            changes |= self.insert_notification(view.device, view.notification);
        }
        changes
    }

    pub fn clear_undo(&mut self) -> Changes {
        if self.last_dismissed.is_empty() && self.last_dismissed_label.is_empty() {
            return Changes::NONE;
        }
        self.last_dismissed.clear();
        self.last_dismissed_label.clear();
        Changes::NOTIFICATIONS
    }

    /// Keeps notifications that went away, while history is on.
    pub(super) fn remember(&mut self, gone: Vec<NotificationView>) -> Changes {
        if !self.history_enabled || gone.is_empty() {
            return Changes::NONE;
        }
        let now = unix_ms(SystemTime::now());
        for view in gone {
            self.history
                .retain(|h| !(h.device == view.device && h.notification.key == view.notification.key));
            self.history.insert(
                0,
                HistoryEntry { device: view.device, notification: view.notification, removed_at: now },
            );
        }
        self.prune_history(now);
        Changes::HISTORY
    }

    /// Drops history older than a day, and beyond the most kept, and the
    /// pictures of notifications neither showing, in history, nor waiting
    /// for an undo.
    pub fn prune_history(&mut self, now: i64) -> Changes {
        let before = self.history.len();
        self.history.retain(|h| now - h.removed_at < HISTORY_MS);
        self.history.truncate(MAX_HISTORY);
        let (notifications, history, undo) = (&self.notifications, &self.history, &self.last_dismissed);
        self.notification_images.retain(|(device, key), _| {
            let is_it = |n: &NotificationView| n.device == *device && n.notification.key == *key;
            notifications.iter().any(is_it)
                || undo.iter().any(is_it)
                || history.iter().any(|h| h.device == *device && h.notification.key == *key)
        });
        if self.history.len() == before { Changes::NONE } else { Changes::HISTORY }
    }

    pub fn set_history_enabled(&mut self, on: bool) -> Changes {
        if self.history_enabled == on {
            return Changes::NONE;
        }
        self.history_enabled = on;
        if !on {
            self.history.clear();
            self.notification_images.clear();
            // Notifications still showing lose their pictures too.
            return Changes::HISTORY | Changes::NOTIFICATIONS;
        }
        Changes::HISTORY
    }

    pub fn clear_history(&mut self) -> Changes {
        if self.history.is_empty() && self.notification_images.is_empty() {
            return Changes::NONE;
        }
        self.history.clear();
        self.notification_images.clear();
        // Notifications still showing lose their pictures too.
        Changes::HISTORY | Changes::NOTIFICATIONS
    }

    pub fn clear_notification_history(&mut self) -> Changes {
        self.clear_history()
    }

    /// Records where a notification's picture is stored.
    pub fn set_notification_image(&mut self, key: (DeviceId, String), path: PathBuf) -> Changes {
        if self.notification_images.get(&key) == Some(&path) {
            return Changes::NONE;
        }
        self.notification_images.insert(key, path);
        Changes::NOTIFICATIONS
    }

    /// Applies a notification event along with where its pictures were saved
    /// (`None`: the notification came without one).
    pub fn apply_with_images(
        &mut self,
        event: &NodeEvent,
        images: Vec<((DeviceId, String), Option<PathBuf>)>,
    ) -> Changes {
        // A snapshot leaves pictures out when it runs short of room, so there a
        // missing picture only means "none" for a notification this PC hasn't
        // seen yet (a new post under a reused key). Single posts always carry theirs.
        let unchanged: Vec<(DeviceId, String)> = match event {
            NodeEvent::NotificationsReset { device, items } => items
                .iter()
                .filter(|n| {
                    n.image.is_none()
                        && self.notifications.iter().any(|v| {
                            v.device == *device
                                && v.notification.key == n.key
                                && v.notification.when == n.when
                                && v.notification.title == n.title
                                && v.notification.text == n.text
                        })
                })
                .map(|n| (*device, n.key.clone()))
                .collect(),
            _ => Vec::new(),
        };
        let mut changes = self.apply(event);
        for (key, path) in images {
            changes |= match path {
                Some(path) => self.set_notification_image(key, path),
                None if unchanged.contains(&key) => Changes::NONE,
                None => self.clear_notification_image(&key),
            };
        }
        changes
    }

    /// Forgets a notification's picture. Apps reuse a key for new posts (X
    /// does), and one without a picture must not show the previous one's.
    pub fn clear_notification_image(&mut self, key: &(DeviceId, String)) -> Changes {
        if self.notification_images.remove(key).is_some() { Changes::NOTIFICATIONS } else { Changes::NONE }
    }

    /// Records where an app's icon is stored.
    pub fn set_app_icon(&mut self, app: &str, path: PathBuf) -> Changes {
        if self.app_icons.get(app) == Some(&path) {
            return Changes::NONE;
        }
        self.app_icons.insert(app.to_owned(), path);
        Changes::NOTIFICATIONS
    }
}
