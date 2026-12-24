// SPDX-License-Identifier: MPL-2.0
//! `Node`: messages, conversations, calls, contacts, photos and notifications.

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{Notification, NotifyAction, NotifyKey, types},
};

use super::emit::{history_copy, history_order};
use super::{NOTIFICATION_HISTORY_MAX, Node, lock};
use crate::{Error, Result, events::NodeEvent};

impl Node {
    // ---- Messages (docs/protocol/sms.md) ----

    /// This phone's messages changed (in `thread`, or anywhere): connected
    /// PCs that show them catch up.
    pub async fn sms_changed(&self, thread: Option<String>) {
        self.shared.sms_changed(thread).await;
    }

    /// A paired phone's latest conversations, newest first.
    pub async fn sms_threads(&self, peer: DeviceId, limit: u32) -> Result<Vec<crate::SmsThread>> {
        self.sms_threads_and_app(peer, limit).await.map(|(threads, _)| threads)
    }

    /// [`Node::sms_threads`], and the phone's default SMS app (a package
    /// name) when it says which.
    pub async fn sms_threads_and_app(
        &self,
        peer: DeviceId,
        limit: u32,
    ) -> Result<(Vec<crate::SmsThread>, Option<String>)> {
        let session = self.connected(&peer)?;
        crate::sms::threads(&self.shared, &session, limit).await
    }

    /// A conversation's messages before `before` (Unix ms; the latest when
    /// `None`), newest first.
    pub async fn sms_messages(
        &self,
        peer: DeviceId,
        thread: String,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<crate::SmsMessage>> {
        let session = self.connected(&peer)?;
        crate::sms::messages(&self.shared, &session, thread, before, limit).await
    }

    /// Sends a text through a paired phone.
    pub async fn sms_send(&self, peer: DeviceId, to: Vec<String>, body: String) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::sms::send(&self.shared, &session, to, body, Vec::new()).await
    }

    /// Sends a text (no attachments) through a paired phone.
    pub async fn send_sms(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        to: Vec<String>,
        body: String,
    ) -> Result<()> {
        let session = self.connected(peer.borrow())?;
        crate::sms::send(&self.shared, &session, to, body, Vec::new()).await
    }

    /// Sends a text or MMS with optional image attachments through a paired phone.
    pub async fn send_sms_with_attachments(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        to: Vec<String>,
        body: String,
        attachments: Vec<crate::SmsAttachment>,
    ) -> Result<()> {
        let session = self.connected(peer.borrow())?;
        crate::sms::send(&self.shared, &session, to, body, attachments).await
    }

    /// Alias for [`Node::send_sms_with_attachments`].
    pub async fn sms_send_with_attachments(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        to: Vec<String>,
        body: String,
        attachments: Vec<crate::SmsAttachment>,
    ) -> Result<()> {
        self.send_sms_with_attachments(peer, to, body, attachments).await
    }

    /// A picture in a message: its type and bytes.
    pub async fn sms_part(&self, peer: DeviceId, id: String) -> Result<(String, Vec<u8>)> {
        let session = self.connected(&peer)?;
        crate::sms::part(&self.shared, &session, id).await
    }

    // ---- Unified Conversations (MessagingStyle notification threads) ----

    /// The chat threads the Messages list shows for a paired phone, newest
    /// first: live ones (`active`: the notification is on the phone now) and
    /// kept ones whose notification left.
    pub fn chat_threads(&self, peer: impl std::borrow::Borrow<DeviceId>) -> Vec<crate::ChatThreadRecord> {
        self.shared.store.chat_threads(peer.borrow()).unwrap_or_default()
    }

    /// Looks up a stored chat thread by ID (`chat:<app>:i:<conversation ID>`
    /// or `chat:<app>:t:<title>`), listed or not.
    pub fn chat_thread(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        thread_id: &str,
    ) -> Option<crate::ChatThreadRecord> {
        self.shared.store.chat_thread(peer.borrow(), thread_id).ok().flatten()
    }

    /// Lists up to `limit` messages in a locally stored `MessagingStyle` chat
    /// thread, newest first.
    pub fn chat_messages(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        thread_id: &str,
        limit: u32,
    ) -> Vec<crate::ChatMessageRecord> {
        self.shared.store.chat_messages(peer.borrow(), thread_id, limit as usize).unwrap_or_default()
    }

