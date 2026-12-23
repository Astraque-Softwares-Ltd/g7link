// SPDX-License-Identifier: MPL-2.0
//! Phone storage in the PC's file manager (`docs/protocol/storage.md`).
//!
//! A phone that offers `storage.read` / `storage.write` lets a paired PC
//! (while the `storage` per-device toggle is on) list directories, read file
//! ranges on a dedicated stream, upload files with resume on a dedicated
//! stream, and create folders, rename and delete entries.

mod client;
mod folder;
mod serve;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub use g7link_protocol::messages::{
    StorageChanged, StorageDelete, StorageEntries, StorageEntry, StorageExpect, StorageList, StorageMkdir,
    StorageRead, StorageReadMeta, StorageRename, StorageStamp, StorageWriteAccept, StorageWriteDone,
    StorageWriteOffer, is_valid_storage_dir_path, is_valid_storage_id, is_valid_storage_name,
    is_valid_storage_path,
    storage::{MOUNT as STORAGE_MOUNT, READ as STORAGE_READ, WRITE as STORAGE_WRITE},
};
use g7link_protocol::{DeviceId, Envelope, ErrorCode, messages::types};

use crate::{NodeEvent, Platform, Result, node::Shared, transfer::FileSource};

pub(crate) use client::{delete, list, mkdir, new_upload_id, open_read_stream, rename, write_with_id};
pub use folder::FolderStorage;
pub(crate) use serve::{handle, serve_read, serve_write};

/// Per-device toggle name (off by default on the phone).
pub const TOGGLE: &str = "storage";

/// Per-device toggle name for away-mode / relay file access (off by default).
pub const REMOTE_FILES_TOGGLE: &str = "remote_files";

const STREAM_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK_SIZE: usize = 64 * 1024;
const MAX_OPEN_FOLDERS_PER_PEER: usize = 256;
const CHANGED_DEBOUNCE: Duration = Duration::from_millis(250);

/// Why a phone storage operation failed on the platform side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    NotFound,
    Denied,
    Invalid(String),
    NoSpace,
    /// What's there isn't what was expected.
    Conflict,
    Unsupported,
    Failed(String),
}

impl StorageError {
    pub fn into_code_and_msg(self) -> (ErrorCode, String) {
        match self {
            StorageError::NotFound => (ErrorCode::NotFound, "not found".into()),
            StorageError::Denied => (ErrorCode::Denied, "access denied".into()),
            StorageError::Invalid(m) => (ErrorCode::BadMessage, m),
            StorageError::NoSpace => (ErrorCode::Busy, "not enough space".into()),
            StorageError::Conflict => (ErrorCode::Conflict, "it changed in the meantime".into()),
            StorageError::Unsupported => (ErrorCode::Unsupported, "storage not available".into()),
            StorageError::Failed(m) => (ErrorCode::Internal, m),
        }
    }
}

/// What a folder holds (`storage.list`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorageListing {
    pub entries: Vec<StorageEntry>,
    /// Something in the folder couldn't be read and isn't in `entries`. It may
    /// still be there: what's missing here isn't known to be deleted.
    pub incomplete: bool,
}

/// An opened file on the phone ready for ranged reading (`storage.read`).
#[derive(Debug)]
pub struct StorageReadFile {
    pub source: FileSource,
    pub size: u64,
    /// Last-modified time in Unix milliseconds.
    pub modified: i64,
}

/// Per-node state for the storage service: one-time prompt tracking, folders
/// each connected PC has listed, and debounce timestamps for `storage.changed`.
#[derive(Debug, Default)]
pub(crate) struct StorageState {
    prompted: HashSet<DeviceId>,
    open_folders: HashMap<DeviceId, HashSet<String>>,
    last_changed: HashMap<(DeviceId, String), Instant>,
}

impl StorageState {
    pub fn mark_prompted(&mut self, peer: DeviceId) -> bool {
        self.prompted.insert(peer)
    }

    pub fn clear_prompted(&mut self, peer: &DeviceId) {
        self.prompted.remove(peer);
    }

    pub fn record_open_folder(&mut self, peer: DeviceId, path: &str) {
        let set = self.open_folders.entry(peer).or_default();
        // At the cap one folder makes room, rather than every watched one going quiet.
        if set.len() >= MAX_OPEN_FOLDERS_PER_PEER
            && !set.contains(path)
            && let Some(evicted) = set.iter().next().cloned()
        {
            set.remove(&evicted);
        }
        set.insert(path.to_owned());
    }

    pub fn open_folders_all(&self) -> Vec<String> {
        let mut out: HashSet<String> = HashSet::new();
        for set in self.open_folders.values() {
            for p in set {
                out.insert(p.clone());
            }
        }
        let mut v: Vec<String> = out.into_iter().collect();
        v.sort();
        v
    }

