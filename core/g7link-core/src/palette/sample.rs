// SPDX-License-Identifier: MPL-2.0
//! The pixels a seed is taken from: the artwork made small, without its borders.

use material_colors::color::Rgb;

/// Maximum side length for image downsampling before color quantization.
pub const MAX_SAMPLE_SIDE: u32 = 112;

/// Downsamples an RGBA8 pixel buffer (`4 * width * height` bytes) to fit within
/// [`MAX_SAMPLE_SIDE`] × [`MAX_SAMPLE_SIDE`] using area-box averaging.
pub fn downsample_rgba(rgba: &[u8], width: u32, height: u32) -> (u32, u32, Vec<Rgb>) {
    if width == 0 || height == 0 || rgba.len() < (width as usize).saturating_mul(height as usize) * 4 {
        return (0, 0, Vec::new());
    }
    let max_dim = width.max(height);
    let (dst_w, dst_h) = if max_dim <= MAX_SAMPLE_SIDE {
        (width, height)
    } else {
        let scale = f64::from(MAX_SAMPLE_SIDE) / f64::from(max_dim);
        (
            ((f64::from(width) * scale).round() as u32).max(1),
            ((f64::from(height) * scale).round() as u32).max(1),
        )
    };
    if dst_w == width && dst_h == height {
        let mut out = Vec::with_capacity((width * height) as usize);
        for chunk in rgba.as_chunks::<4>().0.iter().take((width * height) as usize) {
            if chunk[3] < 128 {
                out.push(Rgb::new(0, 0, 0));
            } else {
                out.push(Rgb::new(chunk[0], chunk[1], chunk[2]));
            }
        }
        return (dst_w, dst_h, out);
    }

    let mut out = Vec::with_capacity((dst_w * dst_h) as usize);
    for dy in 0..dst_h {
        let y0 = (u64::from(dy) * u64::from(height) / u64::from(dst_h)) as u32;
        let y1 = ((u64::from(dy + 1) * u64::from(height) / u64::from(dst_h)) as u32).max(y0 + 1).min(height);
        for dx in 0..dst_w {
            let x0 = (u64::from(dx) * u64::from(width) / u64::from(dst_w)) as u32;
            let x1 =
                ((u64::from(dx + 1) * u64::from(width) / u64::from(dst_w)) as u32).max(x0 + 1).min(width);
            let (mut r_sum, mut g_sum, mut b_sum, mut count) = (0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                let row_off = (sy as usize) * (width as usize) * 4;
                for sx in x0..x1 {
                    let idx = row_off + (sx as usize) * 4;
                    let a = rgba[idx + 3];
                    if a >= 128 {
                        r_sum += u64::from(rgba[idx]);
                        g_sum += u64::from(rgba[idx + 1]);
                        b_sum += u64::from(rgba[idx + 2]);
                        count += 1;
                    }
                }
            }
            if let (Some(r), Some(g), Some(b)) =
                (r_sum.checked_div(count), g_sum.checked_div(count), b_sum.checked_div(count))
            {
                out.push(Rgb::new(r as u8, g as u8, b as u8));
            } else {
                out.push(Rgb::new(0, 0, 0));
            }
        }
    }
    (dst_w, dst_h, out)
}

/// Downsamples an [`Rgb`] pixel slice (`width * height` elements) to fit within
/// [`MAX_SAMPLE_SIDE`] × [`MAX_SAMPLE_SIDE`] using area-box averaging.
pub fn downsample_rgb(pixels: &[Rgb], width: u32, height: u32) -> (u32, u32, Vec<Rgb>) {
    if width == 0 || height == 0 || pixels.len() < (width as usize).saturating_mul(height as usize) {
        return (0, 0, Vec::new());
    }
    let max_dim = width.max(height);
    if max_dim <= MAX_SAMPLE_SIDE {
        return (width, height, pixels[..(width * height) as usize].to_vec());
    }
    let scale = f64::from(MAX_SAMPLE_SIDE) / f64::from(max_dim);
    let dst_w = ((f64::from(width) * scale).round() as u32).max(1);
    let dst_h = ((f64::from(height) * scale).round() as u32).max(1);
    let mut out = Vec::with_capacity((dst_w * dst_h) as usize);
    for dy in 0..dst_h {
        let y0 = (u64::from(dy) * u64::from(height) / u64::from(dst_h)) as u32;
        let y1 = ((u64::from(dy + 1) * u64::from(height) / u64::from(dst_h)) as u32).max(y0 + 1).min(height);
        for dx in 0..dst_w {
            let x0 = (u64::from(dx) * u64::from(width) / u64::from(dst_w)) as u32;
            let x1 =
                ((u64::from(dx + 1) * u64::from(width) / u64::from(dst_w)) as u32).max(x0 + 1).min(width);
            let (mut r_sum, mut g_sum, mut b_sum, mut count) = (0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                let row_off = (sy as usize) * (width as usize);
                for sx in x0..x1 {
                    let px = pixels[row_off + (sx as usize)];
                    r_sum += u64::from(px.red);
                    g_sum += u64::from(px.green);
                    b_sum += u64::from(px.blue);
                    count += 1;
                }
            }
            out.push(Rgb::new((r_sum / count) as u8, (g_sum / count) as u8, (b_sum / count) as u8));
        }
    }
    (dst_w, dst_h, out)
}

