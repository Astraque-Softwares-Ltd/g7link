// SPDX-License-Identifier: GPL-3.0-or-later
//! What a recording is made at. Nothing here knows a particular computer: the
//! sizes come from the screen, and what this one can keep up with is measured
//! by encoding a few pictures.

use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use super::source::nv12_len;
use crate::pc_mirror::ScreenEncoder;

/// Frame rates offered.
pub(crate) const RATES: [u32; 2] = [60, 30];
/// Shorter sides offered below the screen's own.
const SIDES: [u32; 4] = [2160, 1440, 1080, 720];
/// The part of a picture's time that encoding may take: capturing and
/// converting need theirs, and so does what's being recorded.
const BUDGET: f64 = 0.35;
/// Pictures encoded to measure. The first is a keyframe and isn't counted.
const TRIED: u32 = 12;

/// How much detail is kept, for how large a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
    Low,
    #[default]
    Standard,
    High,
}

impl Level {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Level::Low => "low",
            Level::Standard => "standard",
            Level::High => "high",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Level> {
        [Level::Low, Level::Standard, Level::High].into_iter().find(|level| level.name() == name)
    }

    /// Bits for each pixel of each picture.
    fn bits(self) -> f64 {
        match self {
            Level::Low => 0.06,
            Level::Standard => 0.10,
            Level::High => 0.16,
        }
    }
}

/// How the pictures are encoded. H.264 plays everywhere; HEVC has room for
/// the largest screens and makes smaller files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Codec {
    #[default]
    H264,
    Hevc,
}

impl Codec {
    /// What the encoders call it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Codec::H264 => "h264",
            Codec::Hevc => "h265",
        }
    }

    /// The part of H.264's bits it needs for the same picture.
    fn bits(self) -> f64 {
        match self {
            Codec::H264 => 1.0,
            Codec::Hevc => 0.65,
        }
    }
}

/// Which of them the user wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Format {
    /// H.264, and HEVC for what is too large for it.
    #[default]
    Automatic,
    H264,
    Hevc,
}

impl Format {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Format::Automatic => "automatic",
            Format::H264 => "h264",
            Format::Hevc => "hevc",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Format> {
        [Format::Automatic, Format::H264, Format::Hevc].into_iter().find(|format| format.name() == name)
    }

    /// What to try for a picture of this size, the best first.
    fn codecs(self, width: u32, height: u32) -> &'static [Codec] {
        match self {
            Format::H264 => &[Codec::H264],
            Format::Automatic if !beyond_h264(width, height) => &[Codec::H264, Codec::Hevc],
            Format::Automatic | Format::Hevc => &[Codec::Hevc, Codec::H264],
        }
    }
}

/// Whether a picture is larger than H.264 has a level for (5.2), or wider than
/// the graphics cards' H.264 encoders go.
fn beyond_h264(width: u32, height: u32) -> bool {
    width.max(height) > 4096 || u64::from(width) * u64::from(height) > 4096 * 2304
}

/// The size, rate and codec of a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shape {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: u32,
    #[serde(default)]
    pub(crate) codec: Codec,
}

impl Shape {
    pub(crate) fn new(width: u32, height: u32, fps: u32) -> Shape {
        Shape { width, height, fps, codec: Codec::H264 }
    }

    pub(crate) fn bitrate(self, level: Level) -> u32 {
        let pixels = f64::from(self.width) * f64::from(self.height) * f64::from(self.fps);
        (pixels * level.bits() * self.codec.bits()).clamp(1_000_000.0, 400_000_000.0) as u32
    }

    /// What's less work, on a `width` x `height` screen: a lower rate, and
    /// then the next smaller size. The smallest stays as it is.
    pub(crate) fn easier(self, width: u32, height: u32) -> Shape {
        if let Some(fps) = RATES.into_iter().find(|fps| *fps < self.fps) {
            return Shape { fps, ..self };
        }
        let smaller = sizes(width, height).into_iter().find(|(w, h)| *w < self.width && *h < self.height);
        smaller.map_or(self, |(width, height)| Shape { width, height, ..self })
    }

