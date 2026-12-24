// SPDX-License-Identifier: MPL-2.0
//! Records of the outgoing send queue.

use g7link_core as core;

/// Kind of item in the persistent outgoing send queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiQueueKind {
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

impl From<core::QueueKind> for FfiQueueKind {
    fn from(k: core::QueueKind) -> Self {
        match k {
            core::QueueKind::Files => FfiQueueKind::Files,
            core::QueueKind::Folder => FfiQueueKind::Folder,
            core::QueueKind::Clipboard => FfiQueueKind::Clipboard,
            core::QueueKind::ClipboardImage => FfiQueueKind::ClipboardImage,
            core::QueueKind::Link => FfiQueueKind::Link,
            core::QueueKind::HandoffDocument => FfiQueueKind::HandoffDocument,
            core::QueueKind::Recording => FfiQueueKind::Recording,
            core::QueueKind::TaskNotify => FfiQueueKind::TaskNotify,
            core::QueueKind::CameraRequest => FfiQueueKind::CameraRequest,
        }
    }
}

/// Lifecycle state of an item in the persistent outgoing send queue.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiQueueStatus {
    Waiting,
    Sending,
    Failed { error: String },
    Expired { error: String },
}

impl From<core::QueueStatus> for FfiQueueStatus {
    fn from(s: core::QueueStatus) -> Self {
        match s {
            core::QueueStatus::Waiting => FfiQueueStatus::Waiting,
            core::QueueStatus::Sending => FfiQueueStatus::Sending,
            core::QueueStatus::Failed { error } => FfiQueueStatus::Failed { error },
            core::QueueStatus::Expired { error } => FfiQueueStatus::Expired { error },
        }
    }
}

/// Source or staged file metadata for a queued file, folder, handoff, or recording item.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiQueueFile {
    pub path: String,
    pub name: String,
    pub folder: Option<String>,
    pub size: u64,
    pub mtime_ms: i64,
    pub staged: bool,
}

impl From<core::QueuedFileSpec> for FfiQueueFile {
    fn from(f: core::QueuedFileSpec) -> Self {
        FfiQueueFile {
            path: f.path.to_string_lossy().into_owned(),
            name: f.name,
            folder: f.folder,
            size: f.size,
            mtime_ms: f.mtime_ms,
            staged: f.staged,
        }
    }
}

/// One item in the persistent outgoing send queue.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiQueueItem {
    pub id: String,
    pub seq: i64,
    pub device_id: String,
    pub device_name: String,
    pub kind: FfiQueueKind,
    pub status: FfiQueueStatus,
    pub created_at: i64,
    pub expires_at: i64,
    pub attempts: u32,
    pub title: String,
    pub detail: String,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub files_total: u32,
    pub files_done: u32,
    pub files: Vec<FfiQueueFile>,
}

impl From<core::QueueItem> for FfiQueueItem {
    fn from(i: core::QueueItem) -> Self {
        FfiQueueItem {
            id: i.id,
            seq: i.seq,
            device_id: i.peer.to_string(),
            device_name: i.peer_name,
            kind: i.kind.into(),
            status: i.status.into(),
            created_at: i.created_at,
            expires_at: i.expires_at,
            attempts: i.attempts,
            title: i.title,
            detail: i.detail,
            bytes_total: i.bytes_total,
            bytes_done: i.bytes_done,
            files_total: i.files_total,
            files_done: i.files_done,
            files: i.files.into_iter().map(Into::into).collect(),
        }
    }
}
