// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes steady noise out of a microphone: a fan, hiss, hum. What it takes
//! out is learned all the time, while nobody speaks and between the words.
//!
//! The noise's power is followed after Gerkmann and Hendriks (2012), by how
//! likely it is that somebody speaks at each pitch, and the rest is made
//! quieter after Ephraim and Malah (1985), which leaves no warbling behind.

use std::f32::consts::{EULER_GAMMA, PI};

/// Samples looked at together, 21 ms, and how far apart the looks are.
const FRAME: usize = 1024;
const HOP: usize = FRAME / 2;
/// The pitches there are: the others mirror them.
const PITCHES: usize = FRAME / 2 + 1;
/// Noise is made this much quieter at most (12 dB). More would let the speech
/// sound as if it came out of nothing.
const LEAST_GAIN: f32 = 0.25;
/// Speech is this much louder than the noise when it's there (15 dB).
const SPEECH: f32 = 31.6;
/// How much the noise's power follows each look.
const FOLLOW: f32 = 0.2;
/// The first looks are taken for noise altogether.
const LEARNS: u32 = 6;
/// How much what was speech before counts for what is now.
const SMOOTH: f32 = 0.96;
/// Silence to the last bit is no noise to divide by.
const NOTHING: f32 = 1e-9;

#[derive(Debug, Clone, Copy, Default)]
struct Complex {
    re: f32,
    im: f32,
}

/// Left and right go through together, as the two parts of one number: what's
/// done to a pitch is done to both alike, so they come out apart again.
#[derive(Debug)]
pub(crate) struct Cleaner {
    window: Vec<f32>,
    turns: Vec<Complex>,
    /// What came in and wasn't looked at yet, after the half that was.
    waiting: Vec<[f32; 2]>,
    /// The half of the last look that the next one completes.
    rest: Vec<[f32; 2]>,
    spectrum: Vec<Complex>,
    noise: Vec<f32>,
    speaks: Vec<f32>,
    /// The power of the speech in the last look, by pitch.
    before: Vec<f32>,
    looks: u32,
}

impl Cleaner {
    pub(crate) fn new() -> Self {
        let turns = (0..FRAME / 2).map(|n| {
            let angle = -2.0 * PI * n as f32 / FRAME as f32;
            Complex { re: angle.cos(), im: angle.sin() }
        });
        Self {
            window: (0..FRAME).map(|n| (PI * (n as f32 + 0.5) / FRAME as f32).sin()).collect(),
            turns: turns.collect(),
            waiting: vec![[0.0; 2]; HOP],
            rest: vec![[0.0; 2]; HOP],
            spectrum: vec![Complex::default(); FRAME],
            noise: vec![0.0; PITCHES],
            speaks: vec![0.0; PITCHES],
            before: vec![0.0; PITCHES],
            looks: 0,
        }
    }

    /// Takes what a microphone sent, and gives what it could clean by now. In
    /// all that's the same samples, the last ones a little later.
    pub(crate) fn clean(&mut self, samples: impl Iterator<Item = [f32; 2]>, mut out: impl FnMut([f32; 2])) {
        for sample in samples {
            self.waiting.push(sample);
            if self.waiting.len() < FRAME {
                continue;
            }
            self.look();
            // The first half has what was there before the first sample.
            let begins = self.looks == 1;
            for n in 0..HOP {
                let ready = &self.spectrum[n];
                let pair = [ready.re + self.rest[n][0], ready.im + self.rest[n][1]];
                self.rest[n] = [self.spectrum[n + HOP].re, self.spectrum[n + HOP].im];
                if !begins {
                    out(pair);
                }
            }
            self.waiting.drain(..HOP);
        }
    }

