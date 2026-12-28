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

mod camera;
mod canvas;
mod choose;
mod control;
pub(crate) mod denoise;
mod desk;
mod devices;
mod edit;
pub(crate) mod editor;
mod facts;
#[cfg(test)]
mod fakes;
pub(crate) mod floating;
mod hand;
pub(crate) mod library;
mod listen;
mod locked;
mod mix;
pub(crate) mod notes;
mod notify;
mod options;
mod original;
mod pace;
mod pen;
mod playback;
mod preview;
mod quality;
mod session;
mod small;
mod sound;
mod source;
mod stage;
mod take;
mod timeline;
mod veil;
pub(crate) mod zoom;
mod zoomed;

pub(crate) use choose::{Answer, LEAST, Offer, Question, Spot};
pub(crate) use control::View;
use control::{Command, Outcome, Pace};
pub(crate) use facts::{Facts, look_at};
pub use notify::{TOAST_GROUP, on_toast};
pub(crate) use options::{COUNTDOWNS, Options};
pub(crate) use pen::{COLORS, Drawing, Ground};
use preview::Show;
pub(crate) use quality::{Format, Level};
pub(crate) use session::Phase;
pub(crate) use source::What;
pub(crate) use stage::{Bubble, Form, Shown, Size};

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
        /// It's being zoomed in where it was clicked, and this far, in
        /// hundredths.
        zooming: Option<u8>,
    },
    /// There's no recording, and this is why.
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// What the recording does now.
    pub(crate) view: View,
    pub(crate) ended: Ended,
    /// Counts the times the recorder's window was asked for.
    pub(crate) asked: i32,
    /// Counts the times its shortcut was pressed with nothing to stop.
    pub(crate) called: i32,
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
    if let Some(host) = core_host::try_host() {
        host.hub.changed(Changes::RECORDER);
    }
}

