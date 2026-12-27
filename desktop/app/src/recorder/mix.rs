// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound of a recording: what each source captured, held to the
//! recording's clock and mixed, a block of 10 ms at a time.
//!
//! Each sound belongs to the moment it was captured, whenever it comes and
//! whenever it's mixed. A sound card's clock isn't the PC's, so a block takes
//! one sample more or less now and then, which nobody can hear.

use std::collections::VecDeque;

use super::denoise::Cleaner;

pub(crate) const RATE: u32 = 48_000;
/// Samples (left and right together) in a block of 10 ms.
pub(crate) const BLOCK: usize = 480;
/// A block as the encoder takes it: 16-bit, left and right in turn.
pub(crate) type Pcm = [i16; BLOCK * 2];

/// Off by this many samples it's corrected, one at a time.
const SLACK: f64 = 24.0;
/// Off by more than this isn't drift: the source stood still or jumped.
const LOST_US: f64 = 25_000.0;
const LOST: f64 = LOST_US * SAMPLES_PER_US;
const SAMPLES_PER_US: f64 = RATE as f64 / 1e6;
/// A source's clock is judged by what came in this time.
const WINDOW_US: u64 = 50_000;
/// How much the clock's estimate follows a source that is slower than
/// thought, in microseconds a microsecond.
const FOLLOW: f64 = 0.002;
/// The most kept of a source nobody reads.
const MOST_KEPT: usize = RATE as usize * 2;
/// A microphone that sent this much without anything in it is dead.
const DEAD: u64 = RATE as u64 * 4;
/// A mute, a pause and a hole fade this long instead of clicking.
const FADE: usize = BLOCK / 2;

/// What a source sent in a while.
#[derive(Debug)]
struct Window {
    since_us: u64,
    /// The earliest zero that any of it says.
    low_us: f64,
    /// How many samples had come before.
    before: u64,
}

/// When a source's samples were captured. A piece can come late but not
/// early, so the quickest ones lately tell.
#[derive(Debug, Default)]
struct Clock {
    /// When its first sample would have been captured, if it never stood still.
    zero_us: Option<f64>,
    window: Option<Window>,
    count: u64,
}

impl Clock {
    /// Its first `count` samples have come by `at_us`. After it stood still
    /// that gives the first sample from after that.
    fn heard(&mut self, count: u64, at_us: u64) -> Option<u64> {
        let says = at_us as f64 - count as f64 / SAMPLES_PER_US;
        let before = std::mem::replace(&mut self.count, count);
        let zero = self.zero_us.get_or_insert(says);
        let mut again = None;
        match &mut self.window {
            Some(window) if at_us.saturating_sub(window.since_us) < WINDOW_US => {
                window.low_us = window.low_us.min(says);
            }
            window => {
                let new = Window { since_us: at_us, low_us: says, before };
                if let Some(done) = window.replace(new) {
                    let late = done.low_us - *zero;
                    if late > LOST_US {
                        *zero = done.low_us;
                        again = Some(done.before);
                    } else {
                        *zero += late.clamp(0.0, (at_us - done.since_us) as f64 * FOLLOW);
                    }
                }
            }
        }
        *zero = zero.min(says);
        again
    }

    /// Which sample was captured at `at_us`.
    fn sample_at(&self, at_us: u64) -> Option<f64> {
        self.zero_us.map(|zero| (at_us as f64 - zero) * SAMPLES_PER_US)
    }
}

/// What a block takes from a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Take {
    /// This many samples, stretched over the block, after skipping some.
    /// `anew` when they don't follow what the last block took.
    Samples { skip: usize, count: usize, anew: bool },
    /// It has nothing from that moment.
    Nothing,
}

/// Reads a source in step with the recording.
#[derive(Debug, Default)]
struct Reader {
    clock: Clock,
    running: bool,
}

impl Reader {
    /// What the block that begins at `at_us` takes, when the source has sent
    /// `count` samples and the last `kept` of them are waiting.
    fn next(&mut self, count: u64, kept: usize, at_us: u64) -> Take {
        let was_running = std::mem::replace(&mut self.running, false);
        let Some(wanted) = self.clock.sample_at(at_us) else { return Take::Nothing };
        // How many of the waiting ones are from before the block.
        let off = wanted - (count - kept as u64) as f64;
        let take = if was_running && off.abs() <= LOST {
            let count = if off > SLACK {
                BLOCK + 1
            } else if off < -SLACK {
                BLOCK - 1
            } else {
                BLOCK
            };
            Take::Samples { skip: 0, count, anew: false }
        } else if off >= 0.0 {
            Take::Samples { skip: off as usize, count: BLOCK, anew: true }
        } else {
            Take::Nothing
        };
        match take {
            Take::Samples { skip, count, .. } if kept >= skip.saturating_add(count + 2) => {
                self.running = true;
                take
            }
            _ => Take::Nothing,
        }
    }
}

