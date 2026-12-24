// SPDX-License-Identifier: MPL-2.0
//! Records of messages, calls, contacts and photos.

/// A conversation (docs/protocol/sms.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmsThread {
    pub id: String,
    /// The other people's numbers (more than one: a group).
    pub addresses: Vec<String>,
    /// Their contact names, in the same order ("" when not a contact).
    pub names: Vec<String>,
    /// The latest message's text, or a description like "Photo".
    pub snippet: String,
    /// Unix milliseconds.
    pub date: i64,
    pub unread: u32,
    /// The contact's photo (one-person conversations): a JPEG of at most 16 KB.
    pub photo: Option<Vec<u8>>,
}

/// A message in a conversation.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmsMessage {
    pub id: String,
    pub thread: String,
    /// Who sent it (received), or the recipient (sent).
    pub address: String,
    pub body: String,
    /// Unix milliseconds.
    pub date: i64,
    pub outgoing: bool,
    /// Sent messages: "sent", "pending" or "failed".
    pub status: Option<String>,
    /// Pictures and other attachments, fetched with `sms_part`.
    pub parts: Vec<SmsPart>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmsPart {
    pub id: String,
    pub mime: String,
    pub size: u64,
}

/// An attachment's bytes.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmsPartData {
    pub mime: String,
    pub data: Vec<u8>,
}

/// An outgoing MMS image attachment (`image/jpeg` or `image/png`).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmsAttachment {
    pub mime: String,
    pub data: Vec<u8>,
}

/// One SIM (or calling app) this phone places calls with
/// (docs/protocol/calls.md, `call.sims`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallSim {
    /// Stays the same while the SIM is in: what `call_dial_on` gets back.
    pub id: String,
    /// What Android shows for it, such as "SIM 1 · Airtel".
    pub label: String,
    /// Whether the phone calls with it without asking.
    pub is_default: bool,
}

/// One call in this phone's call history (docs/protocol/calls.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallLogEntry {
    pub id: String,
    /// Who called, or who was called ("" when withheld).
    pub number: String,
    /// The contact's name, when the number is a contact.
    pub name: Option<String>,
    /// "incoming", "outgoing", "missed" or "rejected".
    pub direction: String,
    /// Unix milliseconds.
    pub date: i64,
    /// Seconds on the call (0 when missed or not answered).
    pub duration: u32,
    /// The contact's photo: a JPEG of at most 16 KB.
    pub photo: Option<Vec<u8>>,
}

/// One phone number on a contact (docs/protocol/contacts.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContactNumber {
    pub number: String,
    pub label: Option<String>,
}

/// A contact on this phone (docs/protocol/contacts.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub numbers: Vec<ContactNumber>,
    pub starred: bool,
    /// A JPEG of at most 16 KB.
    pub photo: Option<Vec<u8>>,
}

/// A call on this phone (docs/protocol/calls.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct Call {
    /// This app's ID for the call, the same while it lasts.
    pub id: String,
    pub state: CallPhase,
    pub incoming: bool,
    pub number: Option<String>,
    /// The contact's name, when the number is a contact.
    pub name: Option<String>,
    /// The contact's photo: a JPEG of at most 64 KB, sent while ringing.
    pub photo: Option<Vec<u8>>,
    /// With `Ended`: it rang and nobody answered.
    pub missed: bool,
    /// With `Active`: when it was answered, in Unix milliseconds.
    pub since: Option<i64>,
    /// With `Active`, when this app controls the call (its in-call service
    /// is bound): mute, speaker and hold.
    pub controls: Option<CallControls>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct CallControls {
    pub muted: bool,
    pub speaker: bool,
    pub held: bool,
    pub can_hold: bool,
}

/// Never prints the number, name or photo (protocol v1 §11).
impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call").field("id", &self.id).field("state", &self.state).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallPhase {
    Ringing,
    Active,
    Ended,
}

/// What a PC asked of a call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CallCommand {
    Answer,
    /// Decline a ringing call, or hang up an active one.
    Decline,
    /// Stop the ringing.
    Silence,
    /// Mute (true) or unmute the microphone on the call.
    Mute {
        on: bool,
    },
    /// The speaker (true) or the earpiece.
    Speaker {
        on: bool,
    },
    /// Put the call on hold (true) or take it off.
    Hold {
        on: bool,
    },
    /// A keypad tone: "0"-"9", "*" or "#".
    Dtmf {
        digit: String,
    },
    /// The call's volume up (true) or down.
    Volume {
        up: bool,
    },
}

/// A photo or screenshot that just appeared on this phone
/// (docs/protocol/photos.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct Photo {
    /// This app's ID for it (a PC asks for it by this ID).
    pub id: String,
    pub name: String,
    pub size: u64,
    /// When it was taken, in Unix seconds.
    pub taken: i64,
    pub screenshot: bool,
    /// A JPEG preview of at most 96 KB, at most 512 pixels a side.
    pub thumb: Vec<u8>,
}

/// Never prints the name or picture (protocol v1 §11).
impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Photo").field("id", &self.id).finish_non_exhaustive()
    }
}

/// An album (folder) in this phone's gallery (docs/protocol/photos.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhotoAlbum {
    pub id: String,
    pub name: String,
    pub count: u32,
    /// Newest item's ID in the album, for its cover thumbnail.
    pub cover: Option<String>,
}

/// A photo or video in this phone's gallery (docs/protocol/photos.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhotoItem {
    pub id: String,
    pub name: String,
    /// Unix milliseconds.
    pub date: i64,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    /// Video duration in milliseconds; `None` for still photos.
    pub duration: Option<u32>,
    pub album: Option<String>,
}

/// A JPEG thumbnail for a gallery item (docs/protocol/photos.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhotoThumb {
    pub id: String,
    /// JPEG of at most 32 KiB, ~256 px on the longer side.
    pub data: Vec<u8>,
}
