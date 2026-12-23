// SPDX-License-Identifier: MPL-2.0
//! This device's clock, and an estimate of the other one's against it.

#[cfg(not(unix))]
use std::time::Instant;
use std::{collections::VecDeque, sync::Arc, time::Duration};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{MirrorClock, types},
};

use super::MirrorSink;
use crate::node::Shared;

/// The PC's clock is timed this many times, the last few kept: the shortest
/// round trip among them is the least skewed by queues on the way.
pub(super) const CLOCK_SAMPLES: usize = 8;
/// A clock exchange slower than this says nothing useful.
pub(super) const MAX_CLOCK_TRIP_US: u64 = 2_000_000;
/// How often the PC's clock is timed while its screen shows: often at first,
/// then enough to follow a change of path.
const CLOCK_FIRST_EVERY: Duration = Duration::from_secs(1);
const CLOCK_FIRST_COUNT: u32 = 5;
const CLOCK_EVERY: Duration = Duration::from_secs(5);

/// This device's `CLOCK_MONOTONIC`, in microseconds: the clock a PC's video
/// packets are stamped with, and the one Android's `System.nanoTime` reads.
#[cfg(unix)]
#[allow(unsafe_code)]
pub(crate) fn monotonic_us() -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `now` is a valid timespec for the call to fill; CLOCK_MONOTONIC
    // always exists on Linux and Android.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) } != 0 {
        return 0;
    }
    let secs = u64::try_from(now.tv_sec).unwrap_or(0);
    let micros = u64::try_from(now.tv_nsec).unwrap_or(0) / 1000;
    secs.saturating_mul(1_000_000).saturating_add(micros)
}

/// Elsewhere, a monotonic clock of this process's own.
#[cfg(not(unix))]
pub(crate) fn monotonic_us() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// The other side's clock against ours, from timed exchanges.
#[derive(Debug, Default)]
pub(super) struct ClockEstimate {
    /// The last few: the other's clock minus ours at the middle of the
    /// exchange, and its round trip, in microseconds.
    pub(super) samples: VecDeque<(i64, u32)>,
}

impl ClockEstimate {
    /// An exchange sent at `sent_us` and answered at `received_us` (our
    /// clock) whose answer read `their_us` (theirs). Returns the estimate:
    /// the kept sample with the shortest round trip.
    pub(super) fn add(&mut self, sent_us: u64, their_us: u64, received_us: u64) -> Option<(i64, u32)> {
        let trip = received_us.checked_sub(sent_us).filter(|trip| *trip <= MAX_CLOCK_TRIP_US);
        if let Some(trip) = trip {
            let middle = sent_us + trip / 2;
            if let Ok(offset) = i64::try_from(i128::from(their_us) - i128::from(middle)) {
                if self.samples.len() == CLOCK_SAMPLES {
                    self.samples.pop_front();
                }
                self.samples.push_back((offset, u32::try_from(trip).unwrap_or(u32::MAX)));
            }
        }
        self.samples.iter().min_by_key(|(_, trip)| *trip).copied()
    }
}

/// Phone: times the PC's clock while its screen shows here, and tells `sink`
/// each new estimate. Runs until it's aborted.
pub(super) async fn follow_clock(shared: std::sync::Weak<Shared>, peer: DeviceId, sink: Arc<dyn MirrorSink>) {
    let mut estimate = ClockEstimate::default();
    let mut timed = 0u32;
    loop {
        let session = shared.upgrade().and_then(|shared| shared.session(&peer));
        if let Some(session) = session {
            let sent = monotonic_us();
            let answer =
                session.request(Envelope::empty(types::MIRROR_CLOCK), crate::session::REQUEST_TIMEOUT).await;
            let received = monotonic_us();
            match answer.map(|env| env.expect_body::<MirrorClock>(types::MIRROR_CLOCK)) {
                Ok(Ok(clock)) => {
                    if let Some((offset, trip)) = estimate.add(sent, clock.now_us, received) {
                        sink.clock(offset, trip);
                    }
                }
                Ok(Err(e)) => {
                    tracing::debug!(error = %e, "the PC didn't tell its clock");
                    return;
                }
                Err(e) => tracing::debug!(error = %e, "couldn't time the PC's clock"),
            }
        }
        timed = timed.saturating_add(1);
        tokio::time::sleep(if timed < CLOCK_FIRST_COUNT { CLOCK_FIRST_EVERY } else { CLOCK_EVERY }).await;
    }
}