/// One source: the PC's sound, or a microphone.
#[derive(Debug)]
pub(crate) struct Voice {
    kept: VecDeque<[f32; 2]>,
    cleaner: Option<Cleaner>,
    /// How many samples it has sent, and how many of them have been cleaned.
    heard: u64,
    count: u64,
    reader: Reader,
    muted: bool,
    /// How loud it is made now, on its way to 0 or 1.
    gain: f32,
    /// The loudest piece since somebody looked.
    loudest: f32,
    /// It has sent something other than plain silence.
    alive: bool,
}

impl Voice {
    pub(crate) fn new() -> Self {
        Self {
            kept: VecDeque::new(),
            cleaner: None,
            heard: 0,
            count: 0,
            reader: Reader::default(),
            muted: false,
            gain: 0.0,
            loudest: 0.0,
            alive: false,
        }
    }

    /// A microphone without the noise around it.
    pub(crate) fn cleaned() -> Self {
        Self { cleaner: Some(Cleaner::new()), ..Self::new() }
    }

    /// Sound that came at `at_us`: 16-bit stereo, little-endian. Half a
    /// sample at the end is left out.
    pub(crate) fn push(&mut self, pcm: &[u8], at_us: u64) {
        let samples = pcm.as_chunks::<4>().0;
        self.heard += samples.len() as u64;
        let again = self.reader.clock.heard(self.heard, at_us);
        let samples = samples.iter().map(|s| {
            let left = i16::from_le_bytes([s[0], s[1]]);
            let right = i16::from_le_bytes([s[2], s[3]]);
            [f32::from(left) / 32_768.0, f32::from(right) / 32_768.0]
        });
        let mut power = 0.0;
        let samples = samples.inspect(|[left, right]| power += left * left + right * right);
        let before = self.kept.len();
        match &mut self.cleaner {
            Some(cleaner) => cleaner.clean(samples, |sample| self.kept.push_back(sample)),
            None => self.kept.extend(samples),
        }
        self.count += (self.kept.len() - before) as u64;
        self.alive |= power > 0.0;
        self.loudest = self.loudest.max((power / (2 * (pcm.len() / 4).max(1)) as f32).sqrt());
        if let Some(first) = again {
            let old = self.kept.len().saturating_sub(self.count.saturating_sub(first) as usize);
            self.kept.drain(..old);
        }
        if self.kept.len() > MOST_KEPT {
            self.kept.drain(..self.kept.len() - MOST_KEPT);
        }
    }

    /// How loud the loudest piece since the last look was: 1 is full scale.
    pub(crate) fn loudest(&mut self) -> f32 {
        std::mem::take(&mut self.loudest)
    }

    /// Whether it has sent a few seconds of plain silence, and nothing else.
    /// Every real microphone hears at least its own noise.
    pub(crate) fn is_dead(&self) -> bool {
        !self.alive && self.heard >= DEAD
    }

    pub(crate) fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Adds what this source captured in the 10 ms from `at_us` to `mix`.
    fn add_to(&mut self, mix: &mut [[f32; 2]; BLOCK], at_us: u64) {
        let Take::Samples { skip, count, anew } = self.reader.next(self.count, self.kept.len(), at_us) else {
            return;
        };
        self.kept.drain(..skip.min(self.kept.len()));
        if anew {
            // It fades in.
            self.gain = 0.0;
        }
        let step = 1.0 / FADE as f32;
        // The last block before the source runs dry fades out.
        let last = self.kept.len() < count + BLOCK + 2;
        let wanted = if self.muted || last { 0.0 } else { 1.0 };
        for (i, out) in mix.iter_mut().enumerate() {
            let at = i * count;
            let (whole, part) = (at / BLOCK, (at % BLOCK) as f32 / BLOCK as f32);
            let from = self.kept.get(whole).copied().unwrap_or_default();
            let to = self.kept.get(whole + 1).copied().unwrap_or(from);
            self.gain += (wanted - self.gain).clamp(-step, step);
            for side in 0..2 {
                out[side] += (from[side] + (to[side] - from[side]) * part) * self.gain;
            }
        }
        self.kept.drain(..count.min(self.kept.len()));
    }
}

/// Whether a block begins or ends a stretch of recording.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Edges {
    pub(crate) first: bool,
    pub(crate) last: bool,
}

