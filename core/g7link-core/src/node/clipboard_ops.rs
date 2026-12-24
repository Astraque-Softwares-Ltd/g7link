// SPDX-License-Identifier: MPL-2.0
//! `Node`: clipboard and actions.

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{ClipSet, types},
};

use super::Node;
use crate::{Error, Result, events::NodeEvent, transfer};

impl Node {
    // ---- Clipboard (docs/protocol/clipboard.md) ----

    /// Puts text on a paired device's clipboard. Fails with
    /// [`Error::Denied`] when the user turned the clipboard off for that
    /// device (here or there), and [`Error::TooLarge`] beyond
    /// [`crate::CLIP_MAX_BYTES`].
    pub async fn send_clipboard(&self, peer: DeviceId, text: String) -> Result<()> {
        self.send_clipboard_rich(peer, text, None, None).await
    }

    /// Puts text (and optional HTML and RTF rich text) on a paired device's
    /// clipboard. Rich-text fields that would push the payload beyond
    /// [`crate::CLIP_MAX_BYTES`] are dropped so the plain text still arrives.
    pub async fn send_clipboard_rich(
        &self,
        peer: DeviceId,
        text: String,
        html: Option<String>,
        rtf: Option<String>,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let max = g7link_protocol::messages::CLIP_MAX_BYTES;
        if text.len() > max {
            return Err(Error::TooLarge);
        }
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if !self.shared.toggle_on(&peer, crate::clipboard::TOGGLE) {
            return Err(Error::Denied);
        }
        let mut used = text.len();
        let html = html.filter(|s| !s.trim().is_empty()).and_then(|s| {
            if used.saturating_add(s.len()) <= max {
                used += s.len();
                Some(s)
            } else {
                None
            }
        });
        let rtf = rtf.filter(|s| !s.trim().is_empty()).filter(|s| used.saturating_add(s.len()) <= max);
        let has_queue = self.shared.store.has_active_queue_for_peer(&peer).unwrap_or(false);
        if !has_queue && self.shared.session(&peer).is_some() {
            let env = Envelope::new(
                types::CLIP_SET,
                &ClipSet { text: text.clone(), html: html.clone(), rtf: rtf.clone(), sensitive: false },
            )?;
            match self.request(peer, env).await.and_then(|r| r.expect(types::OK).map_err(Into::into)) {
                Ok(()) => {
                    let peer_name = self.shared.peer_name(&peer);
                    if let Some((clip_id, evicted)) =
                        self.shared.clipboard_history.record_text_with_id(&text, &peer_name, false)
                    {
                        self.shared.record_timeline_clip(peer, &peer_name, false, "text", clip_id, evicted);
                        self.shared.emit(NodeEvent::ClipboardHistoryChanged);
                    }
                    return Ok(());
                }
                Err(e) if !crate::actions::is_transient_send_error(&e) => return Err(e),
                Err(_) => {}
            }
        }
        // It didn't go over the network, but a Bluetooth link is up: short
        // plain text goes over that.
        if !has_queue && text.len() <= crate::ble_link::MAX_CLIP_TEXT && self.shared.ble_link(&peer).is_some()
        {
            let env = Envelope::new(
                types::CLIP_SET,
                &ClipSet { text: text.clone(), html: None, rtf: None, sensitive: false },
            )?;
            let sent = self.shared.ble_request(peer, env, crate::ble_link::REQUEST_TIMEOUT).await;
            if sent.and_then(|r| r.expect(types::OK).map_err(Into::into)).is_ok() {
                let peer_name = self.shared.peer_name(&peer);
                if let Some((clip_id, evicted)) =
                    self.shared.clipboard_history.record_text_with_id(&text, &peer_name, false)
                {
                    self.shared.record_timeline_clip(peer, &peer_name, false, "text", clip_id, evicted);
                    self.shared.emit(NodeEvent::ClipboardHistoryChanged);
                }
                return Ok(());
            }
        }
        let id = transfer::new_id();
        let payload = crate::QueuePayload::Clipboard { text, html, rtf };
        self.shared.store.enqueue_send_item(&id, &peer, &payload, None, crate::now_unix_ms())?;
        self.shared.emit(NodeEvent::QueueChanged);
        self.shared.queue_notify.notify_waiters();
        Ok(())
    }

