// SPDX-License-Identifier: MPL-2.0
//! Records of the clipboard and its history.

use g7link_core as core;

/// What a PC's clipboard got (`clip.changed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PcClipKind {
    Text,
    Image,
    Private,
}

impl From<core::PcClipKind> for PcClipKind {
    fn from(kind: core::PcClipKind) -> Self {
        match kind {
            core::PcClipKind::Text => PcClipKind::Text,
            core::PcClipKind::Image => PcClipKind::Image,
            core::PcClipKind::Private => PcClipKind::Private,
        }
    }
}

/// The recognized kind of a text clip (`docs/protocol/clipboard.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ClipKind {
    WebLink,
    StreetAddress,
    PhoneNumber,
    TrackingNumber,
    Email,
}

impl From<core::ClipKind> for ClipKind {
    fn from(k: core::ClipKind) -> Self {
        match k {
            core::ClipKind::WebLink => ClipKind::WebLink,
            core::ClipKind::StreetAddress => ClipKind::StreetAddress,
            core::ClipKind::PhoneNumber => ClipKind::PhoneNumber,
            core::ClipKind::TrackingNumber => ClipKind::TrackingNumber,
            core::ClipKind::Email => ClipKind::Email,
        }
    }
}

/// A context chip suggestion for a received text clip.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct ClipSuggestion {
    pub kind: ClipKind,
    pub action_label: String,
    pub target: String,
}

/// Never prints the target text (protocol v1 §11).
impl std::fmt::Debug for ClipSuggestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipSuggestion").field("kind", &self.kind).finish_non_exhaustive()
    }
}

impl From<core::ClipSuggestion> for ClipSuggestion {
    fn from(s: core::ClipSuggestion) -> Self {
        ClipSuggestion { kind: s.kind.into(), action_label: s.action_label().into(), target: s.target }
    }
}

/// Whether a clipboard history item is text or an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ClipboardItemKind {
    Text,
    Image,
}

impl From<core::ClipboardItemKind> for ClipboardItemKind {
    fn from(k: core::ClipboardItemKind) -> Self {
        match k {
            core::ClipboardItemKind::Text => ClipboardItemKind::Text,
            core::ClipboardItemKind::Image => ClipboardItemKind::Image,
        }
    }
}

/// One clip in the local clipboard history.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct ClipboardHistoryEntry {
    pub id: String,
    pub kind: ClipboardItemKind,
    pub text: String,
    pub mime: Option<String>,
    pub device_name: String,
    pub incoming: bool,
    pub timestamp: i64,
    pub pinned: bool,
}

impl From<core::ClipboardHistoryEntry> for ClipboardHistoryEntry {
    fn from(e: core::ClipboardHistoryEntry) -> Self {
        ClipboardHistoryEntry {
            id: e.id,
            kind: e.kind.into(),
            text: e.text,
            mime: e.mime,
            device_name: e.device_name,
            incoming: e.incoming,
            timestamp: e.timestamp,
            pinned: e.pinned,
        }
    }
}
