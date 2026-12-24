// SPDX-License-Identifier: MPL-2.0
//! Records of phone storage and watched files.

use g7link_core as core;

use crate::transfer_records::FileToSend;

/// Play on phone: a video file a PC offers for the phone to play itself
/// (`docs/protocol/media.md` §4), read with `watch_file_read`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WatchFileOffer {
    /// Its file name, for the player to tell the format by.
    pub name: String,
    pub size: u64,
    /// Where the PC had got to, milliseconds.
    pub position_ms: u64,
}

/// Bytes of an offered file (`watch_file_read`), and the file's size.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WatchFileChunk {
    pub size: u64,
    pub data: Vec<u8>,
}

/// One file or folder returned by `list_remote_storage` (`storage.list`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteStorageEntry {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub size: u64,
    pub modified: i64,
}

/// One file or folder in a phone directory listing (`docs/protocol/storage.md`).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct StorageEntry {
    pub name: String,
    pub size: u64,
    /// Unix milliseconds.
    pub modified: i64,
    pub is_dir: bool,
}

/// What a folder in this phone's storage holds (`storage.list`).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct StorageListing {
    pub entries: Vec<StorageEntry>,
    /// Something in the folder couldn't be read and isn't in `entries`, though
    /// it may still be there. A PC then deletes nothing of its own for it.
    pub incomplete: bool,
}

/// An opened file on this phone ready for ranged reading (`storage.read`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StorageReadFile {
    pub source: FileToSend,
    pub size: u64,
    /// Unix milliseconds.
    pub modified: i64,
}

/// What a PC expects at a path in this phone's storage when it writes or
/// deletes there: `file`, or nothing when that's null.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct StorageExpect {
    pub file: Option<StorageStamp>,
}

/// What tells one state of a file from another, as in its [`StorageEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct StorageStamp {
    pub size: u64,
    /// Unix milliseconds, never negative; 0 when the time wasn't known.
    pub modified: i64,
}

impl From<core::StorageExpect> for StorageExpect {
    fn from(expect: core::StorageExpect) -> Self {
        let file = expect.file.map(|file| StorageStamp { size: file.size, modified: file.modified });
        StorageExpect { file }
    }
}

/// Result of writing a file into this phone's storage (`storage.write`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StorageWriteDone {
    pub size: u64,
    /// Unix milliseconds.
    pub modified: i64,
}
