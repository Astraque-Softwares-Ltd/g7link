// SPDX-License-Identifier: MPL-2.0
//! Images attached to messages (§Q4.5).
//!
//! Every image is typed by its first bytes, decoded with the limits set in
//! the decoder (12,000 px a side, 64 MiB decoded), scaled to at most 2,048 px
//! and encoded again, so nothing of the source's metadata (EXIF, GPS, colour
//! profiles, text chunks) is kept and the original bytes are never stored.
//!
//! The store: `<data dir>/images/<thread id or "pending">/<id>.<png|jpg>`,
//! each with a `<id>.json` beside it holding its name, size and owner. Files
//! 0600, directories 0700. Pending images are swept after 24 hours; the total
//! is capped at 512 MiB (the oldest pending images go first, then intake is
//! refused).

mod codec;
mod files;
mod upload;

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use data_encoding::BASE64;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::api::{
    ErrorCode, IMAGE_UPLOAD_IDLE_MS, ImageReadResult, ImageRef, MAX_IMAGE_FILE, MAX_THUMB_SIDE, RpcError,
    is_valid_image_id, is_valid_thread_id,
};
use crate::host::store::{atomic_write, now_ms};
use files::{Inner, Meta, check_ids, info_of, private_dir, read_bounded, scan};
use upload::{clean_name, valid_owner};

pub use codec::{Encoded, Kind, Source, reencode, sniff, thumbnail};
pub use upload::Upload;

/// An upload idle this long is dropped.
pub const UPLOAD_IDLE: Duration = Duration::from_millis(IMAGE_UPLOAD_IDLE_MS);
/// What the decoder may allocate, the decoded pixels included.
pub const MAX_DECODED: u64 = 64 * 1024 * 1024;
/// The longest side of a stored image.
pub const OUT_SIDE: u32 = 2048;
/// A PNG stays PNG below this, else it becomes a JPEG.
pub const PNG_KEEP: usize = 2 * 1024 * 1024;
pub const JPEG_QUALITY: u8 = 85;
/// A stored image larger than this is refused.
pub const MAX_STORED: usize = 5 * 1024 * 1024;
/// Everything stored, at most.
pub const STORE_CAP: u64 = 512 * 1024 * 1024;
/// Pending images kept at most; the oldest go first.
pub const MAX_PENDING: usize = 200;
/// A pending image no message took is removed after this.
pub const PENDING_LIFE: Duration = Duration::from_secs(24 * 60 * 60);
/// A path `image.add_path` takes, in bytes.
pub const MAX_ADD_PATH: usize = 4096;

const PENDING: &str = "pending";
const MAX_OWNER: usize = 128;
const MAX_META_FILE: u64 = 4096;
const MIN_THUMB_SIDE: u32 = 16;

// ---- Errors ----

/// Why an image was refused. Each becomes an [`RpcError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// Not PNG, JPEG, GIF or WebP by its content, not a regular file, or it
    /// doesn't decode.
    NotAnImage,
    /// Over a limit: the file, the pixels, the decoded size or the result.
    TooLarge,
    /// The file can't be opened or read.
    Unreadable,
    /// A path the host never opens (relative, hidden, or in an agent's own
    /// configuration folder).
    NotAllowed,
    /// No such image, or not one this request may use.
    NotFound,
    /// A malformed id, count or upload step.
    BadRequest(&'static str),
    /// The store is full of images that are in use.
    Full,
    /// Writing the store failed.
    Internal,
}

