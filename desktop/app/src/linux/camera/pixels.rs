// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes ordinary pixels out of what cameras send. A camera is anything that
//! was plugged in, so nothing it says about its picture is taken on trust.

use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

use super::super::picture::{Order, Still};

/// How a camera sends its pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// Two pixels in four bytes, brightness first.
    Yuyv,
    /// The same, colour first.
    Uyvy,
    /// All of the brightness, then the colour of each four pixels.
    Nv12,
    /// Each picture is a JPEG.
    Jpeg,
}

/// A picture as a camera sent it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Raw<'a> {
    pub(crate) format: Format,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Bytes from one row to the next; nothing for a JPEG.
    pub(crate) stride: usize,
    pub(crate) bytes: &'a [u8],
    /// When it was taken, on the monotonic clock in microseconds.
    pub(crate) at_us: u64,
}

impl Raw<'_> {
    /// Draws it into `still`, with left and right the other way round if it's
    /// `mirrored`. False if it isn't all there.
    pub(crate) fn draw(&self, mirrored: bool, still: &mut Still) -> bool {
        let (width, height) = (self.width as usize, self.height as usize);
        if width < 2 || height < 2 || !width.is_multiple_of(2) {
            return false;
        }
        let pixels = still.renew(self.width, self.height, Order::Rgbx, self.at_us);
        let drawn = match self.format {
            Format::Yuyv => packed::<0, 1, 3>(self, pixels),
            Format::Uyvy => packed::<1, 0, 2>(self, pixels),
            Format::Nv12 => nv12(self, pixels),
            Format::Jpeg => jpeg(self, pixels),
        };
        if drawn && mirrored {
            for row in pixels.chunks_exact_mut(width * 4) {
                row.as_chunks_mut::<4>().0.reverse();
            }
        }
        drawn
    }
}

/// BT.601 in the limited range, which is what cameras mean unless they say
/// otherwise.
fn pixel(y: u8, u: u8, v: u8) -> [u8; 4] {
    let (y, u, v) = (298 * (i32::from(y) - 16) + 128, i32::from(u) - 128, i32::from(v) - 128);
    let byte = |sum: i32| (sum >> 8).clamp(0, 255) as u8;
    [byte(y + 409 * v), byte(y - 100 * u - 208 * v), byte(y + 516 * u), 255]
}

/// Two pixels in four bytes: brightness at `Y` and two after it, colour at
/// `U` and `V`.
fn packed<const Y: usize, const U: usize, const V: usize>(raw: &Raw<'_>, pixels: &mut [u8]) -> bool {
    let (row, height) = (raw.width as usize * 2, raw.height as usize);
    if raw.stride < row || raw.bytes.len() < raw.stride * (height - 1) + row {
        return false;
    }
    for (from, to) in raw.bytes.chunks(raw.stride).zip(pixels.chunks_exact_mut(row * 2)) {
        for (pair, to) in from[..row].as_chunks::<4>().0.iter().zip(to.as_chunks_mut::<8>().0) {
            let (u, v) = (pair[U], pair[V]);
            to[..4].copy_from_slice(&pixel(pair[Y], u, v));
            to[4..].copy_from_slice(&pixel(pair[Y + 2], u, v));
        }
    }
    true
}

fn nv12(raw: &Raw<'_>, pixels: &mut [u8]) -> bool {
    let (width, height) = (raw.width as usize, raw.height as usize);
    let brightness = raw.stride * height;
    let colours = height.div_ceil(2);
    if raw.stride < width || raw.bytes.len() < brightness + raw.stride * (colours - 1) + width {
        return false;
    }
    let (luma, chroma) = raw.bytes.split_at(brightness);
    let rows = luma.chunks(raw.stride).zip(pixels.chunks_exact_mut(width * 4));
    for (y, (luma, to)) in rows.enumerate() {
        let chroma = &chroma[y / 2 * raw.stride..][..width];
        let pairs = luma[..width].as_chunks::<2>().0.iter().zip(chroma.as_chunks::<2>().0);
        for ((luma, [u, v]), to) in pairs.zip(to.as_chunks_mut::<8>().0) {
            to[..4].copy_from_slice(&pixel(luma[0], *u, *v));
            to[4..].copy_from_slice(&pixel(luma[1], *u, *v));
        }
    }
    true
}

/// Put after a picture's first two bytes, this says that the tables every
/// decoder knows are left out.
const LEFT_OUT: [u8; 10] = [0xFF, 0xE0, 0, 8, b'A', b'V', b'I', b'1', 0, 0];

/// Whether a JPEG brings its own Huffman tables. Most cameras leave them out.
fn has_tables(jpeg: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xFF, marker, high, low]) = jpeg.get(at..at + 4) {
        match marker {
            0xC4 => return true,
            // The picture itself begins.
            0xDA => return false,
            // Padding before a marker.
            0xFF => at += 1,
            _ => at += 2 + usize::from(u16::from_be_bytes([high, low])),
        }
    }
    false
}

