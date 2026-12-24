// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing a phone's sound: a buffer that holds as much as the link needs, and
//! no more. How long packets have kept it waiting lately says how much that
//! is; it gets there by playing 0.2 % slower or faster, which nobody hears.
//!
//! Sound never breaks off: where it stops, starts or skips, it fades over 5 ms,
//! since a jump in the wave is a click.

#[cfg(test)]
mod tests;

use std::{
    collections::VecDeque,
    mem,
    sync::{
        Mutex,
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use super::{
    Output, Report, Shared, Sound,
    figures::{Meter, ReportWhy},
};

/// How much is written at a time.
pub(super) const TURN_MS: u64 = 10;
const TURN: Duration = Duration::from_millis(TURN_MS);
/// Turns that come later than this aren't made up for.
const BEHIND_MAX: Duration = Duration::from_millis(50);
/// While nothing plays there's only a look now and then, unless a packet comes.
const IDLE: Duration = Duration::from_secs(1);
/// Playing starts, at first and after running dry, once this much is there:
/// waiting for more would make every silence longer.
const START_MS: u64 = 40;
/// What's held is between [`START_MS`] and this.
const HOLD_MAX_MS: u64 = 160;
/// Held on top of the longest wait for a packet.
const SPARE_MS: u64 = 20;
/// How far from what's wanted the level may be before the speed changes.
const SLACK_MS: u64 = 10;
/// With more than this, the oldest sound is given up at once…
const TRIM_OVER_MS: u64 = 220;
/// …down to what's wanted, but no less than this.
const TRIM_TO_MS: u64 = 80;
/// Sound that was away for longer had stopped. No buffer helps against that.
const PAUSE_MS: u64 = 1_000;
/// How long the program may take to play the last of the sound.
const LAST_SOUND: Duration = Duration::from_millis(150);

/// What the last player had to hold, and when. The next one starts with it, or
/// it would have to run dry to find out.
static HELD: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
const HELD_FOR: Duration = Duration::from_secs(10 * 60);

fn held_lately() -> u64 {
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .filter(|(at, _)| at.elapsed() < HELD_FOR)
        .map_or(START_MS, |(_, ms)| ms)
}

fn remember(ms: u64) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), ms));
}

/// Plays what arrives until it's told to stop, and then the end of it.
pub(super) fn play(mut output: Output, sound: &Receiver<Sound>, shared: &Shared, report: &Report) {
    let mut held = held_lately();
    let mut deck = Deck::new(output.rate, output.channels, held);
    let mut pcm = vec![0u8; output.rate as usize / 100 * usize::from(output.channels) * 2];
    let started = Instant::now();
    let mut pace = Pace::new(started);
    let mut second = 0;
    let take = |deck: &mut Deck, packet: Sound| {
        let at = packet.arrived.saturating_duration_since(started);
        deck.arrived(at.as_micros() as u64, packet.time_us, packet.after_mute, &packet.data);
    };
    let figures = |deck: &Deck, output: &Output| {
        let refused = shared.refused.load(Ordering::Relaxed);
        let cut = shared.cut.load(Ordering::Relaxed);
        deck.meter.figures(started.elapsed(), output.backend, refused, cut)
    };

    while !shared.stop.load(Ordering::Acquire) {
        let late = pace.late(Instant::now());
        while let Ok(packet) = sound.try_recv() {
            take(&mut deck, packet);
        }
        let now_ms = started.elapsed().as_millis() as u64;
        let playing = deck.turn(now_ms, shared.muted.load(Ordering::Relaxed), &mut pcm);
        if playing {
            let began = Instant::now();
            if output.write(&pcm, began) {
                deck.restarted();
            }
            deck.meter.wrote(late, began.elapsed());
        }
        if now_ms / 1_000 != second {
            second = now_ms / 1_000;
            deck.meter.piped(output.waiting());
            if deck.held_ms() != held {
                held = deck.held_ms();
                remember(held);
            }
            if deck.meter.is_bad(now_ms) {
                report(ReportWhy::Bad, &figures(&deck, &output));
            }
        }

        if playing {
            thread::sleep(pace.rest(Instant::now()));
            continue;
        }
        match sound.recv_timeout(IDLE) {
            Ok(packet) => take(&mut deck, packet),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        pace.start_over(Instant::now());
    }

    let last: &[u8] = if deck.stop(&mut pcm) { &pcm } else { &[] };
    remember(deck.held_ms());
    let ended = figures(&deck, &output);
    output.finish(last, LAST_SOUND);
    report(ReportWhy::Ended, &ended);
}

/// When the turns come: one after another while there's sound.
#[derive(Debug)]
struct Pace {
    /// When this turn was due, and when the next one is.
    due: Instant,
    next: Instant,
}

impl Pace {
    fn new(now: Instant) -> Pace {
        Pace { due: now, next: now + TURN }
    }

    /// How late a turn is that begins `now`.
    fn late(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.due)
    }

    /// A turn is done: how long until the next one. Late ones follow at once
    /// until they've caught up, unless they're too far behind.
    fn rest(&mut self, now: Instant) -> Duration {
        self.due = self.next;
        if self.late(now) > BEHIND_MAX {
            self.next = now;
        }
        self.next += TURN;
        self.due.saturating_duration_since(now)
    }

    /// Nothing played: the turn that begins `now` is the first again.
    fn start_over(&mut self, now: Instant) {
        *self = Pace::new(now);
    }
}

