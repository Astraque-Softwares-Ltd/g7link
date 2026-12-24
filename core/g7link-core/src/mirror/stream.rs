// SPDX-License-Identifier: MPL-2.0
//! The stream the sharing device sends its video or sound on, and what keeps it
//! from getting ahead of what the other side received.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_protocol::{
    DeviceId, Envelope, PacketKind,
    messages::{StreamHeader, mirror, types},
    video_packet_header, write_frame,
};
use iroh::endpoint::{RecvStream, SendStream};
use tokio::sync::mpsc;

use super::{
    AUDIO_PRIORITY, TOGGLE, VIDEO_PRIORITY, is_local_desktop, pc_mirror_allowed,
    sound_source::{SoundCounts, SoundWatch, next_look},
};
use crate::{Error, Result, node::Shared, session::Session};

/// Packets waiting to go out, at most. Beyond this the network is behind:
/// sending more would only add delay.
const QUEUE: usize = 4;
/// The same for a stream that's held back (`Pacer`): enough to ride out a
/// short wait, as overflowing costs a keyframe, which is what's slow to send.
const PACED_QUEUE: usize = 8;
/// Sound packets waiting to go out, at most (each is a few milliseconds).
const AUDIO_QUEUE: usize = 24;
/// Video stops going out once the oldest packet not yet reported received is
/// this much later than a round trip takes. QUIC would take megabytes more, and
/// on a slow link that's many seconds between moving the pointer and seeing it.
const MAX_LAG: Duration = Duration::from_millis(250);
/// A hold longer than this leaves what waited through it too old to show:
/// it's dropped for a fresh keyframe instead of being sent late, which would
/// only start the next hold.
const STALE_AFTER: Duration = Duration::from_millis(500);
/// How long a measured round trip stays in use: long enough to span a busy
/// spell, short enough to notice a move from Wi-Fi to a relay.
const TRIP_MEMORY: Duration = Duration::from_secs(10);
/// A hold also needs at least this much on its way (and a quarter of a
/// second of the stream's rate): a few late reports of a quiet stream say the
/// other side's radio dozed for a moment, not that the link is full.
const HOLD_MIN_BYTES: u64 = 32 * 1024;
/// Report trips kept for the stats between two looks, at most.
const MAX_TRIP_SAMPLES: usize = 4096;

/// What became of a packet handed to [`MirrorStream::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorSend {
    Queued,
    /// Sound dropped to keep the delay low (the next packet may go).
    Dropped,
    /// Dropped to keep the delay low: send a keyframe next (frames are
    /// dropped until one comes).
    NeedKeyframe,
    /// The PC stopped watching, or the connection is gone: stop sharing.
    Closed,
}

/// A phone's video (or sound) stream to one PC.
#[derive(Debug)]
pub struct MirrorStream {
    queue: mpsc::Sender<(PacketKind, u64, Vec<u8>)>,
    closed: Arc<AtomicBool>,
    /// Wakes the sending task when the stream is closed, so it finishes the
    /// stream even if no more packets come.
    stop: Arc<tokio::sync::Notify>,
    /// Frames are being dropped until a keyframe. The sending task sets it
    /// too, when it drops what waited too long.
    resyncing: Arc<Mutex<bool>>,
    /// Sound: each packet stands alone, so a dropped one needs no keyframe.
    audio: bool,
    /// What the link was last measured to carry, in bits per second; 0 for
    /// nothing new (`link_measure`).
    link_rate: Arc<AtomicU64>,
    /// How many bytes that measure was made over.
    link_bytes: Arc<AtomicU64>,
    /// The stream's bitrate, as its sender last said (`set_rate`).
    rate: Arc<AtomicU64>,
    /// Whether the sending task holds video back now (`is_held`).
    holding: Arc<AtomicBool>,
    /// What the pacing did since the stats were last taken.
    pace: Arc<Mutex<PaceStats>>,
    /// What's counted here of a phone's sound (`sound_source`).
    pub(super) sound: Option<Arc<SoundCounts>>,
}

/// What a video stream's pacing did since it was last asked
/// ([`MirrorStream::take_stats`]). Empty for a stream that isn't paced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MirrorStats {
    /// Holds started: video waited for the other side to catch up.
    pub holds: u32,
    /// How long video was held, in all.
    pub held: Duration,
    /// The shortest time from writing a packet to its report.
    pub shortest_trip: Option<Duration>,
    /// The 95th percentile of those times.
    pub p95_trip: Option<Duration>,
}

