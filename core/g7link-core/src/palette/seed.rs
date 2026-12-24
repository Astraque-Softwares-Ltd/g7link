// SPDX-License-Identifier: MPL-2.0
//! The color that stands for an artwork, weighed in OKLab.

use material_colors::{
    color::Rgb,
    hct::Hct,
    quantize::{Quantizer, QuantizerCelebi},
};

use super::sample::trim_borders;

/// Maximum colors retained during Celebi quantization.
const QUANTIZE_COLORS: usize = 128;

#[inline]
fn srgb_to_linear(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn linear_to_srgb(v: f64) -> u8 {
    let clamped = v.clamp(0.0, 1.0);
    let s = if clamped <= 0.0031308 { clamped * 12.92 } else { 1.055 * clamped.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn rgb_to_oklab(c: Rgb) -> (f64, f64, f64) {
    let r = srgb_to_linear(c.red);
    let g = srgb_to_linear(c.green);
    let b = srgb_to_linear(c.blue);

    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();

    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

#[inline]
fn oklab_to_rgb(l_ok: f64, a_ok: f64, b_ok: f64) -> Rgb {
    let l_ = l_ok + 0.3963377774 * a_ok + 0.2158037573 * b_ok;
    let m_ = l_ok - 0.1055613458 * a_ok - 0.0638541728 * b_ok;
    let s_ = l_ok - 0.0894841775 * a_ok - 1.2914855480 * b_ok;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let b = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;

    Rgb::new(linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b))
}

#[inline]
pub(super) fn hue_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[inline]
fn chroma_weight(chroma: f64) -> f64 {
    if chroma < 6.0 {
        0.0
    } else if chroma < 30.0 {
        ((chroma - 6.0) / 24.0).powf(0.85)
    } else {
        // Soft-cap chroma above 30 so small neon accents (chroma 90-120) can
        // never outweigh a dominant background (max multiplier 1.35x).
        1.0 + 0.35 * ((chroma - 30.0) / 25.0).tanh()
    }
}

#[inline]
fn tone_weight(tone: f64) -> f64 {
    if !(5.0..=94.0).contains(&tone) {
        0.0
    } else if tone < 18.0 {
        0.35 + 0.65 * ((tone - 5.0) / 13.0)
    } else if tone <= 82.0 {
        1.0
    } else {
        0.40 + 0.60 * ((94.0 - tone) / 12.0)
    }
}

/// Extracts the most representative perceptual seed color from a 2D pixel grid,
/// returning `None` when the image is empty or monochrome/greyscale.
pub fn seed_from_grid(pixels: &[Rgb], width: u32, height: u32) -> Option<Rgb> {
    // Fewer pixels than the size says would index past the end below.
    if pixels.is_empty() || pixels.len() < width as usize * height as usize {
        return None;
    }
    // Single-pixel / very small input fast path (e.g., solid desktop background).
    if pixels.len() < 16 || width < 4 || height < 4 {
        let mut weighted: Option<(f64, Rgb)> = None;
        for &px in pixels {
            let hct = Hct::new(px);
            if hct.get_chroma() >= 8.0 && (5.0..=95.0).contains(&hct.get_tone()) {
                let score = hct.get_chroma();
                if weighted.is_none_or(|(best, _)| score > best) {
                    weighted = Some((score, px));
                }
            }
        }
        return weighted.map(|(_, px)| px);
    }

    let (tw, th, trimmed) = trim_borders(pixels, width, height);
    let w = tw as usize;
    let h = th as usize;
    let margin_x = w / 10;
    let margin_y = h / 10;

    // Filter out near-black shadows and near-white specular glare while weighting
    // the central 80% region 2:1 over the outer 10% ring.
    let mut valid_samples = Vec::with_capacity(trimmed.len() * 2);
    for y in 0..h {
        let in_y = y >= margin_y && y < h.saturating_sub(margin_y);
        for x in 0..w {
            let px = trimmed[y * w + x];
            let max = px.red.max(px.green).max(px.blue);
            let min = px.red.min(px.green).min(px.blue);
            if max < 14 || (min > 244 && max - min < 10) {
                continue;
            }
            valid_samples.push(px);
            if in_y && x >= margin_x && x < w.saturating_sub(margin_x) {
                valid_samples.push(px);
            }
        }
    }

    if valid_samples.is_empty() {
        return None;
    }

    let quantized = QuantizerCelebi::quantize(&valid_samples, QUANTIZE_COLORS);
    if quantized.color_to_count.is_empty() {
        return None;
    }

    struct Cluster {
        rgb: Rgb,
        count: u32,
        hue: f64,
        chroma: f64,
        salience: f64,
    }

    let total_valid: f64 = quantized.color_to_count.values().map(|&c| f64::from(c)).sum();
    if total_valid <= 0.0 {
        return None;
    }

    let mut clusters = Vec::with_capacity(quantized.color_to_count.len());
    let mut chromatic_pop = 0.0f64;
    let mut chroma_sum = 0.0f64;

    // Deterministic order by sorting clusters by RGB value.
    let mut raw_entries: Vec<(Rgb, u32)> = quantized.color_to_count.into_iter().collect();
    raw_entries.sort_by_key(|(rgb, _)| rgb.as_u32());

    for (rgb, count) in raw_entries {
        let hct = Hct::new(rgb);
        let hue = hct.get_hue();
        let chroma = hct.get_chroma();
        let tone = hct.get_tone();
        let prop = f64::from(count) / total_valid;
        chroma_sum += prop * chroma;
        if chroma >= 8.0 && (6.0..=94.0).contains(&tone) {
            chromatic_pop += prop;
        }
        let salience = prop * chroma_weight(chroma) * tone_weight(tone);
        clusters.push(Cluster { rgb, count, hue, chroma, salience });
    }

    // Monochrome / near-neutral detection:
    // 1. Fewer than 6% of non-extreme pixels have HCT chroma >= 8, OR
    // 2. Mean chroma is very low (< 5.5) and no 30-degree hue neighborhood holds
    //    at least 8% of pixels with chroma >= 14.
    if chromatic_pop < 0.06 {
        return None;
    }
    if chroma_sum < 5.5 {
        let mut max_meaningful_family = 0.0f64;
        for deg in (0..360).step_by(10) {
            let center = f64::from(deg);
            let fam_pop: f64 = clusters
                .iter()
                .filter(|c| c.chroma >= 14.0 && hue_distance(c.hue, center) <= 15.0)
                .map(|c| f64::from(c.count) / total_valid)
                .sum();
            if fam_pop > max_meaningful_family {
                max_meaningful_family = fam_pop;
            }
        }
        if max_meaningful_family < 0.08 {
            return None;
        }
    }

    // Evaluate 360-degree Gaussian hue-neighborhood salience (sigma = 15 deg).
    let mut best_hue = None;
    let mut best_score = 0.0f64;

    for deg in 0..360 {
        let theta = f64::from(deg);
        let mut neighborhood_pop = 0.0f64;
        let mut score = 0.0f64;
        for c in &clusters {
            if c.salience <= 0.0 {
                continue;
            }
            let dist = hue_distance(theta, c.hue);
            if dist <= 20.0 {
                neighborhood_pop += f64::from(c.count) / total_valid;
            }
            if dist <= 45.0 {
                let gauss = (-0.5 * (dist / 15.0).powi(2)).exp();
                score += c.salience * gauss;
            }
        }
        if neighborhood_pop >= 0.03 && score > best_score {
            best_score = score;
            best_hue = Some(theta);
        }
    }

    let winning_hue = match best_hue {
        Some(h) => h,
        None => {
            clusters
                .iter()
                .filter(|c| c.salience > 0.0)
                .max_by(|a, b| a.salience.partial_cmp(&b.salience).unwrap_or(std::cmp::Ordering::Equal))?
                .hue
        }
    };

    // Compute the salience-weighted OKLab centroid of clusters in the winning hue family.
    let (mut l_sum, mut a_sum, mut b_sum, mut w_sum) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for c in &clusters {
        if c.salience <= 0.0 {
            continue;
        }
        let dist = hue_distance(c.hue, winning_hue);
        if dist <= 22.0 {
            let w = c.salience * (-0.5 * (dist / 12.0).powi(2)).exp();
            let (l, a, b) = rgb_to_oklab(c.rgb);
            l_sum += w * l;
            a_sum += w * a;
            b_sum += w * b;
            w_sum += w;
        }
    }

    if w_sum <= 0.0 {
        return None;
    }

    let seed = oklab_to_rgb(l_sum / w_sum, a_sum / w_sum, b_sum / w_sum);
    if Hct::new(seed).get_chroma() < 6.0 { None } else { Some(seed) }
}

/// The best seed color in a flat slice of pixels (assumes an approximately square
/// grid when dimensions are not provided), or `None` when the image has no chromatic
/// color worth building a theme on (black and white, grey, near-empty).
pub fn seed_from_pixels(pixels: &[Rgb]) -> Option<Rgb> {
    if pixels.is_empty() {
        return None;
    }
    let side = (pixels.len() as f64).sqrt().floor() as u32;
    if side >= 4 && (side * side) as usize <= pixels.len() {
        let h = (pixels.len() as u32) / side;
        seed_from_grid(pixels, side, h)
    } else {
        seed_from_grid(pixels, pixels.len() as u32, 1)
    }
}
