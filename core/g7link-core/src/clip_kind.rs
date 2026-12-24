// SPDX-License-Identifier: MPL-2.0
//! Smart clipboard classification ("context chips").
//!
//! Inspects plain-text clipboard items and suggests at most one fitting
//! action (`Open`, `Open in Maps`, `Call`, `Track`, `Email`). One-time
//! verification codes ([`crate::otp::is_otp_clip`]) keep their own handling
//! and never produce a chip.
//!
//! Privacy: [`ClipSuggestion`]'s [`fmt::Debug`] implementation intentionally
//! prints only the [`ClipKind`], never the clipboard text or target.

use std::fmt;

use serde::{Deserialize, Serialize};

mod address;
mod link;
mod number;
#[cfg(test)]
mod tests;

use address::detect_street_address;
use link::{detect_email, detect_web_link};
use number::{detect_phone_number, detect_tracking_number};

/// Kind of actionable content recognized in a plain-text clipboard item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    /// `http://` or `https://` web link -> `"Open"`.
    WebLink,
    /// Street address -> `"Open in Maps"`.
    StreetAddress,
    /// Phone number -> `"Call"`.
    PhoneNumber,
    /// Parcel tracking number from a known carrier format -> `"Track"`.
    TrackingNumber,
    /// Email address -> `"Email"`.
    Email,
}

impl ClipKind {
    /// Short chip label shown on the confirmation toast or banner.
    pub fn action_label(self) -> &'static str {
        match self {
            Self::WebLink => "Open",
            Self::StreetAddress => "Open in Maps",
            Self::PhoneNumber => "Call",
            Self::TrackingNumber => "Track",
            Self::Email => "Email",
        }
    }

    /// Stable snake_case identifier for QML/Kotlin bridges and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WebLink => "web_link",
            Self::StreetAddress => "street_address",
            Self::PhoneNumber => "phone_number",
            Self::TrackingNumber => "tracking_number",
            Self::Email => "email",
        }
    }
}

/// Actionable suggestion for a plain-text clipboard item.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipSuggestion {
    pub kind: ClipKind,
    /// Normalized action target:
    /// - [`ClipKind::WebLink`]: full `http://` or `https://` URL
    /// - [`ClipKind::StreetAddress`]: single-line street address
    /// - [`ClipKind::PhoneNumber`]: dialable phone number (`+` and digits)
    /// - [`ClipKind::TrackingNumber`]: uppercase tracking code
    /// - [`ClipKind::Email`]: email address (`user@domain`)
    pub target: String,
}

impl ClipSuggestion {
    /// Short chip label shown on the confirmation toast or banner.
    pub fn action_label(&self) -> &'static str {
        self.kind.action_label()
    }
}

impl fmt::Debug for ClipSuggestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipSuggestion").field("kind", &self.kind).finish_non_exhaustive()
    }
}

/// Maximum clipboard text length considered for smart suggestions.
const MAX_CLIP_LEN: usize = 512;

/// Classifies `text` and returns at most one [`ClipSuggestion`].
///
/// Returns `None` for empty strings, long prose, file paths, currency amounts,
/// dates, ordinary numbers, and one-time verification codes.
pub fn classify_clip(text: &str) -> Option<ClipSuggestion> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CLIP_LEN {
        return None;
    }

    // One-time verification codes keep their own handling and get no chip.
    if crate::otp::is_otp_clip(trimmed) {
        return None;
    }

    if let Some(url) = detect_web_link(trimmed) {
        return Some(ClipSuggestion { kind: ClipKind::WebLink, target: url });
    }
    if let Some(email) = detect_email(trimmed) {
        return Some(ClipSuggestion { kind: ClipKind::Email, target: email });
    }
    if let Some(tracking) = detect_tracking_number(trimmed) {
        return Some(ClipSuggestion { kind: ClipKind::TrackingNumber, target: tracking });
    }
    if let Some(phone) = detect_phone_number(trimmed) {
        return Some(ClipSuggestion { kind: ClipKind::PhoneNumber, target: phone });
    }
    if let Some(address) = detect_street_address(trimmed) {
        return Some(ClipSuggestion { kind: ClipKind::StreetAddress, target: address });
    }

    None
}

/// Builds a web search URL for a parcel tracking number (no carrier-specific APIs).
pub fn tracking_search_url(tracking_number: &str) -> String {
    format!("https://www.google.com/search?q={}", percent_encode(tracking_number.trim()))
}

/// Builds a web Maps search URL for a street address.
pub fn maps_web_url(address: &str) -> String {
    format!("https://www.google.com/maps/search/?api=1&query={}", percent_encode(address.trim()))
}

/// Percent-encodes a UTF-8 query parameter component (RFC 3986 unreserved characters kept).
pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}
