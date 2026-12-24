// SPDX-License-Identifier: MPL-2.0
//! Numbers about the sound a phone sends to a PC, so poor sound can be told
//! apart (docs/protocol/mirror.md §5.1): what the phone counts while it sends,
//! and what a PC keeps of what its phones say. Never the sound itself.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU8, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{MirrorSoundStats, mirror, types},
};
use iroh::endpoint::{Connection, PathId};
use tokio::time::{Interval, MissedTickBehavior};

use super::MirrorStream;
use crate::{node::Shared, session::Session};

/// How often the phone looks at the connection, and after how many looks it
/// tells the PC.
const LOOK_EVERY: Duration = Duration::from_secs(1);
const LOOKS_PER_REPORT: u32 = 5;
/// A write longer than this is a slow one.
const SLOW_WRITE: Duration = Duration::from_millis(20);
/// A PC takes a phone's figures at most this often, and logs them at most
/// this often.
const TAKE_EVERY: Duration = Duration::from_secs(1);
const LOG_EVERY: Duration = Duration::from_secs(10);

/// What the app counted while capturing the sound
/// ([`MirrorStream::sound_figures`]), since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SoundCaptureFigures {
    /// How the sound is captured (`g7link_protocol::messages::mirror::VIA_*`).
    pub via: u8,
    pub packets: u32,
    /// Packets that took more than 30 ms to capture, and the longest.
    pub read_gaps: u32,
    pub read_gap_max_ms: u32,
    /// The highest sample, without its sign.
    pub peak: u16,
    /// Samples at the top of the range, or next to it.
    pub full_scale: u32,
}

impl MirrorStream {
    /// The app's newest capture figures, for a phone's sound stream; nothing
    /// on any other. Only stores them.
    pub fn sound_figures(&self, figures: SoundCaptureFigures) {
        if let Some(sound) = &self.sound {
            *sound.captured.lock().unwrap_or_else(|e| e.into_inner()) = figures;
        }
    }
}

// ---- The phone ----

/// What the side that hands over the sound counts.
#[derive(Debug, Default)]
pub(super) struct SoundCounts {
    captured: Mutex<SoundCaptureFigures>,
    dropped: AtomicU32,
    queue_max: AtomicU8,
}

impl SoundCounts {
    /// A packet was queued, with `waiting` in the queue now.
    pub(super) fn queued(&self, waiting: usize) {
        self.queue_max.fetch_max(waiting.min(usize::from(u8::MAX)) as u8, Ordering::Relaxed);
    }

    /// The queue was full: the packet is gone.
    pub(super) fn refused(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    /// This side's part of the figures; the sending task adds its own.
    pub(super) fn figures(&self) -> MirrorSoundStats {
        let captured = *self.captured.lock().unwrap_or_else(|e| e.into_inner());
        MirrorSoundStats {
            via: captured.via,
            packets: captured.packets,
            read_gaps: captured.read_gaps,
            read_gap_max_ms: captured.read_gap_max_ms,
            peak: captured.peak,
            full_scale: captured.full_scale,
            dropped: self.dropped.load(Ordering::Relaxed),
            queue_max: self.queue_max.load(Ordering::Relaxed),
            ..MirrorSoundStats::default()
        }
    }
}

/// How the connection does, at one moment.
#[derive(Debug, Clone, Copy)]
struct PathLook {
    id: PathId,
    relay: bool,
    lost: u64,
    congestion: u64,
    cwnd: u64,
    rtt: Duration,
}

/// What the looks and the writes add up to.
#[derive(Debug, Default)]
struct Sending {
    write_slow: u32,
    write_max: Duration,
    /// The path of the last look, with its counts then.
    path: Option<PathLook>,
    lost: u64,
    congestion: u64,
    cwnd_min: Option<u64>,
    rtt_min: Option<Duration>,
    rtt_max: Duration,
    relay: bool,
}

fn whole_ms(d: Duration) -> u32 {
    d.as_millis().min(u128::from(u32::MAX)) as u32
}

fn short_ms(d: Duration) -> u16 {
    d.as_millis().min(u128::from(u16::MAX)) as u16
}

fn count(n: u64) -> u32 {
    n.min(u64::from(u32::MAX)) as u32
}

impl Sending {
    fn wrote(&mut self, took: Duration) {
        self.write_slow += u32::from(took > SLOW_WRITE);
        self.write_max = self.write_max.max(took);
    }

