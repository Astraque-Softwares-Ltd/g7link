// SPDX-License-Identifier: MPL-2.0
//! What waits in the outgoing send queue: kinds, payloads and states.

use std::path::PathBuf;

use g7link_protocol::DeviceId;

use crate::{CameraCaptureMode, RecordingMarker, TaskNotify};

/// Maximum active (`Waiting` + `Sending`) items in `send_queue` across all peers.
pub const MAX_QUEUE_ACTIVE_ITEMS: usize = 200;
/// Maximum pending bytes across all active (`Waiting` + `Sending`) file-based and clipboard-image queue items (10 GiB).
pub const MAX_QUEUE_ACTIVE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Maximum size in bytes of a single queued clipboard image (`payload_blob`) (50 MiB).
pub const MAX_QUEUE_CLIPBOARD_IMAGE_BYTES: usize = 50 * 1024 * 1024;

/// Returns a file's modification time in Unix milliseconds (or `0` if unavailable).
#[must_use]
pub fn file_mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Kind of outgoing action stored in the persistent send queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueKind {
    Files,
    Folder,
    Clipboard,
    ClipboardImage,
    Link,
    HandoffDocument,
    Recording,
    TaskNotify,
    CameraRequest,
}

impl QueueKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            QueueKind::Files => "files",
            QueueKind::Folder => "folder",
            QueueKind::Clipboard => "clipboard",
            QueueKind::ClipboardImage => "clipboard_image",
            QueueKind::Link => "link",
            QueueKind::HandoffDocument => "handoff_document",
            QueueKind::Recording => "recording",
            QueueKind::TaskNotify => "task_notify",
            QueueKind::CameraRequest => "camera_request",
        }
    }

    #[must_use]
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "files" => Some(QueueKind::Files),
            "folder" => Some(QueueKind::Folder),
            "clipboard" => Some(QueueKind::Clipboard),
            "clipboard_image" => Some(QueueKind::ClipboardImage),
            "link" => Some(QueueKind::Link),
            "handoff_document" => Some(QueueKind::HandoffDocument),
            "recording" => Some(QueueKind::Recording),
            "task_notify" => Some(QueueKind::TaskNotify),
            "camera_request" => Some(QueueKind::CameraRequest),
            _ => None,
        }
    }

    /// Per-type time-to-live in milliseconds (`task-queue.md` §4).
    #[must_use]
    pub const fn ttl_ms(self) -> i64 {
        match self {
            QueueKind::CameraRequest => 2 * 60 * 1000,
            QueueKind::Link | QueueKind::Clipboard | QueueKind::ClipboardImage | QueueKind::TaskNotify => {
                24 * 60 * 60 * 1000
            }
            QueueKind::Files | QueueKind::Folder | QueueKind::HandoffDocument | QueueKind::Recording => {
                7 * 24 * 60 * 60 * 1000
            }
        }
    }

    /// Human-readable expiry message when an item exceeds its TTL.
    #[must_use]
    pub const fn expiry_error_message(self) -> &'static str {
        match self {
            QueueKind::CameraRequest => "Expired (camera requests expire after 2 minutes)",
            QueueKind::Link | QueueKind::Clipboard | QueueKind::ClipboardImage | QueueKind::TaskNotify => {
                "Expired (waited more than 24 hours)"
            }
            QueueKind::Files | QueueKind::Folder | QueueKind::HandoffDocument | QueueKind::Recording => {
                "Expired (waited more than 7 days)"
            }
        }
    }

    #[must_use]
    pub const fn is_clipboard(self) -> bool {
        matches!(self, QueueKind::Clipboard | QueueKind::ClipboardImage)
    }

    /// What this kind holds is the user's own content rather than a reference
    /// to a file, so it's sealed in the database and gone when it expires.
    #[must_use]
    pub const fn is_sealed(self) -> bool {
        matches!(
            self,
            QueueKind::Clipboard | QueueKind::ClipboardImage | QueueKind::Link | QueueKind::TaskNotify
        )
    }

    #[must_use]
    pub const fn is_file_based(self) -> bool {
        matches!(
            self,
            QueueKind::Files | QueueKind::Folder | QueueKind::HandoffDocument | QueueKind::Recording
        )
    }
}