/// A camera went away, or came back.
fn camera_changed() {
    changed();
    if core_host::try_host().is_some() {
        facts::look();
    }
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
        preview::update(&self::options());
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

/// The camera to record; `None` is the first there is.
pub(crate) fn choose_camera(device: Option<String>) {
    change_options(|options| {
        options.camera = true;
        options.camera_device = device;
    });
}

/// Shows the camera in the window, if it's to be recorded.
pub(crate) fn show_preview(show: Option<Show>) {
    preview::set(show, &options());
}

/// Changes how the bubble looks, or where it is, also in a recording that
/// runs.
pub(crate) fn change_bubble(change: impl FnOnce(Bubble) -> Bubble) {
    change_options(|options| options.bubble = change(options.bubble));
    send(Command::Move(options().bubble));
}

/// What of the camera is in the video from now on.
pub(crate) fn show_camera(shown: Shown) {
    send(Command::Show(shown));
}

/// The next of the ways to show it.
pub(crate) fn next_camera() {
    if let Some(shown) = state().view.camera {
        show_camera(shown.next());
    }
}

/// The way at this place in the menu.
pub(crate) fn show_camera_as(way: usize) {
    if let Some(shown) = Shown::ALL.get(way) {
        show_camera(*shown);
    }
}

/// Why the camera shows nothing, in words.
pub(crate) fn camera_trouble() -> Option<String> {
    camera::trouble().map(|trouble| notify::camera_text(&trouble))
}

/// The next recording asks which screen.
pub(crate) fn forget_screen() {
    desk::forget_screen(data_dir());
    facts::look();
}

/// Shows what the recording does now.
fn publish(view: View) {
    // The notification changes with what it says, not with every second.
    let said = |view: &View| View {
        phase: if let Phase::Countdown(_) = view.phase { Phase::Recording } else { view.phase },
        room_secs: view.room_secs.map(|_| 0),
        slowed: view.slowed,
        unheard: view.unheard,
        unseen: view.unseen,
        ..View::default()
    };
    let differs = said(&view) != said(&state().view);
    change_state(|state| {
        state.ended = Ended::Nothing;
        if view.phase != Phase::Arming {
            state.question = Question::None;
        }
        state.view = view.clone();
    });
    if differs {
        notify::recording(&view);
    }
    notify::menu(&view);
}

/// What the user should know about the recording that runs now.
pub(crate) fn trouble() -> Option<String> {
    notify::trouble_text(&state().view)
}

/// Finishes what a crash left behind. Once, when the app starts.
pub fn init() {
    let recover = || {
        crate::sys::quiet::put_back(data_dir());
        let _files = lock(&FILES);
        for file in options::recover(data_dir()) {
            tracing::info!(secs = file.duration.as_secs(), "recovered an interrupted screen recording");
            notify::recovered(&file);
        }
        zoomed::resume();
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
    // The window lets go of it now.
    let (options, camera) = {
        let options = options();
        let camera = options.wish().map(|wish| camera::look(&wish, options.mirrored));
        (options, camera)
    };
    let (commands, received) = channel();
    let sender = commands.clone();
    let record = move || {
        let files = lock(&FILES);
        let pace = Pace::with(options.countdown);
        let mut here = desk::Here::new(options, data_dir().to_path_buf(), desk::videos(), camera);
        let outcome = control::run(&mut here, pace, sender, &received);
        drop(files);
        here.learn(&outcome);
        finish(outcome, here.what(), here.notes);
    };
    match std::thread::Builder::new().name("recorder".into()).spawn(record) {
        Ok(thread) => *running = Some(Running { commands, thread: Some(thread) }),
        Err(error) => tracing::error!(%error, "can't start the recorder"),
    }
}

fn finish(outcome: Outcome, what: What, notes: desk::Notes) {
    let mut saved = None;
    let ended = match outcome {
        Outcome::Saved { file, why } => {
            tracing::info!(
                secs = file.duration.as_secs(),
                bytes = file.bytes,
                ?why,
                "saved a screen recording"
            );
            let why = notify::why_text(&why, what).or_else(|| notify::notes_text(notes));
            let ended = Ended::Saved {
                path: file.path.clone(),
                duration: file.duration,
                bytes: file.bytes,
                why: why.clone(),
                zooming: None,
            };
            saved = Some((file.path, why));
            ended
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
    notify::menu(&View::default());
    lock(&RUNNING).take();
    change_state(|state| {
        let facts = std::mem::take(&mut state.facts);
        *state = State { ended, asked: state.asked, called: state.called, facts, ..State::default() };
    });
    facts::look();
    if let Some((path, why)) = saved {
        zoomed::start(zoomed::Made { path, what, why });
    }
}

/// The last recording has another name now.
fn renamed(from: &Path, to: &Path) {
    if let Some(State { ended: Ended::Saved { path, .. }, .. }) = &mut *lock(&STATE)
        && path == from
    {
        *path = to.to_path_buf();
    }
    changed();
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

/// Draws on the screen, or no longer. A paused recording goes on first.
pub(crate) fn draw(on: bool) {
    send(Command::Draw(Some(on)));
}

pub(crate) fn toggle_drawing() {
    send(Command::Draw(None));
}

/// The recorder's own windows are closed, now that it records.
pub fn clear() {
    send(Command::Clear);
}

pub(crate) fn toggle_mute() {
    mute(!state().view.muted);
}

/// Whether there's a recording, or one is about to begin.
pub(crate) fn is_running() -> bool {
    lock(&RUNNING).is_some()
}

/// What `--task` can ask of the recorder, also from a key that's bound to it
/// where the desktop has no shortcuts for apps.
const TASKS: [(&str, fn()); 8] = [
    ("record-screen", open),
    ("screen-recordings", || editor::ask(None)),
    ("record-toggle", toggle),
    ("record-pause", toggle_pause),
    ("record-stop", stop),
    ("record-mute", toggle_mute),
    ("record-camera", next_camera),
    ("record-draw", toggle_drawing),
];

pub fn is_task(action: &str) -> bool {
    TASKS.iter().any(|(task, _)| *task == action)
}

/// Does it, if it's one of them.
pub(crate) fn run_task(action: &str) -> bool {
    let task = TASKS.iter().find(|(task, _)| *task == action);
    if let Some((_, run)) = task {
        run();
    }
    task.is_some()
}

/// Brings the recorder's window up. While recording it pauses first, so that
/// the window is never in the video.
pub(crate) fn open() {
    pause();
    change_state(|state| state.asked = state.asked.wrapping_add(1));
}

/// The shortcut: stops a recording, or else brings the window up. The window in
/// front goes instead.
pub(crate) fn toggle() {
    match state().view.phase {
        Phase::Idle | Phase::Arming | Phase::Saving => {
            change_state(|state| state.called = state.called.wrapping_add(1));
        }
        Phase::Countdown(_) | Phase::Recording | Phase::Paused { .. } => stop(),
    }
}

/// The other shortcut: pauses, or goes on.
pub(crate) fn toggle_pause() {
    if matches!(state().view.phase, Phase::Paused { .. }) { resume() } else { pause() }
}

/// The window was closed: how the last recording ended has been seen.
pub(crate) fn seen() {
    if state().ended != Ended::Nothing {
        change_state(|state| state.ended = Ended::Nothing);
    }
}

/// Saves a recording that's running, when the app quits.
pub fn shutdown() {
    zoomed::leave();
    floating::close();
    save_running();
    zoomed::wait();
}

fn save_running() {
    let thread = {
        let mut running = lock(&RUNNING);
        let Some(running) = running.as_mut() else { return };
        let _ = running.commands.send(Command::Stop);
        // Nothing is recorded yet, and the desktop's dialog may stay open.
        if state().view.phase == Phase::Arming {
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
            include_str!("recorder/camera.rs"),
            include_str!("recorder/canvas.rs"),
            include_str!("recorder/choose.rs"),
            include_str!("recorder/control.rs"),
            include_str!("recorder/desk.rs"),
            include_str!("recorder/devices.rs"),
            include_str!("recorder/facts.rs"),
            include_str!("recorder/floating.rs"),
            include_str!("recorder/hand.rs"),
            include_str!("recorder/listen.rs"),
            include_str!("recorder/mix.rs"),
            include_str!("recorder/notify.rs"),
            include_str!("recorder/options.rs"),
            include_str!("recorder/original.rs"),
            include_str!("recorder/pace.rs"),
            include_str!("recorder/preview.rs"),
            include_str!("recorder/quality.rs"),
            include_str!("recorder/session.rs"),
            include_str!("recorder/sound.rs"),
            include_str!("recorder/source.rs"),
            include_str!("recorder/veil.rs"),
            include_str!("recorder/zoomed.rs"),
            include_str!("recorder/source/filmed.rs"),
            include_str!("recorder/source/live.rs"),
            include_str!("recorder/source/piped.rs"),
            include_str!("recorder/source/x11.rs"),
            include_str!("recorder/stage.rs"),
            include_str!("recorder/take.rs"),
            include_str!("recorder/timeline.rs"),
            include_str!("recorder/zoom.rs"),
            include_str!("recorder/zoom/plan.rs"),
            include_str!("recorder/zoom/track.rs"),
            include_str!("recorder/zoom/witness.rs"),
            include_str!("linux/camera.rs"),
            include_str!("linux/camera/kernel.rs"),
            include_str!("linux/camera/pixels.rs"),
            include_str!("linux/fmp4.rs"),
            include_str!("linux/launcher_clicks.rs"),
            include_str!("linux/picture.rs"),
            include_str!("linux/pipewire.rs"),
            include_str!("linux/pipewire/api.rs"),
            include_str!("linux/pipewire/cursor.rs"),
            include_str!("linux/pipewire/pod.rs"),
            include_str!("linux/quiet.rs"),
            include_str!("linux/x11_screen.rs"),
            include_str!("linux/x11_screen/api.rs"),
            include_str!("linux/x11_screen/buttons.rs"),
            include_str!("linux/x11_screen/panel.rs"),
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
