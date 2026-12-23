// SPDX-License-Identifier: MPL-2.0
//! The store's files on disk, and what it knows of them.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use super::codec::{Encoded, Kind};
use super::upload::random_hex;
use super::{ImageError, ImageInfo, MAX_META_FILE, MAX_PENDING, MAX_STORED, PENDING, PENDING_LIFE, Place};
use crate::api::{MAX_IMAGE_FILE, MAX_IMAGES, is_valid_image_id, is_valid_thread_id};
use crate::host::store::{atomic_write, now_ms};

/// A stored file's bytes (blocking), at most [`MAX_STORED`].
pub(super) fn read_bounded(path: &Path) -> Result<Vec<u8>, ImageError> {
    let file = File::open(path).map_err(|_| ImageError::NotFound)?;
    let mut bytes = Vec::new();
    file.take(u64::try_from(MAX_STORED).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ImageError::NotFound)?;
    if bytes.len() > MAX_STORED {
        return Err(ImageError::TooLarge);
    }
    Ok(bytes)
}

/// The `<id>.json` beside each image.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Meta {
    pub(super) name: String,
    pub(super) bytes: u32,
    pub(super) w: u16,
    pub(super) h: u16,
    pub(super) kind: Kind,
    pub(super) created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) owner: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Held {
    pub(super) meta: Meta,
    /// [`PENDING`] or a thread id.
    pub(super) dir: String,
}

#[derive(Debug, Default)]
pub(super) struct State {
    pub(super) images: HashMap<String, Held>,
    pub(super) total: u64,
}

#[derive(Debug)]
pub(super) struct Inner {
    pub(super) root: PathBuf,
    pub(super) cap: u64,
    /// Folders `image.add_path` never opens anything in.
    pub(super) refused: Vec<PathBuf>,
    pub(super) state: Mutex<State>,
    /// One decode at a time: each may hold 64 MiB of pixels and more to scale them.
    pub(super) intake: Arc<Semaphore>,
    pub(super) thumbs: Arc<Semaphore>,
}

pub(super) fn private_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

fn read_meta(path: &Path) -> Option<Meta> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_META_FILE).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// What is on disk: images with their sidecars. Stale temporary files, and
/// pending images without a readable sidecar, are removed.
pub(super) fn scan(root: &Path) -> State {
    let mut state = State::default();
    let Ok(dirs) = fs::read_dir(root) else { return state };
    for dir in dirs.flatten() {
        let Ok(dir_name) = dir.file_name().into_string() else { continue };
        if (dir_name != PENDING && !is_valid_thread_id(&dir_name))
            || !dir.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let dir_path = dir.path();
        let Ok(files) = fs::read_dir(&dir_path) else { continue };
        let mut images: Vec<(String, Kind, u64, u64)> = Vec::new();
        let mut sidecars: Vec<String> = Vec::new();
        for file in files.flatten() {
            let Ok(name) = file.file_name().into_string() else { continue };
            let Ok(meta) = file.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            if name.starts_with('.') {
                let _ = fs::remove_file(file.path());
                continue;
            }
            let Some((id, ext)) = name.split_once('.') else { continue };
            if !is_valid_image_id(id) {
                continue;
            }
            if ext == "json" {
                sidecars.push(id.to_owned());
            } else if let Some(kind) = Kind::from_ext(ext) {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
                images.push((id.to_owned(), kind, meta.len(), modified));
            }
        }
        for (id, kind, size, modified) in images {
            let meta = read_meta(&dir_path.join(format!("{id}.json"))).filter(|m| m.kind == kind);
            let meta = match (meta, dir_name == PENDING) {
                (Some(meta), _) => meta,
                (None, true) => {
                    let _ = fs::remove_file(dir_path.join(format!("{id}.{}", kind.ext())));
                    continue;
                }
                (None, false) => Meta {
                    name: format!("image.{}", kind.ext()),
                    bytes: u32::try_from(size).unwrap_or(u32::MAX),
                    w: 0,
                    h: 0,
                    kind,
                    created_ms: modified,
                    owner: None,
                },
            };
            state.total += size;
            sidecars.retain(|s| s != &id);
            state.images.insert(
                id,
                Held {
                    meta: Meta { bytes: u32::try_from(size).unwrap_or(u32::MAX), ..meta },
                    dir: dir_name.clone(),
                },
            );
        }
        for orphan in sidecars {
            let _ = fs::remove_file(dir_path.join(format!("{orphan}.json")));
        }
    }
    state
}

pub(super) fn info_of(id: &str, held: &Held) -> ImageInfo {
    ImageInfo {
        id: id.to_owned(),
        name: held.meta.name.clone(),
        bytes: held.meta.bytes,
        w: held.meta.w,
        h: held.meta.h,
        kind: held.meta.kind,
        created_ms: held.meta.created_ms,
        place: if held.dir == PENDING {
            Place::Pending { owner: held.meta.owner.clone().unwrap_or_default() }
        } else {
            Place::Thread(held.dir.clone())
        },
    }
}

