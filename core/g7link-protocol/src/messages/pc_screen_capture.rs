// SPDX-License-Identifier: MPL-2.0
//! Screenshots and recordings of a PC (docs/protocol/pc-capture.md).

use serde::{Deserialize, Serialize};

use super::file_transfer::{is_valid_file_name, is_valid_transfer_id};

// ---- Screenshots and recordings of a PC (docs/protocol/pc-capture.md) ----

pub mod pc_capture {
    /// Offered by PCs that take screenshots and record their screen for a paired phone.
    pub const CAP: &str = "pc.capture";
    /// `msg` of a `denied` answer: the PC's `pc_mirror` toggle for the phone is off.
    pub const OFF: &str = "off";
    /// `msg` of a `denied` answer: the PC's session is locked.
    pub const LOCKED: &str = "locked";
    /// `msg` of a `denied` answer: the person at the PC dismissed its screen-sharing dialog.
    pub const DECLINED: &str = "declined";
    /// `msg` of a `denied` answer: the PC's `files` toggle for the phone is off, so the
    /// file can't go to it.
    pub const FILES_OFF: &str = "files_off";
    /// The longest recording, in seconds: the PC stops one there.
    pub const MAX_RECORD_SECS: u64 = 30 * 60;
}

/// The answer to `pc.capture.shot` and `pc.capture.record.stop`,
/// and the file in `pc.capture.record.ended`. The file itself comes as an ordinary
/// transfer (`docs/protocol/files.md`) with this ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcCaptureResult {
    /// The transfer's ID.
    pub transfer: String,
    /// The file's name.
    pub name: String,
}

impl PcCaptureResult {
    pub fn is_valid(&self) -> bool {
        is_valid_transfer_id(&self.transfer) && is_valid_file_name(&self.name)
    }
}

/// `pc.capture.record.ended`: the PC stopped a recording the phone started, on its
/// own (its user, a lock, the length limit). `file` is the recording on its way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcCaptureRecordEnded {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PcCaptureResult>,
}
