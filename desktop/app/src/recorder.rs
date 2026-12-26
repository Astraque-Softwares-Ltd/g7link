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

mod control;
mod desk;
mod facts;
#[cfg(test)]
mod fakes;
mod locked;
mod mix;
mod notify;
mod options;
mod quality;
mod session;
mod sound;
mod source;
mod take;
mod timeline;

use control::{Command, Outcome, Pace, View};
pub(crate) use facts::{Facts, look_at};
pub use notify::{TOAST_GROUP, on_toast};
pub(crate) use options::{COUNTDOWNS, Options};
pub(crate) use quality::Level;
pub(crate) use session::Phase;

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
    pub(crate) ended: Ended,
    /// Counts the times the recorder's window was asked for.
    pub(crate) asked: i32,
    pub(crate) facts: Facts,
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

/// The next recording asks which screen.
pub(crate) fn forget_screen() {
    desk::forget_screen(data_dir());
    facts::look();
}

/// Shows what the recording does now.
fn publish(view: View) {
    let before = state();
    let said = |phase, room: Option<u64>| (std::mem::discriminant(&phase), phase, room.is_some());
    let View { phase, recorded_secs, muted, room_secs } = view;
    change_state(|state| {
        *state = State { phase, recorded_secs, muted, room_secs, ended: Ended::Nothing, ..state.clone() };
    });
    // The notification changes with what it says, not with every second.
    let quiet = |phase| if let Phase::Countdown(_) = phase { Phase::Recording } else { phase };
    if said(quiet(before.phase), before.room_secs) != said(quiet(phase), room_secs) {
        notify::recording(phase, room_secs);
    }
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
    let (commands, received) = channel();
    let sender = commands.clone();
    let record = move || {
        let files = lock(&FILES);
        let options = options();
        let pace = Pace::with(options.countdown);
        let mut here = desk::Here::new(options, data_dir().to_path_buf(), desk::videos());
        let outcome = control::run(&mut here, pace, sender, &received);
        drop(files);
        finish(outcome, here.silent);
    };
    match std::thread::Builder::new().name("recorder".into()).spawn(record) {
        Ok(thread) => *running = Some(Running { commands, thread: Some(thread) }),
        Err(error) => tracing::error!(%error, "can't start the recorder"),
    }
}

/// `silent` when sound was wanted and couldn't be had.
fn finish(outcome: Outcome, silent: bool) {
    let ended = match outcome {
        Outcome::Saved { file, why } => {
            tracing::info!(
                secs = file.duration.as_secs(),
                bytes = file.bytes,
                ?why,
                "saved a screen recording"
            );
            let why = notify::why_text(&why).or_else(|| silent.then(notify::silent_text));
            notify::saved(&file, why.clone());
            Ended::Saved { path: file.path, duration: file.duration, bytes: file.bytes, why }
        }
        Outcome::Nothing => Ended::Nothing,
        Outcome::Refused(error) => {
            tracing::info!(?error, "no screen recording");
            notify::refusal_text(&error).map_or(Ended::Nothing, Ended::Failed)
        }
        Outcome::NoRoom => Ended::Failed(notify::no_room_text()),
        Outcome::Broken(_) => {
            // Nothing of ours need be on the screen by now.
            notify::unfinished();
            Ended::Failed(notify::unfinished_text())
        }
    };
    notify::recording(Phase::Idle, None);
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
    send(Command::Cancel);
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
            include_str!("recorder/control.rs"),
            include_str!("recorder/desk.rs"),
            include_str!("recorder/facts.rs"),
            include_str!("recorder/mix.rs"),
            include_str!("recorder/notify.rs"),
            include_str!("recorder/options.rs"),
            include_str!("recorder/quality.rs"),
            include_str!("recorder/session.rs"),
            include_str!("recorder/sound.rs"),
            include_str!("recorder/source.rs"),
            include_str!("recorder/take.rs"),
            include_str!("recorder/timeline.rs"),
            include_str!("linux/fmp4.rs"),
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