    /// Cleans the frame that waits; it's in `spectrum` then, as sound again.
    fn look(&mut self) {
        for ((part, sample), window) in self.spectrum.iter_mut().zip(&self.waiting).zip(&self.window) {
            *part = Complex { re: sample[0] * window, im: sample[1] * window };
        }
        transform(&mut self.spectrum, &self.turns);
        self.looks = self.looks.saturating_add(1);
        for pitch in 0..PITCHES {
            let mirror = (FRAME - pitch) % FRAME;
            let power_of = |part: Complex| part.re * part.re + part.im * part.im;
            let power = (power_of(self.spectrum[pitch]) + power_of(self.spectrum[mirror])) / 2.0;
            let gain = self.gain(pitch, power);
            for part in [pitch, mirror].into_iter().take(if pitch == mirror { 1 } else { 2 }) {
                self.spectrum[part].re *= gain;
                self.spectrum[part].im *= gain;
            }
        }
        // Back again: the same transform with the parts swapped.
        self.spectrum.iter_mut().for_each(|part| std::mem::swap(&mut part.re, &mut part.im));
        transform(&mut self.spectrum, &self.turns);
        for (part, window) in self.spectrum.iter_mut().zip(&self.window) {
            let scale = window / FRAME as f32;
            *part = Complex { re: part.im * scale, im: part.re * scale };
        }
    }

    /// What this pitch is made quieter by, when it's this strong now.
    fn gain(&mut self, pitch: usize, power: f32) -> f32 {
        let noise = &mut self.noise[pitch];
        if self.looks <= LEARNS {
            *noise += (power - *noise) / self.looks as f32;
        } else {
            let over = power / noise.max(NOTHING);
            let mut speaks = 1.0 / (1.0 + (1.0 + SPEECH) * (-over * SPEECH / (1.0 + SPEECH)).exp());
            let lately = &mut self.speaks[pitch];
            *lately = 0.9 * *lately + 0.1 * speaks;
            // Something that never stops is noise too.
            if *lately > 0.99 {
                speaks = speaks.min(0.99);
            }
            *noise += FOLLOW * (speaks * *noise + (1.0 - speaks) * power - *noise);
        }
        let noise = noise.max(NOTHING);
        let over = power / noise;
        let speech = SMOOTH * self.before[pitch] / noise + (1.0 - SMOOTH) * (over - 1.0).max(0.0);
        let share = speech / (1.0 + speech);
        let gain = (share * (0.5 * rest_of_integral(share * over)).exp()).clamp(LEAST_GAIN, 1.0);
        self.before[pitch] = gain * gain * power;
        gain
    }
}

/// The exponential integral E1, close enough for loudness: within a hundredth
/// (Abramowitz and Stegun 5.1.53 and 5.1.54).
fn rest_of_integral(x: f32) -> f32 {
    let x = x.max(1e-4);
    if x < 1.0 {
        return -x.ln() - EULER_GAMMA
            + x * (0.999_991_9 + x * (-0.249_910_6 + x * (0.055_199_7 - x * 0.009_760_0)));
    }
    let above = x * x + 2.334_733 * x + 0.250_621;
    let below = x * x + 3.330_657 * x + 1.681_534;
    (-x).exp() / x * above / below
}

