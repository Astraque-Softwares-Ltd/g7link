// SPDX-License-Identifier: GPL-3.0-or-later
//! A screen and an encoder for the recorder's tests: nothing here touches a
//! real one.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::{
    pc_mirror::monotonic_us,
    sys::{
        fmp4::{AudioTrack, HybridWriter, VideoCodec, VideoTrack},
        picture::{Order, Still},
    },
};

use super::{
    quality::{Recipe, Shape},
    source::{Frame, Slot, Source, nv12_len},
    take::Encode,
};

pub(super) const WIDTH: u32 = 64;
pub(super) const HEIGHT: u32 = 64;

/// H.264 parameter sets for a 64 x 64 picture.
const SETS: [u8; 21] =
    [0, 0, 0, 1, 0x67, 0x42, 0xC0, 0x1F, 0xDA, 0x10, 0x90, 0x99, 0x20, 0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80];

/// Encodes nothing: a packet is its picture's first byte.
#[derive(Debug, Default)]
pub(super) struct FakeEncoder {
    pub(super) behind: bool,
    /// It fails at this picture.
    pub(super) breaks_at: Option<usize>,
    /// It gives nothing for this picture.
    pub(super) leaves_out: Option<usize>,
    /// What a picture takes.
    pub(super) takes: Duration,
    pub(super) pictures: usize,
    pub(super) keyframe: bool,
    pub(super) held: Option<(bool, Vec<u8>)>,
}

impl Encode for FakeEncoder {
    fn encode(&mut self, nv12: &[u8], _time_us: u64) -> Result<Vec<(bool, Vec<u8>)>, String> {
        if self.breaks_at == Some(self.pictures) {
            return Err("the encoder broke".into());
        }
        std::thread::sleep(self.takes);
        self.pictures += 1;
        if self.leaves_out == Some(self.pictures - 1) {
            return Ok(Vec::new());
        }
        let keyframe = std::mem::take(&mut self.keyframe) || self.pictures == 1;
        let mut packet = if keyframe { SETS.to_vec() } else { Vec::new() };
        // One byte of the picture, never one that looks like a start code.
        packet.extend([0, 0, 0, 1, if keyframe { 0x65 } else { 0x41 }, 0x80 | nv12[0], 0x80]);
        let packet = (keyframe, packet);
        let out = if self.behind { self.held.replace(packet) } else { Some(packet) };
        Ok(out.into_iter().collect())
    }

    fn request_keyframe(&mut self) {
        self.keyframe = true;
    }

    fn runs_behind(&self) -> bool {
        self.behind
    }
}

/// A recording of `pictures`, thirty a second, that says how it was made.
pub(super) fn write_recording(path: &Path, pictures: u32, sound: bool) {
    let video = VideoTrack { codec: VideoCodec::H264, width: WIDTH, height: HEIGHT };
    let audio = AudioTrack { sample_rate: 48_000, channels: 2, priming: 1024 };
    let mut writer = HybridWriter::create(path, video, sound.then_some(audio)).expect("a file");
    let recipe = Recipe { shape: Shape::new(WIDTH, HEIGHT, 30), bitrate: 500_000 };
    writer.keep_about(recipe.to_bytes());
    let mut encoder = FakeEncoder::default();
    for picture in 0..pictures {
        let nv12 = vec![picture as u8 & 0x7F; nv12_len(WIDTH, HEIGHT)];
        for (keyframe, bytes) in encoder.encode(&nv12, 0).expect("encoded") {
            writer.video(u64::from(picture) * 3000, keyframe, &bytes).expect("written");
        }
        if sound {
            writer.audio(&picture.to_be_bytes()).expect("written");
        }
    }
    writer.finish(u64::from(pictures) * 3000).expect("finished");
}

/// A camera's picture of one colour: blue, green, red.
pub(super) fn plain_picture((width, height): (u32, u32), [b, g, r]: [u8; 3], at_us: u64) -> Still {
    let mut still = Still::default();
    for pixel in still.renew(width, height, Order::Bgrx, at_us).as_chunks_mut::<4>().0 {
        *pixel = [b, g, r, 255];
    }
    still
}

/// A screen that shows a new picture every `every`.
pub(super) struct FakeScreen {
    slot: Arc<Slot>,
    stop: Arc<AtomicBool>,
    pub(super) allowed: Arc<AtomicBool>,
    painter: Option<JoinHandle<()>>,
}

impl FakeScreen {
    pub(super) fn new(every: Duration) -> Self {
        Self::slow(every, Duration::ZERO)
    }

    /// Reading a picture takes `reading` of that time.
    pub(super) fn slow(every: Duration, reading: Duration) -> Self {
        let slot = Arc::new(Slot::default());
        let stop = Arc::new(AtomicBool::new(false));
        let paint = {
            let (slot, stop) = (Arc::clone(&slot), Arc::clone(&stop));
            move || {
                let mut shade = 0u8;
                let mut nv12 = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    nv12.clear();
                    nv12.resize(nv12_len(WIDTH, HEIGHT), shade & 0x7F);
                    nv12 =
                        slot.put(Frame { nv12, at_us: monotonic_us(), took_us: reading.as_micros() as u64 });
                    shade = shade.wrapping_add(1);
                    std::thread::sleep(every);
                }
                slot.end();
            }
        };
        let painter = Some(std::thread::spawn(paint));
        Self { slot, stop, allowed: Arc::new(AtomicBool::new(true)), painter }
    }

    /// Unplugs it.
    pub(super) fn plug(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }
}

impl Source for FakeScreen {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.slot)
    }

    fn allowed(&self) -> bool {
        self.allowed.load(Ordering::Relaxed)
    }
}

impl Drop for FakeScreen {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(painter) = self.painter.take() {
            let _ = painter.join();
        }
    }
}
