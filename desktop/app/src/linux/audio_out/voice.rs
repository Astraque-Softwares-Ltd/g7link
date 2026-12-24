// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing a microphone: an adaptive jitter buffer that stays as short as it
//! can, with smooth sample interpolation.

use std::{
    collections::VecDeque,
    sync::{atomic::Ordering, mpsc::Receiver},
    thread,
    time::{Duration, Instant},
};

use super::{Output, Shared, Sound};

const BYTES_PER_SAMPLE: usize = 2;
const JITTER_START_MS: usize = 40;
const JITTER_LOW_MS: usize = 20;
const JITTER_TARGET_MS: usize = 80;
const JITTER_HIGH_MS: usize = 160;
const JITTER_MAX_MS: usize = 220;

/// Linearly interpolates two interleaved `s16le` frames (`a` and `b`) into `out`.
fn interpolate_frame_s16le(a: &[u8], b: &[u8], out: &mut [u8]) {
    let len = a.len().min(b.len()).min(out.len()) & !1;
    for i in (0..len).step_by(2) {
        let sa = i16::from_le_bytes([a[i], a[i + 1]]);
        let sb = i16::from_le_bytes([b[i], b[i + 1]]);
        let mid = ((i32::from(sa) + i32::from(sb)) / 2) as i16;
        let bytes = mid.to_le_bytes();
        out[i] = bytes[0];
        out[i + 1] = bytes[1];
    }
}

#[derive(Debug)]
struct Jitter {
    pcm: VecDeque<u8>,
    frame_bytes: usize,
    start_bytes: usize,
    low_bytes: usize,
    target_bytes: usize,
    high_bytes: usize,
    max_bytes: usize,
    primed: bool,
    last_frame: Vec<u8>,
}

impl Jitter {
    fn new(rate: u32, channels: u16) -> Self {
        let frame_bytes = (channels as usize).max(1) * BYTES_PER_SAMPLE;
        let bytes_per_ms = ((rate as usize) * frame_bytes / 1000).max(frame_bytes);
        let align = |ms: usize| {
            let raw = (ms * bytes_per_ms).max(frame_bytes);
            (raw / frame_bytes) * frame_bytes
        };
        Self {
            pcm: VecDeque::with_capacity(align(JITTER_MAX_MS)),
            frame_bytes,
            start_bytes: align(JITTER_START_MS),
            low_bytes: align(JITTER_LOW_MS),
            target_bytes: align(JITTER_TARGET_MS),
            high_bytes: align(JITTER_HIGH_MS),
            max_bytes: align(JITTER_MAX_MS),
            primed: false,
            last_frame: vec![0u8; frame_bytes],
        }
    }

    fn push(&mut self, data: &[u8]) {
        let usable = (data.len() / self.frame_bytes) * self.frame_bytes;
        if usable == 0 {
            return;
        }
        self.pcm.extend(&data[..usable]);
        if self.pcm.len() > self.max_bytes {
            let drop = ((self.pcm.len() - self.target_bytes) / self.frame_bytes) * self.frame_bytes;
            self.pcm.drain(..drop.min(self.pcm.len()));
        }
        if self.pcm.len() >= self.start_bytes {
            self.primed = true;
        }
    }

    fn pull(&mut self, dst: &mut [u8], frames: usize) -> bool {
        let total_bytes = (frames * self.frame_bytes).min(dst.len());
        if !self.primed {
            dst[..total_bytes].fill(0);
            return false;
        }

        if self.pcm.len() > self.high_bytes && frames >= 8 {
            for _ in 0..self.frame_bytes {
                let _ = self.pcm.pop_front();
            }
        }

        let available_frames = self.pcm.len() / self.frame_bytes;
        if available_frames == 0 {
            self.primed = false;
            self.last_frame.fill(0);
            dst[..total_bytes].fill(0);
            return false;
        }

        let stretch = self.pcm.len() < self.low_bytes && frames >= 16;
        let mut written = 0usize;
        let mut produced_frames = 0usize;
        let mut next_peek = vec![0u8; self.frame_bytes];

        while produced_frames < frames && written + self.frame_bytes <= total_bytes {
            if self.pcm.len() >= self.frame_bytes {
                for b in &mut self.last_frame {
                    *b = self.pcm.pop_front().unwrap_or(0);
                }
                dst[written..written + self.frame_bytes].copy_from_slice(&self.last_frame);
                written += self.frame_bytes;
                produced_frames += 1;

                if stretch && produced_frames == frames / 2 && written + self.frame_bytes <= total_bytes {
                    if self.pcm.len() >= self.frame_bytes {
                        for (i, b) in next_peek.iter_mut().enumerate() {
                            *b = self.pcm.get(i).copied().unwrap_or(0);
                        }
                        interpolate_frame_s16le(
                            &self.last_frame,
                            &next_peek,
                            &mut dst[written..written + self.frame_bytes],
                        );
                    } else {
                        dst[written..written + self.frame_bytes].copy_from_slice(&self.last_frame);
                    }
                    written += self.frame_bytes;
                    produced_frames += 1;
                }
            } else {
                self.primed = false;
                dst[written..total_bytes].fill(0);
                break;
            }
        }
        true
    }
}

