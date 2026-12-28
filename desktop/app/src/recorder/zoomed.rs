// SPDX-License-Identifier: GPL-3.0-or-later
//! Zooms a recording that was just made in where it was clicked, so that what's
//! in the Videos folder is zoomed in without anything to do. When G7 Link quits
//! before that's done the recording stays as it is, and the next start goes on.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use crate::atomic_file;

use super::{Ended, STATE, State, changed, data_dir, editor, lock, notify, options, source::What};

/// Those the next start goes on with.
const LATER: &str = "recorder-zoom.json";
/// How long quitting waits for one to stop.
const STOP_WAIT: Duration = Duration::from_secs(2);

static LEAVING: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicUsize = AtomicUsize::new(0);
static FILE: Mutex<()> = Mutex::new(());

/// A recording that's there.
pub(super) struct Made {
    pub(super) path: PathBuf,
    pub(super) what: What,
    /// What the user should know about it.
    pub(super) why: Option<String>,
}

pub(super) fn is_leaving() -> bool {
    LEAVING.load(Ordering::Relaxed)
}

/// Zooms it in if that's wanted, and tells the user it's there.
pub(super) fn start(made: Made) {
    spawn(made, true);
}

/// Goes on with those that weren't done when G7 Link quit.
pub(super) fn resume() {
    let paths = {
        let _file = lock(&FILE);
        let path = data_dir().join(LATER);
        let paths: Vec<PathBuf> = if path.exists() { atomic_file::read_json(&path) } else { Vec::new() };
        // Before it's tried: one that can't be zoomed is tried only once more.
        let _ = std::fs::remove_file(path);
        paths
    };
    for path in paths {
        spawn(Made { path, what: What::Screen, why: None }, false);
    }
}

/// Stops them, when G7 Link quits.
pub(super) fn leave() {
    LEAVING.store(true, Ordering::Relaxed);
    editor::stop_making();
}

/// Waits until they stopped.
pub(super) fn wait() {
    let began = Instant::now();
    while RUNNING.load(Ordering::Acquire) > 0 && began.elapsed() < STOP_WAIT {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One that's `new` is told of, whether it's zoomed in or not.
fn spawn(made: Made, new: bool) {
    RUNNING.fetch_add(1, Ordering::AcqRel);
    let run = move || {
        run(made, new);
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    };
    if let Err(error) = std::thread::Builder::new().name("recorder-zoom".into()).spawn(run) {
        RUNNING.fetch_sub(1, Ordering::AcqRel);
        tracing::warn!(%error, "can't zoom a recording in");
    }
}

fn run(made: Made, new: bool) {
    let Made { mut path, what, why } = made;
    let first = path.clone();
    let told = Cell::new(false);
    let tell = |path: &Path, done: f32| {
        if !told.replace(true) {
            notify::zooming(path);
        }
        change_ended(path, |zooming, _| *zooming = Some((done * 100.0) as u8));
    };
    let wanted = what != What::Camera && options().auto_zoom;
    let zoomed = wanted.then(|| editor::zoom_in(&path, &tell)).flatten();
    let is_zoomed = matches!(zoomed, Some((_, Ok(()))));
    let mut trouble = None;
    if let Some((now, result)) = zoomed {
        path = now;
        if let Err(failed) = &result {
            trouble = notify::unzoomed_text(failed);
            if is_leaving() {
                later(&path);
            }
        }
    }
    let bytes = std::fs::metadata(&path).map(|meta| meta.len()).ok();
    change_ended(&path, |zooming, size| (*zooming, *size) = (None, bytes.unwrap_or(*size)));
    if told.get() && (path != first || bytes.is_none()) {
        notify::gone(&first);
    }
    // Unless it's in the trash by now.
    if bytes.is_some() && (new || told.get()) {
        notify::saved(&path, what, is_zoomed, why.or(trouble));
    }
}

fn later(recording: &Path) {
    let _file = lock(&FILE);
    let path = data_dir().join(LATER);
    let mut all: Vec<PathBuf> = if path.exists() { atomic_file::read_json(&path) } else { Vec::new() };
    all.push(recording.to_path_buf());
    if let Err(error) = atomic_file::write_json(&path, &all) {
        tracing::warn!(%error, "can't note a recording to zoom in later");
    }
}

/// Changes what's shown of the last recording, if it's still this one.
fn change_ended(path: &Path, change: impl FnOnce(&mut Option<u8>, &mut u64)) {
    let mut state = lock(&STATE);
    let Some(State { ended: Ended::Saved { path: last, bytes, zooming, .. }, .. }) = &mut *state else {
        return;
    };
    if last != path {
        return;
    }
    let before = *zooming;
    change(zooming, bytes);
    let news = before != *zooming;
    drop(state);
    if news {
        changed();
    }
}