    /// Tells a connected phone that this PC's clipboard got something new
    /// (`clip.changed`), so it can offer to paste it. Nothing is sent when the
    /// clipboard is off for the phone; `preview` goes only with text.
    pub async fn announce_clip(
        &self,
        peer: DeviceId,
        kind: crate::PcClipKind,
        preview: Option<String>,
    ) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::clipboard::announce(&self.shared, &session, kind, preview).await
    }

    /// Puts a password or the like on a connected device's clipboard, as the user
    /// chose to allow. Never recorded on either side and never queued:
    /// [`Error::Offline`] when the device isn't connected.
    pub async fn send_clipboard_private(&self, peer: DeviceId, text: String) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        if text.len() > g7link_protocol::messages::CLIP_MAX_BYTES {
            return Err(Error::TooLarge);
        }
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if !self.shared.toggle_on(&peer, crate::clipboard::TOGGLE) {
            return Err(Error::Denied);
        }
        let short = text.len() <= crate::ble_link::MAX_CLIP_TEXT;
        let env = Envelope::new(types::CLIP_SET, &ClipSet { text, html: None, rtf: None, sensitive: true })?;
        if self.shared.session(&peer).is_none() && short && self.shared.ble_link(&peer).is_some() {
            self.shared.ble_request(peer, env, crate::ble_link::REQUEST_TIMEOUT).await?.expect(types::OK)?;
            return Ok(());
        }
        self.connected(&peer)?;
        self.request(peer, env).await?.expect(types::OK)?;
        Ok(())
    }

    /// Puts an image on a paired device's clipboard (`image/png` or
    /// `image/jpeg`), when the user copied one. [`Error::Unsupported`] when
    /// the device's app can't take images, [`Error::Denied`] when the user
    /// turned the clipboard off for it, and [`Error::TooLarge`] beyond
    /// [`crate::CLIP_MAX_IMAGE_BYTES`].
    pub async fn send_clipboard_image(&self, peer: DeviceId, mime: String, bytes: Vec<u8>) -> Result<()> {
        let Some(peer_rec) = self.shared.store.get_peer(&peer)? else {
            return Err(Error::NotPaired);
        };
        let image = g7link_protocol::messages::ClipImage { mime: mime.clone(), size: bytes.len() as u64 };
        if image.size > g7link_protocol::messages::clip::MAX_IMAGE_BYTES {
            return Err(Error::TooLarge);
        }
        if !image.is_valid() {
            return Err(Error::Internal("not a PNG or JPEG image".into()));
        }
        if !self.shared.toggle_on(&peer, crate::clipboard::TOGGLE) {
            return Err(Error::Denied);
        }
        if !peer_rec.caps.is_empty() && !peer_rec.caps.iter().any(|c| c == "clip.image") {
            return Err(Error::Unsupported);
        }
        let has_queue = self.shared.store.has_active_queue_for_peer(&peer).unwrap_or(false);
        if !has_queue && let Some(session) = self.shared.session(&peer) {
            match crate::clipboard::send_image(&self.shared, &session, mime.clone(), bytes.clone()).await {
                Ok(()) => return Ok(()),
                Err(e) if !crate::actions::is_transient_send_error(&e) => return Err(e),
                Err(_) => {}
            }
        }
        let id = transfer::new_id();
        let payload = crate::QueuePayload::ClipboardImage { mime, width: 0, height: 0 };
        self.shared.store.enqueue_send_item(&id, &peer, &payload, Some(&bytes), crate::now_unix_ms())?;
        self.shared.emit(NodeEvent::QueueChanged);
        self.shared.queue_notify.notify_waiters();
        Ok(())
    }

    /// Puts an image on a connected PC's clipboard now, to paste it where
    /// that PC is typing: never queued for later, and an error when the PC's
    /// clipboard didn't take it.
    pub async fn paste_image(&self, peer: DeviceId, mime: String, bytes: Vec<u8>) -> Result<()> {
        let image = g7link_protocol::messages::ClipImage { mime: mime.clone(), size: bytes.len() as u64 };
        if image.size > g7link_protocol::messages::clip::MAX_IMAGE_BYTES {
            return Err(Error::TooLarge);
        }
        if !image.is_valid() {
            return Err(Error::Internal("not a PNG or JPEG image".into()));
        }
        if !self.shared.toggle_on(&peer, crate::clipboard::TOGGLE) {
            return Err(Error::Denied);
        }
        let peer_rec = self.shared.store.get_peer(&peer)?.ok_or(Error::NotPaired)?;
        if !peer_rec.caps.is_empty() && !peer_rec.caps.iter().any(|c| c == "clip.image") {
            return Err(Error::Unsupported);
        }
        let session = self.connected(&peer)?;
        crate::clipboard::send_image(&self.shared, &session, mime, bytes).await
    }

    /// Whether the local clipboard history is enabled.
    pub fn clipboard_history_enabled(&self) -> bool {
        self.shared.clipboard_history.enabled()
    }

    /// Turns the local clipboard history on or off.
    pub fn set_clipboard_history_enabled(&self, enabled: bool) -> Result<()> {
        self.shared.clipboard_history.set_enabled(enabled)
    }

    /// Lists the local clipboard history (pinned first, then newest first),
    /// optionally filtered by `query`.
    pub fn clipboard_history(&self, query: Option<&str>) -> Vec<crate::ClipboardHistoryEntry> {
        self.shared.clipboard_history.list(query)
    }

    /// Decrypts and returns `(mime, bytes)` for an image entry in the
    /// clipboard history.
    pub fn clipboard_history_image(&self, id: &str) -> Option<(String, Vec<u8>)> {
        self.shared.clipboard_history.image_bytes(id)
    }

    /// Pins or unpins an entry in the clipboard history.
    pub fn pin_clipboard_history(&self, id: &str, pinned: bool) -> bool {
        let changed = self.shared.clipboard_history.set_pinned(id, pinned);
        if changed {
            self.shared.emit(NodeEvent::ClipboardHistoryChanged);
        }
        changed
    }

    /// Deletes one entry from the clipboard history.
    pub fn delete_clipboard_history(&self, id: &str) -> bool {
        let deleted = self.shared.clipboard_history.delete(id);
        let removed_tl = self.shared.store.delete_timeline_by_ref(id).unwrap_or(false);
        if deleted {
            self.shared.emit(NodeEvent::ClipboardHistoryChanged);
        }
        if removed_tl {
            self.shared.emit(NodeEvent::TimelineChanged);
        }
        deleted
    }

    /// Clears the entire clipboard history and deletes its encrypted files from disk.
    pub fn clear_clipboard_history(&self) -> Result<()> {
        self.shared.clipboard_history.clear()?;
        let _ = self.shared.store.delete_timeline_clips();
        // Clips still waiting to send are clipboard history too.
        let _ = self
            .shared
            .store
            .remove_queue_items_of_kinds(&[crate::QueueKind::Clipboard, crate::QueueKind::ClipboardImage]);
        self.shared.emit(NodeEvent::QueueChanged);
        self.shared.emit(NodeEvent::ClipboardHistoryChanged);
        self.shared.emit(NodeEvent::TimelineChanged);
        Ok(())
    }

    /// Copies a clipboard history entry back onto this device's OS clipboard.
    pub fn copy_clipboard_history(&self, id: &str) -> Result<()> {
        let entry = self.shared.clipboard_history.entry(id).ok_or(Error::NotFound)?;
        match entry.kind {
            crate::ClipboardItemKind::Text => {
                self.shared.platform.set_clipboard(&entry.text).map_err(|e| Error::Internal(e.to_string()))
            }
            crate::ClipboardItemKind::Image => {
                let (mime, bytes) = self.shared.clipboard_history.image_bytes(id).ok_or(Error::NotFound)?;
                self.shared
                    .platform
                    .set_clipboard_image(&mime, &bytes)
                    .map_err(|e| Error::Internal(e.to_string()))
            }
        }
    }

    /// Sends a clipboard history entry to `peer` again.
    pub async fn resend_clipboard_history(&self, peer: DeviceId, id: &str) -> Result<()> {
        let entry = self.shared.clipboard_history.entry(id).ok_or(Error::NotFound)?;
        match entry.kind {
            crate::ClipboardItemKind::Text => self.send_clipboard(peer, entry.text).await,
            crate::ClipboardItemKind::Image => {
                let (mime, bytes) = self.shared.clipboard_history.image_bytes(id).ok_or(Error::NotFound)?;
                self.send_clipboard_image(peer, mime, bytes).await
            }
        }
    }

    /// Returns the smart suggestion classified for the most recently received
    /// text clip (`None` when the latest clip had no suggestion or was an OTP).
    pub fn last_clip_suggestion(&self) -> Option<(DeviceId, crate::ClipSuggestion)> {
        self.shared.last_clip_suggestion.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    // ---- Actions (docs/protocol/actions.md) ----

    /// Locks or sleeps a paired PC.
    pub async fn pc_power(&self, peer: DeviceId, action: crate::PowerAction) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::actions::pc_power(&self.shared, &session, action).await
    }
}
