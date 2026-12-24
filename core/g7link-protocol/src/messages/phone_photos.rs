// SPDX-License-Identifier: MPL-2.0
//! Photos (docs/protocol/photos.md).

use serde::{Deserialize, Serialize};

use super::file_transfer::is_valid_file_name;

// ---- Photos (docs/protocol/photos.md) ----

pub mod photos {
    /// Offered by phones that announce new photos (and can read them).
    pub const READ: &str = "photos.read";
    /// Offered by PCs that show announced photos and the phone's gallery.
    pub const SHOW: &str = "photos.show";
    /// A photo's ID: at most this many bytes.
    pub const MAX_ID_BYTES: usize = 64;
    /// A preview or thumbnail: a JPEG of at most this many bytes.
    pub const MAX_THUMB_BYTES: usize = 96 * 1024;
    /// Most items in one `photos.list` answer.
    pub const MAX_PAGE: u32 = 200;
    /// Most thumbnails requested in one `photos.thumbs` batch.
    pub const MAX_THUMB_BATCH: usize = 24;
    /// Most full items requested in one `photos.get` transfer.
    pub const MAX_GET_ITEMS: usize = 200;
}

/// Body of `photos.new`: a photo or screenshot just appeared on the phone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoNew {
    /// The phone's ID for it; asks for the photo with `photos.get`.
    pub id: String,
    pub name: String,
    pub size: u64,
    /// When it was taken, in Unix seconds.
    pub taken: i64,
    /// A screenshot rather than a photo.
    #[serde(default)]
    pub screenshot: bool,
    /// A small JPEG preview.
    #[serde(with = "serde_bytes")]
    pub thumb: Vec<u8>,
}

/// Never prints the name or picture (protocol v1 §11).
impl std::fmt::Debug for PhotoNew {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoNew")
            .field("id", &self.id)
            .field("size", &self.size)
            .field("screenshot", &self.screenshot)
            .field("thumb", &self.thumb.len())
            .finish_non_exhaustive()
    }
}

impl PhotoNew {
    pub fn is_valid(&self) -> bool {
        is_valid_photo_id(&self.id)
            && is_valid_file_name(&self.name)
            && self.thumb.len() <= photos::MAX_THUMB_BYTES
    }
}

/// Whether a photo ID is 1-64 printable ASCII characters without path separators or `..`.
pub fn is_valid_photo_id(id: &str) -> bool {
    (1..=photos::MAX_ID_BYTES).contains(&id.len())
        && !id.contains("..")
        && id.bytes().all(|b| b.is_ascii_graphic() && b != b'/' && b != b'\\')
}

/// One album on the phone (in the `photos.albums` answer).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoAlbum {
    /// Album bucket identifier on the phone.
    pub id: String,
    /// Display name, e.g. `"Camera"`, `"Screenshots"`.
    pub name: String,
    /// Number of photos and videos in the album.
    pub count: u32,
    /// Newest item's ID, for its cover thumbnail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

/// Never prints the album's name (protocol v1 §11).
impl std::fmt::Debug for PhotoAlbum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoAlbum").field("id", &self.id).field("count", &self.count).finish_non_exhaustive()
    }
}

/// Body of `photos.albums` request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoAlbumsGet {}

/// Answer to `photos.albums` (paged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoAlbumsList {
    #[serde(default)]
    pub albums: Vec<PhotoAlbum>,
}

/// Body of `photos.list`: photos and videos on the phone (or in `album`),
/// newest first, after the item at (`before`, `before_id`) when given (the
/// last item of the previous page), else from the latest.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoListGet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The previous page's last `date` (Unix milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    /// The previous page's last `id`, so items sharing its date aren't
    /// skipped or repeated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_id: Option<String>,
    pub limit: u32,
}

impl std::fmt::Debug for PhotoListGet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoListGet")
            .field("has_album", &self.album.is_some())
            .field("before", &self.before)
            .field("before_id", &self.before_id)
            .field("limit", &self.limit)
            .finish()
    }
}

/// One photo or video in the `photos.list` answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoItem {
    pub id: String,
    pub name: String,
    /// When it was taken (Unix milliseconds), or else when it was saved.
    pub date: i64,
    pub size: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Video duration in milliseconds (`None` for photos).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    /// Album bucket identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
}

/// Never prints the file name (protocol v1 §11).
impl std::fmt::Debug for PhotoItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoItem")
            .field("id", &self.id)
            .field("date", &self.date)
            .field("size", &self.size)
            .field("video", &self.duration.is_some())
            .finish_non_exhaustive()
    }
}

/// Answer to `photos.list` (paged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoItems {
    #[serde(default)]
    pub items: Vec<PhotoItem>,
}

/// Body of `photos.thumbs`: ask for small JPEG thumbnails for these IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoThumbsGet {
    pub ids: Vec<String>,
}

/// Body of `photos.delete`: move these to the phone's trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoDelete {
    pub ids: Vec<String>,
}

/// The answer to `photos.delete`: how many of them went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosDeleted {
    pub count: u32,
}

/// One thumbnail in the `photos.thumbs` answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoThumb {
    pub id: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

/// Never prints thumbnail bytes (protocol v1 §11).
impl std::fmt::Debug for PhotoThumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoThumb").field("id", &self.id).field("bytes", &self.data.len()).finish()
    }
}

/// Answer to `photos.thumbs` (paged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoThumbsList {
    #[serde(default)]
    pub thumbs: Vec<PhotoThumb>,
}

/// Body of `photos.get`: send one (`id`) or several (`ids`) photos or videos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoGet {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
}

impl PhotoGet {
    /// Requested item IDs in order: `id` (when set), then `ids`, each once.
    pub fn requested_ids(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::with_capacity(self.ids.len() + 1);
        let mut out = Vec::with_capacity(self.ids.len() + 1);
        for id in std::iter::once(&self.id).chain(&self.ids) {
            if !id.is_empty() && seen.insert(id.as_str()) {
                out.push(id.clone());
            }
        }
        out
    }
}

/// The answer to `photos.get`: the files
/// transfer that brings it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoSending {
    pub transfer: String,
}

/// Body of `photos.changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosChanged {}