/// [`MirrorStats`] as they build up.
#[derive(Debug, Default)]
struct PaceStats {
    holds: u32,
    held: Duration,
    /// When the hold under way started.
    holding_since: Option<Instant>,
    /// Report trips, at most [`MAX_TRIP_SAMPLES`].
    trips: Vec<Duration>,
}

impl PaceStats {
    /// What built up since the last time, as of `now` (a hold under way
    /// counts up to now).
    fn take(&mut self, now: Instant) -> MirrorStats {
        let mut held = std::mem::take(&mut self.held);
        if let Some(since) = self.holding_since.as_mut() {
            held += now.saturating_duration_since(*since);
            *since = now;
        }
        let mut trips = std::mem::take(&mut self.trips);
        trips.sort_unstable();
        let p95_trip = trips.len().checked_sub(1).map(|last| trips[last * 95 / 100]);
        MirrorStats {
            holds: std::mem::take(&mut self.holds),
            held,
            shortest_trip: trips.first().copied(),
            p95_trip,
        }
    }
}

impl MirrorStream {
    /// Queues a packet without waiting. A config packet waits for room:
    /// the PC can't decode without it.
    pub fn send(&self, kind: PacketKind, time_us: u64, data: Vec<u8>) -> MirrorSend {
        if self.closed.load(Ordering::Acquire) {
            return MirrorSend::Closed;
        }
        {
            let resyncing = self.resyncing.lock().unwrap_or_else(|e| e.into_inner());
            if *resyncing && kind == PacketKind::Frame && !self.audio {
                return MirrorSend::NeedKeyframe;
            }
        }
        let sent = if kind == PacketKind::Config {
            self.queue.blocking_send((kind, time_us, data)).map_err(|_| ())
        } else {
            self.queue.try_send((kind, time_us, data)).map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => (),
                mpsc::error::TrySendError::Closed(_) => self.closed.store(true, Ordering::Release),
            })
        };
        match sent {
            Ok(()) => {
                if kind == PacketKind::Keyframe {
                    *self.resyncing.lock().unwrap_or_else(|e| e.into_inner()) = false;
                }
                if let Some(sound) = &self.sound {
                    sound.queued(self.queue.max_capacity() - self.queue.capacity());
                }
                MirrorSend::Queued
            }
            Err(()) if self.closed.load(Ordering::Acquire) => MirrorSend::Closed,
            Err(()) if self.audio => {
                if let Some(sound) = &self.sound {
                    sound.refused();
                }
                MirrorSend::Dropped
            }
            Err(()) => {
                *self.resyncing.lock().unwrap_or_else(|e| e.into_inner()) = true;
                MirrorSend::NeedKeyframe
            }
        }
    }

    /// Ends the stream (the phone stopped sharing).
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.stop.notify_one();
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.queue.is_closed()
    }

    /// What the link was last measured to carry, in bits per second, and
    /// over how many bytes, once, when video got too far ahead of it. Never
    /// from a device that doesn't report what it receives.
    ///
    /// The measure is those bytes over the time they took, so it says what
    /// the link carries only if they kept it busy: a few bytes that arrived
    /// late (a quiet picture, a phone's radio asleep for a moment) measure
    /// the delay, not the link. The caller knows its bitrate and judges.
    pub fn link_measure(&self) -> Option<(u64, u64)> {
        let rate = Some(self.link_rate.swap(0, Ordering::AcqRel)).filter(|rate| *rate > 0)?;
        Some((rate, self.link_bytes.load(Ordering::Acquire)))
    }

    /// Whether everything queued is still waiting to go out: the link is
    /// held, and anything made now would only be dropped.
    pub fn is_backed_up(&self) -> bool {
        self.queue.capacity() == 0 && !self.is_closed()
    }

    /// Whether video is held back now, until the other side has what's on its
    /// way. A picture made meanwhile would only wait: keep the newest, and
    /// send it once this ends.
    pub fn is_held(&self) -> bool {
        self.holding.load(Ordering::Acquire) && !self.is_closed()
    }

    /// The bitrate the stream is encoded at now. A hold needs a quarter of a
    /// second of it on its way (and at least [`HOLD_MIN_BYTES`]).
    pub fn set_rate(&self, bits_per_second: u32) {
        self.rate.store(u64::from(bits_per_second), Ordering::Release);
    }

    /// What the pacing did since the last call: holds, how long they lasted,
    /// and how long reports took.
    pub fn take_stats(&self) -> MirrorStats {
        self.pace.lock().unwrap_or_else(|e| e.into_inner()).take(Instant::now())
    }
}