    /// Marks a locally stored `MessagingStyle` chat thread as read (`unread = 0`).
    pub fn mark_chat_thread_read(&self, peer: impl std::borrow::Borrow<DeviceId>, thread_id: &str) -> bool {
        self.shared.store.mark_chat_thread_read(peer.borrow(), thread_id).unwrap_or(false)
    }

    /// Deletes a single `MessagingStyle` chat thread and its messages.
    pub fn delete_chat_thread(&self, peer: impl std::borrow::Borrow<DeviceId>, thread_id: &str) -> bool {
        self.shared.store.delete_chat_thread(peer.borrow(), thread_id).unwrap_or(false)
    }

    /// Pins a chat thread on this PC (`kept`), or unpins it. True when it
    /// changed; then emits [`NodeEvent::SmsChanged`].
    pub fn set_chat_kept(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        thread_id: &str,
        kept: bool,
    ) -> bool {
        let peer = *peer.borrow();
        let changed = self.shared.store.set_chat_kept(&peer, thread_id, kept).unwrap_or(false);
        if changed {
            self.shared.emit(NodeEvent::SmsChanged { device: peer, thread: Some(thread_id.to_owned()) });
        }
        changed
    }

    /// "Remove conversation": deletes a chat thread and its messages here
    /// (stored before anything is sent), then, when its notification is on
    /// the phone, dismisses it there, so the chat doesn't come back with the
    /// next snapshot. An error is the dismiss's; the thread stays deleted. A
    /// thread that's already gone is `Ok`.
    pub async fn remove_chat_thread(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        thread_id: &str,
    ) -> Result<()> {
        let peer = *peer.borrow();
        let id = thread_id.to_owned();
        let removed = crate::session::store_blocking(&self.shared, move |shared| {
            shared.store.take_chat_thread(&peer, &id)
        })
        .await?;
        let Some(thread) = removed else { return Ok(()) };
        self.shared.emit(NodeEvent::SmsChanged { device: peer, thread: Some(thread_id.to_owned()) });
        if thread.active && !thread.notification_key.is_empty() {
            self.dismiss_notification(peer, thread.notification_key).await?;
        }
        Ok(())
    }

    /// Clears all locally stored `MessagingStyle` chat threads.
    pub fn clear_chat_threads(&self) -> usize {
        self.shared.store.clear_chat_threads().unwrap_or(0)
    }

    /// Upserts a `MessagingStyle` conversation notification into the local chat thread store.
    pub fn upsert_chat_notification(
        &self,
        peer: DeviceId,
        notification: &Notification,
        is_snapshot: bool,
    ) -> Result<Option<String>> {
        self.shared.store.upsert_chat_notification(
            &peer,
            notification,
            notification.icon.as_deref(),
            is_snapshot,
        )
    }

