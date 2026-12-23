// SPDX-License-Identifier: GPL-3.0-or-later
//! Image decoding, scaling, square cropping, and PNG/JPEG/DIB encoding on Linux.

use std::{
    io::{Error, ErrorKind, Result},
    time::{Duration, Instant},
};

mod bmp;
mod jpeg;
mod png;
#[cfg(test)]
mod tests;

use bmp::{bmp_from_dib, decode_bmp};
use jpeg::decode_baseline_jpeg;
pub use jpeg::encode_jpeg;
use png::decode_stored_png;
pub use png::encode_png;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// The largest picture decoded here (400 MB of pixels). Images come from paired
/// devices and a JPEG's header alone can ask for 17 GB, which would abort the
/// app when the allocation fails.
const MAX_PIXELS: u64 = 100_000_000;

fn fits(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= MAX_PIXELS
}

/// `QImage` decodes to ARGB32, which is BGRA in memory on little-endian CPUs.
fn decode_with_qt(bytes: &[u8], cover: u32) -> Option<Bitmap> {
    let decoded = crate::bridge::native::ffi::decode_image(bytes, cover);
    let out = decoded.as_ref()?.as_slice();
    let width = u32::from_le_bytes(out.get(0..4)?.try_into().ok()?);
    let height = u32::from_le_bytes(out.get(4..8)?.try_into().ok()?);
    let bgra = out.get(8..)?;
    if width == 0 || height == 0 || bgra.len() != width as usize * height as usize * 4 {
        return None;
    }
    Some(Bitmap { width, height, bgra: bgra.to_vec() })
}

/// The demuxers ffmpeg may pick for a picture: still-image formats, and
/// `mov` for HEIC and AVIF. Playlists and concat lists, which read other
/// files, never.
const FFMPEG_FORMATS: &str = "image2pipe,png_pipe,jpeg_pipe,webp_pipe,gif,gif_pipe,bmp_pipe,tiff_pipe,\
                              jpegxl_pipe,qoi_pipe,ico,mov";
/// How long ffmpeg may take over one picture.
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(10);
/// A BMP of the largest picture allowed, headers included.
const MAX_FFMPEG_OUTPUT: u64 = MAX_PIXELS * 4 + 1024;

/// The last resort, for HEIC, AVIF and other formats Qt has no plugin for.
/// The bytes come from paired devices and other apps, so ffmpeg reads only
/// stdin, as a picture format, no larger than `MAX_PIXELS`, and is stopped
/// after `FFMPEG_TIMEOUT`.
fn decode_with_ffmpeg(bytes: &[u8]) -> Option<Bitmap> {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    let max_pixels = MAX_PIXELS.to_string();
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "pipe",
            "-format_whitelist",
            FFMPEG_FORMATS,
            "-max_pixels",
            &max_pixels,
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-c:v",
            "bmp",
            "-pix_fmt",
            "bgra",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = bytes.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (sent, received) = std::sync::mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let read = stdout.take(MAX_FFMPEG_OUTPUT + 1).read_to_end(&mut out);
            let whole = read.is_ok() && out.len() as u64 <= MAX_FFMPEG_OUTPUT;
            let _ = sent.send(whole.then_some(out));
        });
    }
    let deadline = Instant::now() + FFMPEG_TIMEOUT;
    let out = received.recv_timeout(FFMPEG_TIMEOUT).ok().flatten();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if out.is_some() && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    if status?.success() { decode_bmp(&out?) } else { None }
}

pub fn decode(bytes: &[u8]) -> Result<Bitmap> {
    if bytes.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "empty image"));
    }
    if let Some(bmp) = decode_stored_png(bytes) {
        return Ok(bmp);
    }
    if let Some(bmp) = decode_bmp(bytes) {
        return Ok(bmp);
    }
    if let Some(dib_bmp) = bmp_from_dib(bytes).and_then(|b| decode_bmp(&b)) {
        return Ok(dib_bmp);
    }
    if let Some(jpg) = decode_baseline_jpeg(bytes) {
        return Ok(jpg);
    }
    // Compressed PNGs (nearly all), progressive JPEGs, WebP and GIF: Qt's
    // decoders and the image format plugins every package ships. ffmpeg is
    // optional, so it's only the last resort.
    if let Some(bmp) = decode_with_qt(bytes, 0) {
        return Ok(bmp);
    }
    if let Some(bmp) = decode_with_ffmpeg(bytes) {
        return Ok(bmp);
    }
    Err(Error::new(ErrorKind::InvalidData, "unsupported or corrupt image data"))
}

/// `bytes` for a thumbnail of `side` pixels: a large photo is scaled as it's
/// read, down to a shorter side of `side`, instead of held whole.
pub fn decode_small(bytes: &[u8], side: u32) -> Result<Bitmap> {
    decode_with_qt(bytes, side).map_or_else(|| decode(bytes), Ok)
}

/// The largest square from the middle of `bitmap`, for a slot that is always
/// square: cut down to fit, never squeezed.
pub fn crop_square(bitmap: &Bitmap) -> Bitmap {
    let side = bitmap.width.min(bitmap.height);
    let (x0, y0) = ((bitmap.width - side) / 2, (bitmap.height - side) / 2);
    let mut bgra = Vec::with_capacity((side * side * 4) as usize);
    for y in y0..y0 + side {
        let start = ((y * bitmap.width + x0) * 4) as usize;
        bgra.extend_from_slice(&bitmap.bgra[start..start + (side * 4) as usize]);
    }
    Bitmap { width: side, height: side, bgra }
}

/// Scales down (never up) so neither side exceeds `max`, averaging covered pixels.
pub fn scale_to(bitmap: &Bitmap, max: u32) -> Bitmap {
    let longest = bitmap.width.max(bitmap.height);
    if longest <= max || max == 0 || bitmap.width == 0 || bitmap.height == 0 {
        return bitmap.clone();
    }
    let width = ((u64::from(bitmap.width) * u64::from(max)) / u64::from(longest)).max(1) as u32;
    let height = ((u64::from(bitmap.height) * u64::from(max)) / u64::from(longest)).max(1) as u32;
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let y0 = (u64::from(y) * u64::from(bitmap.height) / u64::from(height)) as u32;
        let y1 = ((u64::from(y + 1) * u64::from(bitmap.height) / u64::from(height)) as u32)
            .max(y0 + 1)
            .min(bitmap.height);
        for x in 0..width {
            let x0 = (u64::from(x) * u64::from(bitmap.width) / u64::from(width)) as u32;
            let x1 = ((u64::from(x + 1) * u64::from(bitmap.width) / u64::from(width)) as u32)
                .max(x0 + 1)
                .min(bitmap.width);
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * bitmap.width + sx) * 4) as usize;
                    for (total, &val) in sum.iter_mut().zip(&bitmap.bgra[i..i + 4]) {
                        *total += u32::from(val);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1);
            bgra.extend(sum.map(|s| (s / n) as u8));
        }
    }
    Bitmap { width, height, bgra }
}