/// Keeps video from getting ahead of what the other side has received, from
/// its one-byte report per packet. Works at any bitrate and through any queue
/// on the way, a relay's included, which QUIC's own windows can't see.
#[derive(Debug, Default)]
struct Pacer {
    /// Written and not yet reported: when, and how many bytes.
    in_flight: VecDeque<(Instant, usize)>,
    in_flight_bytes: u64,
    /// Recent times from writing a packet to its report, the shortest first:
    /// the shortest is close to a round trip with nothing queued.
    trips: VecDeque<(Instant, Duration)>,
    /// Too far ahead: writes nothing until all of it has arrived. This is also
    /// what keeps `trips` honest, as the next packet finds the way clear.
    draining: Option<Drain>,
    /// How many bytes the last wait measured the link over.
    measured_bytes: u64,
    /// The stream's bitrate, in bits per second (0: not known).
    rate: u64,
    /// Holds and report trips, for the stats.
    stats: Arc<Mutex<PaceStats>>,
}

/// A wait for what's on its way to arrive, which also measures the link: it's
/// been busy with these bytes since the first of them was written.
#[derive(Debug)]
struct Drain {
    since: Instant,
    bytes: u64,
}

impl Pacer {
    fn written(&mut self, now: Instant, bytes: usize) {
        self.in_flight.push_back((now, bytes));
        self.in_flight_bytes += bytes as u64;
    }

    /// `reports` more packets arrived. Returns what the link carries, in bits
    /// per second, if that ended a wait.
    fn reported(&mut self, now: Instant, reports: usize) -> Option<u64> {
        let mut stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..reports {
            let Some((written, bytes)) = self.in_flight.pop_front() else { break };
            self.in_flight_bytes -= bytes as u64;
            let trip = now.saturating_duration_since(written);
            if stats.trips.len() < MAX_TRIP_SAMPLES {
                stats.trips.push(trip);
            }
            while self.trips.back().is_some_and(|(_, t)| *t >= trip) {
                self.trips.pop_back();
            }
            self.trips.push_back((now, trip));
        }
        while self.trips.len() > 1
            && self.trips.front().is_some_and(|(at, _)| now.saturating_duration_since(*at) > TRIP_MEMORY)
        {
            self.trips.pop_front();
        }
        if !self.in_flight.is_empty() {
            return None;
        }
        let drain = self.draining.take()?;
        if let Some(since) = stats.holding_since.take() {
            stats.held += now.saturating_duration_since(since);
        }
        self.measured_bytes = drain.bytes;
        // Less a round trip: the last report took that on top of the link's time.
        let queued = now.saturating_duration_since(drain.since).saturating_sub(self.round_trip());
        Some(drain.bytes * 8 * 1000 / (queued.as_millis() as u64).max(50))
    }

    fn round_trip(&self) -> Duration {
        self.trips.front().map_or(Duration::ZERO, |(_, trip)| *trip)
    }

    /// Whether to hold video back for now: the oldest packet is late by more
    /// than [`MAX_LAG`] beyond a round trip, and enough is on its way to keep
    /// the link busy ([`Self::busy_bytes`]). A late report of a quiet stream
    /// alone says the other side dozed, and holding would only stall the
    /// picture. Nothing's known until the first report, which arrives within
    /// a round trip.
    fn hold(&mut self, now: Instant) -> bool {
        if self.draining.is_some() {
            return true;
        }
        let Some((oldest, _)) = self.in_flight.front() else { return false };
        if self.trips.is_empty()
            || now.saturating_duration_since(*oldest).saturating_sub(self.round_trip()) <= MAX_LAG
            || self.in_flight_bytes <= self.busy_bytes()
        {
            return false;
        }
        self.draining = Some(Drain { since: *oldest, bytes: self.in_flight_bytes });
        let mut stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        stats.holds += 1;
        stats.holding_since = Some(now);
        true
    }

    /// More than this on its way keeps the link busy: a quarter of a second
    /// of the stream's rate, and at least [`HOLD_MIN_BYTES`].
    fn busy_bytes(&self) -> u64 {
        (self.rate / 8 / 4).max(HOLD_MIN_BYTES)
    }

    /// When the wait for the oldest packet will have gone on too long, for a
    /// link with nothing coming back to wake the sender. None while too little
    /// is on its way to hold for: a write or a report changes that, and both
    /// wake the sender anyway.
    fn next_check(&self) -> Option<Instant> {
        let (oldest, _) = self.in_flight.front()?;
        (self.draining.is_none() && !self.trips.is_empty() && self.in_flight_bytes > self.busy_bytes())
            .then(|| *oldest + self.round_trip() + MAX_LAG)
    }
}