/// Everything about playing but the clock and the program: the buffer, and
/// what's counted about it.
#[derive(Debug)]
struct Deck {
    buffer: Buffer,
    meter: Meter,
}

impl Deck {
    fn new(rate: u32, channels: u16, hold_ms: u64) -> Deck {
        Deck { buffer: Buffer::new(rate, channels, hold_ms), meter: Meter::new(rate, channels) }
    }

    /// A packet arrived `at_us` after the start. It was captured at `time_us`
    /// by the phone's clock.
    fn arrived(&mut self, at_us: u64, time_us: u64, after_mute: bool, data: &[u8]) {
        if let Some(waited_ms) = self.meter.arrived(at_us, time_us, after_mute, data) {
            self.buffer.hold.waited(waited_ms);
        }
        self.buffer.push(data);
    }

    /// The next 10 ms. Whether there's anything to write.
    fn turn(&mut self, now_ms: u64, muted: bool, out: &mut [u8]) -> bool {
        let turn = self.buffer.pull(now_ms, out);
        let sound = turn.wrote && out.iter().any(|byte| *byte != 0);
        self.meter.turned(now_ms, &turn, sound, muted);
        turn.wrote
    }

    /// The end of the sound, if any was playing.
    fn stop(&mut self, out: &mut [u8]) -> bool {
        self.buffer.stop(out)
    }

    /// The program had to be started again: it goes on from silence.
    fn restarted(&mut self) {
        self.buffer.fade_in = true;
        self.meter.restarted();
    }

    fn held_ms(&self) -> u64 {
        self.buffer.hold.ms
    }
}

/// What one turn of the buffer did, in frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Turn {
    /// There's something to write.
    pub(super) wrote: bool,
    /// What was there before it.
    pub(super) level: usize,
    /// The sound ran out in it.
    pub(super) dry: bool,
    /// How much of it was silence for that.
    pub(super) missing: usize,
    /// Times the oldest sound was given up since the last turn, and how much.
    pub(super) trims: u32,
    pub(super) trimmed: usize,
    pub(super) stretched: u32,
    pub(super) squeezed: u32,
    pub(super) hold_ms: u64,
}

#[derive(Debug)]
struct Buffer {
    /// Interleaved, the oldest first.
    samples: VecDeque<i16>,
    channels: usize,
    rate: usize,
    /// How many frames fading takes.
    ramp: usize,
    playing: bool,
    /// What's written next follows silence.
    fade_in: bool,
    /// The last frame written.
    last: Vec<i16>,
    hold: Hold,
    /// The highest level before a turn, in this second and in the one before.
    peaks: [usize; 2],
    second: u64,
    /// Since the last turn.
    trims: u32,
    trimmed: usize,
}

impl Buffer {
    fn new(rate: u32, channels: u16, hold_ms: u64) -> Buffer {
        let (rate, channels) = (rate as usize, usize::from(channels));
        Buffer {
            samples: VecDeque::with_capacity(rate * channels),
            channels,
            rate,
            ramp: rate / 200,
            playing: false,
            fade_in: true,
            last: vec![0; channels],
            hold: Hold::new(hold_ms),
            peaks: [0; 2],
            second: 0,
            trims: 0,
            trimmed: 0,
        }
    }

    fn frames(&self, ms: u64) -> usize {
        self.rate * ms as usize / 1_000
    }

    fn level(&self) -> usize {
        self.samples.len() / self.channels
    }