    /// The larger of two is better, and then the smoother one.
    pub(crate) fn rank(self) -> (u64, u32) {
        (u64::from(self.width) * u64::from(self.height), self.fps)
    }

    /// The best there is for a `width` x `height` screen.
    pub(crate) fn best(width: u32, height: u32) -> Shape {
        Shape::new(even(width), even(height), RATES[0])
    }

    fn frame_time(self) -> Duration {
        Duration::from_secs(1) / self.fps.max(1)
    }
}

/// How a recording's pictures are encoded. It's kept in the file, so that what
/// has to be encoded again after a cut is encoded alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Recipe {
    pub(crate) shape: Shape,
    pub(crate) bitrate: u32,
}

impl Recipe {
    pub(crate) fn to_bytes(self) -> Vec<u8> {
        serde_json::to_vec(&self).unwrap_or_default()
    }

    /// What `to_bytes` gave, if it fits a video of this size.
    pub(crate) fn from_bytes(bytes: &[u8], width: u32, height: u32) -> Option<Recipe> {
        let recipe: Recipe = serde_json::from_slice(bytes).ok()?;
        let Shape { fps, .. } = recipe.shape;
        let fits = (recipe.shape.width, recipe.shape.height) == (width, height);
        (fits && (1..=240).contains(&fps) && (100_000..=400_000_000).contains(&recipe.bitrate))
            .then_some(recipe)
    }
}

/// Encoders take even sizes only.
fn even(length: u32) -> u32 {
    (length & !1).max(2)
}

/// The sizes a `width` x `height` screen can be recorded at: its own first,
/// then smaller ones of the same shape. Never a larger one, which would only
/// be a blurred picture.
pub(crate) fn sizes(width: u32, height: u32) -> Vec<(u32, u32)> {
    let own = (even(width), even(height));
    let short = width.min(height).max(1);
    let scaled = |length: u32, side: u32| {
        even(((u64::from(length) * u64::from(side) + u64::from(short) / 2) / u64::from(short)) as u32)
    };
    let smaller = SIDES.into_iter().filter(|side| *side < short);
    std::iter::once(own).chain(smaller.map(|side| (scaled(width, side), scaled(height, side)))).collect()
}

/// Encodes test pictures at a shape and says how long one takes, or `None`
/// when there's no encoder for it.
pub(crate) trait Measure {
    fn measure(&mut self, shape: Shape) -> Option<Duration>;
}

/// The largest shape this computer keeps up with, trying the best first. If
/// it keeps up with none, the smallest one that works at all.
pub(crate) fn pick(width: u32, height: u32, format: Format, measure: &mut impl Measure) -> Option<Shape> {
    let mut works = None;
    for (width, height) in sizes(width, height) {
        for codec in format.codecs(width, height) {
            let shape = |fps| Shape { width, height, fps, codec: *codec };
            let Some(took) = measure.measure(shape(RATES[0])) else { continue };
            let keeps_up = |shape: &Shape| took <= shape.frame_time().mul_f64(BUDGET);
            if let Some(shape) = RATES.map(shape).into_iter().find(keeps_up) {
                return Some(shape);
            }
            works = Some(shape(RATES[1]));
            break;
        }
    }
    works
}

/// What a `wanted` shape becomes on this computer: the codec that takes its
/// size, or else the next smaller size. Only what may be too large for H.264
/// is tried.
pub(crate) fn settle(screen: (u32, u32), wanted: Shape, format: Format, measure: &mut impl Measure) -> Shape {
    let fits = |(width, height): &(u32, u32)| *width <= wanted.width && *height <= wanted.height;
    for (width, height) in sizes(screen.0, screen.1).into_iter().filter(fits) {
        let codecs = format.codecs(width, height);
        let shape = Shape { width, height, codec: codecs[0], ..wanted };
        if shape.codec == Codec::H264 && !beyond_h264(width, height) {
            return shape;
        }
        let shapes = codecs.iter().map(|codec| Shape { codec: *codec, ..shape });
        if let Some(works) = shapes.into_iter().find(|shape| measure.measure(*shape).is_some()) {
            return works;
        }
    }
    wanted
}

