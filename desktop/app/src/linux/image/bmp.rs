// SPDX-License-Identifier: GPL-3.0-or-later
//! BMP files and the clipboard's DIBs.

use super::{Bitmap, fits};

const BITMAPFILEHEADER_SIZE: usize = 14;
const BI_BITFIELDS: u32 = 3;

pub(super) fn decode_bmp(bytes: &[u8]) -> Option<Bitmap> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return None;
    }
    let pixel_offset = u32::from_le_bytes(bytes[10..14].try_into().ok()?) as usize;
    let header_size = u32::from_le_bytes(bytes[14..18].try_into().ok()?) as usize;
    if header_size < 40 || bytes.len() < 14 + header_size {
        return None;
    }
    let width = i32::from_le_bytes(bytes[18..22].try_into().ok()?);
    let height_raw = i32::from_le_bytes(bytes[22..26].try_into().ok()?);
    let bpp = u16::from_le_bytes(bytes[28..30].try_into().ok()?);
    if width <= 0
        || height_raw == 0
        || (bpp != 24 && bpp != 32)
        || !fits(width as u32, height_raw.unsigned_abs())
    {
        return None;
    }
    let top_down = height_raw < 0;
    let width_u = width as u32;
    let height_u = height_raw.unsigned_abs();
    let bytes_per_px = (bpp / 8) as usize;
    let row_stride = (width_u as usize * bytes_per_px).div_ceil(4) * 4;
    if pixel_offset + row_stride * height_u as usize > bytes.len() {
        return None;
    }
    let mut bgra = vec![0u8; width_u as usize * height_u as usize * 4];
    for y in 0..height_u as usize {
        let src_row = if top_down { y } else { height_u as usize - 1 - y };
        let src = &bytes[pixel_offset + src_row * row_stride..];
        let dst = &mut bgra[y * width_u as usize * 4..(y + 1) * width_u as usize * 4];
        for x in 0..width_u as usize {
            let s = &src[x * bytes_per_px..];
            let d = &mut dst[x * 4..x * 4 + 4];
            d[0] = s[0];
            d[1] = s[1];
            d[2] = s[2];
            d[3] = if bytes_per_px == 4 { s[3] } else { 255 };
        }
    }
    Some(Bitmap { width: width_u, height: height_u, bgra })
}

pub fn bmp_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if header_size < 40 || (header_size as usize) > dib.len() {
        return None;
    }
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let colors_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);

    let palette_entries = if colors_used != 0 {
        colors_used
    } else if bit_count <= 8 {
        1u32 << bit_count
    } else {
        0
    };
    let masks_bytes: u32 = if compression == BI_BITFIELDS && header_size == 40 {
        if bit_count == 32 { 16 } else { 12 }
    } else {
        0
    };
    let pixel_offset = (BITMAPFILEHEADER_SIZE as u32)
        .checked_add(header_size)?
        .checked_add(palette_entries.checked_mul(4)?)?
        .checked_add(masks_bytes)?;
    let total_size = (BITMAPFILEHEADER_SIZE as u32).checked_add(u32::try_from(dib.len()).ok()?)?;

    let mut bmp = Vec::with_capacity(BITMAPFILEHEADER_SIZE + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&total_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}
