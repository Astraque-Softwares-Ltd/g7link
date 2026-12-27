// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures out of recordings: one to know a recording by, and a strip
//! of them to find a place in it.

use std::{io, path::Path};

use crate::sys::{
    fmp4::{VideoCodec, read::Reader},
    h264::{Decoder, Picture, to_bgrx},
    image::{Bitmap, encode_jpeg},
};

use super::edit::save::annexb;

/// How good the ones that are kept look, of 100.
const QUALITY: u8 = 82;

/// Rows of blue, green, red and nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Small {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgrx: Vec<u8>,
}

/// The keyframe that `at` is shown from.
fn keyframe(reader: &Reader, at: u64, decoder: &mut Option<Decoder>) -> Option<Picture> {
    let samples = &reader.pictures.samples;
    let sample = samples.get(samples.key_of(samples.at(at)))?;
    let bytes = annexb(reader, &sample, true).ok()?;
    // One picture isn't worth setting a graphics card up for.
    let codec = if reader.pictures.track.codec == VideoCodec::H264 { "h264" } else { "h265" };
    let decoder = match decoder {
        Some(decoder) => {
            decoder.flush();
            decoder
        }
        None => decoder.insert(Decoder::new_for_codec(codec).ok()?),
    };
    decoder.decode(&bytes, 0).ok()?.pop()
}

/// The largest size inside `most` with the shape of `size`.
fn fit(size: (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let (w, h) = (u64::from(size.0.max(1)), u64::from(size.1.max(1)));
    let (most_w, most_h) = (u64::from(most.0), u64::from(most.1));
    let (width, height) =
        if w * most_h > h * most_w { (most_w, h * most_w / w) } else { (w * most_h / h, most_h) };
    (width.clamp(1, w) as u32, height.clamp(1, h) as u32)
}

/// Makes a picture smaller: each pixel is the mean of those it stands for.
fn shrink(picture: &Picture, most: (u32, u32)) -> Small {
    let (from_w, from_h) = (picture.width as usize, picture.height as usize);
    let (width, height) = fit((picture.width, picture.height), most);
    let large = to_bgrx(picture, picture.width, picture.height);
    let mut bgrx = Vec::with_capacity(width as usize * height as usize * 4);
    let part = |n: u32, of: u32, all: usize| {
        let edge = |n: u32| n as usize * all / of as usize;
        edge(n)..edge(n + 1).max(edge(n) + 1)
    };
    for y in 0..height {
        for x in 0..width {
            let (rows, columns) = (part(y, height, from_h), part(x, width, from_w));
            let count = (rows.len() * columns.len()) as u32;
            let mut sum = [0u32; 3];
            for row in rows {
                for pixel in
                    large[(row * from_w + columns.start) * 4..][..columns.len() * 4].as_chunks::<4>().0
                {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                }
            }
            bgrx.extend(sum.map(|sum| (sum / count) as u8));
            bgrx.push(255);
        }
    }
    Small { width, height, bgrx }
}

/// A picture to know the recording by.
pub(crate) fn cover(reader: &Reader, most: (u32, u32)) -> Option<Small> {
    // The first moment is often an empty desktop.
    let at = (reader.pictures.samples.end() / 10).min(5 * 90_000);
    keyframe(reader, at, &mut None).map(|picture| shrink(&picture, most))
}

/// `count` pictures side by side, from the beginning to the end, `height`
/// high. `going` says whether to go on.
pub(crate) fn strip(reader: &Reader, count: u32, height: u32, going: impl Fn() -> bool) -> Option<Small> {
    let track = reader.pictures.track;
    let (width, height) = fit((track.width, track.height), (u32::MAX, height));
    let mut strip =
        Small { width: width * count, height, bgrx: vec![0; (width * count * height * 4) as usize] };
    let mut decoder = None;
    for n in 0..count {
        if !going() {
            return None;
        }
        let at = reader.pictures.samples.end() * u64::from(2 * n + 1) / u64::from(2 * count);
        let small = shrink(&keyframe(reader, at, &mut decoder)?, (width, height));
        let row = width as usize * 4;
        for (y, line) in small.bgrx.chunks_exact(small.width as usize * 4).enumerate() {
            let at = (y * count as usize + n as usize) * row;
            strip.bgrx[at..at + line.len()].copy_from_slice(line);
        }
    }
    Some(strip)
}

impl Small {
    /// Writes it as a JPEG.
    pub(crate) fn save(self, path: &Path) -> io::Result<()> {
        let bitmap = Bitmap { width: self.width, height: self.height, bgra: self.bgrx };
        crate::atomic_file::write(path, &encode_jpeg(&bitmap, QUALITY)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::h264::Colors;

    #[test]
    fn small_pictures_keep_their_shape() {
        assert_eq!(fit((1920, 1080), (320, 180)), (320, 180));
        assert_eq!(fit((3440, 1440), (320, 180)), (320, 133));
        assert_eq!(fit((1080, 1920), (320, 180)), (101, 180));
        assert_eq!(fit((100, 60), (320, 180)), (100, 60), "never larger");
        assert_eq!(fit((1920, 1080), (u32::MAX, 54)), (96, 54));
    }

    #[test]
    fn a_small_picture_has_the_colours_of_the_large_one() {
        // The left half white, the right half black.
        let (width, height) = (64, 32);
        let mut nv12: Vec<u8> = (0..width * height).map(|n| if n % width < 32 { 235 } else { 16 }).collect();
        nv12.resize(width * height * 3 / 2, 128);
        let picture = Picture {
            width: 64,
            height: 32,
            stride: width,
            plane_rows: height,
            nv12,
            colors: Colors::default(),
        };
        let small = shrink(&picture, (8, 8));
        assert_eq!((small.width, small.height, small.bgrx.len()), (8, 4, 128));
        for (n, pixel) in small.bgrx.as_chunks::<4>().0.iter().enumerate() {
            let light = if n % 8 < 4 { 253..=255 } else { 0..=2 };
            assert!(pixel[..3].iter().all(|value| light.contains(value)), "{n}: {pixel:?}");
        }
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.jpg");
        small.save(&path).expect("written");
        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(bytes[..3], [0xFF, 0xD8, 0xFF]);
    }
}
