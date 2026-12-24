// SPDX-License-Identifier: GPL-3.0-or-later
//! Fitting a frame into another size, and BGRX to NV12.

use super::{MAX_HEIGHT, MAX_WIDTH};

pub(super) fn scale_or_mirror_bgrx(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    mirror: bool,
) {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return;
    }
    if sw == dw && sh == dh && mirror {
        let row_bytes = sw * 4;
        for (src_row, dst_row) in src[..sh * row_bytes]
            .chunks_exact(row_bytes)
            .zip(dst[..dh * row_bytes].chunks_exact_mut(row_bytes))
        {
            for (i, d_px) in dst_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let s_idx = row_bytes - (i + 1) * 4;
                d_px.copy_from_slice(&src_row[s_idx..s_idx + 4]);
            }
        }
        return;
    }
    for y in 0..dh {
        let sy = (y * sh / dh).min(sh - 1);
        let src_row = &src[sy * sw * 4..(sy + 1) * sw * 4];
        let dst_row = &mut dst[y * dw * 4..(y + 1) * dw * 4];
        for x in 0..dw {
            let sx = (x * sw / dw).min(sw - 1);
            let sx = if mirror { sw - 1 - sx } else { sx };
            dst_row[x * 4..x * 4 + 4].copy_from_slice(&src_row[sx * 4..sx * 4 + 4]);
        }
    }
}

/// Scales `src` (`src_w x src_h`) into `dst` (`dst_w x dst_h`) preserving aspect
/// ratio with dark pillarbox/letterbox bars when aspect ratios differ (e.g.
/// portrait phone camera in a 16:9 webcam frame).
pub fn fit_bgrx_aspect(src: &[u8], src_w: u32, src_h: u32, dst: &mut [u8], dst_w: u32, dst_h: u32) {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return;
    }
    // Fill background with dark neutral (#101216) when letterboxing/pillarboxing.
    let (fit_w, fit_h) = if sw * dh >= sh * dw {
        (dw, (dw * sh / sw).max(1).min(dh))
    } else {
        ((dh * sw / sh).max(1).min(dw), dh)
    };
    let off_x = (dw - fit_w) / 2;
    let off_y = (dh - fit_h) / 2;
    if off_x > 0 || off_y > 0 {
        for px in dst.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[0x16, 0x12, 0x10, 0xFF]);
        }
    }
    for y in 0..fit_h {
        let sy = (y * sh / fit_h).min(sh - 1);
        let src_row = &src[sy * sw * 4..(sy + 1) * sw * 4];
        let dst_row = &mut dst[(off_y + y) * dw * 4..(off_y + y + 1) * dw * 4];
        for x in 0..fit_w {
            let sx = (x * sw / fit_w).min(sw - 1);
            let dx = (off_x + x) * 4;
            dst_row[dx..dx + 4].copy_from_slice(&src_row[sx * 4..sx * 4 + 4]);
        }
    }
}

/// Fits packed BT.709 limited-range NV12 without converting through RGB. Chroma
/// samples move as UV pairs and the fitted rectangle stays aligned to 2x2 pixels.
pub fn fit_nv12_aspect(src: &[u8], sw: u32, sh: u32, dst: &mut [u8], dw: u32, dh: u32) -> bool {
    if sw > MAX_WIDTH || dw > MAX_WIDTH || sh > MAX_HEIGHT || dh > MAX_HEIGHT {
        return false;
    }
    if [sw, sh, dw, dh].iter().any(|n| *n == 0 || n % 2 != 0) {
        return false;
    }
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    if src.len() < sw * sh * 3 / 2 || dst.len() < dw * dh * 3 / 2 {
        return false;
    }
    if (sw, sh) == (dw, dh) {
        dst[..dw * dh * 3 / 2].copy_from_slice(&src[..sw * sh * 3 / 2]);
        return true;
    }
    let (fw, fh) = if dw * sh <= dh * sw {
        (dw, ((sh * dw / sw) & !1).max(2))
    } else {
        (((sw * dh / sh) & !1).max(2), dh)
    };
    let (ox, oy) = (((dw - fw) / 2) & !1, ((dh - fh) / 2) & !1);
    dst[..dw * dh].fill(16);
    dst[dw * dh..dw * dh * 3 / 2].fill(128);
    for y in 0..fh {
        for x in 0..fw {
            dst[(y + oy) * dw + x + ox] = src[(y * sh / fh) * sw + x * sw / fw];
        }
    }
    for y in 0..fh / 2 {
        for x in 0..fw / 2 {
            let s = sw * sh + (y * (sh / 2) / (fh / 2)) * sw + (x * (sw / 2) / (fw / 2)) * 2;
            let d = dw * dh + (y + oy / 2) * dw + ox + x * 2;
            dst[d..d + 2].copy_from_slice(&src[s..s + 2]);
        }
    }
    true
}

/// Converts top-down BGRX (`width * height * 4`) to NV12 (`width * height * 3 / 2`,
/// BT.709 limited range).
pub fn bgrx_to_nv12(bgrx: &[u8], width: u32, height: u32, nv12: &mut [u8]) {
    let w = width as usize;
    let h = height as usize;
    let y_size = w * h;
    let total = y_size + (w * (h / 2));
    if bgrx.len() < w * h * 4 || nv12.len() < total {
        return;
    }
    let (y_plane, uv_plane) = nv12[..total].split_at_mut(y_size);
    for y in 0..h {
        let row = &bgrx[y * w * 4..(y + 1) * w * 4];
        let y_row = &mut y_plane[y * w..(y + 1) * w];
        for x in 0..w {
            let b = i32::from(row[x * 4]);
            let g = i32::from(row[x * 4 + 1]);
            let r = i32::from(row[x * 4 + 2]);
            let luma = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
            y_row[x] = luma.clamp(16, 235) as u8;
        }
        if y % 2 == 0 && (y / 2) * w < uv_plane.len() {
            let uv_row = &mut uv_plane[(y / 2) * w..((y / 2) + 1) * w];
            for x in (0..w).step_by(2) {
                let b = i32::from(row[x * 4]);
                let g = i32::from(row[x * 4 + 1]);
                let r = i32::from(row[x * 4 + 2]);
                let u = ((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
                uv_row[x] = u.clamp(16, 240) as u8;
                if x + 1 < w {
                    uv_row[x + 1] = v.clamp(16, 240) as u8;
                }
            }
        }
    }
}
