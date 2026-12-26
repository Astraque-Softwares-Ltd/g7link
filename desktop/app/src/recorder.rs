// SPDX-License-Identifier: GPL-3.0-or-later
//! Records this PC's screen, with its sound and a microphone, to a video in
//! the user's Videos folder. Nothing leaves the PC: no part of this talks to
//! a network.
//!
//! One recording at a time, on a thread of its own (`control`). What it does
//! is kept here for the window, the notification and the tray to show.

use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard,
        mpsc::{Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::{core_host, state::Changes};

mod canvas;
mod choose;
mod control;
mod desk;
mod devices;
mod facts;
#[cfg(test)]
mod fakes;
mod listen;
mod locked;
mod mix;
mod notify;
mod options;
mod pace;
mod quality;
mod session;
mod sound;
mod source;
mod take;
mod timeline;

pub(crate) use choose::{Answer, LEAST, Offer, Question, Spot};
use control::{Command, Outcome, Pace, View};
pub(crate) use facts::{Facts, look_at};
pub use notify::{TOAST_GROUP, on_toast};
pub(crate) use options::{COUNTDOWNS, Options};
pub(crate) use quality::{Format, Level};
pub(crate) use session::Phase;
pub(crate) use source::What;

/// How long quitting waits for a recording to be saved.
const QUIT_SAVE_WAIT: Duration = Duration::from_secs(10);

/// How the last recording ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Ended {
    #[default]
    Nothing,
    Saved {
        path: PathBuf,
        duration: Duration,
        bytes: u64,
        /// Why it ended, when the user didn't end it.
        why: Option<String>,
    },
    /// There's no recording, and this is why.
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    pub(crate) phase: Phase,
    pub(crate) recorded_secs: u64,
    pub(crate) muted: bool,
    pub(crate) room_secs: Option<u64>,
    pub(crate) slowed: Option<u32>,
    pub(crate) unheard: bool,
    pub(crate) ended: Ended,
    /// Counts the times the recorder's window was asked for.
    pub(crate) asked: i32,
    pub(crate) facts: Facts,
    /// What the user is asked, on a picture of the screen.
    pub(crate) question: Question,
}

struct Running {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
static OPTIONS: Mutex<Option<Options>> = Mutex::new(None);
/// Held while files a crash left behind are finished, and while one is made.
static FILES: Mutex<()> = Mutex::new(());

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn data_dir() -> &'static Path {
    &core_host::host().data_dir
}

fn changed() {
    core_host::host().hub.changed(Changes::RECORDER);
}

pub(crate) fn state() -> State {
    lock(&STATE).clone().unwrap_or_default()
}

fn change_state(change: impl FnOnce(&mut State)) {
    change(lock(&STATE).get_or_insert_default());
    changed();
}

pub(crate) fn options() -> Options {
    lock(&OPTIONS).get_or_insert_with(|| Options::load(data_dir())).clone()
}

/// Changes the choices for the next recording. They're kept in a moment.
pub(crate) fn change_options(change: impl FnOnce(&mut Options)) {
    let differs = {
        let mut options = lock(&OPTIONS);
        let options = options.get_or_insert_with(|| Options::load(data_dir()));
        let before = options.clone();
        change(options);
        *options != before
    };
    if differs {
        changed();
        facts::look();
    }
}

fn save_options() {
    static KEPT: Mutex<Option<Options>> = Mutex::new(None);
    let mut kept = lock(&KEPT);
    let options = options();
    if kept.as_ref() != Some(&options) {
        match options.save(data_dir()) {
            Ok(()) => *kept = Some(options),
            Err(error) => tracing::warn!(%error, "can't keep the recorder's choices"),
        }
    }
}

/// The microphone to record; `None` is the desktop's default one.
pub(crate) fn choose_microphone(device: Option<String>) {
    change_options(|options| {
        options.microphone = true;
        options.microphone_device.clone_from(&device);
    });
    listen::change(device);
}

/// Listens to the microphone while the window shows how loud it is.
pub(crate) fn show_level(on: bool) {
    if on && lock(&RUNNING).is_none() { listen::start(options().microphone_device) } else { listen::stop() }
}