    fn push(&mut self, data: &[u8]) {
        let whole = data.len() - data.len() % (self.channels * 2);
        self.samples.extend(data[..whole].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)));
        // A turn trims once for all that came. This is only so that it can't
        // grow without end before one.
        if self.level() > self.frames(1_000) {
            self.trim();
        }
        if self.level() >= self.frames(START_MS) {
            self.playing = true;
        }
    }

    /// Fills `out`, one turn long, unless nothing is playing.
    fn pull(&mut self, now_ms: u64, out: &mut [u8]) -> Turn {
        self.hold.at(now_ms);
        if self.playing && self.level() > self.frames(TRIM_OVER_MS) {
            self.trim();
        }
        let frames = out.len() / (self.channels * 2);
        let mut turn = Turn {
            level: self.level(),
            trims: mem::take(&mut self.trims),
            trimmed: mem::take(&mut self.trimmed),
            hold_ms: self.hold.ms,
            ..Turn::default()
        };
        if !self.playing {
            return turn;
        }
        turn.wrote = true;
        let peak = self.peak(now_ms, turn.level);
        let mut take = frames;
        if peak < self.frames(self.hold.ms - SLACK_MS) {
            take -= 1;
        } else if peak > self.frames((self.hold.ms + SLACK_MS).min(HOLD_MAX_MS)) && turn.level > frames {
            take += 1;
        }
        if turn.level < take {
            turn.dry = true;
            turn.missing = frames - turn.level;
            self.fade_out(turn.level, out);
            return turn;
        }
        turn.stretched = u32::from(take < frames);
        turn.squeezed = u32::from(take > frames);
        self.write(take, out);
        turn
    }

    /// The level in the last second or two when nothing was late: packets that
    /// are late can only lower it.
    fn peak(&mut self, now_ms: u64, level: usize) -> usize {
        let second = now_ms / 1_000;
        if second != self.second {
            self.second = second;
            self.peaks = [0, self.peaks[0]];
        }
        self.peaks[0] = self.peaks[0].max(level);
        self.peaks[0].max(self.peaks[1])
    }

    /// Writes the next `take` frames, drawn out or squeezed evenly to fill `out`.
    fn write(&mut self, take: usize, out: &mut [u8]) {
        let channels = self.channels;
        let frames = out.len() / (channels * 2);
        for (frame, bytes) in out.chunks_exact_mut(channels * 2).enumerate() {
            let (from, part) = (frame * take / frames, frame * take % frames);
            for (channel, sample) in bytes.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let at = from * channels + channel;
                let mut value = self.samples[at];
                if part > 0 {
                    let next = self.samples.get(at + channels).copied().unwrap_or(value);
                    value = mix(value, next, part, frames);
                }
                if self.fade_in {
                    value = mix(0, value, frame.min(self.ramp), self.ramp);
                }
                *sample = value.to_le_bytes();
                self.last[channel] = value;
            }
        }
        self.fade_in = false;
        self.samples.drain(..take * channels);
    }

    /// Writes the next `frames` frames and then silence. Between them the
    /// sound sinks for one ramp, from its last frame on if need be. The rest of
    /// the buffer goes.
    fn fade_out(&mut self, frames: usize, out: &mut [u8]) {
        let sinks_from = frames.saturating_sub(self.ramp);
        for (frame, bytes) in out.chunks_exact_mut(self.channels * 2).enumerate() {
            let sunk = (frame + 1).saturating_sub(sinks_from).min(self.ramp);
            for (channel, sample) in bytes.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                if frame < frames {
                    self.last[channel] = self.samples[frame * self.channels + channel];
                }
                let value = mix(self.last[channel], 0, sunk, self.ramp);
                *sample = value.to_le_bytes();
            }
        }
        self.samples.clear();
        self.last.fill(0);
        self.playing = false;
        self.fade_in = true;
        self.peaks = [0; 2];
    }

    /// Fades out what's playing, if anything is.
    fn stop(&mut self, out: &mut [u8]) -> bool {
        if !self.playing || self.fade_in {
            return false;
        }
        self.fade_out(self.level().min(self.ramp), out);
        true
    }

    /// Gives up the oldest sound, down to what's wanted. What was to play next
    /// fades into what plays instead.
    fn trim(&mut self) {
        let keep = self.frames(self.hold.ms.max(TRIM_TO_MS));
        let gone = self.level() - keep;
        let kept_from = gone * self.channels;
        for i in 0..self.ramp * self.channels {
            let (old, new) = (self.samples[i], self.samples[kept_from + i]);
            self.samples[kept_from + i] = mix(old, new, i / self.channels, self.ramp);
        }
        self.samples.drain(..kept_from);
        self.peaks = [0; 2];
        self.trims += 1;
        self.trimmed += gone;
    }
}

/// `at` of `of` parts of the way from one sample to another.
fn mix(from: i16, to: i16, at: usize, of: usize) -> i16 {
    let (at, of) = (at as i32, of as i32);
    ((i32::from(from) * (of - at) + i32::from(to) * at) / of) as i16
}

/// How much sound to hold: the longest wait for a packet in the last two
/// minutes, and some to spare.
#[derive(Debug)]
struct Hold {
    ms: u64,
    /// The longest wait in these 10 s, and in each of the 12 before them.
    longest: u64,
    before: [u64; 12],
    ten_seconds: u64,
}

impl Hold {
    fn new(ms: u64) -> Hold {
        let longest = if ms > START_MS { ms - SPARE_MS } else { 0 };
        Hold { ms: Self::for_wait(longest), longest, before: [0; 12], ten_seconds: 0 }
    }

    fn for_wait(ms: u64) -> u64 {
        (ms + SPARE_MS).clamp(START_MS, HOLD_MAX_MS)
    }

    /// More is held at once: the same wait may come again right away.
    fn waited(&mut self, ms: u64) {
        if ms <= PAUSE_MS {
            self.longest = self.longest.max(ms);
            self.ms = self.ms.max(Self::for_wait(ms));
        }
    }

    /// Less is held once a wait is two minutes ago.
    fn at(&mut self, now_ms: u64) {
        let now = now_ms / 10_000;
        if now == self.ten_seconds {
            return;
        }
        while self.ten_seconds < now {
            self.before[(self.ten_seconds % 12) as usize] = mem::take(&mut self.longest);
            self.ten_seconds += 1;
        }
        self.ms = Self::for_wait(self.before.into_iter().max().unwrap_or(0));
    }
}
