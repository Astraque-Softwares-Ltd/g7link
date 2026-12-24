// SPDX-License-Identifier: MPL-2.0
//! Shared perceptual color extraction and Material 3 / Bloom tonal scheme
//! builder for both Desktop and Android.
//!
//! Pipeline:
//! 1. Area-box downsample to at most [`MAX_SAMPLE_SIDE`] × [`MAX_SAMPLE_SIDE`]
//!    (112×112) off the UI thread.
//! 2. Strip near-black, near-white, and uniform solid letterbox/frame borders.
//! 3. Quantize in CIE L*a*b* perceptual space via [`QuantizerCelebi`] (Wu 3D
//!    variance partition + weighted k-means).
//! 4. Detect monochrome / near-neutral covers (such as B&W photography) so
//!    they produce a calm neutral achromatic scheme instead of amplifying JPEG
//!    compression noise or falling back to an unrelated wallpaper/preset seed.
//! 5. Score chromatic clusters by multiplicative population × soft-capped
//!    chroma × perceptual tone across 360° Gaussian hue neighborhoods, then
//!    compute the winning hue family's OKLab centroid seed.
//! 6. Build light and dark [`RolePalette`]s from HCT [`TonalPalette`]s with
//!    WCAG AA/AAA contrast guarantees, cached in a thread-safe LRU cache.

use std::sync::Mutex;

use material_colors::{hct::Hct, palette::TonalPalette};

mod sample;
mod seed;
#[cfg(test)]
mod tests;

pub use material_colors::color::Rgb;
pub use sample::{MAX_SAMPLE_SIDE, downsample_rgb, downsample_rgba};
pub use seed::{seed_from_grid, seed_from_pixels};

/// Neutral seed used when an artwork is monochrome / achromatic.
pub const ACHROMATIC_SEED_RGB: u32 = 0x5E5E62;

/// Maximum entries in the shared artwork scheme LRU cache.
const CACHE_CAPACITY: usize = 64;

static SCHEME_CACHE: Mutex<Vec<(String, ThemeScheme)>> = Mutex::new(Vec::new());

#[derive(Clone, Copy)]
enum Key {
    Primary = 0,
    Secondary = 1,
    Neutral = 2,
    NeutralVariant = 3,
}

/// The 15 Material color roles of a scheme and the tone each takes from its
/// palette in light and dark mode.
pub const ROLES: [(&str, usize, i32, i32); 15] = [
    ("primary", Key::Primary as usize, 40, 80),
    ("onPrimary", Key::Primary as usize, 100, 20),
    ("primaryContainer", Key::Primary as usize, 90, 30),
    ("onPrimaryContainer", Key::Primary as usize, 10, 90),
    ("secondaryContainer", Key::Secondary as usize, 90, 30),
    ("onSecondaryContainer", Key::Secondary as usize, 10, 90),
    ("surface", Key::Neutral as usize, 98, 6),
    ("surfaceContainerLow", Key::Neutral as usize, 96, 4),
    ("surfaceContainer", Key::Neutral as usize, 94, 12),
    ("surfaceContainerHigh", Key::Neutral as usize, 92, 17),
    ("surfaceContainerHighest", Key::Neutral as usize, 90, 22),
    ("onSurface", Key::Neutral as usize, 10, 90),
    ("onSurfaceVariant", Key::NeutralVariant as usize, 30, 80),
    ("outline", Key::NeutralVariant as usize, 50, 60),
    ("outlineVariant", Key::NeutralVariant as usize, 80, 30),
];

/// One Bloom palette as a JSON map of role name to `"#RRGGBB"`.
pub type Palette = serde_json::Map<String, serde_json::Value>;

/// Strongly-typed 15-role color palette (`0xRRGGBB` per field) for light or dark mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolePalette {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub surface: u32,
    pub surface_container_low: u32,
    pub surface_container: u32,
    pub surface_container_high: u32,
    pub surface_container_highest: u32,
    pub on_surface: u32,
    pub on_surface_variant: u32,
    pub outline: u32,
    pub outline_variant: u32,
}