impl Inner {
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn file(&self, dir: &str, id: &str, kind: Kind) -> PathBuf {
        self.root.join(dir).join(format!("{id}.{}", kind.ext()))
    }

    pub(super) fn sidecar(&self, dir: &str, id: &str) -> PathBuf {
        self.root.join(dir).join(format!("{id}.json"))
    }

    /// Removes an image's files (blocking). The caller already dropped it
    /// from the state.
    pub(super) fn remove_files(&self, id: &str, held: &Held) {
        let _ = fs::remove_file(self.file(&held.dir, id, held.meta.kind));
        let _ = fs::remove_file(self.sidecar(&held.dir, id));
    }

    /// Takes out pending images older than [`PENDING_LIFE`]; returns them for removal.
    pub(super) fn take_expired(state: &mut State, now: u64) -> Vec<(String, Held)> {
        let life = u64::try_from(PENDING_LIFE.as_millis()).unwrap_or(u64::MAX);
        let expired: Vec<String> = state
            .images
            .iter()
            .filter(|(_, h)| h.dir == PENDING && now.saturating_sub(h.meta.created_ms) >= life)
            .map(|(id, _)| id.clone())
            .collect();
        Self::take(state, expired)
    }

    pub(super) fn take(state: &mut State, ids: Vec<String>) -> Vec<(String, Held)> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(held) = state.images.remove(&id) {
                state.total = state.total.saturating_sub(u64::from(held.meta.bytes));
                out.push((id, held));
            }
        }
        out
    }

    /// Makes room for `size` more bytes and one more pending image by taking
    /// out the oldest pending images; `Full` when that isn't enough.
    fn make_room(&self, state: &mut State, size: u64) -> Result<Vec<(String, Held)>, ImageError> {
        let mut pending: Vec<(u64, String, u64)> = state
            .images
            .iter()
            .filter(|(_, h)| h.dir == PENDING)
            .map(|(id, h)| (h.meta.created_ms, id.clone(), u64::from(h.meta.bytes)))
            .collect();
        pending.sort();
        let mut count = pending.len();
        let mut total = state.total;
        let mut out = Vec::new();
        for (_, id, bytes) in pending {
            if total.saturating_add(size) <= self.cap && count < MAX_PENDING {
                break;
            }
            total = total.saturating_sub(bytes);
            count -= 1;
            out.push(id);
        }
        if total.saturating_add(size) > self.cap {
            return Err(ImageError::Full);
        }
        Ok(Self::take(state, out))
    }

    /// Stores an encoded image as pending for `owner` (blocking).
    pub(super) fn put_pending(
        &self,
        name: String,
        owner: String,
        encoded: Encoded,
    ) -> Result<ImageInfo, ImageError> {
        let size = u64::try_from(encoded.data.len()).map_err(|_| ImageError::TooLarge)?;
        let meta = Meta {
            name,
            bytes: u32::try_from(size).map_err(|_| ImageError::TooLarge)?,
            w: u16::try_from(encoded.w).map_err(|_| ImageError::TooLarge)?,
            h: u16::try_from(encoded.h).map_err(|_| ImageError::TooLarge)?,
            kind: encoded.kind,
            created_ms: now_ms(),
            owner: Some(owner),
        };
        let (reserved, gone) = {
            let mut state = self.state();
            let mut gone = Self::take_expired(&mut state, meta.created_ms);
            let reserved = self.make_room(&mut state, size).map(|more| {
                gone.extend(more);
                // Counted now so a concurrent intake can't pass the cap.
                state.total += size;
                let mut id = random_hex(16);
                while state.images.contains_key(&id) {
                    id = random_hex(16);
                }
                id
            });
            (reserved, gone)
        };
        for (old, held) in &gone {
            self.remove_files(old, held);
        }
        let id = reserved?;
        let written = self.write_pending(&id, &meta, &encoded.data);
        let mut state = self.state();
        match written {
            Ok(()) => {
                let held = Held { meta, dir: PENDING.to_owned() };
                let info = info_of(&id, &held);
                state.images.insert(id, held);
                Ok(info)
            }
            Err(e) => {
                state.total = state.total.saturating_sub(size);
                tracing::warn!("couldn't store an image: {e}");
                Err(ImageError::Internal)
            }
        }
    }

    fn write_pending(&self, id: &str, meta: &Meta, data: &[u8]) -> io::Result<()> {
        let dir = self.root.join(PENDING);
        private_dir(&dir)?;
        let path = self.file(PENDING, id, meta.kind);
        let result = (|| {
            let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
            file.write_all(data)?;
            file.sync_all()?;
            let json = serde_json::to_vec(meta).map_err(io::Error::other)?;
            atomic_write(&self.sidecar(PENDING, id), &json)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&path);
        }
        result
    }

    /// Opens a file a PC client picked (blocking): never a path in an agent's
    /// configuration folder or a hidden file, never anything but a regular
    /// file, and never more than [`MAX_IMAGE_FILE`] bytes read.
    pub(super) fn read_picked(&self, path: &Path) -> Result<Vec<u8>, ImageError> {
        if !path.is_absolute() {
            return Err(ImageError::NotAllowed);
        }
        let real = fs::canonicalize(path).map_err(|_| ImageError::Unreadable)?;
        let hidden = real.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
        // Resolved now: a folder created after the host started counts too.
        let refused = |root: &PathBuf| {
            real.starts_with(root) || fs::canonicalize(root).is_ok_and(|r| real.starts_with(r))
        };
        if hidden || self.refused.iter().any(refused) {
            return Err(ImageError::NotAllowed);
        }
        use rustix::fs::{Mode, OFlags};
        // Non-blocking, so a FIFO can't hold the open; no link at the end.
        let fd = rustix::fs::open(
            real.as_path(),
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NOFOLLOW,
            Mode::empty(),
        )
        .map_err(|_| ImageError::Unreadable)?;
        let file = File::from(fd);
        let meta = file.metadata().map_err(|_| ImageError::Unreadable)?;
        if !meta.is_file() {
            return Err(ImageError::NotAnImage);
        }
        if meta.len() > MAX_IMAGE_FILE {
            return Err(ImageError::TooLarge);
        }
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
        file.take(MAX_IMAGE_FILE + 1).read_to_end(&mut bytes).map_err(|_| ImageError::Unreadable)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_IMAGE_FILE {
            return Err(ImageError::TooLarge);
        }
        Ok(bytes)
    }

    /// The stored bytes of an image (blocking), bounded.
    pub(super) fn read_stored(&self, id: &str, held: &Held) -> Result<Vec<u8>, ImageError> {
        read_bounded(&self.file(&held.dir, id, held.meta.kind))
    }

    pub(super) fn claim(
        &self,
        ids: &[String],
        owner: Option<&str>,
        thread_id: &str,
    ) -> Result<Vec<ImageInfo>, ImageError> {
        let mut state = self.state();
        for id in ids {
            let held = state.images.get(id).ok_or(ImageError::NotFound)?;
            let usable = if held.dir == PENDING {
                owner.is_none_or(|o| held.meta.owner.as_deref() == Some(o))
            } else {
                held.dir == thread_id
            };
            if !usable {
                return Err(ImageError::NotFound);
            }
        }
        let to_move: Vec<&String> =
            ids.iter().filter(|id| state.images.get(*id).is_some_and(|h| h.dir == PENDING)).collect();
        if !to_move.is_empty() {
            private_dir(&self.root.join(thread_id)).map_err(|_| ImageError::Internal)?;
        }
        let mut moved: Vec<(&String, Kind)> = Vec::new();
        let mut failed = false;
        for id in &to_move {
            let Some(kind) = state.images.get(*id).map(|h| h.meta.kind) else { continue };
            let image = fs::rename(self.file(PENDING, id, kind), self.file(thread_id, id, kind));
            if image.is_err() {
                failed = true;
                break;
            }
            if fs::rename(self.sidecar(PENDING, id), self.sidecar(thread_id, id)).is_err() {
                let _ = fs::rename(self.file(thread_id, id, kind), self.file(PENDING, id, kind));
                failed = true;
                break;
            }
            moved.push((id, kind));
        }
        if failed {
            for (id, kind) in moved {
                let _ = fs::rename(self.file(thread_id, id, kind), self.file(PENDING, id, kind));
                let _ = fs::rename(self.sidecar(thread_id, id), self.sidecar(PENDING, id));
            }
            return Err(ImageError::Internal);
        }
        for id in &to_move {
            if let Some(held) = state.images.get_mut(*id) {
                held.dir = thread_id.to_owned();
            }
        }
        Ok(ids.iter().filter_map(|id| state.images.get(id).map(|h| info_of(id, h))).collect())
    }
}

pub(super) fn check_ids(ids: &[String]) -> Result<(), ImageError> {
    if ids.len() > MAX_IMAGES {
        return Err(ImageError::BadRequest("A message can carry up to 4 images."));
    }
    for (i, id) in ids.iter().enumerate() {
        if !is_valid_image_id(id) {
            return Err(ImageError::BadRequest("That isn't an image id."));
        }
        if ids[..i].contains(id) {
            return Err(ImageError::BadRequest("The same image is there twice."));
        }
    }
    Ok(())
}