/// On-disk file reference and integrity snapshot for a queued file transfer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueuedFileSpec {
    /// Absolute path on disk (or staged path under `<data_dir>/queue_staging/<id>/` when `staged == true`).
    pub path: PathBuf,
    /// Sanitized file name sent to the peer.
    pub name: String,
    /// Relative folder path inside a folder transfer (`None` for flat files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// File size in bytes recorded at enqueue time.
    pub size: u64,
    /// Last-modified timestamp (Unix ms) recorded at enqueue time.
    pub mtime_ms: i64,
    /// `true` if the file was copied into `<data_dir>/queue_staging/<id>/` from an ephemeral FD/URI.
    #[serde(default)]
    pub staged: bool,
}

impl QueuedFileSpec {
    /// Verifies that the file still exists on disk and has the exact same `size` and `mtime_ms`
    /// recorded when it was enqueued.
    pub fn verify_integrity(&self) -> std::result::Result<(), String> {
        let meta = std::fs::metadata(&self.path)
            .map_err(|_| format!("File was deleted before sending: {}", self.name))?;
        if meta.len() != self.size || file_mtime_ms(&meta) != self.mtime_ms {
            return Err(format!("File was modified before sending: {}", self.name));
        }
        Ok(())
    }
}

/// Typed payload persisted in `send_queue.payload_json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum QueuePayload {
    Files {
        files: Vec<QueuedFileSpec>,
    },
    Folder {
        root_name: String,
        files: Vec<QueuedFileSpec>,
    },
    Clipboard {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rtf: Option<String>,
    },
    ClipboardImage {
        mime: String,
        width: u32,
        height: u32,
    },
    Link {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The user shared it from the share sheet: the receiver needn't ask.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        user_shared: bool,
    },
    HandoffDocument {
        file: QueuedFileSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position_json: Option<String>,
    },
    Recording {
        file: QueuedFileSpec,
        markers: Vec<RecordingMarker>,
    },
    TaskNotify {
        task: TaskNotify,
    },
    CameraRequest {
        request_id: String,
        mode: CameraCaptureMode,
    },
}

impl QueuePayload {
    #[must_use]
    pub const fn kind(&self) -> QueueKind {
        match self {
            QueuePayload::Files { .. } => QueueKind::Files,
            QueuePayload::Folder { .. } => QueueKind::Folder,
            QueuePayload::Clipboard { .. } => QueueKind::Clipboard,
            QueuePayload::ClipboardImage { .. } => QueueKind::ClipboardImage,
            QueuePayload::Link { .. } => QueueKind::Link,
            QueuePayload::HandoffDocument { .. } => QueueKind::HandoffDocument,
            QueuePayload::Recording { .. } => QueueKind::Recording,
            QueuePayload::TaskNotify { .. } => QueueKind::TaskNotify,
            QueuePayload::CameraRequest { .. } => QueueKind::CameraRequest,
        }
    }

    #[must_use]
    pub fn files_vec(&self) -> Vec<QueuedFileSpec> {
        match self {
            QueuePayload::Files { files } | QueuePayload::Folder { files, .. } => files.clone(),
            QueuePayload::HandoffDocument { file, .. } | QueuePayload::Recording { file, .. } => {
                vec![file.clone()]
            }
            _ => Vec::new(),
        }
    }

    #[must_use]
    pub fn totals(&self, payload_blob: Option<&[u8]>) -> (u64, u32) {
        match self {
            QueuePayload::Files { files } | QueuePayload::Folder { files, .. } => {
                let bytes = files.iter().map(|f| f.size).fold(0u64, u64::saturating_add);
                let count = u32::try_from(files.len()).unwrap_or(u32::MAX);
                (bytes, count)
            }
            QueuePayload::HandoffDocument { file, .. } | QueuePayload::Recording { file, .. } => {
                (file.size, 1)
            }
            QueuePayload::ClipboardImage { .. } => (payload_blob.map_or(0, |b| b.len() as u64), 0),
            _ => (0, 0),
        }
    }

