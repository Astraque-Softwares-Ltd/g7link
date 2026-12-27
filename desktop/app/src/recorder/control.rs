// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries a recording from the question which screen to the saved file, on a
//! thread of its own: the rules are `session`'s, the work is `take`'s.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use g7link_core::PcCaptureError;

use crate::sys::{camera::Trouble, fmp4::Finished};

use super::{
    camera::On,
    pen::{Behind, Drawing, Ground, Pen},
    quality::Recipe,
    session::{Act, Event, Phase, step},
    sound::{Ears, lock},
    source::{Source, Taken},
    stage::{Bubble, Scene, Shown, Stage},
    take::{Fault, MakeEncoder, OnFault, Parts, Take},
};

/// How long the first picture of a screen may take.
const FIRST_PICTURE: Duration = Duration::from_secs(10);
/// How long the picture that's recorded now may take to get.
const LATEST: Duration = Duration::from_secs(1);
/// Less free than this ends a recording, and so does a minute's worth.
const LEAST_FREE: u64 = 300 << 20;
const LEAST_SECS: u64 = 60;
/// Said once when there's room for less than this.
const LOW_SECS: u64 = 10 * 60;
/// How often it's looked whether the recorder's own windows are gone.
const GLANCE: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Command {
    Pause,
    Resume,
    Stop,
    Cancel,
    Restart,
    Mute(bool),
    /// Where the camera is in the video.
    Show(Shown),
    Move(Bubble),
    /// Draw on the screen, or no longer; `None` is the other one of the two.
    Draw(Option<bool>),
    /// The recorder's own windows are closed, now that it records.
    Clear,
    /// Of the recording with this number.
    Fault(u32, Fault),
}

/// Why a recording ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Why {
    Asked,
    ScreenGone,
    NoRoom,
    Failed(String),
}

/// Why a recording never began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    Screen(PcCaptureError),
    Camera(Trouble),
}

impl From<PcCaptureError> for Refusal {
    fn from(error: PcCaptureError) -> Self {
        Refusal::Screen(error)
    }
}

impl From<Trouble> for Refusal {
    fn from(trouble: Trouble) -> Self {
        Refusal::Camera(trouble)
    }
}

fn failed(error: impl Into<String>) -> Outcome {
    Outcome::Refused(PcCaptureError::Failed(error.into()).into())
}

#[derive(Debug)]
pub(crate) enum Outcome {
    Saved {
        file: Finished,
        why: Why,
    },
    /// Thrown away, or given up before it began.
    Nothing,
    /// It never began.
    Refused(Refusal),
    NoRoom,
    /// The file couldn't be finished. What is there is recovered at the next
    /// start.
    Broken,
}

/// What the user sees of a recording.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct View {
    pub(crate) phase: Phase,
    pub(crate) recorded_secs: u64,
    pub(crate) muted: bool,
    /// For how long there's room, once that's little.
    pub(crate) room_secs: Option<u64>,
    /// The pictures a second now, when they're fewer than wanted because the
    /// computer can't keep up.
    pub(crate) slowed: Option<u32>,
    /// Nothing comes from the microphone.
    pub(crate) unheard: bool,
    /// The video's size, once it's known.
    pub(crate) size: (u32, u32),
    /// Where the camera is in the video, if there's one over the screen.
    pub(crate) camera: Option<Shown>,
    /// Nothing comes from it any more.
    pub(crate) unseen: bool,
    /// There's nothing but the camera in it.
    pub(crate) filmed: bool,
    /// The recorder's own windows can't get into it.
    pub(crate) apart: bool,
    /// There's a microphone in it.
    pub(crate) hears: bool,
    /// Where on the desktop it is, if that's known.
    pub(crate) ground: Option<Ground>,
    /// The screen can be drawn on.
    pub(crate) can_draw: bool,
    pub(crate) drawing: Option<Drawing>,
}

/// The camera over what's recorded.
pub(crate) struct Over {
    pub(crate) on: Arc<On>,
    pub(crate) scene: Arc<Mutex<Scene>>,
}

/// A screen being captured, and all that's needed to record it.
pub(crate) struct Opened {
    pub(crate) source: Box<dyn Source>,
    pub(crate) recipe: Recipe,
    /// Bits a second, sound included.
    pub(crate) bitrate: u32,
    pub(crate) encoder: Box<dyn Fn() -> MakeEncoder + Send>,
    pub(crate) ears: Option<Ears>,
    pub(crate) camera: Option<Over>,
    /// It's the camera that's recorded, not the screen.
    pub(crate) filmed: bool,
    /// Other windows don't get into the picture.
    pub(crate) apart: bool,
    /// Where it is, if that's known and it stays there.
    pub(crate) ground: Option<Ground>,
    /// What to draw on it with, if that can be seen in the picture.
    pub(crate) pen: Option<Pen>,
}