/// The shape for what the user chose (a shorter side, a rate), the rest from
/// `picked`. A size the screen doesn't have (another one is recorded now)
/// falls back to the nearest smaller one.
pub(crate) fn chosen(
    width: u32,
    height: u32,
    side: Option<u32>,
    fps: Option<u32>,
    picked: Option<Shape>,
) -> Shape {
    let sizes = sizes(width, height);
    let own = sizes[0];
    let picked = picked.unwrap_or(Shape::new(own.0, own.1, 30));
    let (width, height) = match side {
        None => (picked.width, picked.height),
        Some(side) => sizes.iter().copied().find(|(w, h)| *w.min(h) <= side).unwrap_or(own),
    };
    let fps = fps.filter(|fps| RATES.contains(fps)).unwrap_or(picked.fps);
    Shape { width, height, fps, codec: picked.codec }
}

/// Measures with this computer's own encoder.
#[derive(Debug, Default)]
pub(crate) struct Encoders {
    last: Option<(Shape, Option<Duration>)>,
    name: Option<String>,
}

impl Encoders {
    /// The encoder measured last.
    pub(crate) fn name(self) -> Option<String> {
        self.name
    }

    /// Whether two names are the same encoder: what follows the first word is
    /// how it's set for one recording.
    pub(crate) fn same(one: &str, other: &str) -> bool {
        one.split(' ').next() == other.split(' ').next()
    }
}

impl Measure for Encoders {
    fn measure(&mut self, shape: Shape) -> Option<Duration> {
        // The time for a picture hardly depends on the rate.
        if let Some((last, took)) = self.last
            && last == (Shape { fps: last.fps, ..shape })
        {
            return took;
        }
        let took = encode_test_pictures(shape, &mut self.name);
        tracing::info!(
            width = shape.width,
            height = shape.height,
            codec = shape.codec.name(),
            ms = took.map(|t| t.as_secs_f64() * 1000.0),
            "measured the encoder for a recording"
        );
        self.last = Some((shape, took));
        took
    }
}

/// This computer's encoder for a recording.
pub(crate) fn open_encoder(shape: Shape, bitrate: u32) -> Result<ScreenEncoder, String> {
    ScreenEncoder::new_for_codec(shape.codec.name(), shape.width, shape.height, shape.fps, bitrate)
}

static HEVC: OnceLock<bool> = OnceLock::new();

/// Whether this computer can make HEVC, as far as it was tried.
pub(crate) fn has_hevc() -> bool {
    HEVC.get().copied().unwrap_or(false)
}

/// Tries whether it can, once. Only a graphics card does here.
pub(crate) fn try_hevc() -> bool {
    *HEVC.get_or_init(|| {
        let shape = Shape { codec: Codec::Hevc, ..Shape::new(1280, 720, 30) };
        open_encoder(shape, shape.bitrate(Level::Standard)).is_ok()
    })
}

fn encode_test_pictures(shape: Shape, name: &mut Option<String>) -> Option<Duration> {
    let never = std::sync::atomic::AtomicBool::new(false);
    let bitrate = shape.bitrate(Level::Standard);
    let mut encoder = open_encoder(shape, bitrate)
        .inspect_err(|error| tracing::info!(%error, "no encoder for a recording at this size"))
        .ok()?;
    *name = Some(encoder.name());
    let mut nv12 = Vec::new();
    let (mut took, mut came) = (Vec::new(), false);
    let hns = i64::from(10_000_000 / shape.fps.max(1));
    for i in 0..TRIED {
        test_picture(&mut nv12, shape.width, shape.height, i);
        let began = Instant::now();
        came |= !encoder.encode(&nv12, i64::from(i) * hns, hns, &never).ok()?.is_empty();
        if i > 0 {
            took.push(began.elapsed());
        }
        // Hopeless already: don't keep the user waiting for the rest.
        if took.len() == 3 && took.iter().all(|t| *t > shape.frame_time() * 4) {
            break;
        }
    }
    took.sort_unstable();
    // The slowest but one: one hiccup isn't the encoder's.
    came.then(|| took[took.len().saturating_sub(2)])
}

