// SPDX-License-Identifier: MPL-2.0
//! Records of notifications.

/// A button on a notification.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationAction {
    pub id: String,
    pub title: String,
    /// Takes text (an inline reply).
    pub reply: bool,
}

/// One segment in an Android 16 `Notification.ProgressStyle` progress bar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LiveSegment {
    pub length: u32,
    #[uniffi(default = None)]
    pub color: Option<u32>,
}

/// One milestone point on an Android 16 `Notification.ProgressStyle` progress bar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LivePoint {
    pub position: u32,
    #[uniffi(default = None)]
    pub color: Option<u32>,
}

/// Live Update and ongoing progress/timer metadata attached to a [`Notification`].
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationLive {
    #[uniffi(default = 1)]
    pub v: u32,
    #[uniffi(default = None)]
    pub progress: Option<u32>,
    #[uniffi(default = None)]
    pub max: Option<u32>,
    #[uniffi(default = false)]
    pub indeterminate: bool,
    #[uniffi(default = None)]
    pub chip: Option<String>,
    #[uniffi(default = [])]
    pub segments: Vec<LiveSegment>,
    #[uniffi(default = [])]
    pub points: Vec<LivePoint>,
    #[uniffi(default = false)]
    pub chronometer: bool,
    #[uniffi(default = false)]
    pub countdown: bool,
}

impl std::fmt::Debug for NotificationLive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationLive")
            .field("v", &self.v)
            .field("progress", &self.progress)
            .field("max", &self.max)
            .field("indeterminate", &self.indeterminate)
            .field("chronometer", &self.chronometer)
            .field("countdown", &self.countdown)
            .finish_non_exhaustive()
    }
}

/// Ongoing or completed task notification sent by a paired PC (`task.notify`).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct TaskNotify {
    pub id: String,
    pub title: String,
    pub active: bool,
    pub elapsed_ms: u64,
    #[uniffi(default = None)]
    pub exit_code: Option<i32>,
}

impl std::fmt::Debug for TaskNotify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskNotify")
            .field("id", &self.id)
            .field("active", &self.active)
            .field("elapsed_ms", &self.elapsed_ms)
            .field("exit_code", &self.exit_code)
            .finish_non_exhaustive()
    }
}

/// One chat message inside a `MessagingStyle` notification conversation.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationChatMessage {
    /// Sender display name (`None` for the user's own messages or 1:1 chats
    /// where the conversation title is the sender).
    #[uniffi(default = None)]
    pub sender: Option<String>,
    pub text: String,
    /// Unix milliseconds.
    pub time: i64,
    /// True when sent by the phone user.
    #[uniffi(default = false)]
    pub self_sent: bool,
    /// Optional sender avatar (JPEG/PNG, at most 16 KiB).
    #[uniffi(default = None)]
    pub avatar: Option<Vec<u8>>,
}

/// Never prints message text or sender names (protocol v1 §11).
impl std::fmt::Debug for NotificationChatMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationChatMessage")
            .field("time", &self.time)
            .field("self_sent", &self.self_sent)
            .finish_non_exhaustive()
    }
}

/// Structured `MessagingStyle` conversation metadata carried on a notification.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationConversation {
    /// Schema version (`1`).
    #[uniffi(default = 1)]
    pub v: u32,
    /// Conversation or sender display title.
    pub title: String,
    /// True for group conversations (`MessagingStyle.isGroupConversation`).
    #[uniffi(default = false)]
    pub group: bool,
    /// Optional conversation/sender avatar (JPEG/PNG, at most 16 KiB).
    #[uniffi(default = None)]
    pub avatar: Option<Vec<u8>>,
    /// Chronological messages in the notification (oldest first).
    pub messages: Vec<NotificationChatMessage>,
    /// What names the conversation on the wire, when the app gave it an ID:
    /// a hash of that ID, never the ID itself (1 to 64 bytes of
    /// `[A-Za-z0-9_-]`; the core drops anything else).
    #[uniffi(default = None)]
    pub id: Option<String>,
}

/// Never prints conversation title, ID or messages (protocol v1 §11).
impl std::fmt::Debug for NotificationConversation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationConversation")
            .field("v", &self.v)
            .field("has_id", &self.id.is_some())
            .field("group", &self.group)
            .field("messages_len", &self.messages.len())
            .finish_non_exhaustive()
    }
}

/// A notification, as mirrored between devices
/// (docs/protocol/notifications.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct Notification {
    /// This device's ID for it (Android: the StatusBarNotification key).
    pub key: String,
    /// Package name.
    pub app: String,
    pub app_name: String,
    pub title: Option<String>,
    pub text: Option<String>,
    pub sub: Option<String>,
    /// Unix milliseconds.
    pub when: i64,
    pub actions: Vec<NotificationAction>,
    /// Arrived without sound or pop-up.
    pub silent: bool,
    /// The app icon as PNG; pass it every time, the core sends it once per
    /// device and connection.
    pub icon: Option<Vec<u8>>,
    /// A picture it shows (a photo in a message, a big picture): JPEG, at
    /// most 160 KiB.
    pub image: Option<Vec<u8>>,
    /// Live Update / ongoing progress or timer metadata, when present.
    #[uniffi(default = None)]
    pub live: Option<NotificationLive>,
    /// Structured `MessagingStyle` conversation metadata, when present.
    #[uniffi(default = None)]
    pub conversation: Option<NotificationConversation>,
    /// Can't be dismissed (ongoing or no-clear), so a PC's Clear all leaves
    /// it. Last, with a default, so positional callers keep working.
    #[uniffi(default = false)]
    pub ongoing: bool,
}
