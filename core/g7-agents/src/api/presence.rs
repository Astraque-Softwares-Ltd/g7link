// SPDX-License-Identifier: MPL-2.0
//! Who is at this PC, and what goes between it and the phone: views, hand-off and photos.

use serde::{Deserialize, Serialize};

use super::fields::lenient;
use super::{By, ImageRef};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiViewingParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// The part of a thread a phone shows (`RemoteView.pane`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    Thread,
    Changes,
    Plan,
    Requests,
}

/// What one paired phone shows, as G7 Link last heard it (`agent/viewing`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteView {
    /// At most [`MAX_DEVICE_ID`] bytes; one view per device.
    pub device_id: String,
    /// At most [`MAX_DEVICE_NAME`] bytes.
    pub device_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// A word this version doesn't know reads as absent.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub pane: Option<Pane>,
    /// The phone is in Do Not Disturb.
    #[serde(default)]
    pub dnd: bool,
}

/// `ui.presence` (G7 Link only): who is at this PC and what its phones
/// show. Kept for [`PRESENCE_LIFE_MS`]; G7 Link refreshes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPresenceParams {
    /// Input in the last 30 s and not locked.
    pub at_pc: bool,
    pub locked: bool,
    /// This PC is in Do Not Disturb.
    pub dnd: bool,
    /// At most [`MAX_REMOTE_VIEWS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote: Vec<RemoteView>,
}

/// The `ui.presence` event, to a launcher or G7 Link that said `cap::PRESENCE`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceEvent {
    pub at_pc: bool,
    pub locked: bool,
    pub dnd: bool,
    /// Threads a launcher or G7 Link shows now, newest first, at most [`MAX_PRESENCE_VIEWING`].
    #[serde(default)]
    pub viewing: Vec<String>,
    /// Sessions they show, likewise.
    #[serde(default)]
    pub viewing_sessions: Vec<String>,
    /// The phones' views, while fresh; at most [`MAX_REMOTE_VIEWS`].
    #[serde(default)]
    pub remote: Vec<RemoteView>,
}

/// `ui.handoff` (a launcher or G7 Link): continue a thread on a phone.
/// The sender saves its composer's draft (`draft.set`) first; the phone loads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHandoffParams {
    pub thread_id: String,
    /// The phone, as [`RemoteView::device_id`] names it: 1 to
    /// [`MAX_DEVICE_ID`] bytes. Absent: G7 Link chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// The first item on the sender's screen: the phone opens the thread there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    pub by: By,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHandoffResult {
    /// G7 Link connections it went to; 0 when G7 Link isn't open.
    pub sent: u32,
}

/// The `ui.handoff` event, to G7 Link connections that said
/// [`cap::HANDOFF`]: send the thread to the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffEvent {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
}

/// `ui.beside` (G7 Link only): show `pane` on the phone that shows the
/// thread beside this PC. Answered `{}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiBesideParams {
    pub thread_id: String,
    /// The phone, as [`RemoteView::device_id`] names it: 1 to [`MAX_DEVICE_ID`] bytes.
    pub device_id: String,
    pub pane: Pane,
    pub by: By,
}

/// The `ui.beside` event, to G7 Link connections that said [`cap::BESIDE`]:
/// send the pane to the phone (`agent.beside`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BesideEvent {
    pub thread_id: String,
    pub device_id: String,
    pub pane: Pane,
}

/// `ui.photo` (the launcher only): one photo from a phone's camera, through
/// G7 Link. The reply waits up to [`PHOTO_WAIT_MS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPhotoParams {
    pub by: By,
}

/// Why no photo came.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoError {
    /// Someone cancelled it, on the phone or on this PC.
    Cancelled,
    /// No phone that can take one is reachable.
    NoPhone,
    /// None came in time.
    Timeout,
    /// A word a newer G7 Link sends.
    #[serde(other)]
    Unknown,
}

/// What `ui.photo` brought: the photo, or why none came (exactly one of them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPhotoResult {
    /// A pending image of the asker's own, decoded and encoded again as every
    /// image is: use it as one it added itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PhotoError>,
}

/// The `ui.photo` event, to one G7 Link connection that said [`cap::PHOTO`]:
/// take a photo with a phone. `ui.photo.cancel`, the same: stop waiting for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoEvent {
    /// [`PHOTO_REQUEST_LEN`] lowercase hex digits, issued by the host.
    pub request: String,
}

/// `ui.photo.done` (G7 Link, on the connection the request went to):
/// exactly one of `image` and `error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPhotoDoneParams {
    pub request: String,
    /// A pending image G7 Link added (`image.add_path`); it becomes the asker's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PhotoError>,
}
