// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: media and notifications.

use crate::media_records::{MediaAction, MediaPlayer};
use crate::notification_records::Notification;
use crate::{G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- Media ----

    /// This phone's media players changed (most relevant first).
    pub async fn media_changed(&self, players: Vec<MediaPlayer>) {
        let node = self.node.clone();
        self.run(async move { node.media_changed(players.into_iter().map(Into::into).collect()).await })
            .await;
    }

    /// Runs a command on a paired device's media player; `position`
    /// (milliseconds) for seeking.
    pub async fn media_command(
        &self,
        id: String,
        player: String,
        action: MediaAction,
        position: Option<u64>,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.media_command(id, player, action.into(), position).await?) }).await
    }

    /// Runs a command that takes a value on a paired device's media player:
    /// `Shuffle` with `on` or `off`, `Repeat` with `none`, `track` or
    /// `playlist`. Any other pair is `Internal` (a bad message).
    pub async fn media_command_value(
        &self,
        id: String,
        player: String,
        action: MediaAction,
        value: String,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.media_command_value(id, player, action.into(), value).await?) }).await
    }

    /// The large picture a PC's player names as `art_full`: JPEG or PNG (tell
    /// by the bytes), at most 2 MiB. Keep it in memory by key.
    pub async fn media_art(&self, id: String, key: String) -> Result<Vec<u8>> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.media_art(id, key).await?.0) }).await
    }

    /// The app icon a PC's player names as `icon`: PNG, at most 16 KiB.
    pub async fn media_icon(&self, id: String, key: String) -> Result<Vec<u8>> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.media_icon(id, key).await?) }).await
    }

    // ---- Notifications ----

    /// A notification appeared or changed on this phone.
    pub async fn notification_posted(&self, notification: Notification) {
        let node = self.node.clone();
        self.run(async move { node.notification_posted(notification.into()).await }).await;
    }

    pub async fn notification_removed(&self, key: String) {
        let node = self.node.clone();
        self.run(async move { node.notification_removed(key).await }).await;
    }

    /// Everything this phone shows now (listener connected), or nothing
    /// (access revoked).
    pub async fn notifications_reset(&self, items: Vec<Notification>) {
        let node = self.node.clone();
        self.run(async move { node.notifications_reset(items.into_iter().map(Into::into).collect()).await })
            .await;
    }
}