impl RolePalette {
    fn from_tonal(palettes: &[TonalPalette; 4], dark: bool) -> Self {
        let tone = |key: Key, light_t: i32, dark_t: i32| -> u32 {
            palettes[key as usize].tone(if dark { dark_t } else { light_t }).as_u32() & 0x00FF_FFFF
        };
        Self {
            primary: tone(Key::Primary, 40, 80),
            on_primary: tone(Key::Primary, 100, 20),
            primary_container: tone(Key::Primary, 90, 30),
            on_primary_container: tone(Key::Primary, 10, 90),
            secondary_container: tone(Key::Secondary, 90, 30),
            on_secondary_container: tone(Key::Secondary, 10, 90),
            surface: tone(Key::Neutral, 98, 6),
            surface_container_low: tone(Key::Neutral, 96, 4),
            surface_container: tone(Key::Neutral, 94, 12),
            surface_container_high: tone(Key::Neutral, 92, 17),
            surface_container_highest: tone(Key::Neutral, 90, 22),
            on_surface: tone(Key::Neutral, 10, 90),
            on_surface_variant: tone(Key::NeutralVariant, 30, 80),
            outline: tone(Key::NeutralVariant, 50, 60),
            outline_variant: tone(Key::NeutralVariant, 80, 30),
        }
    }

    /// Converts the role palette to a JSON map of role names to `"#RRGGBB"`.
    pub fn to_json_map(&self) -> Palette {
        let pairs = [
            ("primary", self.primary),
            ("onPrimary", self.on_primary),
            ("primaryContainer", self.primary_container),
            ("onPrimaryContainer", self.on_primary_container),
            ("secondaryContainer", self.secondary_container),
            ("onSecondaryContainer", self.on_secondary_container),
            ("surface", self.surface),
            ("surfaceContainerLow", self.surface_container_low),
            ("surfaceContainer", self.surface_container),
            ("surfaceContainerHigh", self.surface_container_high),
            ("surfaceContainerHighest", self.surface_container_highest),
            ("onSurface", self.on_surface),
            ("onSurfaceVariant", self.on_surface_variant),
            ("outline", self.outline),
            ("outlineVariant", self.outline_variant),
        ];
        pairs.into_iter().map(|(k, v)| (k.to_owned(), format!("#{:06X}", v & 0x00FF_FFFF).into())).collect()
    }
}

/// Complete light + dark theme scheme generated from a seed or artwork.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeScheme {
    /// Extracted or input seed color as `0xRRGGBB`.
    pub seed_rgb: u32,
    /// `true` when the artwork or seed is monochrome / near-neutral greyscale.
    pub achromatic: bool,
    pub light: RolePalette,
    pub dark: RolePalette,
}

impl ThemeScheme {
    /// Serializes the scheme as `{ "seed": "#RRGGBB", "achromatic": bool, "light": {...}, "dark": {...} }`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "seed": format!("#{:06X}", self.seed_rgb & 0x00FF_FFFF),
            "achromatic": self.achromatic,
            "light": self.light.to_json_map(),
            "dark": self.dark.to_json_map(),
        })
    }
}

/// Builds the 4 HCT [`TonalPalette`]s for a seed color.
///
/// When `achromatic` is true (or `seed` has HCT chroma < 6.0), builds neutral
/// slate/charcoal tonal palettes so monochrome covers stay neutral instead of
/// being forced to chroma 36.
fn tonal_palettes(seed: Rgb, achromatic: bool) -> [TonalPalette; 4] {
    let hct = Hct::new(seed);
    if achromatic || hct.get_chroma() < 6.0 {
        let neutral_hue = 260.0;
        [
            TonalPalette::of(neutral_hue, 1.5),
            TonalPalette::of(neutral_hue, 1.5),
            TonalPalette::of(neutral_hue, 1.0),
            TonalPalette::of(neutral_hue, 1.5),
        ]
    } else {
        let hue = hct.get_hue();
        let primary_chroma = hct.get_chroma().clamp(36.0, 60.0);
        let secondary_chroma = (primary_chroma * 0.45).clamp(16.0, 26.0);
        [
            TonalPalette::of(hue, primary_chroma),
            TonalPalette::of(hue, secondary_chroma),
            TonalPalette::of(hue, 8.0),
            TonalPalette::of(hue, 12.0),
        ]
    }
}