/// The block that begins at `at_us`, of every voice together.
pub(crate) fn mix(voices: &mut [&mut Voice], at_us: u64, edges: Edges, out: &mut Pcm) {
    let mut sum = [[0.0f32; 2]; BLOCK];
    let several = voices.len() > 1;
    for voice in voices.iter_mut() {
        voice.add_to(&mut sum, at_us);
    }
    for (i, (pair, out)) in sum.iter().zip(out.as_chunks_mut::<2>().0).enumerate() {
        let mut fade = 1.0f32;
        if edges.first {
            fade = fade.min(i as f32 / FADE as f32);
        }
        if edges.last {
            fade = fade.min((BLOCK - 1 - i) as f32 / FADE as f32);
        }
        for (sample, out) in pair.iter().zip(out) {
            // One source alone passes as it is.
            let level = if several { soften(*sample) } else { *sample };
            *out = (level * fade * 32_767.0).round().clamp(-32_768.0, 32_767.0) as i16;
        }
    }
}

/// Two loud sources together stay under full scale without distorting: above
/// 0.8 the level bends towards 1.
fn soften(level: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let over = level.abs() - KNEE;
    if over <= 0.0 {
        return level;
    }
    (KNEE + (1.0 - KNEE) * (over / (1.0 - KNEE)).tanh()).copysign(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: usize, level: i16) -> Vec<u8> {
        std::iter::repeat_n(level.to_le_bytes(), samples * 2).flatten().collect()
    }

    const START: u64 = 5_000_000;

    /// A voice that captured `level` for `ms` from [`START`] on.
    fn voice(ms: u64, level: i16) -> Voice {
        let mut voice = Voice::new();
        speak(&mut voice, 0, ms, level);
        voice
    }

    /// `ms` more of it, from `from_ms` after [`START`], as it comes.
    fn speak(voice: &mut Voice, from_ms: u64, ms: u64, level: i16) {
        for ten in 1..=ms / 10 {
            voice.push(&pcm(BLOCK, level), START + (from_ms + ten * 10) * 1000);
        }
    }

    #[test]
    fn loudness_is_told_once_and_a_dead_microphone_is_noticed() {
        let mut heard = voice(100, 16_384);
        assert!((heard.loudest() - 0.5).abs() < 0.001);
        assert_eq!(heard.loudest(), 0.0, "nothing new came");
        assert!(!heard.is_dead());
        let mut dead = voice(3_000, 0);
        assert!(!dead.is_dead(), "too early to tell");
        speak(&mut dead, 3_000, 2_000, 0);
        assert!(dead.is_dead());
        speak(&mut dead, 5_000, 10, 1);
        assert!(!dead.is_dead());
        dead.push(&[1, 2, 3], START);
    }

    /// The block `n` after [`START`].
    fn block(voices: &mut [&mut Voice], n: u64) -> Pcm {
        let mut out = [0; BLOCK * 2];
        mix(voices, START + n * 10_000, Edges::default(), &mut out);
        out
    }

    /// Reads a source for `seconds`, whose clock is wrong by `ppm` and which
    /// comes in pieces of `piece` samples, each up to `late_us` late: how
    /// far off it was at worst after a while, in microseconds.
    fn stray(ppm: f64, piece: u64, late_us: u64, seconds: u64) -> f64 {
        let mut reader = Reader::default();
        let (mut count, mut read, mut seed, mut worst) = (0u64, 0u64, 7u64, 0.0f64);
        // When sample `n` is captured.
        let captured = |n: u64| START as f64 + n as f64 / SAMPLES_PER_US / (1.0 + ppm / 1e6);
        for n in 0..seconds * 100 {
            let at_us = START + n * 10_000;
            loop {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let comes = captured(count + piece) as u64 + (seed >> 33) % (late_us + 1);
                if comes > at_us + 250_000 {
                    break;
                }
                count += piece;
                reader.clock.heard(count, comes);
            }
            let Take::Samples { skip, count: taken, anew } =
                reader.next(count, (count - read) as usize, at_us)
            else {
                assert!(n < 2, "it never runs dry, but does at {n}");
                continue;
            };
            assert!(!anew || n < 2, "it never has to jump, but does at {n}");
            read += skip as u64;
            if n > 1_000 {
                worst = worst.max((captured(read) - at_us as f64).abs());
            }
            read += taken as u64;
        }
        worst
    }

    #[test]
    fn an_hour_of_drifting_clocks_stays_in_step() {
        for ppm in [0.0, 100.0, -100.0, 400.0, -400.0] {
            for (piece, late_us) in [(480, 0), (480, 8_000), (1_024, 15_000), (4_096, 5_000)] {
                let worst = stray(ppm, piece, late_us, 3600);
                assert!(worst < 5_000.0, "{ppm} ppm in pieces of {piece}, {late_us} late: {worst} off");
            }
        }
    }

    #[test]
    fn sound_is_heard_when_it_was_captured() {
        // Silence, and a sound that begins 100 ms in.
        let mut voice = voice(100, 0);
        speak(&mut voice, 100, 200, 8000);
        let blocks: Vec<Pcm> = (0..20).map(|n| block(&mut [&mut voice], n)).collect();
        let began = blocks.as_flattened().iter().position(|&s| s > 4000).expect("it's there") / 2;
        assert!(began.abs_diff(BLOCK * 10) <= 2, "at {began}");
    }

    #[test]
    fn mute_and_unmute_fade_and_the_time_goes_on() {
        let mut voice = voice(600, 8000);
        block(&mut [&mut voice], 0);
        voice.set_muted(true);
        let kept = voice.kept.len();
        let going = block(&mut [&mut voice], 1);
        assert!(going[0] > 7900 && going[BLOCK * 2 - 1] == 0);
        assert_eq!(block(&mut [&mut voice], 2), [0; BLOCK * 2]);
        assert_eq!(voice.kept.len(), kept - BLOCK * 2, "still read while muted");
        voice.set_muted(false);
        let back = block(&mut [&mut voice], 3);
        assert!(back[0] < 100 && back[BLOCK * 2 - 1] == 8000);
    }

    #[test]
    fn a_source_that_stops_leaves_silence_and_comes_back_on_time() {
        let mut voice = voice(100, 8000);
        // It stands still for 400 ms and 3 ms, as a sound card that sleeps.
        let mut blocks = Vec::new();
        for n in 0..90 {
            if n == 30 {
                for ten in 1..=60 {
                    voice.push(&pcm(BLOCK, 8000), START + 503_000 + ten * 10_000);
                }
            }
            blocks.push(block(&mut [&mut voice], n));
        }
        let samples = blocks.as_flattened();
        let jump = samples.windows(3).map(|w| (w[2] - w[0]).abs()).max();
        assert!(jump < Some(100), "it fades, a jump of {jump:?} would click");
        assert_eq!(blocks[20], [0; BLOCK * 2]);
        let again =
            BLOCK * 2 * 20 + samples[BLOCK * 2 * 20..].iter().position(|&s| s > 0).expect("it's back");
        assert!((503..=514).contains(&(again / 2 / 48)), "after {} ms", again / 2 / 48);
        assert_eq!(blocks[60][BLOCK], 8000);
    }

    #[test]
    fn sound_that_is_held_up_and_comes_all_at_once_is_not_moved() {
        let mut voice = voice(300, 100);
        for ten in 1..=20 {
            voice.push(&pcm(BLOCK, if ten <= 10 { 100 } else { 8000 }), START + 500_000 + ten);
        }
        speak(&mut voice, 500, 300, 8000);
        let blocks: Vec<Pcm> = (0..60).map(|n| block(&mut [&mut voice], n)).collect();
        let began = blocks.as_flattened().iter().position(|&s| s > 4000).expect("it's there") / 2;
        assert!(began.abs_diff(BLOCK * 40) <= 2, "at {began}");
    }

    #[test]
    fn a_source_nobody_read_keeps_only_its_newest() {
        let mut voice = voice(30_000, 100);
        assert_eq!(voice.kept.len(), MOST_KEPT);
        speak(&mut voice, 30_000, 100, 8000);
        block(&mut [&mut voice], 3_001);
        assert_eq!(block(&mut [&mut voice], 3_002)[BLOCK], 8000);
        assert_eq!(block(&mut [&mut voice], 100), [0; BLOCK * 2], "it has nothing from then");
    }

    #[test]
    fn two_loud_sources_stay_in_range_and_quiet_ones_add_up() {
        let both = |level: i16| {
            let (mut pc, mut mic) = (voice(600, level), voice(600, level));
            block(&mut [&mut pc, &mut mic], 0);
            block(&mut [&mut pc, &mut mic], 1)[BLOCK]
        };
        assert_eq!(both(5000), 10_000);
        let loud = both(30_000);
        assert!(loud > 31_000, "{loud}");
        assert_eq!(both(-30_000), -loud);
    }

    #[test]
    fn one_source_alone_passes_as_it_is() {
        let mut voice = voice(600, 32_000);
        block(&mut [&mut voice], 0);
        assert!((block(&mut [&mut voice], 1)[7] - 32_000).abs() <= 1);
    }

    #[test]
    fn a_stretch_of_recording_begins_and_ends_silent() {
        let mut voice = voice(600, 8000);
        block(&mut [&mut voice], 0);
        let mut out = [0; BLOCK * 2];
        mix(&mut [&mut voice], START + 10_000, Edges { first: true, last: true }, &mut out);
        assert_eq!((out[0], out[BLOCK * 2 - 1]), (0, 0));
        assert!(out[BLOCK] > 7900);
    }
}