impl ImageError {
    pub fn message(self) -> &'static str {
        match self {
            Self::NotAnImage => "That isn't an image G7 can send.",
            Self::TooLarge => "That image is too large.",
            Self::Unreadable => "That file can't be read.",
            Self::NotAllowed => "G7 doesn't open that file.",
            Self::NotFound => "That image isn't there any more.",
            Self::BadRequest(message) => message,
            Self::Full => "There's no room for more images. Remove some threads first.",
            Self::Internal => "Couldn't store the image.",
        }
    }

    pub fn code(self) -> ErrorCode {
        match self {
            Self::NotAnImage | Self::TooLarge | Self::Unreadable | Self::BadRequest(_) => {
                ErrorCode::BadRequest
            }
            Self::NotAllowed => ErrorCode::Denied,
            Self::NotFound => ErrorCode::NotFound,
            Self::Full => ErrorCode::Limit,
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ImageError {}

impl From<ImageError> for RpcError {
    fn from(e: ImageError) -> Self {
        RpcError::new(e.code(), e.message())
    }
}

fn from_image(e: image::ImageError) -> ImageError {
    match e {
        image::ImageError::Limits(_) => ImageError::TooLarge,
        _ => ImageError::NotAnImage,
    }
}

// ---- The store ----

/// Where an image is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Added, not yet sent; usable by `owner` only.
    Pending { owner: String },
    /// Sent (or queued) in this thread.
    Thread(String),
}

/// A stored image, as the host reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub id: String,
    pub name: String,
    pub bytes: u32,
    pub w: u16,
    pub h: u16,
    pub kind: Kind,
    pub created_ms: u64,
    pub place: Place,
}

impl ImageInfo {
    /// As messages, queues and drafts list it.
    pub fn image_ref(&self) -> ImageRef {
        ImageRef { id: self.id.clone(), name: self.name.clone(), bytes: self.bytes, w: self.w, h: self.h }
    }
}

/// A stored image file of a message, for the agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub path: PathBuf,
    /// `"image/png"` or `"image/jpeg"`.
    pub media_type: &'static str,
}

/// Claude's content block for an image, before the text block of the `user` line.
pub fn claude_block(media_type: &str, bytes: &[u8]) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": BASE64.encode(bytes)}})
}

/// Codex's input for an image, before the text input.
pub fn codex_input(path: &str) -> Value {
    json!({"type": "localImage", "path": path})
}

/// The host's image store. Its methods run their file work on the blocking pool.
#[derive(Debug, Clone)]
pub struct ImageStore {
    inner: Arc<Inner>,
}

impl ImageStore {
    /// Opens the store at `root` (blocking: it reads the directory once).
    /// `refused`: folders `image.add_path` never opens anything in, such as
    /// the agents' own configuration folders and the keyrings.
    pub fn open(root: PathBuf, refused: Vec<PathBuf>) -> io::Result<ImageStore> {
        Self::open_with_cap(root, refused, STORE_CAP)
    }

    /// [`ImageStore::open`] with another total cap (tests).
    pub fn open_with_cap(root: PathBuf, refused: Vec<PathBuf>, cap: u64) -> io::Result<ImageStore> {
        private_dir(&root)?;
        let mut state = scan(&root);
        let expired = Inner::take_expired(&mut state, now_ms());
        let inner = Inner {
            root,
            cap,
            refused,
            state: Mutex::new(state),
            intake: Arc::new(Semaphore::new(1)),
            thumbs: Arc::new(Semaphore::new(2)),
        };
        for (id, held) in &expired {
            inner.remove_files(id, held);
        }
        Ok(ImageStore { inner: Arc::new(inner) })
    }