/// The computer a recording is made on, or a test's.
pub(crate) trait Desk {
    /// Asks for the screen, which may wait for the user.
    fn open(&mut self) -> Result<Opened, Refusal>;
    fn locked(&self) -> bool;
    /// Bytes free where recordings go.
    fn free(&self) -> Option<u64>;
    /// A new recording's path, noted for a crash; `finished` strikes it out.
    fn new_file(&mut self) -> io::Result<PathBuf>;
    fn finished(&mut self, path: &std::path::Path);
    fn show(&mut self, view: &View);
}

/// The waits, shorter in tests.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    pub(crate) countdown: u8,
    pub(crate) second: Duration,
    /// How long the desktop takes to take a closed window off the screen.
    pub(crate) settle: Duration,
    /// How long the recorder's own windows are waited for at most.
    pub(crate) longest: Duration,
}

impl Pace {
    pub(crate) fn with(countdown: u8) -> Self {
        Self {
            countdown,
            second: Duration::from_secs(1),
            settle: Duration::from_millis(400),
            longest: Duration::from_secs(2),
        }
    }
}

struct Session<'a> {
    desk: &'a mut dyn Desk,
    pace: Pace,
    commands: Sender<Command>,
    view: View,
    opened: Option<Opened>,
    take: Option<Take>,
    path: Option<PathBuf>,
    /// The screen is drawn on once the recorder's own windows are gone.
    draws: bool,
    /// Counts the recordings, from 1.
    number: u32,
    /// What was on the screen last.
    latest: Option<Vec<u8>>,
    why: Why,
    outcome: Outcome,
}

/// Runs a recording until it's over. `commands` is what `sender` sends to.
pub(crate) fn run(
    desk: &mut dyn Desk,
    pace: Pace,
    sender: Sender<Command>,
    commands: &Receiver<Command>,
) -> Outcome {
    let mut session = Session {
        desk,
        pace,
        commands: sender,
        view: View { phase: Phase::Arming, ..View::default() },
        opened: None,
        take: None,
        path: None,
        draws: false,
        number: 0,
        latest: None,
        why: Why::Asked,
        outcome: Outcome::Nothing,
    };
    session.desk.show(&session.view);
    let ready = session.arm();
    session.event(ready);
    session.watch(commands);
    session.outcome
}