/// How loud the microphone is now, from 0 to 1.
pub(crate) fn level() -> f32 {
    listen::level()
}

/// The next recording asks which screen.
pub(crate) fn forget_screen() {
    desk::forget_screen(data_dir());
    facts::look();
}

/// Shows what the recording does now.
fn publish(view: View) {
    let mut said = {
        let View { phase, room_secs, slowed, unheard, .. } = view;
        let before = state();
        let before = (before.phase, before.room_secs, before.slowed, before.unheard);
        [before, (phase, room_secs, slowed, unheard)]
    };
    let View { phase, recorded_secs, muted, room_secs, slowed, unheard } = view.clone();
    change_state(|state| {
        let ended = Ended::Nothing;
        let before = std::mem::take(state);
        let question = if phase == Phase::Arming { before.question } else { Question::None };
        *state = State { phase, recorded_secs, muted, room_secs, slowed, unheard, ended, question, ..before };
    });
    // The notification changes with what it says, not with every second.
    for (phase, room, ..) in &mut said {
        if let Phase::Countdown(_) = phase {
            *phase = Phase::Recording;
        }
        *room = room.map(|_| 0);
    }
    if said[0] != said[1] {
        notify::recording(&view);
    }
}

/// What the user should know about the recording that runs now.
pub(crate) fn trouble() -> Option<String> {
    let State { room_secs, slowed, unheard, .. } = state();
    notify::trouble_text(room_secs, slowed, unheard)
}

/// Finishes what a crash left behind. Once, when the app starts.
pub fn init() {
    let recover = || {
        let _files = lock(&FILES);
        for file in options::recover(data_dir()) {
            tracing::info!(secs = file.duration.as_secs(), "recovered an interrupted screen recording");
            notify::recovered(&file);
        }
    };
    if let Err(error) = std::thread::Builder::new().name("recorder-recover".into()).spawn(recover) {
        tracing::warn!(%error, "can't look for interrupted recordings");
    }
}

/// Starts a recording with the choices as they are, unless one is running.
pub(crate) fn start() {
    let mut running = lock(&RUNNING);
    if running.is_some() {
        return;
    }
    listen::stop();
    choose::begin();
    let (commands, received) = channel();
    let sender = commands.clone();
    let record = move || {
        let files = lock(&FILES);
        let options = options();
        let pace = Pace::with(options.countdown);
        let mut here = desk::Here::new(options, data_dir().to_path_buf(), desk::videos());
        let outcome = control::run(&mut here, pace, sender, &received);
        drop(files);
        here.learn(&outcome);
        finish(outcome, here.notes);
    };
    match std::thread::Builder::new().name("recorder".into()).spawn(record) {
        Ok(thread) => *running = Some(Running { commands, thread: Some(thread) }),
        Err(error) => tracing::error!(%error, "can't start the recorder"),
    }
}

fn finish(outcome: Outcome, notes: desk::Notes) {
    let ended = match outcome {
        Outcome::Saved { file, why } => {
            tracing::info!(
                secs = file.duration.as_secs(),
                bytes = file.bytes,
                ?why,
                "saved a screen recording"
            );
            let why = notify::why_text(&why).or_else(|| notify::notes_text(notes));
            notify::saved(&file, why.clone());
            Ended::Saved { path: file.path, duration: file.duration, bytes: file.bytes, why }
        }
        Outcome::Nothing => Ended::Nothing,
        Outcome::Refused(error) => {
            tracing::info!(?error, "no screen recording");
            notify::refusal_text(&error).map_or(Ended::Nothing, Ended::Failed)
        }
        Outcome::NoRoom => Ended::Failed(notify::no_room_text()),
        Outcome::Broken => {
            // Nothing of ours need be on the screen by now.
            notify::unfinished();
            Ended::Failed(notify::unfinished_text())
        }
    };
    notify::recording(&View::default());
    lock(&RUNNING).take();
    change_state(|state| {
        *state =
            State { ended, asked: state.asked, facts: std::mem::take(&mut state.facts), ..State::default() };
    });
    facts::look();
}

fn send(command: Command) {
    if let Some(running) = &*lock(&RUNNING) {
        let _ = running.commands.send(command);
    }
}

