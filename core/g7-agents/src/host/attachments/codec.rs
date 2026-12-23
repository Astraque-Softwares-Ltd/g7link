// SPDX-License-Identifier: MPL-2.0
//! Image types, bounded decoding, and the encoding kept.

use std::io::Cursor;

use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngDecoder, PngEncoder};
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{ColorType, DynamicImage, GenericImageView, ImageDecoder, Limits, Rgb, RgbImage};
use serde::{Deserialize, Serialize};

use super::{
    ImageError, JPEG_QUALITY, MAX_DECODED, MAX_STORED, MIN_THUMB_SIDE, OUT_SIDE, PNG_KEEP, from_image,
};
use crate::api::{MAX_IMAGE_SIDE, MAX_THUMB_BYTES, MAX_THUMB_SIDE};

// ---- Types and encoding ----

/// A source type, told by the first bytes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Png,
    Jpeg,
    Gif,
    WebP,
}

pub fn sniff(bytes: &[u8]) -> Option<Source> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Source::Png)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Source::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(Source::Gif)
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some(Source::WebP)
    } else {
        None
    }
}

/// What a stored image is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Png,
    Jpeg,
}

impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    pub(super) fn from_ext(ext: &str) -> Option<Kind> {
        match ext {
            "png" => Some(Self::Png),
            "jpg" => Some(Self::Jpeg),
            _ => None,
        }
    }
}

/// An image as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoded {
    pub kind: Kind,
    pub data: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

/// Decodes with the limits set in the decoder before anything is allocated
/// for the pixels, and turns the image the way its EXIF says.
fn decode_limited(bytes: &[u8], source: Source) -> Result<DynamicImage, ImageError> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODED);
    let input = Cursor::new(bytes);
    let mut decoder: Box<dyn ImageDecoder + '_> = match source {
        Source::Png => Box::new(PngDecoder::with_limits(input, limits.clone()).map_err(from_image)?),
        Source::Jpeg => Box::new(JpegDecoder::new(input).map_err(from_image)?),
        Source::Gif => Box::new(GifDecoder::new(input).map_err(from_image)?),
        Source::WebP => Box::new(WebPDecoder::new(input).map_err(from_image)?),
    };
    // The pixels count against the budget first; the decoder gets the rest.
    limits.reserve(decoder.total_bytes()).map_err(from_image)?;
    decoder.set_limits(limits).map_err(from_image)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(from_image)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// `w`×`h` scaled so the longest side is at most `side`.
pub(super) fn fitted(w: u32, h: u32, side: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= side || long == 0 {
        return (w, h);
    }
    let scale = |n: u32| {
        let scaled = (u64::from(n) * u64::from(side) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(scaled).unwrap_or(side).clamp(1, side)
    };
    (scale(w), scale(h))
}

/// Scales down: a box filter for large steps (no big intermediate buffer), a
/// sharper one for small steps.
fn scale_to(image: &DynamicImage, side: u32) -> Option<DynamicImage> {
    let (w, h) = image.dimensions();
    let (nw, nh) = fitted(w, h, side);
    if (nw, nh) == (w, h) {
        return None;
    }
    Some(if w.max(h) >= side.saturating_mul(2) {
        image.thumbnail_exact(nw, nh)
    } else {
        image.resize_exact(nw, nh, FilterType::CatmullRom)
    })
}

fn to_8bit(image: DynamicImage) -> DynamicImage {
    match image.color() {
        ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8 => image,
        ColorType::L16 => DynamicImage::ImageLuma8(image.into_luma8()),
        ColorType::La16 => DynamicImage::ImageLumaA8(image.into_luma_alpha8()),
        color if color.has_alpha() => DynamicImage::ImageRgba8(image.into_rgba8()),
        _ => DynamicImage::ImageRgb8(image.into_rgb8()),
    }
}

/// Transparent pixels over white, for JPEG.
fn flatten(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    let blend = |c: u8, a: u8| {
        let (c, a) = (u32::from(c), u32::from(a));
        u8::try_from((c * a + 255 * (255 - a) + 127) / 255).unwrap_or(u8::MAX)
    };
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        Rgb([blend(p[0], p[3]), blend(p[1], p[3]), blend(p[2], p[3])])
    })
}

fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, ImageError> {
    let mut out = Vec::new();
    image
        .write_with_encoder(PngEncoder::new_with_quality(
            &mut out,
            CompressionType::Default,
            PngFilter::Adaptive,
        ))
        .map_err(|_| ImageError::Internal)?;
    Ok(out)
}

fn encode_jpeg(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, ImageError> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&flatten(image))
        .map_err(|_| ImageError::Internal)?;
    Ok(out)
}

/// The intake (blocking): type by the first bytes, bounded decode, at most
/// [`OUT_SIDE`] a side, then PNG (PNG and GIF sources, and WebP with alpha,
/// while under [`PNG_KEEP`]) or JPEG at [`JPEG_QUALITY`]. A GIF keeps its
/// first frame only. Nothing of the source's metadata is written.
pub fn reencode(bytes: &[u8]) -> Result<Encoded, ImageError> {
    let source = sniff(bytes).ok_or(ImageError::NotAnImage)?;
    let decoded = decode_limited(bytes, source)?;
    let image = to_8bit(scale_to(&decoded, OUT_SIDE).unwrap_or(decoded));
    let (w, h) = image.dimensions();
    let png_first = match source {
        Source::Png | Source::Gif => true,
        Source::WebP => image.color().has_alpha(),
        Source::Jpeg => false,
    };
    let (kind, data) = match png_first.then(|| encode_png(&image)).transpose()? {
        Some(png) if png.len() < PNG_KEEP => (Kind::Png, png),
        _ => (Kind::Jpeg, encode_jpeg(&image, JPEG_QUALITY)?),
    };
    if data.len() > MAX_STORED {
        return Err(ImageError::TooLarge);
    }
    Ok(Encoded { kind, data, w, h })
}

/// A JPEG of a stored image at most `max` px a side and [`MAX_THUMB_BYTES`].
pub fn thumbnail(bytes: &[u8], max: u16) -> Result<Vec<u8>, ImageError> {
    let source = sniff(bytes).ok_or(ImageError::NotAnImage)?;
    let image = decode_limited(bytes, source)?;
    let mut side = u32::from(max.clamp(1, MAX_THUMB_SIDE)).max(MIN_THUMB_SIDE);
    loop {
        let scaled = scale_to(&image, side);
        let small = scaled.as_ref().unwrap_or(&image);
        for quality in [80, 65, 50] {
            let jpeg = encode_jpeg(small, quality)?;
            if jpeg.len() <= MAX_THUMB_BYTES {
                return Ok(jpeg);
            }
        }
        if side <= MIN_THUMB_SIDE {
            return Err(ImageError::TooLarge);
        }
        side = (side * 3 / 4).max(MIN_THUMB_SIDE);
    }
}