#[inline]
fn is_near_black(px: Rgb) -> bool {
    px.red.max(px.green).max(px.blue) <= 18
}

#[inline]
fn is_near_white(px: Rgb) -> bool {
    let max = px.red.max(px.green).max(px.blue);
    let min = px.red.min(px.green).min(px.blue);
    min >= 242 && (max - min) <= 12
}

#[inline]
fn color_diff(a: Rgb, b: Rgb) -> u8 {
    a.red.abs_diff(b.red).max(a.green.abs_diff(b.green)).max(a.blue.abs_diff(b.blue))
}

/// Checks whether a strip of pixels is a removable border (near-black, near-white,
/// or a uniform solid frame distinct from the interior average).
fn is_border_strip(strip: &[Rgb], interior_avg: Rgb) -> bool {
    if strip.is_empty() {
        return false;
    }
    let len = strip.len();
    let black_count = strip.iter().filter(|&&p| is_near_black(p)).count();
    if black_count * 100 >= len * 85 && !is_near_black(interior_avg) {
        return true;
    }
    let white_count = strip.iter().filter(|&&p| is_near_white(p)).count();
    if white_count * 100 >= len * 85 && !is_near_white(interior_avg) {
        return true;
    }
    let first = strip[len / 2];
    let uniform_count = strip.iter().filter(|&&p| color_diff(p, first) <= 8).count();
    uniform_count * 100 >= len * 92 && color_diff(first, interior_avg) >= 24
}

/// Trims near-black, near-white, and uniform solid letterbox/frame borders up to
/// 22% on each side while retaining at least 56% of the central image.
pub(super) fn trim_borders(pixels: &[Rgb], width: u32, height: u32) -> (u32, u32, Vec<Rgb>) {
    if width < 8 || height < 8 || pixels.len() < (width * height) as usize {
        return (width, height, pixels.to_vec());
    }
    let w = width as usize;
    let h = height as usize;

    // Compute central 50% average color so we don't strip a dark or light interior.
    let (cx0, cx1) = (w / 4, (w * 3) / 4);
    let (cy0, cy1) = (h / 4, (h * 3) / 4);
    let (mut r_sum, mut g_sum, mut b_sum, mut c_cnt) = (0u64, 0u64, 0u64, 0u64);
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            let p = pixels[y * w + x];
            r_sum += u64::from(p.red);
            g_sum += u64::from(p.green);
            b_sum += u64::from(p.blue);
            c_cnt += 1;
        }
    }
    let interior_avg = if let (Some(r), Some(g), Some(b)) =
        (r_sum.checked_div(c_cnt), g_sum.checked_div(c_cnt), b_sum.checked_div(c_cnt))
    {
        Rgb::new(r as u8, g as u8, b as u8)
    } else {
        pixels[0]
    };

    let max_trim_y = (h * 22) / 100;
    let max_trim_x = (w * 22) / 100;

    let mut top = 0usize;
    while top < max_trim_y {
        let row = &pixels[top * w..(top + 1) * w];
        if is_border_strip(row, interior_avg) {
            top += 1;
        } else {
            break;
        }
    }

    let mut bottom = h;
    while h - bottom < max_trim_y && bottom > top + 4 {
        let row = &pixels[(bottom - 1) * w..bottom * w];
        if is_border_strip(row, interior_avg) {
            bottom -= 1;
        } else {
            break;
        }
    }

    let mut left = 0usize;
    let mut col_buf = Vec::with_capacity(bottom - top);
    while left < max_trim_x {
        col_buf.clear();
        for y in top..bottom {
            col_buf.push(pixels[y * w + left]);
        }
        if is_border_strip(&col_buf, interior_avg) {
            left += 1;
        } else {
            break;
        }
    }

    let mut right = w;
    while w - right < max_trim_x && right > left + 4 {
        col_buf.clear();
        for y in top..bottom {
            col_buf.push(pixels[y * w + (right - 1)]);
        }
        if is_border_strip(&col_buf, interior_avg) {
            right -= 1;
        } else {
            break;
        }
    }

    let new_w = right - left;
    let new_h = bottom - top;
    if new_w == w && new_h == h {
        return (width, height, pixels[..w * h].to_vec());
    }
    let mut trimmed = Vec::with_capacity(new_w * new_h);
    for y in top..bottom {
        trimmed.extend_from_slice(&pixels[y * w + left..y * w + right]);
    }
    (new_w as u32, new_h as u32, trimmed)
}