pub(crate) fn pause() {
    send(Command::Pause);
}

pub(crate) fn resume() {
    send(Command::Resume);
}

pub(crate) fn stop() {
    send(Command::Stop);
}

pub(crate) fn cancel() {
    choose::answer(None);
    send(Command::Cancel);
}

/// What the user chose on the picture.
pub(crate) fn choose(answer: Answer) {
    choose::answer(Some(answer));
}

/// The next recording of an area asks which, beginning with the last one.
pub(crate) fn forget_part() {
    change_options(|options| {
        if let Some(part) = &mut options.part {
            part.again = true;
        }
    });
}

pub(crate) fn restart() {
    send(Command::Restart);
}

pub(crate) fn mute(muted: bool) {
    send(Command::Mute(muted));
}

/// Brings the recorder's window up. While recording it pauses first, so that
/// the window is never in the video.
pub(crate) fn open() {
    pause();
    change_state(|state| state.asked = state.asked.wrapping_add(1));
}

/// The shortcut: stops a recording, or else brings the window up.
pub(crate) fn toggle() {
    match state().phase {
        Phase::Idle | Phase::Arming | Phase::Saving => open(),
        Phase::Countdown(_) | Phase::Recording | Phase::Paused { .. } => stop(),
    }
}

/// The other shortcut: pauses, or goes on.
pub(crate) fn toggle_pause() {
    if matches!(state().phase, Phase::Paused { .. }) { resume() } else { pause() }
}

/// The window was closed: how the last recording ended has been seen.
pub(crate) fn seen() {
    if state().ended != Ended::Nothing {
        change_state(|state| state.ended = Ended::Nothing);
    }
}

/// Saves a recording that's running, when the app quits.
pub fn shutdown() {
    let thread = {
        let mut running = lock(&RUNNING);
        let Some(running) = running.as_mut() else { return };
        let _ = running.commands.send(Command::Stop);
        // Nothing is recorded yet, and the desktop's dialog may stay open.
        if state().phase == Phase::Arming {
            return;
        }
        running.thread.take()
    };
    let Some(thread) = thread else { return };
    let began = Instant::now();
    while !thread.is_finished() && began.elapsed() < QUIT_SAVE_WAIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    if thread.is_finished() {
        let _ = thread.join();
    } else {
        tracing::warn!("a screen recording is still being saved; the next start finishes it");
    }
}

#[cfg(test)]
mod tests {
    /// What a recording shows is nobody else's business.
    #[test]
    fn nothing_here_talks_to_a_network() {
        let sources = [
            include_str!("recorder.rs"),
            include_str!("recorder/canvas.rs"),
            include_str!("recorder/choose.rs"),
            include_str!("recorder/control.rs"),
            include_str!("recorder/desk.rs"),
            include_str!("recorder/devices.rs"),
            include_str!("recorder/facts.rs"),
            include_str!("recorder/listen.rs"),
            include_str!("recorder/mix.rs"),
            include_str!("recorder/notify.rs"),
            include_str!("recorder/options.rs"),
            include_str!("recorder/pace.rs"),
            include_str!("recorder/quality.rs"),
            include_str!("recorder/session.rs"),
            include_str!("recorder/sound.rs"),
            include_str!("recorder/source.rs"),
            include_str!("recorder/source/live.rs"),
            include_str!("recorder/source/piped.rs"),
            include_str!("recorder/source/x11.rs"),
            include_str!("recorder/take.rs"),
            include_str!("recorder/timeline.rs"),
            include_str!("linux/fmp4.rs"),
            include_str!("linux/picture.rs"),
            include_str!("linux/pipewire.rs"),
            include_str!("linux/pipewire/api.rs"),
            include_str!("linux/pipewire/pod.rs"),
            include_str!("linux/x11_screen.rs"),
            include_str!("linux/x11_screen/api.rs"),
        ];
        for source in sources {
            let code = source.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
            for word in ["TcpStream", "UdpSocket", "http", "core_host::node", "iroh", "reqwest", "spawn_link"]
            {
                assert!(!code.contains(word), "{word}");
            }
        }
    }
}