    async fn blocking<T: Send + 'static>(
        &self,
        permits: Option<&Arc<Semaphore>>,
        job: impl FnOnce(&Inner) -> Result<T, ImageError> + Send + 'static,
    ) -> Result<T, ImageError> {
        let permit = match permits {
            Some(semaphore) => {
                Some(semaphore.clone().acquire_owned().await.map_err(|_| ImageError::Internal)?)
            }
            None => None,
        };
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            let result = job(&inner);
            drop(permit);
            result
        })
        .await
        .map_err(|_| ImageError::Internal)?
    }

    /// `image.add_path`: a file on this PC, for PC clients only.
    pub async fn add_path(&self, path: &str, owner: &str) -> Result<ImageInfo, ImageError> {
        if path.len() > MAX_ADD_PATH || path.contains('\0') {
            return Err(ImageError::BadRequest("That path is too long."));
        }
        if !valid_owner(owner) {
            return Err(ImageError::BadRequest("Bad owner."));
        }
        let path = PathBuf::from(path);
        let owner = owner.to_owned();
        let intake = self.inner.intake.clone();
        self.blocking(Some(&intake), move |inner| {
            let bytes = inner.read_picked(&path)?;
            let name =
                clean_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            let encoded = reencode(&bytes)?;
            drop(bytes);
            inner.put_pending(name, owner, encoded)
        })
        .await
    }

    /// An image whose bytes arrived another way (an [`Upload`]).
    pub async fn add_bytes(&self, name: &str, bytes: Vec<u8>, owner: &str) -> Result<ImageInfo, ImageError> {
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_IMAGE_FILE {
            return Err(ImageError::TooLarge);
        }
        if !valid_owner(owner) {
            return Err(ImageError::BadRequest("Bad owner."));
        }
        let name = clean_name(name);
        let owner = owner.to_owned();
        let intake = self.inner.intake.clone();
        self.blocking(Some(&intake), move |inner| {
            let encoded = reencode(&bytes)?;
            drop(bytes);
            inner.put_pending(name, owner, encoded)
        })
        .await
    }

    pub fn info(&self, id: &str) -> Option<ImageInfo> {
        if !is_valid_image_id(id) {
            return None;
        }
        self.inner.state().images.get(id).map(|h| info_of(id, h))
    }

    /// The stored file (for Codex's `localImage`).
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        if !is_valid_image_id(id) {
            return None;
        }
        self.inner.state().images.get(id).map(|h| self.inner.file(&h.dir, id, h.meta.kind))
    }

    /// Moves pending images into `thread_id` for a message (or a queued one).
    /// Each must be pending for `owner` (any owner when `None`), or already in
    /// that thread. Nothing moves unless all can.
    pub async fn claim(
        &self,
        ids: &[String],
        owner: Option<&str>,
        thread_id: &str,
    ) -> Result<Vec<ImageInfo>, ImageError> {
        check_ids(ids)?;
        if !is_valid_thread_id(thread_id) {
            return Err(ImageError::BadRequest("That isn't a thread id."));
        }
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = ids.to_vec();
        let owner = owner.map(str::to_owned);
        let thread_id = thread_id.to_owned();
        self.blocking(None, move |inner| inner.claim(&ids, owner.as_deref(), &thread_id)).await
    }

    /// Makes a pending image of `from` one of `to` (a phone's photo G7 Link
    /// took for the launcher). `NotFound` unless it is pending for `from`.
    pub async fn give(&self, id: &str, from: &str, to: &str) -> Result<ImageInfo, ImageError> {
        if !is_valid_image_id(id) {
            return Err(ImageError::NotFound);
        }
        if !valid_owner(to) {
            return Err(ImageError::BadRequest("Bad owner."));
        }
        let (id, from, to) = (id.to_owned(), from.to_owned(), to.to_owned());
        self.blocking(None, move |inner| {
            let mut state = inner.state();
            let held = state
                .images
                .get_mut(&id)
                .filter(|h| h.dir == PENDING && h.meta.owner.as_deref() == Some(from.as_str()))
                .ok_or(ImageError::NotFound)?;
            let meta = Meta { owner: Some(to), ..held.meta.clone() };
            let json = serde_json::to_vec(&meta).map_err(|_| ImageError::Internal)?;
            atomic_write(&inner.sidecar(PENDING, &id), &json).map_err(|_| ImageError::Internal)?;
            held.meta = meta;
            Ok(info_of(&id, held))
        })
        .await
    }

    /// `image.drop`: removes a pending image of `owner` (any owner when `None`).
    pub async fn drop_pending(&self, id: &str, owner: Option<&str>) -> Result<(), ImageError> {
        if !is_valid_image_id(id) {
            return Err(ImageError::NotFound);
        }
        let id = id.to_owned();
        let owner = owner.map(str::to_owned);
        self.blocking(None, move |inner| {
            let held = {
                let mut state = inner.state();
                let usable = state.images.get(&id).is_some_and(|h| {
                    h.dir == PENDING && owner.as_deref().is_none_or(|o| h.meta.owner.as_deref() == Some(o))
                });
                if !usable {
                    return Err(ImageError::NotFound);
                }
                Inner::take(&mut state, vec![id.clone()])
            };
            for (id, held) in &held {
                inner.remove_files(id, held);
            }
            Ok(())
        })
        .await
    }

    /// `image.read`: a JPEG thumbnail. The host checks first that the client
    /// may see the image's [`Place`].
    pub async fn read(&self, id: &str, max: u16) -> Result<ImageReadResult, ImageError> {
        if !is_valid_image_id(id) {
            return Err(ImageError::NotFound);
        }
        if max == 0 || max > MAX_THUMB_SIDE {
            return Err(ImageError::BadRequest("The size must be 1 to 1024."));
        }
        let id = id.to_owned();
        let thumbs = self.inner.thumbs.clone();
        self.blocking(Some(&thumbs), move |inner| {
            let held = inner.state().images.get(&id).cloned().ok_or(ImageError::NotFound)?;
            let bytes = inner.read_stored(&id, &held)?;
            let jpeg = thumbnail(&bytes, max)?;
            Ok(ImageReadResult { mime: "image/jpeg".to_owned(), data: BASE64.encode(&jpeg) })
        })
        .await
    }

    /// A message's stored images, in order; each must be in `thread_id`
    /// (claimed). Each file is at most [`MAX_STORED`] bytes.
    pub fn files(&self, thread_id: &str, ids: &[String]) -> Result<Vec<StoredFile>, ImageError> {
        check_ids(ids)?;
        let state = self.inner.state();
        ids.iter()
            .map(|id| {
                let held = state.images.get(id).filter(|h| h.dir == thread_id).ok_or(ImageError::NotFound)?;
                Ok(StoredFile {
                    path: self.inner.file(&held.dir, id, held.meta.kind),
                    media_type: held.meta.kind.mime(),
                })
            })
            .collect()
    }

    /// Claude's `image` blocks for a message's images (read on the blocking
    /// pool), to go before its text block.
    pub async fn claude_blocks(&self, thread_id: &str, ids: &[String]) -> Result<Vec<Value>, ImageError> {
        let files = self.files(thread_id, ids)?;
        self.blocking(None, move |_| {
            files.iter().map(|file| Ok(claude_block(file.media_type, &read_bounded(&file.path)?))).collect()
        })
        .await
    }

    /// Codex's `localImage` inputs for a message's images, to go before its
    /// text input.
    pub fn codex_inputs(&self, thread_id: &str, ids: &[String]) -> Result<Vec<Value>, ImageError> {
        self.files(thread_id, ids)?
            .iter()
            .map(|file| file.path.to_str().map(codex_input).ok_or(ImageError::Internal))
            .collect()
    }

    /// Removes a thread's images with it.
    pub async fn remove_thread(&self, thread_id: &str) {
        if !is_valid_thread_id(thread_id) {
            return;
        }
        let thread_id = thread_id.to_owned();
        let _ = self
            .blocking(None, move |inner| {
                {
                    let mut state = inner.state();
                    let ids: Vec<String> = state
                        .images
                        .iter()
                        .filter(|(_, h)| h.dir == thread_id)
                        .map(|(id, _)| id.clone())
                        .collect();
                    Inner::take(&mut state, ids);
                }
                match fs::remove_dir_all(inner.root.join(&thread_id)) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                    Err(e) => {
                        tracing::warn!("couldn't remove a thread's images: {e}");
                        Err(ImageError::Internal)
                    }
                }
            })
            .await;
    }

    /// Removes pending images older than [`PENDING_LIFE`].
    pub async fn sweep(&self) {
        let _ = self
            .blocking(None, |inner| {
                let expired = Inner::take_expired(&mut inner.state(), now_ms());
                for (id, held) in &expired {
                    inner.remove_files(id, held);
                }
                Ok(())
            })
            .await;
    }

    /// Bytes stored now.
    pub fn total(&self) -> u64 {
        self.inner.state().total
    }
}

#[cfg(test)]
mod tests;