/// A picture like a desktop with text that scrolls: rows of light and dark
/// strokes on a plain ground, moved a little for each `step`.
fn test_picture(nv12: &mut Vec<u8>, width: u32, height: u32, step: u32) {
    nv12.clear();
    nv12.resize(nv12_len(width, height), 128);
    let luma = width as usize * height as usize;
    for (row, pixels) in nv12[..luma].chunks_exact_mut(width as usize).enumerate() {
        let line = row + step as usize * 8;
        let blank = line % 24 > 15;
        for (column, pixel) in pixels.iter_mut().enumerate() {
            let mixed =
                (column as u32).wrapping_mul(2_654_435_761) ^ ((line / 24) as u32).wrapping_mul(40_503);
            let stroke = (mixed >> 7) & 7 < 3;
            *pixel = if !blank && stroke && column % 640 < 480 { 40 } else { 220 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer that needs `ns` for a pixel, and can't encode a longer side
    /// than `most`, or `hevc` in HEVC.
    struct Fake {
        ns: f64,
        most: u32,
        hevc: u32,
    }

    impl Measure for Fake {
        fn measure(&mut self, shape: Shape) -> Option<Duration> {
            let pixels = f64::from(shape.width) * f64::from(shape.height);
            let most = if shape.codec == Codec::Hevc { self.hevc } else { self.most };
            let fits = shape.width.max(shape.height) <= most;
            fits.then(|| Duration::from_secs_f64(pixels * self.ns / 1e9))
        }
    }

    fn shape(width: u32, height: u32, fps: u32) -> Shape {
        Shape::new(width, height, fps)
    }

    const AUTO: Format = Format::Automatic;

    #[test]
    fn sizes_are_the_screens_own_and_smaller_ones_of_its_shape() {
        assert_eq!(sizes(3840, 2160), [(3840, 2160), (2560, 1440), (1920, 1080), (1280, 720)]);
        assert_eq!(sizes(1920, 1200), [(1920, 1200), (1728, 1080), (1152, 720)]);
        assert_eq!(sizes(1366, 768), [(1366, 768), (1280, 720)]);
        assert_eq!(sizes(5120, 1440), [(5120, 1440), (3840, 1080), (2560, 720)]);
        assert_eq!(sizes(1080, 1920), [(1080, 1920), (720, 1280)], "a screen on its side");
        assert_eq!(sizes(800, 600), [(800, 600)]);
        for (width, height) in [(3456, 2234), (2256, 1504), (1279, 719), (2880, 1919)] {
            let all = sizes(width, height);
            assert!(all.iter().all(|(w, h)| w % 2 == 0 && h % 2 == 0 && *w <= width && *h <= height));
        }
    }

    #[test]
    fn a_fast_computer_records_the_whole_screen_smoothly_and_a_slow_one_what_it_can() {
        let mut fast = Fake { ns: 0.4, most: 8192, hevc: 0 };
        assert_eq!(pick(3840, 2160, AUTO, &mut fast), Some(shape(3840, 2160, 60)));
        let mut fair = Fake { ns: 4.0, most: 8192, hevc: 0 };
        assert_eq!(pick(1920, 1080, AUTO, &mut fair), Some(shape(1920, 1080, 30)));
        let mut slow = Fake { ns: 7.0, most: 8192, hevc: 0 };
        assert_eq!(pick(3840, 2160, AUTO, &mut slow), Some(shape(1280, 720, 30)));
        assert_eq!(pick(1366, 768, AUTO, &mut slow), Some(shape(1366, 768, 30)));
        let mut hopeless = Fake { ns: 100.0, most: 8192, hevc: 0 };
        assert_eq!(pick(1920, 1080, AUTO, &mut hopeless), Some(shape(1280, 720, 30)));
    }

    #[test]
    fn a_size_the_encoder_refuses_gives_way_to_one_it_takes() {
        let mut narrow = Fake { ns: 0.4, most: 4096, hevc: 0 };
        assert_eq!(pick(5120, 1440, AUTO, &mut narrow), Some(shape(3840, 1080, 60)));
        assert_eq!(pick(5120, 2880, AUTO, &mut narrow), Some(shape(3840, 2160, 60)));
        assert_eq!(pick(1920, 1080, AUTO, &mut Fake { ns: 0.4, most: 100, hevc: 0 }), None);
    }

    #[test]
    fn a_screen_too_large_for_h264_is_recorded_whole_in_hevc() {
        let hevc = |width, height| Shape { codec: Codec::Hevc, ..shape(width, height, 60) };
        let mut card = Fake { ns: 0.2, most: 4096, hevc: 8192 };
        assert_eq!(pick(5120, 1440, AUTO, &mut card), Some(hevc(5120, 1440)));
        assert_eq!(pick(5120, 2880, AUTO, &mut card), Some(hevc(5120, 2880)));
        assert_eq!(pick(3840, 2160, AUTO, &mut card), Some(shape(3840, 2160, 60)), "H.264 where it can");
        assert_eq!(pick(5120, 1440, Format::H264, &mut card), Some(shape(3840, 1080, 60)));
        assert_eq!(pick(1920, 1080, Format::Hevc, &mut card), Some(hevc(1920, 1080)));
        let mut without = Fake { ns: 0.2, most: 4096, hevc: 0 };
        assert_eq!(pick(1920, 1080, Format::Hevc, &mut without), Some(shape(1920, 1080, 60)));

        // Sizes the user chose, which aren't measured.
        let whole = shape(5120, 1440, 30);
        let settled = |format, card: &mut Fake| settle((5120, 1440), whole, format, card);
        assert_eq!(settled(AUTO, &mut card), Shape { codec: Codec::Hevc, ..whole });
        assert_eq!(settled(Format::H264, &mut card), shape(3840, 1080, 30));
        assert_eq!(settled(AUTO, &mut without), shape(3840, 1080, 30));
        let never = &mut Fake { ns: 0.2, most: 0, hevc: 0 };
        assert_eq!(
            settle((1920, 1080), shape(1280, 720, 60), AUTO, never),
            shape(1280, 720, 60),
            "not tried"
        );
    }

    #[test]
    fn less_work_is_a_lower_rate_and_then_a_smaller_picture() {
        let mut now = shape(2560, 1440, 60);
        let mut steps = Vec::new();
        for _ in 0..5 {
            now = now.easier(2560, 1440);
            steps.push((now.height, now.fps));
        }
        assert_eq!(steps, [(1440, 30), (1080, 30), (720, 30), (720, 30), (720, 30)]);
    }

    #[test]
    fn a_choice_wins_and_fits_the_screen_recorded_now() {
        let picked = Some(shape(2560, 1440, 60));
        assert_eq!(chosen(2560, 1440, None, None, picked), shape(2560, 1440, 60));
        assert_eq!(chosen(2560, 1440, Some(1080), None, picked), shape(1920, 1080, 60));
        assert_eq!(chosen(2560, 1440, Some(1080), Some(30), picked), shape(1920, 1080, 30));
        assert_eq!(chosen(1366, 768, Some(1080), None, None), shape(1366, 768, 30), "a smaller screen");
        assert_eq!(chosen(2560, 1440, None, Some(17), picked).fps, 60, "not a rate there is");
    }

    #[test]
    fn detail_costs_bits() {
        let hd = shape(1920, 1080, 30);
        assert_eq!(hd.bitrate(Level::Standard), 6_220_800);
        assert!(hd.bitrate(Level::Low) < hd.bitrate(Level::Standard));
        assert!(hd.bitrate(Level::High) > hd.bitrate(Level::Standard));
        assert_eq!(shape(320, 240, 30).bitrate(Level::Low), 1_000_000);
        let hevc = Shape { codec: Codec::Hevc, ..hd };
        assert!(hevc.bitrate(Level::Standard) < hd.bitrate(Level::Standard));
    }

    #[test]
    fn test_pictures_are_whole_and_move() {
        let (mut one, mut two) = (Vec::new(), Vec::new());
        test_picture(&mut one, 1366, 768, 0);
        test_picture(&mut two, 1366, 768, 1);
        assert_eq!(one.len(), nv12_len(1366, 768));
        assert_ne!(one, two);
    }
}