/// Plays what arrives until it's told to stop.
pub(super) fn play(mut output: Output, sound: &Receiver<Sound>, shared: &Shared) {
    let mut jitter = Jitter::new(output.rate, output.channels);
    let frames_per_tick = ((output.rate as usize) / 100).max(1);
    let mut scratch = vec![0u8; frames_per_tick * jitter.frame_bytes];
    let tick = Duration::from_millis(10);
    let mut next_tick = Instant::now() + tick;

    while !shared.stop.load(Ordering::Acquire) {
        while let Ok(packet) = sound.try_recv() {
            jitter.push(&packet.data);
        }
        if jitter.pull(&mut scratch, frames_per_tick) {
            output.write(&scratch, Instant::now());
        }
        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        } else if now.duration_since(next_tick) > Duration::from_millis(50) {
            next_tick = now;
        }
        next_tick += tick;
    }
    output.finish(&[], Duration::ZERO);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_waits_for_prime_threshold_before_emitting_audio() {
        let mut jitter = Jitter::new(48_000, 2);
        let mut out = vec![0xFFu8; 480 * 4];
        jitter.push(&vec![0x11u8; 480 * 4]);
        assert!(!jitter.pull(&mut out, 480));
        assert!(out.iter().all(|&b| b == 0));

        jitter.push(&vec![0x22u8; 480 * 4 * 4]);
        assert!(jitter.pull(&mut out, 480));
        assert!(out.iter().any(|&b| b != 0));
    }

    #[test]
    fn jitter_caps_overflow_to_target_depth() {
        let mut jitter = Jitter::new(48_000, 2);
        jitter.push(&vec![0x33u8; jitter.max_bytes + 4096]);
        assert!(jitter.pcm.len() <= jitter.max_bytes);
        assert!(jitter.pcm.len() >= jitter.target_bytes);
    }

    #[test]
    fn interpolate_frame_s16le_averages_per_channel_samples() {
        let mut a = Vec::new();
        a.extend_from_slice(&1000i16.to_le_bytes());
        a.extend_from_slice(&(-2000i16).to_le_bytes());

        let mut b = Vec::new();
        b.extend_from_slice(&3000i16.to_le_bytes());
        b.extend_from_slice(&(-1000i16).to_le_bytes());

        let mut out = [0u8; 4];
        interpolate_frame_s16le(&a, &b, &mut out);
        assert_eq!(i16::from_le_bytes([out[0], out[1]]), 2000);
        assert_eq!(i16::from_le_bytes([out[2], out[3]]), -1500);
    }

    /// A microphone sounds as it did before the phone's sound got a buffer of
    /// its own: two waits, one of them longer than the buffer holds, and every
    /// byte written since, as a checksum.
    #[test]
    fn a_microphone_plays_as_it_always_did() {
        let arrives_ms = |packet: u64| match (packet + 1) * 10 {
            301..420 => 420,
            901..1_200 => 1_200,
            at => at,
        };
        let pcm = |packet: u64| -> Vec<u8> {
            (0..480u64)
                .flat_map(|frame| [0, 13].map(|channel| (packet * 480 + frame) * 7_919 + channel))
                .flat_map(|sample| (sample as u16).to_le_bytes())
                .collect()
        };
        let mut jitter = Jitter::new(48_000, 2);
        let mut out = vec![0u8; 1_920];
        let (mut packet, mut writes, mut sum) = (0, 0, 0xcbf2_9ce4_8422_2325_u64);
        for now_ms in (0..1_500).step_by(10) {
            while arrives_ms(packet) <= now_ms {
                jitter.push(&pcm(packet));
                packet += 1;
            }
            if jitter.pull(&mut out, 480) {
                writes += 1;
                sum = out.iter().fold(sum, |sum, b| (sum ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
            }
        }
        assert_eq!((packet, writes), (149, 122));
        assert_eq!(sum, 0x1c65_a55a_dd7f_6e22);
    }
}
