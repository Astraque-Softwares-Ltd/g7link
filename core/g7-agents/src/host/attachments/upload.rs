// SPDX-License-Identifier: MPL-2.0
//! Uploads in parts, and the names they come with.

use std::time::Instant;

use data_encoding::BASE64;

use super::{ImageError, MAX_OWNER, UPLOAD_IDLE};
use crate::api::{MAX_IMAGE_CHUNK, MAX_IMAGE_NAME, MAX_IMAGE_UPLOAD, clean_cut};

// ---- Names and ids ----

pub(super) fn random_hex(bytes: usize) -> String {
    let mut out = String::with_capacity(bytes * 2);
    for _ in 0..bytes {
        out.push_str(&format!("{:02x}", rand::random::<u8>()));
    }
    out
}

/// A name to show: the last component of what the client sent, cleaned, on
/// one line, at most [`MAX_IMAGE_NAME`] bytes.
pub(super) fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let one_line: String = base.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).collect();
    let (cleaned, _) = clean_cut(one_line.trim(), MAX_IMAGE_NAME);
    let cleaned = cleaned.trim();
    if cleaned.is_empty() { "image".to_owned() } else { cleaned.to_owned() }
}

pub(super) fn valid_owner(owner: &str) -> bool {
    !owner.is_empty() && owner.len() <= MAX_OWNER && !owner.chars().any(char::is_control)
}

// ---- Uploads ----

/// One `image.begin` … `image.end` in progress. A connection holds at most
/// one; the bytes may never exceed what was announced, and one idle for
/// [`UPLOAD_IDLE`] is over.
#[derive(Debug)]
pub struct Upload {
    pub(super) id: String,
    pub(super) name: String,
    declared: usize,
    pub(super) data: Vec<u8>,
    next_seq: u32,
    last: Instant,
}

impl Upload {
    pub fn begin(name: &str, bytes: u32) -> Result<Upload, ImageError> {
        if bytes == 0 {
            return Err(ImageError::BadRequest("The image is empty."));
        }
        if bytes > MAX_IMAGE_UPLOAD {
            return Err(ImageError::TooLarge);
        }
        let declared = usize::try_from(bytes).map_err(|_| ImageError::TooLarge)?;
        Ok(Upload {
            id: random_hex(8),
            name: clean_name(name),
            declared,
            data: Vec::with_capacity(declared),
            next_seq: 0,
            last: Instant::now(),
        })
    }

    /// The `upload` the client names in its chunks.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Nothing arrived for [`UPLOAD_IDLE`]: the host drops it.
    pub fn expired(&self) -> bool {
        self.last.elapsed() >= UPLOAD_IDLE
    }

    /// Adds chunk `seq` (they count from 0, in order).
    pub fn chunk(&mut self, seq: u32, data: &str) -> Result<(), ImageError> {
        if self.expired() {
            return Err(ImageError::BadRequest("The upload took too long."));
        }
        if seq != self.next_seq {
            return Err(ImageError::BadRequest("A chunk arrived out of order."));
        }
        if data.len() > MAX_IMAGE_CHUNK {
            return Err(ImageError::BadRequest("A chunk is too large."));
        }
        let room = self.declared - self.data.len();
        let most =
            BASE64.decode_len(data.len()).map_err(|_| ImageError::BadRequest("A chunk isn't base64."))?;
        if most > room.saturating_add(2) {
            return Err(ImageError::TooLarge);
        }
        let bytes =
            BASE64.decode(data.as_bytes()).map_err(|_| ImageError::BadRequest("A chunk isn't base64."))?;
        if bytes.len() > room {
            return Err(ImageError::TooLarge);
        }
        self.data.extend_from_slice(&bytes);
        self.next_seq = self.next_seq.saturating_add(1);
        self.last = Instant::now();
        Ok(())
    }

    /// The name and the bytes, when every announced byte arrived in time.
    pub fn finish(self) -> Result<(String, Vec<u8>), ImageError> {
        if self.expired() {
            return Err(ImageError::BadRequest("The upload took too long."));
        }
        if self.data.len() != self.declared {
            return Err(ImageError::BadRequest("The upload is incomplete."));
        }
        Ok((self.name, self.data))
    }
}