    #[must_use]
    /// What the database shows for this item: for sealed kinds a label that
    /// says nothing about the content, and otherwise [`Self::title_and_detail`].
    pub(super) fn stored_title_and_detail(&self) -> (String, String) {
        match self {
            QueuePayload::Clipboard { .. } => ("Copied text".into(), "Clipboard text".into()),
            QueuePayload::ClipboardImage { .. } => ("Copied image".into(), "Clipboard image".into()),
            QueuePayload::Link { .. } => ("Link".into(), "Link".into()),
            QueuePayload::TaskNotify { .. } => ("Task".into(), "Task".into()),
            _ => self.title_and_detail(),
        }
    }

    pub fn title_and_detail(&self) -> (String, String) {
        match self {
            QueuePayload::Files { files } => {
                let title = match files.len() {
                    0 => "Files".into(),
                    1 => files[0].name.clone(),
                    n => format!("{} (+{} more)", files[0].name, n - 1),
                };
                let detail = match files.len() {
                    1 => "1 file".into(),
                    n => format!("{n} files"),
                };
                (title, detail)
            }
            QueuePayload::Folder { root_name, files } => {
                let title = if root_name.trim().is_empty() {
                    files
                        .first()
                        .and_then(|f| f.folder.as_deref())
                        .and_then(|f| f.split('/').find(|s| !s.is_empty()))
                        .unwrap_or("Folder")
                        .to_owned()
                } else {
                    root_name.clone()
                };
                let detail = match files.len() {
                    1 => "Folder · 1 file".into(),
                    n => format!("Folder · {n} files"),
                };
                (title, detail)
            }
            QueuePayload::Clipboard { text, .. } => {
                let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let title = if collapsed.chars().count() > 80 {
                    let prefix: String = collapsed.chars().take(79).collect();
                    format!("{prefix}…")
                } else if collapsed.is_empty() {
                    "Copied text".into()
                } else {
                    collapsed
                };
                (title, "Clipboard text".into())
            }
            QueuePayload::ClipboardImage { mime, width, height } => {
                let detail = if *width > 0 && *height > 0 {
                    format!("{mime} · {width}×{height}")
                } else {
                    mime.clone()
                };
                ("Copied image".into(), detail)
            }
            QueuePayload::Link { url, title, .. } => {
                let display_title = title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(url.as_str())
                    .to_owned();
                (display_title, url.clone())
            }
            QueuePayload::HandoffDocument { file, .. } => (file.name.clone(), "Document handoff".into()),
            QueuePayload::Recording { file, markers } => {
                let detail = match markers.len() {
                    0 => "Voice recording".into(),
                    1 => "Voice recording · 1 marker".into(),
                    n => format!("Voice recording · {n} markers"),
                };
                (file.name.clone(), detail)
            }
            QueuePayload::TaskNotify { task } => {
                let detail = if task.active { "Task started".into() } else { "Task finished".into() };
                (task.title.clone(), detail)
            }
            QueuePayload::CameraRequest { mode, .. } => {
                let title = match mode {
                    CameraCaptureMode::Photo => "Take photo with phone".into(),
                    CameraCaptureMode::Scan => "Scan document with phone".into(),
                };
                (title, "Camera request".into())
            }
        }
    }
}

/// Lifecycle state of an item in the persistent send queue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum QueueStatus {
    Waiting,
    Sending,
    Failed { error: String },
    Expired { error: String },
}

impl QueueStatus {
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            QueueStatus::Waiting => "waiting",
            QueueStatus::Sending => "sending",
            QueueStatus::Failed { .. } => "failed",
            QueueStatus::Expired { .. } => "expired",
        }
    }
}

/// An item in the persistent outgoing send queue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub seq: i64,
    pub peer: DeviceId,
    pub peer_name: String,
    pub kind: QueueKind,
    pub status: QueueStatus,
    pub created_at: i64,
    pub expires_at: i64,
    pub attempts: u32,
    pub title: String,
    pub detail: String,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub files_total: u32,
    pub files_done: u32,
    pub files: Vec<QueuedFileSpec>,
}