/// Opens a video stream to a PC that asked for the screen, or (`audio`) a
/// sound stream to one that asked for the sound too.
pub(crate) async fn open(shared: &Arc<Shared>, session: &Arc<Session>, audio: bool) -> Result<MirrorStream> {
    let allowed = if is_local_desktop(shared) {
        pc_mirror_allowed(shared, &session.peer) || crate::media::watch_open(shared, &session.peer)
    } else {
        shared.toggle_on(&session.peer, TOGGLE)
    };
    if !allowed {
        return Err(Error::Denied);
    }
    let (mut send, recv) = session.conn.open_bi().await.map_err(crate::error::net)?;
    let op = if audio { mirror::OP_AUDIO } else { mirror::OP_VIDEO };
    let header = StreamHeader { svc: mirror::SERVICE.into(), op: op.into(), v: mirror::VERSION };
    write_frame(&mut send, &Envelope::new(types::STREAM, &header)?.to_cbor()).await?;
    let paced = !audio && peer_reports(shared, &session.peer);
    let on_end = if !audio {
        shared
            .record_timeline(crate::timeline::NewTimelineEntry {
                kind: crate::TimelineKind::Session,
                device_id: session.peer,
                device_name: shared.peer_name(&session.peer),
                incoming: false,
                timestamp: crate::now_unix(),
                title: "Screen mirroring".into(),
                detail: String::new(),
                target: "mirror".into(),
                size_bytes: 0,
                duration_secs: 0,
                ref_id: None,
            })
            .map(|id| (shared.clone(), id, std::time::Instant::now()))
    } else {
        None
    };
    let watch = audio.then(|| SoundWatch::new(shared, session));
    Ok(MirrorStream::spawn_watched(send, recv, audio, paced, on_end, watch))
}

/// Removes what a keyframe in `batch` replaces: sending it would only delay the
/// keyframe, and start another wait. A format change stays, as what follows
/// is in that format.
fn skip_to_keyframe(batch: &mut Vec<(PacketKind, u64, Vec<u8>)>) {
    let Some(key) = batch.iter().rposition(|p| p.0 == PacketKind::Keyframe) else { return };
    let mut index = 0;
    batch.retain(|p| {
        index += 1;
        index > key || p.0 == PacketKind::Config
    });
}

/// What still goes out of `waiting` after a long hold. From its last
/// keyframe on, if it has one. Otherwise nothing but format changes: the
/// frames are old by now, and sending them would only delay the keyframe
/// that has to follow. Returns whether frames were dropped, so one must.
fn drop_stale(waiting: &mut Vec<(PacketKind, u64, Vec<u8>)>) -> bool {
    if waiting.iter().any(|p| p.0 == PacketKind::Keyframe) {
        skip_to_keyframe(waiting);
        return false;
    }
    let before = waiting.len();
    waiting.retain(|p| p.0 == PacketKind::Config);
    waiting.len() < before
}

/// Whether this device reports video packets as they arrive. Anything else
/// mustn't be sent reports: it would take them for the end of the stream.
pub(super) fn peer_reports(shared: &Shared, peer: &DeviceId) -> bool {
    shared.peer_offers_cap(peer, mirror::PACE)
}

impl MirrorStream {
    pub(crate) fn spawn_stream(
        send: SendStream,
        recv: RecvStream,
        audio: bool,
        paced: bool,
        on_end: Option<(Arc<Shared>, i64, std::time::Instant)>,
    ) -> MirrorStream {
        Self::spawn_watched(send, recv, audio, paced, on_end, None)
    }