/// The Fourier transform in place, after Cooley and Tukey.
fn transform(parts: &mut [Complex], turns: &[Complex]) {
    let size = parts.len();
    let bits = size.trailing_zeros();
    for n in 0..size {
        let other = n.reverse_bits() >> (usize::BITS - bits);
        if n < other {
            parts.swap(n, other);
        }
    }
    let mut half = 1;
    while half < size {
        let step = turns.len() / half;
        for group in parts.chunks_exact_mut(2 * half) {
            let (low, high) = group.split_at_mut(half);
            for ((low, high), turn) in low.iter_mut().zip(high).zip(turns.iter().step_by(step)) {
                let turned = Complex {
                    re: high.re * turn.re - high.im * turn.im,
                    im: high.re * turn.im + high.im * turn.re,
                };
                *high = Complex { re: low.re - turned.re, im: low.im - turned.im };
                *low = Complex { re: low.re + turned.re, im: low.im + turned.im };
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 48_000;

    /// Hiss, the same every time.
    fn hiss(count: usize, level: f32) -> Vec<f32> {
        let mut seed = 0x2545_F491u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        (0..count).map(|_| next() * level).collect()
    }

    /// Something like a voice: a tone with overtones that glides, in syllables
    /// with gaps, from the first second on.
    fn voice(count: usize) -> Vec<f32> {
        let mut phase = 0.0f32;
        let say = |n: usize| {
            let at = n as f32 / RATE as f32;
            phase = (phase + (140.0 + 30.0 * (at * 2.1).sin()) / RATE as f32).fract();
            let syllable = (at * 2.0 * PI * 1.7).sin().max(0.0).sqrt();
            let tone: f32 = (1..18).map(|k| (phase * k as f32 * 2.0 * PI).sin() / k as f32).sum();
            if n < RATE { 0.0 } else { tone * syllable * 0.15 }
        };
        (0..count).map(say).collect()
    }

    fn cleaned(left: &[f32], right: &[f32]) -> Vec<[f32; 2]> {
        let mut cleaner = Cleaner::new();
        let mut out = Vec::new();
        // In uneven pieces, as they come.
        let pairs: Vec<[f32; 2]> = left.iter().zip(right).map(|(l, r)| [*l, *r]).collect();
        for piece in pairs.chunks(347) {
            cleaner.clean(piece.iter().copied(), |pair| out.push(pair));
        }
        out
    }

    fn power(samples: impl Iterator<Item = f32>) -> f32 {
        let (sum, count) =
            samples.fold((0.0f64, 0u32), |(sum, count), s| (sum + f64::from(s * s), count + 1));
        (sum / f64::from(count.max(1))) as f32
    }

    fn decibels(ratio: f32) -> f32 {
        10.0 * ratio.log10()
    }

    #[test]
    fn what_has_no_noise_comes_out_as_it_went_in() {
        let (left, right) = (voice(RATE * 3), vec![0.0; RATE * 3]);
        let out = cleaned(&left, &right);
        assert!(out.len() + FRAME > left.len() && out.len() <= left.len(), "{}", out.len());
        // Sample for sample: it isn't shifted either.
        let wrong = power(out.iter().zip(&left).map(|(out, wanted)| out[0] - wanted));
        let all = power(left.iter().copied());
        assert!(decibels(all / wrong) > 25.0, "{} dB", decibels(all / wrong));
        assert!(power(out.iter().map(|out| out[1])) < 1e-9, "left stays out of right");
    }

    #[test]
    fn a_fan_goes_and_the_voice_stays() {
        let count = RATE * 6;
        let (noise, voice) = (hiss(count, 0.02), voice(count));
        let noisy: Vec<f32> = noise.iter().zip(&voice).map(|(n, v)| n + v).collect();
        let out = cleaned(&noisy, &noisy);
        // Before anybody speaks.
        let quiet = RATE / 2..RATE;
        let gone = power(noise[quiet.clone()].iter().copied()) / power(out[quiet].iter().map(|s| s[0]));
        assert!(decibels(gone) > 10.0, "{} dB of noise gone", decibels(gone));
        // And in all of it, what isn't the voice is much less than it was.
        let later = RATE * 2..out.len();
        let left = power(out[later.clone()].iter().zip(&voice[later.clone()]).map(|(out, v)| out[0] - v));
        let was = power(noise[later.clone()].iter().copied());
        assert!(decibels(was / left) > 4.0, "{} dB better", decibels(was / left));
        let loud = power(out[later.clone()].iter().map(|s| s[0])) / power(voice[later].iter().copied());
        assert!(decibels(loud).abs() < 1.0, "the voice changed by {} dB", decibels(loud));
    }

    #[test]
    fn a_fan_that_starts_later_goes_too() {
        let count = RATE * 8;
        let mut noise = hiss(count, 0.03);
        noise[..RATE * 2].iter_mut().for_each(|sample| *sample *= 0.1);
        let out = cleaned(&noise, &noise);
        let late = RATE * 6..RATE * 7;
        let gone = power(noise[late.clone()].iter().copied()) / power(out[late].iter().map(|s| s[1]));
        assert!(decibels(gone) > 9.0, "{} dB of noise gone", decibels(gone));
    }

    #[test]
    fn nothing_at_all_and_full_scale_do_no_harm() {
        let out = cleaned(&vec![0.0; RATE], &vec![0.0; RATE]);
        assert!(out.iter().flatten().all(|sample| *sample == 0.0));
        let loud: Vec<f32> = (0..RATE).map(|n| if n / 100 % 2 == 0 { 1.0 } else { -1.0 }).collect();
        assert!(
            cleaned(&loud, &loud).iter().flatten().all(|sample| sample.is_finite() && sample.abs() < 1.6)
        );
    }
}
