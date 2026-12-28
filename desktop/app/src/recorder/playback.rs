// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays a recording in the app, for cutting it: what's cut out is skipped,
//! and it can go to any picture at once.

use std::{
    mem,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use crate::sys::{
    audio_out::Direct,
    fmp4::{AAC_FRAME, VIDEO_TIMESCALE, read::Reader},
    h264::Picture,
    mp4::AacDecoder,
};

use super::{
    edit::{Cuts, save::annexb, scale, tools::Pictures},
    sound::lock,
    zoom::{View, path::Path},
};

/// Shows a picture of the recording, or the one that's there already, and which
/// part of it is seen.
pub(crate) type Show = fn(Option<&Picture>, View);

/// Sound is handed over this much before it's heard.
const SOUND_AHEAD: Duration = Duration::from_millis(60);
/// What the program that plays the sound takes to begin. The pictures wait.
const SOUND_BEGINS: Duration = Duration::from_millis(60);
/// How often sound is handed over.
const TURN: Duration = Duration::from_millis(10);
/// Further behind than this the computer is too slow, and time waits for it.
const TOO_LATE: Duration = Duration::from_millis(300);
/// Pictures decoded for a jump between looks for the next one.
const LOOK_AFTER: usize = 4;
/// After a jump it plays on once no other one comes for this long: while the
/// user drags, there's no sound.
const SETTLES: Duration = Duration::from_millis(150);

/// What's asked of the player since it last looked.
#[derive(Default)]
struct Wanted {
    cuts: Option<(Cuts, Path)>,
    go: Option<u64>,
    play: Option<bool>,
    closed: bool,
}

impl Wanted {
    fn is_empty(&self) -> bool {
        self.cuts.is_none() && self.go.is_none() && self.play.is_none() && !self.closed
    }
}

#[derive(Default)]
struct State {
    /// In the recording's ticks.
    at: u64,
    playing: bool,
    wanted: Wanted,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    asked: Condvar,
}

impl Shared {
    fn ask(&self, ask: impl FnOnce(&mut State)) {
        ask(&mut lock(&self.state));
        self.asked.notify_one();
    }

    /// Waits this long for something to do; `None` waits until there is.
    fn wait(&self, most: Option<Duration>) -> Wanted {
        let state = lock(&self.state);
        let nothing = |state: &mut State| state.wanted.is_empty();
        let mut state = match most {
            None => self.asked.wait_while(state, nothing).unwrap_or_else(|broken| broken.into_inner()),
            Some(most) => {
                self.asked
                    .wait_timeout_while(state, most, nothing)
                    .unwrap_or_else(|broken| broken.into_inner())
                    .0
            }
        };
        mem::take(&mut state.wanted)
    }

    fn is_asked(&self) -> bool {
        !lock(&self.state).wanted.is_empty()
    }

    /// Whether what it's going to isn't wanted any more.
    fn goes_elsewhere(&self) -> bool {
        let state = lock(&self.state);
        state.wanted.go.is_some() || state.wanted.closed
    }

    /// It's here now, unless it's to go elsewhere.
    fn reached(&self, at: u64) {
        let mut state = lock(&self.state);
        if state.wanted.go.is_none() {
            state.at = at;
        }
    }
}

/// A recording that's open. Dropping it closes it.
pub(crate) struct Player(Arc<Shared>);

impl Player {
    /// Opens it at its first picture. `changed` is called when it stops by
    /// itself.
    pub(crate) fn open(
        reader: Arc<Reader>,
        cuts: Cuts,
        path: Path,
        show: Show,
        changed: fn(),
    ) -> Result<Player, String> {
        let shared = Arc::<Shared>::default();
        let pictures = Pictures::new(reader.pictures.track.codec)?;
        let mut playing = Playing {
            sound: Sound::new(&reader),
            reader,
            cuts,
            path,
            pictures,
            next: 0,
            latest: None,
            view: View::WHOLE,
            shared: Arc::clone(&shared),
            show,
            changed,
        };
        std::thread::Builder::new()
            .name("recorder-player".into())
            .spawn(move || playing.run())
            .map_err(|error| error.to_string())?;
        let player = Player(shared);
        player.go(0);
        Ok(player)
    }

    pub(crate) fn play(&self) {
        self.0.ask(|state| {
            state.playing = true;
            state.wanted.play = Some(true);
        });
    }

    pub(crate) fn pause(&self) {
        self.0.ask(|state| {
            state.playing = false;
            state.wanted.play = Some(false);
        });
    }

    /// Goes to this time, and goes on from there if it's playing.
    pub(crate) fn go(&self, at: u64) {
        self.0.ask(|state| {
            state.at = at;
            state.wanted.go = Some(at);
        });
    }

    /// What it skips from now on, and what's seen of the rest.
    pub(crate) fn skip(&self, cuts: Cuts, path: Path) {
        self.0.ask(|state| state.wanted.cuts = Some((cuts, path)));
    }

    pub(crate) fn is_playing(&self) -> bool {
        lock(&self.0.state).playing
    }

    pub(crate) fn at(&self) -> u64 {
        lock(&self.0.state).at
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.0.ask(|state| state.wanted.closed = true);
    }
}

/// Time while it plays: the recording's `from` was at `since`.
#[derive(Clone, Copy)]
struct Clock {
    since: Instant,
    from: u64,
}

impl Clock {
    /// Runs on from `from` in a moment.
    fn after(wait: Duration, from: u64) -> Self {
        Self { since: Instant::now() + wait, from }
    }

    fn now(&self) -> u64 {
        self.from + ticks(self.since.elapsed())
    }

    /// How long until `at`; nothing when it's past.
    fn until(&self, at: u64) -> Duration {
        (self.since + duration(at.saturating_sub(self.from))).saturating_duration_since(Instant::now())
    }
}

fn ticks(time: Duration) -> u64 {
    scale(time.as_micros() as u64, VIDEO_TIMESCALE, 1_000_000)
}

fn duration(ticks: u64) -> Duration {
    Duration::from_micros(scale(ticks, 1_000_000, VIDEO_TIMESCALE))
}

/// What it's doing.
enum Now {
    Stands,
    /// Plays once this has come.
    Waits(Instant),
    Plays(Clock),
}

struct Playing {
    reader: Arc<Reader>,
    cuts: Cuts,
    path: Path,
    pictures: Pictures,
    sound: Option<Sound>,
    /// The next picture to decode.
    next: usize,
    /// The one that was decoded last, and when it's shown.
    latest: Option<(u64, Picture)>,
    /// What's seen of it now.
    view: View,
    shared: Arc<Shared>,
    show: Show,
    changed: fn(),
}

impl Playing {
    fn run(&mut self) {
        let mut now = Now::Stands;
        loop {
            let most = match &mut now {
                _ if self.shared.is_asked() => Some(Duration::ZERO),
                Now::Stands => None,
                Now::Waits(until) => match until.checked_duration_since(Instant::now()) {
                    Some(wait) => Some(wait),
                    None => {
                        now = Now::Plays(self.play());
                        continue;
                    }
                },
                Now::Plays(clock) => match self.step(clock) {
                    Some(wait) => Some(wait),
                    None => {
                        now = Now::Stands;
                        self.ended();
                        continue;
                    }
                },
            };
            let wanted = self.shared.wait(most);
            if wanted.closed {
                return;
            }
            if let Some((cuts, path)) = wanted.cuts {
                (self.cuts, self.path) = (cuts, path);
                if matches!(now, Now::Stands) && wanted.go.is_none() {
                    let at = lock(&self.shared.state).at;
                    self.look(at);
                }
            }
            if wanted.play == Some(false) {
                now = Now::Stands;
                self.silence();
            }
            if let Some(at) = wanted.go {
                self.silence();
                self.go(at);
                if !matches!(now, Now::Stands) {
                    now = Now::Waits(Instant::now() + SETTLES);
                }
            }
            if wanted.play == Some(true) {
                now = Now::Plays(self.play());
            }
        }
    }

    /// Plays from where it is; at the end it begins again.
    fn play(&mut self) -> Clock {
        let at = lock(&self.shared.state).at;
        let end = self.reader.pictures.samples.end();
        let from = self.cuts.next_kept(at).filter(|at| at + ticks(TURN) < end);
        let from = from.or_else(|| self.cuts.next_kept(0)).unwrap_or(0);
        self.shared.reached(from);
        self.go(from);
        self.start(from)
    }

    /// It came to the end by itself.
    fn ended(&mut self) {
        self.silence();
        let mut state = lock(&self.shared.state);
        // Unless it's to play again already.
        if state.wanted.play.is_none() {
            state.playing = false;
        }
        drop(state);
        (self.changed)();
    }

    fn start(&mut self, from: u64) -> Clock {
        let wait = self.sound.as_mut().is_some_and(|sound| sound.start(from));
        Clock::after(if wait { SOUND_BEGINS } else { Duration::ZERO }, from)
    }

    fn silence(&mut self) {
        if let Some(sound) = &mut self.sound {
            sound.stop();
        }
    }

    /// Decodes the next picture into `latest`. False when there's none.
    fn decode(&mut self) -> Result<bool, String> {
        let Some(sample) = self.reader.pictures.samples.get(self.next) else { return Ok(false) };
        let bytes = annexb(&self.reader, &sample, sample.keyframe).map_err(|error| error.to_string())?;
        self.next += 1;
        if let Some(picture) = self.pictures.decode(&bytes)?.pop() {
            self.latest = Some((sample.time, picture));
        }
        Ok(true)
    }

    /// Goes to the picture at `at` and shows it, or one on the way there when
    /// it's to go elsewhere meanwhile: when the user drags, only the last
    /// place counts.
    fn go(&mut self, at: u64) {
        let samples = &self.reader.pictures.samples;
        let wanted = samples.at(at);
        let key = samples.key_of(wanted);
        let shown = self.latest.is_some().then(|| self.next.saturating_sub(1));
        // What's decoded already may be on the way there, or be it.
        if shown.is_none_or(|shown| wanted < shown || key > shown) {
            self.next = key;
            self.pictures.jump();
        }
        let mut count = 0;
        while self.next <= wanted {
            match self.decode() {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    tracing::warn!(%error, "can't show a picture of the recording");
                    break;
                }
            }
            count += 1;
            if count % LOOK_AFTER == 0 && self.shared.goes_elsewhere() {
                break;
            }
        }
        self.present(at);
    }

    /// Shows the latest picture as it's seen at `at`.
    fn present(&mut self, at: u64) {
        if let Some((_, picture)) = &self.latest {
            self.view = self.path.at(at);
            (self.show)(Some(picture), self.view);
        }
    }

    /// Shows the part of the picture that's seen at `at`.
    fn look(&mut self, at: u64) {
        let view = self.path.at(at);
        if self.latest.is_some() && !view.is_like(&self.view) {
            self.view = view;
            (self.show)(None, view);
        }
    }

    /// Shows what's due and hands over sound; how long to wait before the
    /// next time. `None` at the end.
    fn step(&mut self, clock: &mut Clock) -> Option<Duration> {
        let now = clock.now();
        let end = self.reader.pictures.samples.end();
        match self.cuts.next_kept(now.min(end)) {
            Some(at) if at == now => {}
            Some(at) => {
                self.shared.reached(at);
                self.go(at);
                *clock = self.start(at);
                return Some(Duration::ZERO);
            }
            None => {
                self.shared.reached(end);
                return None;
            }
        }
        self.shared.reached(now);
        if let Some(sound) = &mut self.sound {
            let until = now + ticks(SOUND_AHEAD);
            let broken = self.cuts.gone().iter().find(|gone| gone.start >= now);
            sound.hand_over(&self.reader, broken.map_or(until, |gone| until.min(gone.start)));
        }
        let mut shows = false;
        let mut next = self.reader.pictures.samples.get(self.next);
        while next.is_some_and(|sample| sample.time <= now) {
            if let Err(error) = self.decode() {
                tracing::warn!(%error, "can't play the recording");
                return None;
            }
            shows = true;
            next = self.reader.pictures.samples.get(self.next);
        }
        if !shows {
            self.look(now);
        } else {
            self.present(now);
            // It took longer than the pictures last: time waits for them.
            let behind = duration(clock.now().saturating_sub(now));
            if behind > TOO_LATE {
                *clock = self.start(now);
            }
        }
        let due = next.map_or(end, |sample| sample.time);
        let wait = clock.until(due);
        let moves = !self.path.at(now + ticks(TURN)).is_like(&self.view);
        Some(if self.sound.is_some() || moves { wait.min(TURN) } else { wait.min(TURN * 5) })
    }
}