    fn looked(&mut self, now: PathLook) {
        // Each path counts for itself: only what one lost between two looks at
        // it is the sound's.
        if let Some(before) = self.path.filter(|p| p.id == now.id) {
            self.lost += now.lost.saturating_sub(before.lost);
            self.congestion += now.congestion.saturating_sub(before.congestion);
        }
        self.path = Some(now);
        self.cwnd_min = Some(self.cwnd_min.map_or(now.cwnd, |least| least.min(now.cwnd)));
        self.rtt_min = Some(self.rtt_min.map_or(now.rtt, |least| least.min(now.rtt)));
        self.rtt_max = self.rtt_max.max(now.rtt);
        self.relay |= now.relay;
    }

    /// All the figures, after the stream ran for `ran`.
    fn figures(&self, counts: &SoundCounts, ran: Duration, last: bool) -> MirrorSoundStats {
        MirrorSoundStats {
            last,
            secs: count(ran.as_secs()),
            write_slow: self.write_slow,
            write_max_ms: whole_ms(self.write_max),
            lost: count(self.lost),
            congestion: count(self.congestion),
            cwnd_min: count(self.cwnd_min.unwrap_or(0)),
            rtt_min_ms: short_ms(self.rtt_min.unwrap_or_default()),
            rtt_max_ms: short_ms(self.rtt_max),
            relay: self.relay,
            ..counts.figures()
        }
    }
}

/// Follows a phone's sound stream from the task that sends it.
#[derive(Debug)]
pub(super) struct SoundWatch {
    counts: Arc<SoundCounts>,
    sending: Sending,
    conn: Connection,
    peer: DeviceId,
    /// The session with a PC that takes the figures.
    to: Option<Weak<Session>>,
    started: Instant,
    looks: u32,
    timer: Interval,
}

impl SoundWatch {
    pub(super) fn new(shared: &Shared, session: &Arc<Session>) -> SoundWatch {
        let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + LOOK_EVERY, LOOK_EVERY);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut watch = SoundWatch {
            counts: Arc::default(),
            sending: Sending::default(),
            conn: session.conn.clone(),
            peer: session.peer,
            to: shared.peer_offers_cap(&session.peer, mirror::SOUND_STATS).then(|| Arc::downgrade(session)),
            started: Instant::now(),
            looks: 0,
            timer,
        };
        watch.look_at_path();
        watch
    }

    pub(super) fn counts(&self) -> Arc<SoundCounts> {
        self.counts.clone()
    }

    pub(super) fn wrote(&mut self, took: Duration) {
        self.sending.wrote(took);
    }

    fn look_at_path(&mut self) {
        let look = self.conn.paths().iter().find(|p| p.is_selected()).map(|p| {
            let stats = p.stats();
            PathLook {
                id: p.id(),
                relay: p.is_relay(),
                lost: stats.lost_packets,
                congestion: stats.congestion_events,
                cwnd: stats.cwnd,
                rtt: stats.rtt,
            }
        });
        if let Some(look) = look {
            self.sending.looked(look);
        }
    }

    /// Looks at the connection, and tells the PC every few looks.
    pub(super) fn look(&mut self) {
        self.look_at_path();
        self.looks = self.looks.wrapping_add(1);
        if self.looks.is_multiple_of(LOOKS_PER_REPORT) {
            self.report(&self.sending.figures(&self.counts, self.started.elapsed(), false));
        }
    }