    /// Sends an inline reply to a `MessagingStyle` chat thread using its
    /// latest active notification key and reply action ID, and appends the
    /// outgoing message to the local thread history, which keeps the chat.
    pub async fn reply_chat_thread(
        &self,
        peer: impl std::borrow::Borrow<DeviceId>,
        thread_id: &str,
        text: String,
    ) -> Result<()> {
        let peer = *peer.borrow();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(Error::Protocol("empty reply".into()));
        }
        let thread = self.shared.store.chat_thread(&peer, thread_id)?.ok_or(Error::NotFound)?;
        if !thread.active || thread.notification_key.is_empty() {
            return Err(Error::NotFound);
        }
        let Some(action) = thread.reply_action_id else {
            return Err(Error::NotFound);
        };
        let key = thread.notification_key;
        let env =
            Envelope::new(types::NOTIFY_ACTION, &NotifyAction { key, action, reply: Some(trimmed.into()) })?;
        self.request(peer, env).await?.expect(types::OK)?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let _ = self.shared.store.append_chat_reply(&peer, thread_id, trimmed, now_ms);
        self.shared.emit(NodeEvent::SmsChanged { device: peer, thread: Some(thread_id.to_owned()) });
        Ok(())
    }

    // ---- Calls (docs/protocol/calls.md) ----

    /// A call on this phone rang, was answered or ended; sent to every
    /// connected PC the user allows (and to PCs that connect during it).
    pub async fn call_changed(&self, call: crate::CallState) -> Result<()> {
        self.shared.call_changed(call).await
    }

    /// Answers, declines or silences a call on a paired phone.
    pub async fn call_command(&self, peer: DeviceId, id: String, command: crate::CallCommand) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::calls::command(&self.shared, &session, id, command).await
    }

    /// This phone's call history changed: connected PCs that show it catch up.
    pub async fn call_log_changed(&self) {
        self.shared.call_log_changed().await;
    }

    /// A paired phone's recent calls before `before` (Unix ms; the latest
    /// when `None`), newest first.
    pub async fn call_log(
        &self,
        peer: DeviceId,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<crate::CallLogEntry>> {
        let session = self.connected(&peer)?;
        crate::calls::log(&self.shared, &session, before, limit).await
    }

    /// Asks a paired phone to place a call to `number` (or open the dialer
    /// with it filled in), on the SIM `sim` (an id from [`call_sims`](Self::call_sims))
    /// when given.
    pub async fn call_dial(&self, peer: DeviceId, number: String, sim: Option<String>) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::calls::dial(&self.shared, &session, number, sim).await
    }

    /// A paired phone's SIMs, to choose which one [`call_dial`](Self::call_dial)
    /// uses; empty for a phone that doesn't list them.
    pub async fn call_sims(&self, peer: DeviceId) -> Result<crate::CallSims> {
        let session = self.connected(&peer)?;
        crate::calls::sims(&self.shared, &session).await
    }

    // ---- Contacts (docs/protocol/contacts.md) ----

    /// This phone's contacts changed: connected PCs that show them catch up.
    pub async fn contacts_changed(&self) {
        self.shared.contacts_changed().await;
    }

    /// Lists or searches a paired phone's contacts (favorites first, then
    /// alphabetical), skipping `offset`.
    pub async fn contacts(
        &self,
        peer: DeviceId,
        query: Option<String>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<crate::Contact>> {
        let session = self.connected(&peer)?;
        crate::contacts::list(&self.shared, &session, query, offset, limit).await
    }

    // ---- Photos (docs/protocol/photos.md) ----

    /// A photo or screenshot just appeared on this phone; announced to every
    /// connected PC the user allows. PCs then ask for it through
    /// [`Platform::open_photo`](crate::Platform::open_photo).
    pub async fn photo_taken(&self, photo: crate::Photo) -> Result<()> {
        self.shared.photo_taken(photo).await
    }

    /// This phone's photo or video library changed: connected PCs that show
    /// photos catch up.
    pub async fn photos_changed(&self) {
        self.shared.photos_changed().await;
    }

    /// Lists a paired phone's photo and video albums.
    pub async fn photo_albums(&self, peer: DeviceId) -> Result<Vec<crate::PhotoAlbum>> {
        let session = self.connected(&peer)?;
        crate::photos::albums(&self.shared, &session).await
    }

    /// Lists a paired phone's photos and videos (in `album`, or all when
    /// `None`), newest first: from the latest, or after `before`, the
    /// previous page's last item (its date and ID).
    pub async fn photo_list(
        &self,
        peer: DeviceId,
        album: Option<String>,
        before: Option<(i64, String)>,
        limit: u32,
    ) -> Result<Vec<crate::PhotoItem>> {
        let session = self.connected(&peer)?;
        crate::photos::list(&self.shared, &session, album, before, limit).await
    }

    /// Fetches small JPEG thumbnails for a batch of item IDs on a paired phone.
    pub async fn photo_thumbs(&self, peer: DeviceId, ids: Vec<String>) -> Result<Vec<crate::PhotoThumb>> {
        let session = self.connected(&peer)?;
        crate::photos::thumbs(&self.shared, &session, ids).await
    }

    /// Moves photos and videos to a phone's trash; returns how many went.
    pub async fn photos_delete(&self, peer: DeviceId, ids: Vec<String>) -> Result<u32> {
        let session = self.connected(&peer)?;
        crate::photos::delete(&self.shared, &session, ids).await
    }

    /// Asks a phone for a photo or video; returns the ID of the transfer
    /// that brings it (reported like any other).
    pub async fn fetch_photo(&self, peer: DeviceId, id: String) -> Result<String> {
        let session = self.connected(&peer)?;
        crate::photos::fetch(&self.shared, &session, id).await
    }

    /// Asks a phone for one or more photos or videos in a single transfer;
    /// returns the transfer ID.
    pub async fn fetch_photos(&self, peer: DeviceId, ids: Vec<String>) -> Result<String> {
        let session = self.connected(&peer)?;
        crate::photos::fetch_many(&self.shared, &session, ids).await
    }

    /// Like [`fetch_photos`](Self::fetch_photos), for a backup: the files are
    /// saved as usual, but the transfer leaves nothing in the Timeline.
    pub async fn fetch_photos_quietly(&self, peer: DeviceId, ids: Vec<String>) -> Result<String> {
        let session = self.connected(&peer)?;
        crate::photos::fetch_quietly(&self.shared, &session, ids).await
    }

    /// Keeps a transfer started by [`fetch_photos_quietly`](Self::fetch_photos_quietly)
    /// quiet after a restart, when it resumes.
    pub fn keep_transfer_quiet(&self, transfer_id: &str) {
        crate::transfer::mark_quiet_transfer(&self.shared, transfer_id);
    }

    // ---- Notifications (docs/protocol/notifications.md) ----

    /// A notification appeared or changed on this phone; sent to every
    /// connected PC the user allows. Include the app icon (PNG) each time:
    /// the core sends it once per PC and session.
    /// On a PC: phones send no notifications at all while `held`, and catch it
    /// up with what they show when it ends.
    pub async fn hold_notifications(&self, held: bool) {
        self.shared.hold_notifications(held).await;
    }

    pub async fn notification_posted(&self, notification: Notification) {
        if let Some(clean) = history_copy(&notification).sanitized() {
            let mut hist = lock(&self.shared.notification_history);
            hist.retain(|n| n.key != clean.key);
            let at = hist.partition_point(|n| history_order(n, &clean).is_lt());
            hist.insert(at, clean);
            // Kept in memory: drop the oldest past the cap.
            hist.truncate(NOTIFICATION_HISTORY_MAX);
        }
        self.shared.notification_posted(notification).await;
    }

    /// A notification went away on this phone.
    pub async fn notification_removed(&self, key: String) {
        self.shared.notification_removed(key).await;
    }

    /// Everything this phone shows now (when the notification listener
    /// connects, or an empty list when access was revoked).
    pub async fn notifications_reset(&self, items: Vec<Notification>) {
        self.record_notification_history(&items);
        self.shared.notifications_reset(items).await;
    }

    /// Records a batch of notifications in the local notification history for
    /// listing and substring search.
    pub fn record_notification_history(&self, items: &[Notification]) {
        let mut clean: Vec<Notification> = items.iter().filter_map(|n| history_copy(n).sanitized()).collect();
        clean.sort_by(history_order);
        *lock(&self.shared.notification_history) = clean;
    }

    /// Lists notifications in the local history (newest first), optionally
    /// filtered by a case-insensitive substring `query` matching title, text,
    /// subtext, app display name, or package name.
    pub fn notification_history(&self, query: Option<&str>, limit: usize) -> Vec<Notification> {
        let q = query.map(str::trim).filter(|s| !s.is_empty()).map(str::to_ascii_lowercase);
        let hist = lock(&self.shared.notification_history);
        let cap = limit.max(1);
        hist.iter()
            .filter(|n| match q.as_deref() {
                None => true,
                Some(needle) => {
                    n.app.to_ascii_lowercase().contains(needle)
                        || n.app_name.to_ascii_lowercase().contains(needle)
                        || n.title.as_deref().is_some_and(|s| s.to_ascii_lowercase().contains(needle))
                        || n.text.as_deref().is_some_and(|s| s.to_ascii_lowercase().contains(needle))
                        || n.sub.as_deref().is_some_and(|s| s.to_ascii_lowercase().contains(needle))
                }
            })
            .take(cap)
            .cloned()
            .collect()
    }

    /// Dismisses a phone's notification there.
    pub async fn dismiss_notification(&self, peer: DeviceId, key: String) -> Result<()> {
        let env = Envelope::new(types::NOTIFY_DISMISS, &NotifyKey { key })?;
        self.request(peer, env).await?.expect(types::OK)?;
        Ok(())
    }

    /// Runs an action of a phone's notification; `reply` is the text for a
    /// reply action.
    pub async fn run_notification_action(
        &self,
        peer: DeviceId,
        key: String,
        action: String,
        reply: Option<String>,
    ) -> Result<()> {
        let env = Envelope::new(
            types::NOTIFY_ACTION,
            &NotifyAction { key: key.clone(), action, reply: reply.clone() },
        )?;
        self.request(peer, env).await?.expect(types::OK)?;
        if let Some(text) = reply.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            if let Ok(Some(thread_id)) = self.shared.store.append_chat_reply_by_key(&peer, &key, text, now_ms)
            {
                self.shared.emit(NodeEvent::SmsChanged { device: peer, thread: Some(thread_id) });
            }
        }
        Ok(())
    }
}