struct Sound {
    decoder: AacDecoder,
    out: Option<Direct>,
    rate: u32,
    channels: u8,
    priming: u64,
    /// The next frame to decode.
    next: usize,
    /// Samples before this one aren't played.
    from: u64,
}

impl Sound {
    /// `None` for a recording without it, or when this computer can't decode it.
    fn new(reader: &Reader) -> Option<Sound> {
        let track = reader.sound.as_ref()?.track;
        let decoder = AacDecoder::new(track.sample_rate, track.channels)
            .inspect_err(|error| tracing::warn!(%error, "the recording plays without its sound"))
            .ok()?;
        let (rate, channels, priming) = (track.sample_rate, track.channels, u64::from(track.priming));
        Some(Sound { decoder, out: None, rate, channels, priming, next: 0, from: 0 })
    }

    /// The sample that's heard at `at`, the priming counted.
    fn sample(&self, at: u64) -> u64 {
        scale(at, self.rate, VIDEO_TIMESCALE) + self.priming
    }

    /// Goes on from `at`. Whether what plays it has to be started first.
    fn start(&mut self, at: u64) -> bool {
        self.from = self.sample(at);
        // A frame needs the one before it.
        self.next = (self.from / u64::from(AAC_FRAME)).saturating_sub(1) as usize;
        if self.out.is_some() {
            return false;
        }
        match Direct::open(self.rate, u16::from(self.channels)) {
            Ok(out) => self.out = Some(out),
            Err(error) => tracing::warn!(%error, "the recording plays without its sound"),
        }
        self.out.is_some()
    }

    fn stop(&mut self) {
        self.out = None;
    }

    /// Hands over what's heard before `until`.
    fn hand_over(&mut self, reader: &Reader, until: u64) {
        let Some(sound) = &reader.sound else { return };
        let until = self.sample(until);
        let channels = usize::from(self.channels);
        while let Some(out) = &mut self.out {
            let Some(frame) = sound.samples.get(self.next).filter(|frame| frame.time < until) else { return };
            self.next += 1;
            let heard = reader.read_sample(&frame).map_err(|error| error.to_string());
            let heard = heard.and_then(|bytes| self.decoder.decode(&bytes));
            let samples = match heard {
                Ok(samples) => samples,
                Err(error) => {
                    tracing::warn!(%error, "a frame of the recording's sound is broken");
                    continue;
                }
            };
            let skipped = self.from.saturating_sub(frame.time) as usize * channels;
            if let Some(samples) = samples.get(skipped..).filter(|samples| !samples.is_empty())
                && let Err(error) = out.write(samples)
            {
                tracing::warn!(%error, "the recording's sound stopped");
                self.out = None;
            }
        }
    }
}