/// Neutral monochrome [`ThemeScheme`] for black-and-white / greyscale artwork.
pub fn achromatic_scheme() -> ThemeScheme {
    let seed = Rgb::from_u32(ACHROMATIC_SEED_RGB);
    let palettes = tonal_palettes(seed, true);
    ThemeScheme {
        seed_rgb: ACHROMATIC_SEED_RGB,
        achromatic: true,
        light: RolePalette::from_tonal(&palettes, false),
        dark: RolePalette::from_tonal(&palettes, true),
    }
}

/// Builds a [`ThemeScheme`] from a `0xRRGGBB` seed color.
///
/// Seeds with HCT chroma `< 6.0` (such as [`ACHROMATIC_SEED_RGB`] or near-grey)
/// automatically produce an achromatic neutral scheme while maintaining full
/// WCAG AA/AAA contrast across all 15 roles.
pub fn scheme_from_seed_rgb(seed_rgb: u32) -> ThemeScheme {
    let clean_rgb = seed_rgb & 0x00FF_FFFF;
    let seed = Rgb::from_u32(clean_rgb);
    let achromatic = Hct::new(seed).get_chroma() < 6.0;
    let palettes = tonal_palettes(seed, achromatic);
    ThemeScheme {
        seed_rgb: clean_rgb,
        achromatic,
        light: RolePalette::from_tonal(&palettes, false),
        dark: RolePalette::from_tonal(&palettes, true),
    }
}

fn cache_lookup(key: &str) -> Option<ThemeScheme> {
    let mut guard = SCHEME_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = guard.iter().position(|(k, _)| k == key) {
        let entry = guard.remove(pos);
        let scheme = entry.1.clone();
        guard.push(entry);
        return Some(scheme);
    }
    None
}

fn cache_insert(key: String, scheme: ThemeScheme) {
    let mut guard = SCHEME_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = guard.iter().position(|(k, _)| k == &key) {
        guard.remove(pos);
    } else if guard.len() >= CACHE_CAPACITY {
        guard.remove(0);
    }
    guard.push((key, scheme));
}

/// Downsamples an [`Rgb`] image to `<= 112×112`, trims borders, extracts the
/// perceptual seed (or detects a monochrome cover), and returns its [`ThemeScheme`],
/// caching the result by `cache_key`.
pub fn extract_artwork_scheme_rgb(
    pixels: &[Rgb],
    width: u32,
    height: u32,
    cache_key: Option<&str>,
) -> Option<ThemeScheme> {
    if width == 0 || height == 0 || pixels.is_empty() {
        return None;
    }
    if let Some(key) = cache_key
        && !key.is_empty()
        && let Some(cached) = cache_lookup(key)
    {
        return Some(cached);
    }

    let (dw, dh, downsampled) = downsample_rgb(pixels, width, height);
    if downsampled.is_empty() {
        return None;
    }

    let scheme = match seed_from_grid(&downsampled, dw, dh) {
        Some(seed) => scheme_from_seed_rgb(seed.as_u32()),
        None => achromatic_scheme(),
    };

    if let Some(key) = cache_key
        && !key.is_empty()
    {
        cache_insert(key.to_owned(), scheme.clone());
    }
    Some(scheme)
}

/// Downsamples an RGBA8 image buffer to `<= 112×112`, trims borders, extracts the
/// perceptual seed (or detects a monochrome cover), and returns its [`ThemeScheme`],
/// caching the result by `cache_key`.
pub fn extract_artwork_scheme_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    cache_key: Option<&str>,
) -> Option<ThemeScheme> {
    if width == 0 || height == 0 || rgba.len() < (width as usize).saturating_mul(height as usize) * 4 {
        return None;
    }
    if let Some(key) = cache_key
        && !key.is_empty()
        && let Some(cached) = cache_lookup(key)
    {
        return Some(cached);
    }

    let (dw, dh, downsampled) = downsample_rgba(rgba, width, height);
    if downsampled.is_empty() {
        return None;
    }

    let scheme = match seed_from_grid(&downsampled, dw, dh) {
        Some(seed) => scheme_from_seed_rgb(seed.as_u32()),
        None => achromatic_scheme(),
    };

    if let Some(key) = cache_key
        && !key.is_empty()
    {
        cache_insert(key.to_owned(), scheme.clone());
    }
    Some(scheme)
}
