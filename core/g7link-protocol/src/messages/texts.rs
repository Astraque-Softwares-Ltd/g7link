// SPDX-License-Identifier: MPL-2.0
//! Messages (docs/protocol/sms.md).

use serde::{Deserialize, Serialize};

// ---- Messages (docs/protocol/sms.md) ----

pub mod sms {
    /// Offered by phones that share their text messages.
    pub const READ: &str = "sms.read";
    /// Offered by phones that send texts when a PC asks.
    pub const SEND: &str = "sms.send";
    /// Offered by PCs that show text messages.
    pub const SHOW: &str = "sms.show";
    /// Most conversations or messages in one answer.
    pub const MAX_PAGE: u32 = 100;
    /// A text sent from a PC: at most this many bytes.
    pub const MAX_SEND_BYTES: usize = 8 * 1024;
    /// At most this many recipients.
    pub const MAX_RECIPIENTS: usize = 20;
    /// A picture in a message, fetched with `sms.part`: at most this many bytes.
    pub const MAX_PART_BYTES: usize = 900 * 1024;
    /// Most image attachments in one `sms.send` message.
    pub const MAX_ATTACHMENTS: usize = 1;
    /// An image sent with `sms.send` (MMS): at most this many bytes.
    pub const MAX_ATTACHMENT_BYTES: usize = MAX_PART_BYTES;
    /// A contact's photo with a conversation: a JPEG of at most this many bytes.
    pub const MAX_PHOTO_BYTES: usize = 16 * 1024;

    /// Whether a text can be sent to an address.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ReplyKind {
        /// A phone number (or an email address, for MMS).
        Phone,
        /// A short code ("22141"): texts reach it, and may be charged.
        ShortCode,
        /// A sender name ("M-PESA") or anything else no text can reach.
        NoReply,
    }

    /// What `address` is, for sending it a text: names never take replies,
    /// 3 to 6 digits are a short code, 7 digits or more a phone number.
    pub fn reply_kind(address: &str) -> ReplyKind {
        if address.contains('@') {
            return ReplyKind::Phone;
        }
        let plain: String =
            address.chars().filter(|&c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')' | '.')).collect();
        if plain.chars().any(char::is_alphabetic) {
            return ReplyKind::NoReply;
        }
        let (plus, number) = match plain.strip_prefix('+') {
            Some(rest) => (true, rest),
            None => (false, plain.as_str()),
        };
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return ReplyKind::NoReply;
        }
        match number.len() {
            7.. => ReplyKind::Phone,
            3..=6 if !plus => ReplyKind::ShortCode,
            _ => ReplyKind::NoReply,
        }
    }
}

/// A conversation, as `sms.threads` lists it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThread {
    pub id: String,
    /// The other people's numbers (more than one: a group).
    pub addresses: Vec<String>,
    /// Their contact names, in the same order (empty when not a contact).
    #[serde(default)]
    pub names: Vec<String>,
    /// The latest message's text (or a description, like "Photo").
    #[serde(default)]
    pub snippet: String,
    /// The latest message, in Unix milliseconds.
    pub date: i64,
    /// Unread messages.
    #[serde(default)]
    pub unread: u32,
    /// The contact's photo (one-person conversations), a JPEG.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
}

/// Never prints numbers, names or text (protocol v1 §11).
impl std::fmt::Debug for SmsThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsThread")
            .field("id", &self.id)
            .field("people", &self.addresses.len())
            .field("unread", &self.unread)
            .finish_non_exhaustive()
    }
}

/// A picture (or other attachment) in a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsPart {
    /// Fetched with `sms.part`.
    pub id: String,
    pub mime: String,
    #[serde(default)]
    pub size: u64,
}

/// A message in a conversation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessage {
    pub id: String,
    pub thread: String,
    /// Who sent it (incoming), or the recipient (sent).
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub body: String,
    /// Unix milliseconds.
    pub date: i64,
    /// Sent from this phone (false: received).
    #[serde(default)]
    pub outgoing: bool,
    /// For sent messages: `sent`, `pending` or `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<SmsPart>,
}

/// Never prints numbers or text (protocol v1 §11).
impl std::fmt::Debug for SmsMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsMessage")
            .field("id", &self.id)
            .field("thread", &self.thread)
            .field("outgoing", &self.outgoing)
            .field("parts", &self.parts.len())
            .finish_non_exhaustive()
    }
}

/// Body of `sms.threads`: the latest conversations, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThreadsGet {
    pub limit: u32,
}

/// Answer to `sms.threads`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThreads {
    pub threads: Vec<SmsThread>,
    /// The phone's default SMS app (package name), so a PC can show its icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// Body of `sms.messages`: a conversation's messages before `before`
/// (Unix milliseconds; the latest when missing), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessagesGet {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    pub limit: u32,
}

/// Answer to `sms.messages`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessages {
    pub messages: Vec<SmsMessage>,
}

/// An image attachment sent with `sms.send` (MMS).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsAttachment {
    /// `"image/jpeg"` or `"image/png"`.
    pub mime: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

impl std::fmt::Debug for SmsAttachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsAttachment").field("mime", &self.mime).field("bytes", &self.data.len()).finish()
    }
}

impl SmsAttachment {
    pub fn is_valid(&self) -> bool {
        matches!(
            self.mime.as_str(),
            "image/jpeg"
                | "image/png"
                | "image/gif"
                | "image/webp"
                | "audio/mp4"
                | "audio/m4a"
                | "audio/aac"
                | "audio/mpeg"
                | "audio/ogg"
                | "audio/wav"
                | "audio/amr"
                | "audio/3gpp"
        ) && !self.data.is_empty()
            && self.data.len() <= sms::MAX_ATTACHMENT_BYTES
    }
}

/// Body of `sms.send`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsSend {
    pub to: Vec<String>,
    #[serde(default)]
    pub body: String,
    /// Optional image attachment(s) to send as MMS.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<SmsAttachment>,
}

/// Never prints numbers or text (protocol v1 §11).
impl std::fmt::Debug for SmsSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsSend")
            .field("to", &self.to.len())
            .field("bytes", &self.body.len())
            .field("attachments", &self.attachments.len())
            .finish()
    }
}

impl SmsSend {
    pub fn is_valid(&self) -> bool {
        (1..=sms::MAX_RECIPIENTS).contains(&self.to.len())
            && self.to.iter().all(|a| (1..=64).contains(&a.trim().len()))
            && self.to.iter().all(|a| sms::reply_kind(a) != sms::ReplyKind::NoReply)
            && (!self.body.trim().is_empty() || !self.attachments.is_empty())
            && self.body.len() <= sms::MAX_SEND_BYTES
            && self.attachments.len() <= sms::MAX_ATTACHMENTS
            && self.attachments.iter().all(SmsAttachment::is_valid)
    }
}

/// Body of `sms.part`: send this attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsPartGet {
    pub id: String,
}

/// Answer to `sms.part`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsPartData {
    pub mime: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

impl std::fmt::Debug for SmsPartData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsPartData").field("mime", &self.mime).field("bytes", &self.data.len()).finish()
    }
}

/// Body of `sms.changed`: messages changed in this conversation (or in
/// any, when missing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsChanged {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}