    /// [`Self::spawn_stream`], with `watch` following it.
    fn spawn_watched(
        mut send: SendStream,
        mut recv: RecvStream,
        audio: bool,
        paced: bool,
        on_end: Option<(Arc<Shared>, i64, std::time::Instant)>,
        mut watch: Option<SoundWatch>,
    ) -> MirrorStream {
        // Sound and video go out as soon as they're written; sound first.
        let _ = send.set_priority(if audio { AUDIO_PRIORITY } else { VIDEO_PRIORITY });
        let depth = match (audio, paced) {
            (true, _) => AUDIO_QUEUE,
            (false, true) => PACED_QUEUE,
            (false, false) => QUEUE,
        };
        let (queue, mut packets) = mpsc::channel::<(PacketKind, u64, Vec<u8>)>(depth);
        let closed = Arc::new(AtomicBool::new(false));
        let done = closed.clone();
        let stop = Arc::new(tokio::sync::Notify::new());
        let stopped = stop.clone();
        let link_rate = Arc::new(AtomicU64::new(0));
        let measured = link_rate.clone();
        let link_bytes = Arc::new(AtomicU64::new(0));
        let measured_bytes = link_bytes.clone();
        let resyncing = Arc::new(Mutex::new(false));
        let resync = resyncing.clone();
        let rate = Arc::new(AtomicU64::new(0));
        let stream_rate = rate.clone();
        let holding = Arc::new(AtomicBool::new(false));
        let held_now = holding.clone();
        let pace = Arc::new(Mutex::new(PaceStats::default()));
        let pace_stats = pace.clone();
        let sound = watch.as_ref().map(SoundWatch::counts);
        tokio::spawn(async move {
            let mut pacer = paced.then(|| Pacer { stats: pace_stats, ..Pacer::default() });
            let mut reports = [0u8; 256];
            let mut held_since: Option<Instant> = None;
            'stream: loop {
                let now = Instant::now();
                if let Some(pacer) = &mut pacer {
                    pacer.rate = stream_rate.load(Ordering::Acquire);
                }
                let hold = pacer.as_mut().is_some_and(|p| p.hold(now));
                held_now.store(hold, Ordering::Release);
                let mut batch = Vec::new();
                // How long the hold that just ended lasted.
                let held = match held_since {
                    Some(since) if !hold => now.saturating_duration_since(since),
                    _ => Duration::ZERO,
                };
                held_since = if hold { held_since.or(Some(now)) } else { None };
                if held >= STALE_AFTER {
                    // Under the sender's lock, so no frame slips in between
                    // dropping what it follows and asking for a keyframe.
                    let mut needs_keyframe = resync.lock().unwrap_or_else(|e| e.into_inner());
                    while let Ok(packet) = packets.try_recv() {
                        batch.push(packet);
                    }
                    if drop_stale(&mut batch) {
                        *needs_keyframe = true;
                    }
                }
                if batch.is_empty() {
                    let check = pacer.as_ref().and_then(Pacer::next_check);
                    let next = tokio::select! {
                        _ = stopped.notified() => break,
                        // Each byte is a packet received. The other side stops
                        // reading (STOP_SENDING) when it's done watching.
                        read = recv.read(&mut reports) => match read {
                            Ok(Some(count)) => {
                                let rate = pacer.as_mut().and_then(|p| p.reported(Instant::now(), count));
                                if let (Some(rate), Some(pacer)) = (rate, &pacer) {
                                    measured_bytes.store(pacer.measured_bytes, Ordering::Release);
                                    measured.store(rate.max(1), Ordering::Release);
                                }
                                continue;
                            }
                            Ok(None) | Err(_) => break,
                        },
                        () = tokio::time::sleep_until(check.unwrap_or(now).into()), if check.is_some() => continue,
                        () = next_look(&mut watch) => {
                            if let Some(watch) = &mut watch {
                                watch.look();
                            }
                            continue;
                        }
                        next = packets.recv(), if !hold => next,
                    };
                    let Some(first) = next else { break };
                    if done.load(Ordering::Acquire) {
                        break;
                    }
                    batch.push(first);
                    if pacer.is_some() {
                        while let Ok(packet) = packets.try_recv() {
                            batch.push(packet);
                        }
                        skip_to_keyframe(&mut batch);
                    }
                }
                for (kind, time, data) in batch {
                    let Ok(header) = video_packet_header(kind, time, data.len()) else { continue };
                    if let Some(pacer) = &mut pacer {
                        pacer.written(Instant::now(), header.len() + data.len());
                    }
                    let written = async {
                        send.write_all(&header).await?;
                        send.write_all(&data).await
                    };
                    let began = Instant::now();
                    // A write that can't finish means megabytes are already waiting: the
                    // viewer is gone or the link is hopeless, and a stop mustn't wait on it.
                    let write_res = tokio::select! {
                        _ = stopped.notified() => break 'stream,
                        res = tokio::time::timeout(Duration::from_secs(5), written) => res,
                    };
                    if let Some(watch) = &mut watch {
                        watch.wrote(began.elapsed());
                    }
                    if !matches!(write_res, Ok(Ok(()))) {
                        break 'stream;
                    }
                }
            }
            done.store(true, Ordering::Release);
            held_now.store(false, Ordering::Release);
            let _ = send.finish();
            if let Some(watch) = watch {
                watch.ended();
            }
            if let Some((shared, row_id, started_at)) = on_end {
                shared.finish_timeline_session(row_id, started_at.elapsed().as_secs().max(1));
            }
        });
        MirrorStream {
            queue,
            closed,
            stop,
            resyncing,
            audio,
            link_rate,
            link_bytes,
            rate,
            holding,
            pace,
            sound,
        }
    }
}

#[cfg(test)]
mod tests;
