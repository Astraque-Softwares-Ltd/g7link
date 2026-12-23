// SPDX-License-Identifier: GPL-3.0-or-later
//! BGRA pictures into the NV12 the encoders take, and scaled for a recording.

/// Converts a top-down 32-bit BGRA image (`width * height * 4` bytes) into
/// BT.709 limited-range NV12 (`width * height * 3 / 2` bytes).
pub(crate) fn bgra_to_nv12(bgra: &[u8], width: usize, height: usize, nv12: &mut Vec<u8>) {
    bgra_to_nv12_padded(bgra, width, height, width, height, nv12);
}

/// [`bgra_to_nv12`] of a `src_w` x `src_h` picture into a `width` x
/// `height` frame (even, and at least as large), the picture's last
/// column and row repeated into the rest. A picture shorter than its size
/// says, or an odd frame, leaves `nv12` empty.
pub(crate) fn bgra_to_nv12_padded(
    bgra: &[u8],
    src_w: usize,
    src_h: usize,
    width: usize,
    height: usize,
    nv12: &mut Vec<u8>,
) {
    if src_w == 0
        || src_h == 0
        || width < src_w
        || height < src_h
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || bgra.len() < src_w * src_h * 4
    {
        nv12.clear();
        return;
    }
    let y_size = width * height;
    let uv_size = y_size / 2;
    nv12.resize(y_size + uv_size, 0);
    let (y_plane, uv_plane) = nv12.split_at_mut(y_size);

    for row in 0..height {
        let src_row = row.min(src_h - 1) * src_w * 4;
        let y_row = row * width;
        for col in 0..src_w {
            let px = src_row + col * 4;
            let b = i32::from(bgra[px]);
            let g = i32::from(bgra[px + 1]);
            let r = i32::from(bgra[px + 2]);
            let y = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
            y_plane[y_row + col] = y.clamp(16, 235) as u8;
        }
        let edge = y_plane[y_row + src_w - 1];
        y_plane[y_row + src_w..y_row + width].fill(edge);
    }

    for row in (0..height).step_by(2) {
        let src0 = row.min(src_h - 1) * src_w * 4;
        let src1 = (row + 1).min(src_h - 1) * src_w * 4;
        let uv_row = (row / 2) * width;
        for col in (0..width).step_by(2) {
            let c0 = col.min(src_w - 1) * 4;
            let c1 = (col + 1).min(src_w - 1) * 4;
            let p00 = src0 + c0;
            let p01 = src0 + c1;
            let p10 = src1 + c0;
            let p11 = src1 + c1;

            let b = (i32::from(bgra[p00])
                + i32::from(bgra[p01])
                + i32::from(bgra[p10])
                + i32::from(bgra[p11])
                + 2)
                >> 2;
            let g = (i32::from(bgra[p00 + 1])
                + i32::from(bgra[p01 + 1])
                + i32::from(bgra[p10 + 1])
                + i32::from(bgra[p11 + 1])
                + 2)
                >> 2;
            let r = (i32::from(bgra[p00 + 2])
                + i32::from(bgra[p01 + 2])
                + i32::from(bgra[p10 + 2])
                + i32::from(bgra[p11 + 2])
                + 2)
                >> 2;

            let u = ((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128;
            let v = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
            uv_plane[uv_row + col] = u.clamp(16, 240) as u8;
            uv_plane[uv_row + col + 1] = v.clamp(16, 240) as u8;
        }
    }
}

/// Scales a `src_w` x `src_h` BGRA picture to `dst_w` x `dst_h` (nearest
/// pixel) into `dst`. False when `src` is shorter than its size says.
pub(crate) fn scale_bgra(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    dst: &mut Vec<u8>,
) -> bool {
    let (sw, sh, dw, dh) = (src_w as usize, src_h as usize, dst_w as usize, dst_h as usize);
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() < sw * sh * 4 {
        return false;
    }
    if (sw, sh) == (dw, dh) {
        dst.clear();
        dst.extend_from_slice(&src[..sw * sh * 4]);
        return true;
    }
    dst.resize(dw * dh * 4, 0);
    for (y, row) in dst.chunks_exact_mut(dw * 4).enumerate() {
        let sy = y * sh / dh;
        let src_row = &src[sy * sw * 4..(sy + 1) * sw * 4];
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let sx = x * sw / dw;
            px.copy_from_slice(&src_row[sx * 4..sx * 4 + 4]);
        }
    }
    true
}