    pub fn peers_watching(&mut self, path: &str, now: Instant) -> Vec<DeviceId> {
        let mut peers = Vec::new();
        for (peer, folders) in &self.open_folders {
            if folders.contains(path) {
                let key = (*peer, path.to_owned());
                let should_send = self
                    .last_changed
                    .get(&key)
                    .is_none_or(|prev| now.saturating_duration_since(*prev) >= CHANGED_DEBOUNCE);
                if should_send {
                    self.last_changed.insert(key, now);
                    peers.push(*peer);
                }
            }
        }
        peers
    }

    pub fn remove_peer(&mut self, peer: &DeviceId) {
        self.prompted.remove(peer);
        self.open_folders.remove(peer);
        self.last_changed.retain(|(p, _), _| p != peer);
    }
}

fn peer_offers(shared: &Shared, peer: &DeviceId, cap: &str) -> Result<bool> {
    Ok(shared.store.get_peer(peer)?.is_some_and(|p| p.caps.contains(cap)))
}

/// Checks if the client user explicitly turned `storage` (a PC browsing a
/// phone) or `remote_files` (over Relay) off for `peer`.
fn pc_allows(shared: &Shared, peer: &DeviceId) -> Result<bool> {
    let toggles = shared.store.toggles(peer)?;
    // A PC's `storage` toggle is "browse that phone here"; a phone's is "let
    // that PC browse me", which says nothing about browsing the PC.
    if !serves_phone_storage(shared) && toggles.get(TOGGLE).copied() == Some(false) {
        return Ok(false);
    }
    if shared.session(peer).is_some_and(|s| s.path() == crate::ConnectionPath::Relay)
        && toggles.get(REMOTE_FILES_TOGGLE).copied() == Some(false)
    {
        return Ok(false);
    }
    Ok(true)
}

fn check_phone_allowed(
    shared: &Shared,
    peer: &DeviceId,
    cap: &str,
) -> std::result::Result<(), (ErrorCode, String)> {
    if !shared.we_offer(cap) {
        return Err((ErrorCode::Unsupported, format!("{cap} is not offered by this device")));
    }
    // The `storage` toggle is a phone's "let this PC browse my storage". On a
    // PC the same toggle means the opposite way (browse that phone here), so
    // it doesn't gate the PC's own folders: the app's "share this PC's
    // folders" setting does (`Platform::storage_list` and friends refuse).
    if serves_phone_storage(shared) && !shared.toggle_on(peer, TOGGLE) {
        let first_time = shared.storage.lock().unwrap_or_else(|e| e.into_inner()).mark_prompted(*peer);
        if first_time {
            shared.emit(NodeEvent::StorageRequested { device: *peer });
        }
        return Err((ErrorCode::Denied, "storage access is turned off for this device".into()));
    }
    if shared.session(peer).is_some_and(|s| s.path() == crate::ConnectionPath::Relay)
        && !shared.toggle_on(peer, REMOTE_FILES_TOGGLE)
    {
        return Err((
            ErrorCode::Denied,
            "remote file access over away mode is turned off for this device".into(),
        ));
    }
    Ok(())
}

/// Whether this device is a phone or tablet, sharing its own storage.
fn serves_phone_storage(shared: &Shared) -> bool {
    matches!(
        shared.local.read().unwrap_or_else(|e| e.into_inner()).device.kind,
        g7link_protocol::messages::DeviceKind::Phone | g7link_protocol::messages::DeviceKind::Tablet
    )
}

/// What `platform` lists at `path`, if anything is there.
pub(crate) fn entry_at<P: Platform + ?Sized>(
    platform: &P,
    path: &str,
) -> std::result::Result<Option<StorageEntry>, StorageError> {
    let listing = match platform.storage_listing(parent_dir_of(path)) {
        Ok(listing) => listing,
        // No folder, so nothing in it.
        Err(StorageError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    match listing.entries.into_iter().find(|entry| entry.name == name) {
        None if listing.incomplete => Err(StorageError::Failed("couldn't read what's there".into())),
        found => Ok(found),
    }
}

fn parent_dir_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(idx) => &path[..idx],
        None => "",
    }
}

/// Notifies connected PCs that have `path` open that its contents changed.
pub(crate) async fn notify_changed(shared: &Arc<Shared>, path: String) {
    if !is_valid_storage_dir_path(&path) {
        return;
    }
    let peers = {
        let mut st = shared.storage.lock().unwrap_or_else(|e| e.into_inner());
        st.peers_watching(&path, Instant::now())
    };
    if peers.is_empty() {
        return;
    }
    let Ok(env) = Envelope::new(types::STORAGE_CHANGED, &StorageChanged { path }) else {
        return;
    };
    for peer in peers {
        if shared.toggle_on(&peer, TOGGLE)
            && let Some(session) = shared.session(&peer)
        {
            if session.path() == crate::ConnectionPath::Relay && !shared.toggle_on(&peer, REMOTE_FILES_TOGGLE)
            {
                continue;
            }
            let _ = session.send(env.clone()).await;
        }
    }
}

async fn notify_parent_changed(shared: &Arc<Shared>, path: &str) {
    notify_changed(shared, parent_dir_of(path).to_owned()).await;
}

#[cfg(test)]
mod tests;