fn jpeg(raw: &Raw<'_>, pixels: &mut [u8]) -> bool {
    let [0xFF, 0xD8, rest @ ..] = raw.bytes else { return false };
    let with_note;
    let bytes = if has_tables(raw.bytes) {
        raw.bytes
    } else {
        with_note = [&[0xFF, 0xD8], LEFT_OUT.as_slice(), rest].concat();
        &with_note
    };
    // Four bytes, red first, is what's quickest to make.
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(raw.width as usize)
        .set_max_height(raw.height as usize);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    if decoder.decode_headers().is_err() {
        return false;
    }
    let whole = Some((raw.width as usize, raw.height as usize));
    decoder.dimensions() == whole && decoder.decode_into(pixels).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::picture::Area;

    fn drawn(
        format: Format,
        (width, height): (u32, u32),
        stride: usize,
        bytes: &[u8],
    ) -> Option<Vec<[u8; 4]>> {
        let mut still = Still::default();
        let raw = Raw { format, width, height, stride, bytes, at_us: 7 };
        raw.draw(false, &mut still).then(|| {
            let picture = still.picture();
            assert_eq!((picture.order, picture.at_us), (Order::Rgbx, 7));
            assert_eq!(picture.shown, Area::whole(width, height));
            picture.bytes.as_chunks::<4>().0.to_vec()
        })
    }

    const WHITE: [u8; 4] = [255; 4];
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    #[test]
    fn every_format_gives_the_same_picture() {
        // White and black above, red below; rows are padded.
        let yuyv = [235, 128, 16, 128, 9, 9, 81, 90, 81, 240];
        let uyvy = [128, 235, 128, 16, 9, 9, 90, 81, 240, 81];
        let nv12 = [235, 16, 9, 81, 81, 9, 128, 128];
        let red = [255, 0, 0, 255];
        let both = [WHITE, BLACK, red, red];
        assert_eq!(drawn(Format::Yuyv, (2, 2), 6, &yuyv).as_deref(), Some(both.as_slice()));
        assert_eq!(drawn(Format::Uyvy, (2, 2), 6, &uyvy).as_deref(), Some(both.as_slice()));
        let grey = drawn(Format::Nv12, (2, 2), 3, &nv12).expect("all of it is there");
        assert_eq!(grey[..2], [WHITE, BLACK]);
        assert_eq!(grey[2], grey[3]);
    }

    #[test]
    fn what_isnt_all_there_is_no_picture() {
        for format in [Format::Yuyv, Format::Uyvy] {
            assert!(drawn(format, (4, 2), 8, &[0; 15]).is_none());
            assert!(drawn(format, (4, 2), 6, &[0; 64]).is_none(), "rows would overlap");
            assert!(drawn(format, (3, 2), 8, &[0; 64]).is_none(), "half a pair");
        }
        assert!(drawn(Format::Nv12, (4, 4), 4, &[0; 23]).is_none());
        assert!(drawn(Format::Nv12, (4, 4), 4, &[0; 24]).is_some());
        assert!(drawn(Format::Jpeg, (4, 4), 0, &[]).is_none());
        assert!(drawn(Format::Jpeg, (4, 4), 0, &[0xFF, 0xD8, 0xFF]).is_none());
        assert!(drawn(Format::Yuyv, (0, 0), 0, &[]).is_none());
    }

    #[test]
    fn a_mirror_swaps_left_and_right() {
        let mut still = Still::default();
        let bytes = [235, 128, 16, 128, 16, 128, 16, 128];
        let raw = Raw { format: Format::Yuyv, width: 4, height: 1, stride: 8, bytes: &bytes, at_us: 0 };
        assert!(!raw.draw(true, &mut still), "a picture has at least two rows");
        let bytes = [bytes, bytes].concat();
        assert!(Raw { height: 2, bytes: &bytes, ..raw }.draw(true, &mut still));
        assert_eq!(still.picture().bytes.as_chunks::<4>().0[..4], [BLACK, BLACK, BLACK, WHITE]);
    }

    /// Grey, 16 x 16, made by libjpeg.
    const JPEG: &[u8] = include_bytes!("../testdata/grey16.jpg");

    #[test]
    fn a_jpeg_may_leave_out_the_usual_tables() {
        let whole = drawn(Format::Jpeg, (16, 16), 0, JPEG).expect("a whole JPEG");
        assert!(whole.iter().all(|p| p[0].abs_diff(128) < 4 && p[1].abs_diff(128) < 4 && p[3] == 255));
        assert!(has_tables(JPEG));

        // As a camera sends it: each part but the tables.
        let mut bare = JPEG[..2].to_vec();
        let mut at = 2;
        loop {
            let end = at + 2 + usize::from(u16::from_be_bytes([JPEG[at + 2], JPEG[at + 3]]));
            match JPEG[at + 1] {
                0xC4 => {}
                0xDA => break bare.extend(&JPEG[at..]),
                _ => bare.extend(&JPEG[at..end]),
            }
            at = end;
        }
        assert!(!has_tables(&bare) && bare.len() < JPEG.len());
        assert_eq!(drawn(Format::Jpeg, (16, 16), 0, &bare), Some(whole));

        assert!(drawn(Format::Jpeg, (32, 16), 0, JPEG).is_none(), "not the size that was agreed on");
        assert!(drawn(Format::Jpeg, (8, 8), 0, JPEG).is_none());
        for end in 0..JPEG.len() {
            // Whatever comes out, nothing breaks.
            let _ = drawn(Format::Jpeg, (16, 16), 0, &JPEG[..end]);
        }
    }
}