    /// The stream ended.
    pub(super) fn ended(mut self) {
        self.look_at_path();
        let stats = self.sending.figures(&self.counts, self.started.elapsed(), true);
        log(&self.peer, "ended", &stats);
        self.report(&stats);
    }

    /// Queues the figures for the PC. What doesn't fit is let go: newer ones
    /// follow, and the sound matters more.
    fn report(&self, stats: &MirrorSoundStats) {
        let Some(session) = self.to.as_ref().and_then(Weak::upgrade).filter(|s| s.is_alive()) else {
            return;
        };
        let Ok(env) = Envelope::new(types::MIRROR_SOUND_STATS, stats) else { return };
        let _ = if stats.last { session.send_now(env) } else { session.send_lossy(env) };
    }
}

/// Waits until `watch` should look again; forever without one.
pub(super) async fn next_look(watch: &mut Option<SoundWatch>) {
    match watch {
        Some(watch) => {
            watch.timer.tick().await;
        }
        None => std::future::pending().await,
    }
}

// ---- The PC ----

/// The newest figures of each phone about the sound it sends here.
#[derive(Debug, Default)]
pub(crate) struct SoundSources(Mutex<HashMap<DeviceId, Source>>);

#[derive(Debug, Clone, Copy)]
struct Source {
    stats: MirrorSoundStats,
    taken: Instant,
    logged: Option<Instant>,
}

impl SoundSources {
    pub(crate) fn get(&self, peer: &DeviceId) -> Option<MirrorSoundStats> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(peer).map(|s| s.stats)
    }

    /// `peer` sent figures: keeps them, and logs its last ones.
    pub(super) fn heard(&self, peer: &DeviceId, stats: MirrorSoundStats) {
        if self.take(peer, stats, Instant::now()) {
            log(peer, "ended", &stats);
        }
    }

    /// Keeps `stats` unless the phone sends them too often. A stream's last
    /// ones may follow closely on the ones before. Returns whether they're for
    /// the log.
    fn take(&self, peer: &DeviceId, stats: MirrorSoundStats, now: Instant) -> bool {
        let mut sources = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let before = sources.get(peer).copied();
        let long_ago = |at: Instant, least| now.saturating_duration_since(at) >= least;
        if before.is_some_and(|b| !long_ago(b.taken, TAKE_EVERY) && (b.stats.last || !stats.last)) {
            return false;
        }
        let logged = before.and_then(|b| b.logged);
        let log = stats.last && logged.is_none_or(|at| long_ago(at, LOG_EVERY));
        let logged = if log { Some(now) } else { logged };
        sources.insert(*peer, Source { stats, taken: now, logged });
        log
    }

    /// Unpaired: nothing of `peer` stays.
    pub(crate) fn forget(&self, peer: &DeviceId) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(peer);
    }

    /// The session with `peer` ended. If its sound was still coming, its last
    /// figures never will: the newest there are go in the log instead.
    pub(crate) fn session_ended(&self, peer: &DeviceId) {
        let source = self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(peer);
        if let Some(source) = source.filter(|s| !s.stats.last) {
            log(peer, "cut", &source.stats);
        }
    }
}

