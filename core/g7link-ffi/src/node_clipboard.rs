// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: the clipboard.

use crate::clipboard_records::{ClipSuggestion, ClipboardHistoryEntry};
use crate::{G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- Clipboard ----

    /// Puts text on a paired PC's clipboard.
    pub async fn send_clipboard(&self, id: String, text: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.send_clipboard(id, text).await?) }).await
    }

    /// Puts text (and optional HTML and RTF rich text) on a paired PC's
    /// clipboard.
    pub async fn send_clipboard_rich(
        &self,
        id: String,
        text: String,
        html: Option<String>,
        rtf: Option<String>,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.send_clipboard_rich(id, text, html, rtf).await?) }).await
    }

    /// Puts a password or the like on a connected PC's clipboard: never recorded
    /// or queued.
    pub async fn send_clipboard_private(&self, id: String, text: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.send_clipboard_private(id, text).await?) }).await
    }

    /// Puts an image (`image/png` or `image/jpeg`) on a paired PC's
    /// clipboard.
    /// Puts an image on PC `id`'s clipboard now, to paste where it's typing:
    /// never queued, and an error when its clipboard didn't take it.
    pub async fn paste_image(&self, id: String, mime: String, bytes: Vec<u8>) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.paste_image(id, mime, bytes).await?) }).await
    }

    pub async fn send_clipboard_image(&self, id: String, mime: String, bytes: Vec<u8>) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.send_clipboard_image(id, mime, bytes).await?) }).await
    }

    /// Whether the local clipboard history is enabled.
    pub fn clipboard_history_enabled(&self) -> bool {
        self.node.clipboard_history_enabled()
    }

    /// Turns the local clipboard history on or off.
    pub fn set_clipboard_history_enabled(&self, enabled: bool) -> Result<()> {
        Ok(self.node.set_clipboard_history_enabled(enabled)?)
    }

    /// Lists the local clipboard history (pinned first, then newest first),
    /// optionally filtered by `query`.
    pub fn clipboard_history(&self, query: Option<String>) -> Vec<ClipboardHistoryEntry> {
        self.node.clipboard_history(query.as_deref()).into_iter().map(Into::into).collect()
    }

    /// Decrypts and returns the image bytes for an image entry in the
    /// clipboard history, or `None` if not found.
    pub fn clipboard_history_image(&self, id: String) -> Option<Vec<u8>> {
        self.node.clipboard_history_image(&id).map(|(_, bytes)| bytes)
    }

    /// Pins or unpins an entry in the clipboard history.
    pub fn pin_clipboard_history(&self, id: String, pinned: bool) -> bool {
        self.node.pin_clipboard_history(&id, pinned)
    }

    /// Deletes one entry from the clipboard history.
    pub fn delete_clipboard_history(&self, id: String) -> bool {
        self.node.delete_clipboard_history(&id)
    }

    /// Clears the entire clipboard history and deletes its encrypted files from disk.
    pub fn clear_clipboard_history(&self) -> Result<()> {
        Ok(self.node.clear_clipboard_history()?)
    }

    /// Copies a clipboard history entry back onto this device's OS clipboard.
    pub fn copy_clipboard_history(&self, id: String) -> Result<()> {
        Ok(self.node.copy_clipboard_history(&id)?)
    }

    /// Sends a clipboard history entry (text or image) again to a paired device.
    pub async fn resend_clipboard_history(&self, clip_id: String, device_id: String) -> Result<()> {
        let peer = parse_id(&device_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.resend_clipboard_history(peer, &clip_id).await?) }).await
    }

    /// The context chip suggestion for the most recently received text clip, if any.
    pub fn last_clip_suggestion(&self) -> Option<ClipSuggestion> {
        self.node.last_clip_suggestion().map(|(_, s)| s.into())
    }
}
