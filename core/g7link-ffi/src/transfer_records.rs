// SPDX-License-Identifier: MPL-2.0
//! Records of transfers, and of screenshots and recordings of a PC.

use g7link_core as core;

use crate::Result;

/// What a PC answered when asked for a screenshot or a recording of its screen
/// (`docs/protocol/pc-capture.md`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PcCaptureOutcome {
    /// The file is on its way: transfer `transfer` brings it.
    File { transfer: String, name: String },
    /// The recording started.
    Started,
    /// The PC doesn't let this phone see its screen (its `pc_mirror` toggle).
    Off,
    /// The PC is locked.
    Locked,
    /// Someone at the PC dismissed its screen-sharing dialog.
    Declined,
    /// The PC doesn't send files to this phone (its `files` toggle).
    FilesOff,
    /// The PC is already recording, or taking another screenshot.
    Busy,
    /// The PC can't capture its screen.
    Unsupported,
    /// There was no recording to stop.
    NotRecording,
    /// The PC isn't connected.
    Offline,
    /// Anything else; `reason` is for logs.
    Failed { reason: String },
}

impl From<core::PcCaptureError> for PcCaptureOutcome {
    fn from(err: core::PcCaptureError) -> Self {
        match err {
            core::PcCaptureError::Off => PcCaptureOutcome::Off,
            core::PcCaptureError::Locked => PcCaptureOutcome::Locked,
            core::PcCaptureError::Declined => PcCaptureOutcome::Declined,
            core::PcCaptureError::FilesOff => PcCaptureOutcome::FilesOff,
            core::PcCaptureError::Busy => PcCaptureOutcome::Busy,
            core::PcCaptureError::Unsupported => PcCaptureOutcome::Unsupported,
            core::PcCaptureError::NotRecording => PcCaptureOutcome::NotRecording,
            core::PcCaptureError::Offline => PcCaptureOutcome::Offline,
            core::PcCaptureError::Failed(reason) => PcCaptureOutcome::Failed { reason },
        }
    }
}

pub(crate) fn capture_file(answer: Result<core::PcCaptureResult, core::PcCaptureError>) -> PcCaptureOutcome {
    match answer {
        Ok(file) => PcCaptureOutcome::File { transfer: file.transfer, name: file.name },
        Err(err) => err.into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TransferDirection {
    Outgoing,
    Incoming,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TransferStatus {
    /// Incoming transfer waiting for the user to accept or decline (LocalSend).
    Requested,
    /// Waiting for the other device (to connect, or to continue).
    Waiting,
    Running,
    /// Manually paused by either side; partial files are kept on the receiver.
    Paused,
    /// `saved`: where received files are, one path per item in `names`:
    /// each file, and each sent folder (empty when
    /// sending).
    Done {
        saved: Vec<String>,
    },
    /// `reason`: "denied", "unreachable", "noSpace", "interrupted", "integrity"
    /// or "other".
    Failed {
        reason: String,
    },
    Cancelled,
}

/// A timestamped marker within a voice recording (docs/protocol/recorder.md).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecordingMarker {
    pub at_ms: u64,
    pub label: Option<String>,
}

/// A file transfer (docs/protocol/files.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct Transfer {
    pub id: String,
    /// The other device.
    pub device_id: String,
    pub direction: TransferDirection,
    /// What was sent: file and folder names, in order.
    pub names: Vec<String>,
    /// How many files that is (folders' files included).
    pub files: u32,
    pub total: u64,
    pub done: u64,
    pub status: TransferStatus,
    /// True when this transfer is a voice recording from the phone's recorder.
    pub recording: bool,
    /// Markers captured during the recording.
    pub markers: Vec<RecordingMarker>,
    /// True when the sender handed off a single document that should open with
    /// the default app once it arrives (`docs/protocol/files.md`).
    pub open_on_arrival: bool,
}

/// Never prints file names (protocol v1 §11).
impl std::fmt::Debug for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transfer").field("id", &self.id).field("status", &self.status).finish_non_exhaustive()
    }
}

/// A file to send.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FileToSend {
    /// An open, readable descriptor (Android: from a content URI). The core
    /// takes ownership and closes it.
    Fd {
        name: String,
        fd: i32,
        /// The folder it's in, when sending a folder: `/`-separated names,
        /// starting with the folder's own (`Trip/Day 1`).
        folder: Option<String>,
    },
    Path {
        name: String,
        path: String,
        folder: Option<String>,
    },
}
