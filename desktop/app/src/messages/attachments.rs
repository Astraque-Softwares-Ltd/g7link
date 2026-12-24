// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture or sound staged in the composer, to go as an MMS.

use std::path::{Path, PathBuf};

use super::{changed, files::files_dir, state};
use crate::i18n::tr;

/// Maximum MMS image attachment size (`g7link_protocol::messages::sms::MAX_ATTACHMENT_BYTES`).
pub const MAX_ATTACHMENT_BYTES: usize = 900 * 1024;

/// An image staged in the composer to be sent as an MMS attachment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct StagedAttachment {
    pub(super) name: String,
    pub(super) mime: String,
    pub(super) data: Vec<u8>,
    pub(super) preview_path: Option<PathBuf>,
    pub(super) preview_url: String,
    pub(super) size_text: String,
    pub(super) error: String,
}

// ---- MMS Attachment Staging ----

/// Formats a byte count into a human-readable string (`245 KB`, `1.4 MB`).
pub fn format_attachment_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        let kb = (bytes + 512) / 1024;
        format!("{} KB", kb.max(1))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(super) fn url_to_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix("file:///") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        rest
    } else {
        return PathBuf::from(trimmed);
    };
    let bytes = stripped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

fn detect_or_convert_attachment(path: &Path, raw: Vec<u8>) -> Result<(String, Vec<u8>), String> {
    if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(("image/png".into(), raw));
    }
    if raw.starts_with(b"\xff\xd8\xff") {
        return Ok(("image/jpeg".into(), raw));
    }
    if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        return Ok(("image/gif".into(), raw));
    }
    if raw.len() >= 12 && &raw[0..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
        return Ok(("image/webp".into(), raw));
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "png" => return Ok(("image/png".into(), raw)),
        "jpg" | "jpeg" => return Ok(("image/jpeg".into(), raw)),
        "gif" => return Ok(("image/gif".into(), raw)),
        "webp" => return Ok(("image/webp".into(), raw)),
        "m4a" | "mp4" => return Ok(("audio/mp4".into(), raw)),
        "aac" => return Ok(("audio/aac".into(), raw)),
        "mp3" => return Ok(("audio/mpeg".into(), raw)),
        "ogg" | "oga" => return Ok(("audio/ogg".into(), raw)),
        "wav" => return Ok(("audio/wav".into(), raw)),
        "amr" => return Ok(("audio/amr".into(), raw)),
        "3gp" => return Ok(("audio/3gpp".into(), raw)),
        _ => {}
    }
    // Convert BMP/TIFF/ICO or other decodable images to PNG.
    let bitmap = crate::sys::image::decode(&raw)
        .map_err(|_| tr!("Messages", "Only image or voice-note audio files can be attached."))?;
    let png = crate::sys::image::encode_png(&bitmap).map_err(|e| e.to_string())?;
    Ok(("image/png".into(), png))
}

fn stage_attachment_bytes(name: String, mime: String, data: Vec<u8>) -> bool {
    let size_text = format_attachment_size(data.len());
    let is_audio = mime.starts_with("audio/");
    let ext = if mime.contains("png") {
        "png"
    } else if mime.contains("gif") {
        "gif"
    } else if mime.contains("webp") {
        "webp"
    } else if mime.contains("mp4") || mime.contains("m4a") || mime.contains("aac") {
        "m4a"
    } else if mime.contains("mpeg") || mime.contains("mp3") {
        "mp3"
    } else if mime.contains("ogg") {
        "ogg"
    } else if mime.contains("wav") {
        "wav"
    } else if mime.contains("amr") {
        "amr"
    } else if mime.contains("3gp") {
        "3gp"
    } else {
        "jpg"
    };
    let dir = files_dir();
    let preview_path = std::fs::create_dir_all(&dir).ok().and_then(|()| {
        let p = dir.join(format!("mms-stage-{:016x}.{ext}", crate::photos::fingerprint_bytes(&data)));
        (p.exists() || std::fs::write(&p, &data).is_ok()).then_some(p)
    });
    let preview_url = if is_audio {
        String::new()
    } else {
        preview_path.as_ref().map(|p| crate::icons::file_url(p)).unwrap_or_default()
    };
    let (data, error) = if data.len() > MAX_ATTACHMENT_BYTES {
        (Vec::new(), tr!("Messages", "Attachment is %1 (MMS supports up to 900 KB)", size_text))
    } else {
        (data, String::new())
    };
    state(|s| {
        s.staged_attachment =
            Some(StagedAttachment { name, mime, data, preview_path, preview_url, size_text, error });
    });
    changed();
    true
}

/// Stages an image or audio file from disk (via drag-and-drop or file picker) as an MMS attachment.
pub fn attach_file(path_or_url: String) -> bool {
    let path = url_to_path(&path_or_url);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("attachment").to_owned();
    // Images are made smaller to fit, but no picture needs more than this:
    // a video, say, isn't read into memory to find out.
    const LARGEST_SOURCE: u64 = 50 * 1024 * 1024;
    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
    let converted = if size > LARGEST_SOURCE {
        Err(tr!(
            "Messages",
            "Attachment is %1 (MMS supports up to 900 KB)",
            format_attachment_size(usize::try_from(size).unwrap_or(usize::MAX))
        ))
    } else {
        match std::fs::read(&path) {
            Ok(raw) if !raw.is_empty() => detect_or_convert_attachment(&path, raw),
            _ => return false,
        }
    };
    match converted {
        Ok((mime, data)) => stage_attachment_bytes(name, mime, data),
        Err(error) => {
            state(|s| {
                s.staged_attachment = Some(StagedAttachment {
                    name,
                    mime: String::new(),
                    data: Vec::new(),
                    preview_path: None,
                    preview_url: String::new(),
                    size_text: String::new(),
                    error,
                });
            });
            changed();
            false
        }
    }
}

/// Stages an image from the clipboard (`Ctrl+V`) as an MMS attachment,
/// returning `true` when an image was on the clipboard.
pub fn paste_clipboard_image() -> bool {
    let Some(png) = crate::sys::clipboard::read_image_png() else {
        return false;
    };
    stage_attachment_bytes("Clipboard image.png".into(), "image/png".into(), png)
}

/// Clears any staged MMS image attachment.
pub fn clear_attachment() {
    let had = state(|s| s.staged_attachment.take().is_some());
    if had {
        changed();
    }
}
