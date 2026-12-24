// SPDX-License-Identifier: MPL-2.0
//! Functions on links and clipboard text.

use g7link_core as core;

use crate::clipboard_records::ClipSuggestion;

/// Classifies a text clip into a single context chip suggestion (`None` for
/// OTPs or plain text).
#[uniffi::export]
pub fn classify_clip(text: String) -> Option<ClipSuggestion> {
    core::classify_clip(&text).map(Into::into)
}

/// Builds a web search URL for a parcel tracking number.
#[uniffi::export]
pub fn tracking_search_url(tracking_number: String) -> String {
    core::tracking_search_url(&tracking_number)
}

/// Builds a web maps URL for a street address.
#[uniffi::export]
pub fn maps_web_url(address: String) -> String {
    core::maps_web_url(&address)
}

/// Kind of rich Handoff link (`docs/protocol/actions.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HandoffKind {
    WebLink,
    VideoLink,
    MapLocation,
}

impl From<core::HandoffKind> for HandoffKind {
    fn from(k: core::HandoffKind) -> Self {
        match k {
            core::HandoffKind::WebLink => HandoffKind::WebLink,
            core::HandoffKind::VideoLink => HandoffKind::VideoLink,
            core::HandoffKind::MapLocation => HandoffKind::MapLocation,
        }
    }
}

/// Rich Handoff link metadata extracted from a URL, `geo:` URI, or shared text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HandoffLink {
    pub kind: HandoffKind,
    pub url: String,
    pub label: String,
    pub timestamp_secs: Option<u32>,
    pub map_query: Option<String>,
}

impl From<core::HandoffLink> for HandoffLink {
    fn from(h: core::HandoffLink) -> Self {
        HandoffLink {
            kind: h.kind.into(),
            url: h.url,
            label: h.label,
            timestamp_secs: h.timestamp_secs,
            map_query: h.map_query,
        }
    }
}

/// Extracts and classifies a Handoff link (`http://`, `https://`, or `geo:`)
/// from a URL or shared text snippet.
#[uniffi::export]
pub fn extract_handoff_link(text: String) -> Option<HandoffLink> {
    core::extract_handoff_link(&text).map(Into::into)
}

/// Attaches or updates a playback timestamp (`?t=123` / `&t=123s`) on a
/// YouTube, Vimeo, or direct video link.
#[uniffi::export]
pub fn with_video_timestamp(url: String, seconds: u32) -> String {
    core::with_video_timestamp(&url, seconds)
}

/// Converts a `geo:` URI into a Google Maps `https://` URL.
#[uniffi::export]
pub fn geo_to_maps_https(uri: String) -> Option<String> {
    core::geo_to_maps_https(&uri)
}

/// Returns true when `name` is a safe document/media file (not an executable or
/// script) that may be opened automatically on arrival.
#[uniffi::export]
pub fn is_safe_handoff_document(name: String) -> bool {
    core::is_safe_handoff_document(&name)
}
