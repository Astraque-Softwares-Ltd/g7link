// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures on their way to the encoder: the newest one a capture wrote, when
//! it's encoded, and what the stats line says of them.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use g7link_core::DeviceId;

/// What a sharing session sent in the last stats window.
#[derive(Default)]
pub(super) struct Stats {
    pub(super) frames: u64,
    pub(super) keyframes: u64,
    pub(super) bytes: u64,
    pub(super) dropped: u64,
    pub(super) rebuilds: u64,
    /// Pictures whose pixels were the same as the last one sent's.
    pub(super) unchanged: u64,
    /// How long each picture took to convert to NV12, and to encode.
    pub(super) convert: Vec<Duration>,
    pub(super) encode: Vec<Duration>,
}

/// What the stream's pacing did in the stats window (`MirrorStream::take_stats`).
pub(super) struct Pacing {
    pub(super) holds: u32,
    pub(super) held: Duration,
    pub(super) shortest_trip: Option<Duration>,
    pub(super) p95_trip: Option<Duration>,
}

/// The `pct` percentile of `samples`, in milliseconds.
pub(super) fn percentile_ms(samples: &mut [Duration], pct: usize) -> Option<f64> {
    samples.sort_unstable();
    let last = samples.len().checked_sub(1)?;
    Some(samples[last * pct.min(100) / 100].as_secs_f64() * 1000.0)
}

/// `p50/p95` of `samples` in milliseconds, or `-`.
pub(super) fn p50_p95(samples: &mut [Duration]) -> String {
    match (percentile_ms(samples, 50), percentile_ms(samples, 95)) {
        (Some(p50), Some(p95)) => format!("{p50:.1}/{p95:.1}"),
        _ => "-".to_owned(),
    }
}

impl Stats {
    /// The stats line, every ten seconds: what R0 measures from.
    pub(super) fn log(
        &mut self,
        peer: &DeviceId,
        size: (u32, u32),
        encoder: &str,
        bitrate: u32,
        pace: &Pacing,
        took: Duration,
    ) {
        let secs = took.as_secs_f64().max(0.001);
        let ms = |d: Option<Duration>| d.map_or_else(|| "-".to_owned(), |d| d.as_millis().to_string());
        tracing::info!(
            %peer,
            size = format!("{}x{}", size.0, size.1),
            encoder,
            fps = format!("{:.1}", self.frames as f64 / secs),
            kbps = (self.bytes as f64 * 8.0 / secs / 1000.0) as u64,
            keyframes = self.keyframes,
            unchanged = self.unchanged,
            convert_ms = p50_p95(&mut self.convert),
            encode_ms = p50_p95(&mut self.encode),
            holds = pace.holds,
            held_ms = pace.held.as_millis() as u64,
            trip_ms = format!("{}/{}", ms(pace.shortest_trip), ms(pace.p95_trip)),
            dropped = self.dropped,
            rebuilds = self.rebuilds,
            bitrate,
            "sharing this PC's screen"
        );
    }
}

/// The monotonic clock (`CLOCK_MONOTONIC`) in microseconds: what the
/// stream's packets are stamped with, and what the phone times
/// (`mirror.clock`, answered by the core from the same clock).
pub(crate) fn monotonic_us() -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `now` is a valid timespec for the call to fill.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) } != 0 {
        return 0;
    }
    let secs = u64::try_from(now.tv_sec).unwrap_or(0);
    secs.saturating_mul(1_000_000).saturating_add(u64::try_from(now.tv_nsec).unwrap_or(0) / 1000)
}

/// What the capture loop does next with the pictures.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Encode the newest picture, numbered so: one not sent yet.
    New(u64),
    /// Encode the last picture again: a keyframe is due, and nothing newer came.
    Again,
    /// Too soon after the last: wait this long (at most `fps` a second).
    Pace(Duration),
    /// Nothing new: wait for a picture.
    Idle,
}

/// Encodes a picture the moment it comes, at most `fps` a second, and
/// only one it hasn't sent: a still screen costs nothing. The last one
/// goes again only as a keyframe asked for while nothing newer came.
#[derive(Debug, Default)]
pub(crate) struct FrameGate {
    /// The last picture encoded, by its number from where it came.
    sent: Option<u64>,
    last_encode: Option<Instant>,
}

impl FrameGate {
    /// What to do at `now`, the newest picture being `newest` (0: none
    /// yet), one every `interval` at most.
    pub(crate) fn next(&self, newest: u64, keyframe_due: bool, interval: Duration, now: Instant) -> Next {
        if let Some(ready) = self.last_encode.map(|at| at + interval)
            && ready > now
        {
            return Next::Pace(ready - now);
        }
        match self.sent {
            _ if newest == 0 => Next::Idle,
            Some(sent) if newest <= sent => {
                if keyframe_due {
                    Next::Again
                } else {
                    Next::Idle
                }
            }
            _ => Next::New(newest),
        }
    }

    /// Picture `number` was encoded at `at`.
    pub(crate) fn encoded(&mut self, number: u64, at: Instant) {
        self.sent = Some(number);
        self.last_encode = Some(at);
    }

    /// The last picture encoded.
    pub(crate) fn sent(&self) -> Option<u64> {
        self.sent
    }

    /// Pictures from somewhere new (a restarted capture, another size):
    /// their numbers start again, and there's none to send again.
    pub(crate) fn restart(&mut self) {
        self.sent = None;
    }
}

/// The newest picture a capture process wrote: numbered, stamped with
/// when it reached this app, and waited for by the capture loop.
#[derive(Default)]
pub(crate) struct FrameSlot {
    latest: Mutex<SlotFrame>,
    arrived: std::sync::Condvar,
}

#[derive(Default)]
pub(crate) struct SlotFrame {
    pub(crate) bgra: Option<Vec<u8>>,
    /// Counts pictures from 1; 0 before the first.
    pub(crate) number: u64,
    /// When it reached this app, on the monotonic clock in microseconds.
    pub(crate) at_us: u64,
}

impl FrameSlot {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, SlotFrame> {
        self.latest.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new picture (`buf`) arrived at `at_us`: it takes the slot, and
    /// `buf` gets the one it held, to be read over next.
    pub(crate) fn put(&self, buf: &mut Vec<u8>, at_us: u64) {
        let mut slot = self.lock();
        match slot.bgra.as_mut() {
            Some(shown) => std::mem::swap(shown, buf),
            None => slot.bgra = Some(std::mem::replace(buf, vec![0u8; buf.len()])),
        }
        slot.number += 1;
        slot.at_us = at_us;
        drop(slot);
        self.arrived.notify_all();
    }

    /// The newest picture's number (0: none yet).
    pub(crate) fn newest(&self) -> u64 {
        self.lock().number
    }

    /// Waits up to `wait` for a picture newer than `after`. Returns the
    /// newest's number.
    pub(crate) fn wait_newer(&self, after: u64, wait: Duration) -> u64 {
        let slot = self.lock();
        let (slot, _) = self
            .arrived
            .wait_timeout_while(slot, wait, |slot| slot.number <= after)
            .unwrap_or_else(|e| e.into_inner());
        slot.number
    }

    /// Copies the newest picture into `bgra`: its number and when it came.
    pub(crate) fn copy_newest(&self, bgra: &mut Vec<u8>) -> Option<(u64, u64)> {
        let slot = self.lock();
        let picture = slot.bgra.as_ref()?;
        bgra.clear();
        bgra.extend_from_slice(picture);
        Some((slot.number, slot.at_us))
    }
}