/// One line with everything, on the phone and on a PC that got the figures.
fn log(peer: &DeviceId, why: &str, stats: &MirrorSoundStats) {
    tracing::info!(
        target: "g7link::sound",
        %why,
        device = %peer.short(),
        via = %stats.via_name(),
        secs = stats.secs,
        packets = stats.packets,
        read_gaps = stats.read_gaps,
        read_gap_max = stats.read_gap_max_ms,
        dropped = stats.dropped,
        queue_max = stats.queue_max,
        write_slow = stats.write_slow,
        write_max = stats.write_max_ms,
        lost = stats.lost,
        congestion = stats.congestion,
        cwnd_min = stats.cwnd_min,
        rtt_min = stats.rtt_min_ms,
        rtt_max = stats.rtt_max_ms,
        relay = stats.relay,
        peak = stats.peak,
        full_scale = stats.full_scale,
        "sound source"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mirror::tests::ms;

    const PHONE: DeviceId = DeviceId([1; 32]);

    fn look(id: PathId, lost: u64, congestion: u64, cwnd: u64, rtt: u64) -> PathLook {
        PathLook { id, relay: false, lost, congestion, cwnd, rtt: ms(rtt) }
    }

    #[test]
    fn only_what_a_path_lost_while_the_sound_used_it_counts() {
        let (wifi, relay) = (PathId::ZERO, PathId::MAX);
        let mut sending = Sending::default();
        // 40 lost before the stream opened.
        sending.looked(look(wifi, 40, 9, 60_000, 4));
        sending.looked(look(wifi, 43, 10, 14_000, 118));
        // Another path takes over: what it lost before isn't the sound's.
        sending.looked(PathLook { relay: true, ..look(relay, 500, 70, 30_000, 45) });
        sending.looked(look(relay, 502, 70, 30_000, 45));
        sending.wrote(ms(20));
        sending.wrote(ms(21));
        sending.wrote(ms(300));
        let stats = sending.figures(&SoundCounts::default(), ms(4_900), false);
        assert_eq!(
            stats,
            MirrorSoundStats {
                secs: 4,
                write_slow: 2,
                write_max_ms: 300,
                lost: 5,
                congestion: 1,
                cwnd_min: 14_000,
                rtt_min_ms: 4,
                rtt_max_ms: 118,
                relay: true,
                ..MirrorSoundStats::default()
            }
        );
    }

    #[test]
    fn huge_counts_stop_at_the_top_instead_of_wrapping() {
        let mut sending = Sending::default();
        sending.looked(look(PathId::ZERO, 0, 0, u64::MAX, 0));
        sending.looked(look(PathId::ZERO, u64::MAX, u64::MAX, u64::MAX, 90_000));
        let stats = sending.figures(&SoundCounts::default(), Duration::MAX, true);
        assert_eq!((stats.lost, stats.congestion, stats.cwnd_min), (u32::MAX, u32::MAX, u32::MAX));
        assert_eq!((stats.rtt_max_ms, stats.secs), (u16::MAX, u32::MAX));
    }

    #[test]
    fn a_pc_takes_one_a_second_and_logs_one_in_ten() {
        let sources = SoundSources::default();
        let t = Instant::now();
        let stats = |packets, last| MirrorSoundStats { packets, last, ..MirrorSoundStats::default() };
        // A hundred within a second: the first stays.
        for i in 0..100 {
            assert!(!sources.take(&PHONE, stats(i, false), t + ms(u64::from(i) * 9)));
        }
        assert_eq!(sources.get(&PHONE), Some(stats(0, false)));
        sources.take(&PHONE, stats(100, false), t + ms(1_000));
        assert_eq!(sources.get(&PHONE), Some(stats(100, false)));

        // A stream's last ones count however soon they come, but only once.
        assert!(sources.take(&PHONE, stats(101, true), t + ms(1_010)));
        for i in 0..100 {
            assert!(!sources.take(&PHONE, stats(200 + i, true), t + ms(1_020 + u64::from(i) * 9)));
        }
        assert_eq!(sources.get(&PHONE), Some(stats(101, true)));

        // A hundred streams in ten seconds: one line.
        let logged = (0..100)
            .filter(|i| sources.take(&PHONE, stats(300 + i, true), t + ms(1_020 + u64::from(*i) * 99)))
            .count();
        assert_eq!(logged, 0, "one was logged less than ten seconds ago");
        assert!(sources.take(&PHONE, stats(400, true), t + ms(12_000)));

        // Each phone has its own.
        let other = DeviceId([2; 32]);
        assert_eq!(sources.get(&other), None);
        assert!(sources.take(&other, stats(1, true), t + ms(12_000)));
        sources.forget(&PHONE);
        assert_eq!(sources.get(&PHONE), None);
        sources.session_ended(&other);
        assert_eq!(sources.get(&other), None);
    }
}