impl Session<'_> {
    fn arm(&mut self) -> Event {
        let opened = match self.desk.open() {
            Ok(opened) => opened,
            Err(error) => {
                self.outcome = Outcome::Refused(error);
                return Event::Refused;
            }
        };
        let slot = opened.source.slot();
        self.view.size = (opened.recipe.shape.width, opened.recipe.shape.height);
        self.view.camera = opened.camera.as_ref().map(|camera| lock(&camera.scene).shown);
        self.view.filmed = opened.filmed;
        self.view.apart = opened.apart;
        self.view.ground = opened.ground;
        self.view.can_draw = opened.pen.is_some();
        self.view.hears = opened.ears.as_ref().is_some_and(Ears::has_microphone);
        if opened.apart {
            self.pace.longest = Duration::ZERO;
        }
        self.opened = Some(opened);
        // The dialog may have been open for long.
        if self.desk.locked() {
            self.outcome = Outcome::Refused(PcCaptureError::Locked.into());
            return Event::Locked;
        }
        if self.desk.free().is_some_and(|free| free < LEAST_FREE) {
            self.outcome = Outcome::NoRoom;
            return Event::NoRoom;
        }
        match slot.take(FIRST_PICTURE) {
            Taken::New(frame) => {
                self.latest = Some(frame.nv12);
                Event::Ready
            }
            Taken::Nothing | Taken::Ended => {
                self.outcome = failed("the screen sent no picture");
                Event::Refused
            }
        }
    }

    fn watch(&mut self, commands: &Receiver<Command>) {
        let second = self.pace.second;
        let (mut next_second, mut next_look) = (Instant::now() + second, Instant::now() + second);
        while self.view.phase != Phase::Idle {
            let counting = matches!(self.view.phase, Phase::Countdown(_));
            let next = if counting { next_second.min(next_look) } else { next_look };
            let next = if self.draws { next.min(Instant::now() + GLANCE) } else { next };
            match commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(command) => {
                    if command == Command::Restart {
                        next_second = Instant::now() + second;
                    }
                    self.command(command);
                }
                Err(RecvTimeoutError::Timeout) => {}
                // It holds a sender itself, so this can't be.
                Err(RecvTimeoutError::Disconnected) => self.event(Event::Stop),
            }
            let now = Instant::now();
            if counting && now >= next_second {
                next_second += second;
                self.event(Event::Second);
            }
            if self.draws && self.take.as_ref().is_some_and(|take| !take.is_hidden()) {
                self.draw(true);
            }
            if now >= next_look {
                next_look = now + second;
                self.look();
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Pause => self.event(Event::Pause),
            Command::Resume => self.event(Event::Resume),
            Command::Stop => self.event(Event::Stop),
            Command::Cancel => self.event(Event::Cancel),
            Command::Restart => self.event(Event::Restart),
            Command::Mute(muted) => {
                self.view.muted = muted;
                if let Some(ears) = self.opened.as_ref().and_then(|o| o.ears.as_ref()) {
                    ears.mute_microphone(muted);
                }
                self.desk.show(&self.view);
            }
            Command::Show(shown) => {
                self.set_scene(|scene| scene.shown = shown);
                self.view.camera = self.view.camera.map(|_| shown);
                self.desk.show(&self.view);
            }
            Command::Move(bubble) => self.set_scene(|scene| scene.bubble = bubble),
            Command::Draw(on) => {
                self.draw(on.unwrap_or(self.view.drawing.is_none() && !self.draws));
            }
            Command::Clear => {
                let settle = self.pace.settle;
                self.with_take(|take| take.clear(settle));
            }
            // One thrown away has no say any more.
            Command::Fault(number, fault) if number == self.number => self.fault(fault),
            Command::Fault(..) => {}
        }
    }

    fn draw(&mut self, on: bool) {
        let Some(pen) = self.opened.as_ref().and_then(|opened| opened.pen) else { return };
        if on && matches!(self.view.phase, Phase::Paused { .. }) {
            self.event(Event::Resume);
            if pen == Pen::Paper && self.view.phase == Phase::Recording {
                // The recorder's window would be in the picture.
                self.draws = true;
                return;
            }
        }
        self.draws = false;
        let on = on && self.view.phase == Phase::Recording;
        if on == self.view.drawing.is_some() {
            return;
        }
        self.view.drawing = on.then(|| match pen {
            Pen::Glass => Drawing::Glass,
            Pen::Paper => Drawing::Paper(self.behind().map(Arc::new)),
        });
        self.desk.show(&self.view);
    }

    /// What's recorded now.
    fn behind(&self) -> Option<Behind> {
        let (width, height) = self.view.size;
        let nv12 = self.opened.as_ref()?.source.slot().copy(LATEST)?;
        Some(Behind { width, height, nv12 })
    }

    fn set_scene(&self, change: impl FnOnce(&mut Scene)) {
        if let Some(camera) = self.opened.as_ref().and_then(|opened| opened.camera.as_ref()) {
            change(&mut lock(&camera.scene));
        }
    }

    fn fault(&mut self, fault: Fault) {
        let (why, event) = match fault {
            Fault::Full => (Why::NoRoom, Event::NoRoom),
            Fault::ScreenGone => (Why::ScreenGone, Event::ScreenGone),
            Fault::Failed(error) => (Why::Failed(error), Event::Broken),
        };
        // The first reason counts: what comes after follows from it.
        if self.why == Why::Asked && self.view.phase != Phase::Idle {
            self.why = why;
        }
        self.event(event);
    }

    /// Looks at what can end or pause a recording from outside, once a second.
    fn look(&mut self) {
        if matches!(self.view.phase, Phase::Idle | Phase::Saving) {
            return;
        }
        if self.view.phase != (Phase::Paused { locked: true }) && self.desk.locked() {
            self.event(Event::Locked);
        }
        if self.opened.as_ref().is_some_and(|opened| !opened.source.allowed()) {
            return self.fault(Fault::ScreenGone);
        }
        let Some(take) = &self.take else { return };
        let recorded = take.recorded().as_secs();
        self.view.recorded_secs = recorded;
        if let Some(opened) = &self.opened {
            self.view.slowed = opened.source.slot().fps().filter(|fps| *fps < opened.recipe.shape.fps);
            self.view.unheard = opened.ears.as_ref().is_some_and(Ears::hears_nothing);
            self.view.unseen = opened.camera.as_ref().is_some_and(|c| c.on.eye().trouble().is_some());
        }
        let planned = self.opened.as_ref().map_or(1, |opened| u64::from(opened.bitrate / 8)).max(1);
        // What it really takes is known after a while, and is often far less.
        let a_second = if recorded < 20 { planned } else { (take.bytes() / recorded).max(1) };
        if let Some(free) = self.desk.free() {
            let least = LEAST_FREE.max(a_second.saturating_mul(LEAST_SECS));
            if free <= least {
                return self.fault(Fault::Full);
            }
            let room = (free - least) / a_second;
            self.view.room_secs = (room < LOW_SECS).then_some(room);
        }
        self.desk.show(&self.view);
    }

    fn event(&mut self, event: Event) {
        let (phase, acts) = step(self.view.phase, event, self.pace.countdown);
        if phase == self.view.phase && acts.is_empty() {
            return;
        }
        // The recording stands still before anything about it is shown, or
        // that would be in the picture.
        match acts.first() {
            Some(Act::Pause) => self.with_take(Take::pause),
            Some(Act::Save | Act::Discard) => self.with_take(Take::stop),
            _ => {}
        }
        self.view.phase = phase;
        if phase != Phase::Recording {
            (self.view.drawing, self.draws) = (None, false);
        }
        self.desk.show(&self.view);
        for act in acts {
            match act {
                Act::Prepare => {
                    if let Err(fault) = self.prepare() {
                        return self.give_up(fault);
                    }
                }
                Act::Begin => self.with_take(|take| take.begin(self.pace.longest)),
                Act::Resume => self.with_take(|take| take.resume(self.pace.longest)),
                Act::Pause => {}
                Act::Save => self.save(),
                Act::Discard => self.discard(),
                Act::Release => self.opened = None,
            }
        }
        if phase == Phase::Saving {
            self.event(Event::Saved);
        }
    }

    fn with_take(&self, act: impl FnOnce(&Take)) {
        if let Some(take) = &self.take {
            act(take);
        }
    }

    fn prepare(&mut self) -> Result<(), Fault> {
        let opened = self.opened.as_ref().ok_or(Fault::ScreenGone)?;
        self.view.recorded_secs = 0;
        self.why = Why::Asked;
        let failed = |error: io::Error| Fault::Failed(error.to_string());
        let path = self.desk.new_file().map_err(failed)?;
        self.path = Some(path.clone());
        self.number += 1;
        let (number, commands) = (self.number, self.commands.clone());
        let on_fault: OnFault = Arc::new(move |fault| {
            let _ = commands.send(Command::Fault(number, fault));
        });
        let parts = Parts {
            path,
            recipe: opened.recipe,
            encoder: (opened.encoder)(),
            slot: opened.source.slot(),
            latest: self.latest.take(),
            stage: opened.camera.as_ref().map(|camera| {
                let stage =
                    Stage::new(Arc::clone(camera.on.eye()), Arc::clone(&camera.scene), self.view.size);
                stage.eye().tell(&opened.source.slot());
                stage
            }),
            voices: opened.ears.as_ref().map(Ears::voices).unwrap_or_default(),
            on_fault,
        };
        self.take = Some(Take::start(parts)?);
        Ok(())
    }

    /// Nothing could be prepared: there's no recording.
    fn give_up(&mut self, fault: Fault) {
        self.struck();
        self.opened = None;
        self.outcome = match fault {
            Fault::Full => Outcome::NoRoom,
            Fault::ScreenGone => failed("the screen went away"),
            Fault::Failed(error) => failed(error),
        };
        self.view.phase = Phase::Idle;
        self.desk.show(&self.view);
    }

    fn struck(&mut self) {
        if let Some(path) = self.path.take() {
            self.desk.finished(&path);
        }
    }

    /// Why there's nothing to keep.
    fn nothing(&self) -> Outcome {
        match &self.why {
            Why::Asked => Outcome::Nothing,
            Why::NoRoom => Outcome::NoRoom,
            Why::ScreenGone => failed("the screen went away"),
            Why::Failed(error) => failed(error.as_str()),
        }
    }

    fn save(&mut self) {
        let Some(mut take) = self.take.take() else { return };
        self.outcome = match take.end(true).file {
            Ok(Some(file)) => {
                // Stopped before the fault it met was heard.
                if let (Why::Asked, Some(lost)) = (&self.why, file.lost) {
                    self.why = why_lost(lost);
                }
                Outcome::Saved { file, why: self.why.clone() }
            }
            Ok(None) => self.nothing(),
            // Without a single picture there is no file any more.
            Err(error) if self.path.as_ref().is_none_or(|path| !path.exists()) => {
                if self.why == Why::Asked && error.kind() != io::ErrorKind::UnexpectedEof {
                    self.why = why_lost(error.kind());
                }
                self.nothing()
            }
            Err(error) => {
                tracing::warn!(%error, "can't finish the recording");
                self.outcome = Outcome::Broken;
                return;
            }
        };
        self.struck();
    }

    fn discard(&mut self) {
        let Some(mut take) = self.take.take() else { return };
        let ended = take.end(false);
        self.latest = ended.latest;
        if let Err(error) = ended.file {
            tracing::warn!(%error, "can't delete the recording");
        }
        // Also when it's still there: it mustn't come back as a recovered one.
        self.struck();
        self.outcome = self.nothing();
    }
}

fn why_lost(kind: io::ErrorKind) -> Why {
    match kind {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Why::NoRoom,
        kind => Why::Failed(kind.to_string()),
    }
}

#[cfg(test)]
mod tests;
