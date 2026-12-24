// SPDX-License-Identifier: GPL-3.0-or-later
//! A decoded picture as NV12, and NV12 as BGRX.

use std::ffi::{c_int, c_void};
use std::ptr;

use super::{Colors, Picture};

pub(super) unsafe fn extract_avframe_picture(
    frame: *const c_void,
    stream_colors: Option<Colors>,
) -> Option<Picture> {
    unsafe {
        let data = ptr::slice_from_raw_parts(frame as *const *const u8, 8).as_ref()?;
        let linesize = ptr::slice_from_raw_parts(frame.byte_add(0x40) as *const c_int, 8).as_ref()?;
        let width = *(frame.byte_add(0x68) as *const c_int);
        let height = *(frame.byte_add(0x6c) as *const c_int);
        let format = *(frame.byte_add(0x74) as *const c_int);
        if width <= 0 || height <= 0 || data[0].is_null() {
            return None;
        }
        let w = width as u32;
        let h = height as u32;
        let y_stride = linesize[0].max(width) as usize;
        // AV_PIX_FMT_NV12 = 23
        if format == 23 && !data[1].is_null() {
            let uv_stride = linesize[1].max(width) as usize;
            let even_w = (w as usize) & !1;
            let even_h = (h as usize) & !1;
            if even_w == 0 || even_h == 0 {
                return None;
            }
            let mut nv12 = vec![0u8; even_w * even_h + even_w * (even_h / 2)];
            for row in 0..even_h {
                let src = std::slice::from_raw_parts(data[0].add(row * y_stride), even_w);
                nv12[row * even_w..(row + 1) * even_w].copy_from_slice(src);
            }
            let uv_base = even_w * even_h;
            for row in 0..(even_h / 2) {
                let src = std::slice::from_raw_parts(data[1].add(row * uv_stride), even_w);
                nv12[uv_base + row * even_w..uv_base + (row + 1) * even_w].copy_from_slice(src);
            }
            return Some(Picture {
                width: even_w as u32,
                height: even_h as u32,
                stride: even_w,
                plane_rows: even_h,
                nv12,
                colors: stream_colors.unwrap_or_default(),
            });
        }

        // AV_PIX_FMT_YUV420P = 0, AV_PIX_FMT_YUVJ420P = 12. Anything else, such as
        // 10-bit video, would read as garbage.
        if matches!(format, 0 | 12) && !data[1].is_null() && !data[2].is_null() {
            let uv_stride = linesize[1].max(width / 2) as usize;
            let colors = stream_colors.unwrap_or(Colors { bt601: false, full_range: format == 12 });
            return i420_to_nv12_picture(data[0], data[1], data[2], w, h, y_stride, uv_stride, colors);
        }
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn i420_to_nv12_picture(
    y_ptr: *const u8,
    u_ptr: *const u8,
    v_ptr: *const u8,
    width: u32,
    height: u32,
    y_stride: usize,
    uv_stride: usize,
    colors: Colors,
) -> Option<Picture> {
    let w = (width as usize) & !1;
    let h = (height as usize) & !1;
    if w == 0 || h == 0 {
        return None;
    }
    let uv_rows = h / 2;
    let uv_cols = w / 2;
    let mut nv12 = vec![0u8; w * h + w * uv_rows];
    unsafe {
        for row in 0..h {
            let src = std::slice::from_raw_parts(y_ptr.add(row * y_stride), w);
            nv12[row * w..(row + 1) * w].copy_from_slice(src);
        }
        let uv_base = w * h;
        for row in 0..uv_rows {
            let u_row = std::slice::from_raw_parts(u_ptr.add(row * uv_stride), uv_cols);
            let v_row = std::slice::from_raw_parts(v_ptr.add(row * uv_stride), uv_cols);
            let dst_row = &mut nv12[uv_base + row * w..uv_base + (row + 1) * w];
            for col in 0..uv_cols {
                dst_row[col * 2] = u_row[col];
                dst_row[col * 2 + 1] = v_row[col];
            }
        }
    }
    Some(Picture { width: w as u32, height: h as u32, stride: w, plane_rows: h, nv12, colors })
}

const PARALLEL_FROM_PIXELS: usize = 1920 * 1080;

/// Converts an NV12 picture to top-down 32-bpp BGRX, cropping to `width` x `height`.
pub fn to_bgrx(picture: &Picture, width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width.min(picture.width) as usize, height.min(picture.height) as usize);
    let mut out = vec![0u8; w * h * 4];
    if w == 0 || h == 0 {
        return out;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    if w * h < PARALLEL_FROM_PIXELS || cores < 2 {
        convert_rows(picture, w, 0, &mut out);
        return out;
    }
    let band = h.div_ceil(cores).next_multiple_of(2);
    std::thread::scope(|scope| {
        for (i, rows) in out.chunks_mut(band * w * 4).enumerate() {
            scope.spawn(move || convert_rows(picture, w, i * band, rows));
        }
    });
    out
}

fn convert_rows(p: &Picture, w: usize, first: usize, out: &mut [u8]) {
    let uv_plane = p.stride * p.plane_rows.max(p.height as usize);
    let (cy, crv, cgu, cgv, cbu) = p.colors.coefficients();
    let y_bias = if p.colors.full_range { 0 } else { 16 };
    for (i, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let y_row = first + i;
        let y_line = &p.nv12[y_row * p.stride..][..w];
        let uv_line = &p.nv12[uv_plane + (y_row / 2) * p.stride..][..w.next_multiple_of(2).min(p.stride)];
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let y = cy * (i32::from(y_line[x]) - y_bias) + 128;
            let u = i32::from(uv_line[x & !1]) - 128;
            let v = i32::from(uv_line[(x & !1) + 1]) - 128;
            px[0] = ((y + cbu * u) >> 8).clamp(0, 255) as u8;
            px[1] = ((y + cgu * u + cgv * v) >> 8).clamp(0, 255) as u8;
            px[2] = ((y + crv * v) >> 8).clamp(0, 255) as u8;
            px[3] = 0xff;
        }
    }
}
