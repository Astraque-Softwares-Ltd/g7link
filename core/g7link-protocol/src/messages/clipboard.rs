// SPDX-License-Identifier: MPL-2.0
//! Clipboard (docs/protocol/clipboard.md).

use serde::{Deserialize, Serialize};

use super::device::DeviceInfo;
use crate::DeviceId;

// ---- Clipboard (docs/protocol/clipboard.md) ----

/// Largest clipboard text sent or accepted, in UTF-8 bytes.
pub const CLIP_MAX_BYTES: usize = 512 * 1024;

/// Body of `clip.set`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipSet {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtf: Option<String>,
    /// A password or the like: the receiver marks it private on its clipboard and
    /// keeps no record of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sensitive: bool,
}

impl ClipSet {
    /// Whether the text and optional rich-text fields are within the spec's limits.
    pub fn is_valid(&self) -> bool {
        if self.text.is_empty() {
            return false;
        }
        let html_len = self.html.as_ref().map_or(0, String::len);
        let rtf_len = self.rtf.as_ref().map_or(0, String::len);
        self.text.len().saturating_add(html_len).saturating_add(rtf_len) <= CLIP_MAX_BYTES
    }
}

/// Never prints content (protocol v1 §11).
impl std::fmt::Debug for ClipSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipSet")
            .field("bytes", &self.text.len())
            .field("has_html", &self.html.is_some())
            .field("has_rtf", &self.rtf.is_some())
            .finish()
    }
}

/// What a PC's clipboard got (`clip.changed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PcClipKind {
    Text,
    Image,
    /// Marked private by its app (a password manager): nothing of it is told.
    Private,
}

/// The longest `clip.changed` preview, in characters.
pub const CLIP_PREVIEW_MAX_CHARS: usize = 80;

/// Body of `clip.changed` (PC → phone, one way): the PC's clipboard got
/// something new, so the phone can offer to paste it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipChanged {
    pub kind: PcClipKind,
    /// The text's first line, only for text the PC sends that phone anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

impl ClipChanged {
    /// Whether a preview, if any, is one line of text within the limit.
    pub fn is_valid(&self) -> bool {
        self.preview.as_deref().is_none_or(|p| {
            self.kind == PcClipKind::Text
                && !p.trim().is_empty()
                && p.chars().count() <= CLIP_PREVIEW_MAX_CHARS
                && !p.chars().any(char::is_control)
        })
    }
}

/// Never prints content (protocol v1 §11).
impl std::fmt::Debug for ClipChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipChanged")
            .field("kind", &self.kind)
            .field("has_preview", &self.preview.is_some())
            .finish()
    }
}

/// The preview `clip.changed` carries for `text`: its first line that isn't
/// blank, cut to [`CLIP_PREVIEW_MAX_CHARS`] with an ellipsis.
pub fn clip_preview(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(|line| line.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>())
        .find(|line| !line.trim().is_empty())?;
    let line = line.trim();
    if line.chars().count() <= CLIP_PREVIEW_MAX_CHARS {
        return Some(line.to_owned());
    }
    let mut cut: String = line.chars().take(CLIP_PREVIEW_MAX_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    Some(cut)
}

/// Clipboard images, which travel on their own stream.
pub mod clip {
    pub const SERVICE: &str = "clip";
    pub const OP_IMAGE: &str = "image";
    pub const VERSION: u32 = 1;
    pub const IMAGE: &str = "clip.image";
    /// The largest image sent or accepted.
    pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
    /// Image types a receiver accepts.
    pub const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg"];
}

/// Body of `clip.image`: what follows on the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipImage {
    /// `image/png` or `image/jpeg`.
    pub mime: String,
    pub size: u64,
}

impl ClipImage {
    /// Whether the type and size are within the spec's limits.
    pub fn is_valid(&self) -> bool {
        clip::IMAGE_TYPES.contains(&self.mime.as_str()) && (1..=clip::MAX_IMAGE_BYTES).contains(&self.size)
    }
}

/// A paired device identity as stored in trust stores and exchanged in tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerIdentity {
    pub id: DeviceId,
    pub device: DeviceInfo,
}
