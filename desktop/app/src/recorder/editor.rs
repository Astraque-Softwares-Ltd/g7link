// SPDX-License-Identifier: GPL-3.0-or-later
//! The recording that's open for cutting: what plays, what's cut out and zoomed
//! in. The file itself stays as it is until it's saved. One that's zoomed in is
//! shown as it was made, with its zooms, as long as that's kept.

use std::{
    ops::{Range, RangeInclusive},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    i18n::tr,
    sys::fmp4::{VIDEO_TIMESCALE, read::Reader},
};

use super::{
    changed,
    edit::scale,
    lock,
    original::{self, Id, Note},
    playback::{Player, Show},
    small::{self, Small},
    zoom::{Aim, Spot, Track, Zoom, plan::plan, sharp_depth},
};

mod making;
mod steps;

use making::Making;
pub(crate) use making::{discarded, join, save_cut, stop_making, zoom_in};
use steps::{Edits, Left, Steps};

/// How high the pictures in the strip under the video are, and how many there
/// can be.
const STRIP_HEIGHT: u32 = 72;
const STRIP_PICTURES: RangeInclusive<f64> = 4.0..=40.0;
/// A zoom that's added isn't deeper than this at first.
const USUAL_DEPTH: f32 = 2.0;

/// Shows the strip.
pub(crate) type ShowStrip = fn(&Small);

struct Open {
    path: PathBuf,
    reader: Arc<Reader>,
    /// What was noted while it was recorded; empty for one from another program.
    track: Track,
    steps: Steps,
    /// The recording the file was made from, if it's zoomed in: that's what is
    /// read and shown.
    original: Option<Id>,
    /// What the file is like.
    saved: Edits,
    player: Player,
    /// Its strip isn't wanted any more once this is set.
    closed: Arc<AtomicBool>,
}

#[derive(Default)]
struct Editor {
    /// Counted up each time the window is asked for.
    asked: i32,
    /// The recording it was asked for with.
    wanted: Option<PathBuf>,
    left: Left,
    open: Option<Open>,
    /// It's being read.
    opening: Option<PathBuf>,
    making: Option<Making>,
    /// What went wrong, or what to know.
    said: Option<String>,
}

static EDITOR: Mutex<Editor> = Mutex::new(Editor {
    asked: 0,
    wanted: None,
    left: Left::new(),
    open: None,
    opening: None,
    making: None,
    said: None,
});

/// A zoom as the window shows it. Times are in seconds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) from: f64,
    pub(crate) to: f64,
    pub(crate) depth: f32,
    /// It goes where the pointer goes.
    pub(crate) follows: bool,
}

/// What the window shows. Times are in seconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Shown {
    pub(crate) asked: i32,
    pub(crate) wanted: Option<PathBuf>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) opening: bool,
    pub(crate) size: (u32, u32),
    pub(crate) length: f64,
    pub(crate) kept: f64,
    pub(crate) gone: Vec<Range<f64>>,
    pub(crate) zooms: Vec<Block>,
    /// Zooms come by themselves.
    pub(crate) auto: bool,
    /// It's known where the pointer was.
    pub(crate) pointer: bool,
    /// There's something to save.
    pub(crate) changed: bool,
    pub(crate) sound: bool,
    pub(crate) playing: bool,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
    /// How much of the new video is made, from 0 to 1.
    pub(crate) making: Option<f32>,
    pub(crate) said: Option<String>,
}

fn secs(ticks: u64) -> f64 {
    ticks as f64 / f64::from(VIDEO_TIMESCALE)
}

fn ticks(secs: f64) -> u64 {
    // A float that isn't a time becomes 0, or the end.
    (secs.max(0.0) * f64::from(VIDEO_TIMESCALE)) as u64
}

pub(crate) fn shown() -> Shown {
    let editor = lock(&EDITOR);
    let mut shown = Shown {
        asked: editor.asked,
        wanted: editor.wanted.clone(),
        opening: editor.opening.is_some(),
        making: editor.making.as_ref().map(Making::done),
        said: editor.said.clone(),
        ..Shown::default()
    };
    if let Some(open) = &editor.open {
        let (track, now) = (open.reader.pictures.track, &open.steps.now);
        let cuts = &now.cuts;
        shown.path = Some(open.path.clone());
        shown.size = (track.width, track.height);
        shown.length = secs(open.reader.pictures.samples.end());
        shown.kept = secs(cuts.kept_length());
        shown.gone = cuts.gone().iter().map(|gone| secs(gone.start)..secs(gone.end)).collect();
        let block = |zoom: &Zoom| Block {
            from: secs(zoom.when.start),
            to: secs(zoom.when.end),
            depth: zoom.depth,
            follows: zoom.aim == Aim::Pointer,
        };
        shown.zooms = now.zooms.all().iter().map(block).collect();
        shown.auto = now.auto;
        shown.pointer = !open.track.is_empty();
        shown.changed = !now.is_like(&open.saved);
        shown.sound = open.reader.sound.is_some();
        shown.playing = open.player.is_playing();
        shown.can_undo = open.steps.can_undo();
        shown.can_redo = open.steps.can_redo();
    }
    shown
}

/// Where it plays now, in seconds.
pub(crate) fn at() -> f64 {
    lock(&EDITOR).open.as_ref().map_or(0.0, |open| secs(open.player.at()))
}

fn say(text: Option<String>) {
    lock(&EDITOR).said = text;
    changed();
}

/// What was said last may be about a recording that's gone.
pub(crate) fn hush() {
    say(None);
}

fn thread(name: &str, run: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(run) {
        tracing::warn!(%error, "can't start a thread for the recordings");
    }
}

/// Brings the window with the recordings up, and opens this one in it.
pub(crate) fn ask(path: Option<PathBuf>) {
    let mut editor = lock(&EDITOR);
    editor.asked = editor.asked.wrapping_add(1);
    editor.wanted = path;
    drop(editor);
    changed();
}

/// Opens a recording. `show` gets its pictures, and `strip` the small ones:
/// as many as fill a place that's `wide` times as wide as it's high.
pub(crate) fn open(path: PathBuf, wide: f64, show: Show, strip: ShowStrip) {
    close();
    {
        let mut editor = lock(&EDITOR);
        editor.opening = Some(path.clone());
        editor.said = None;
    }
    changed();
    thread("recorder-open", move || {
        let opened = open_now(&path, show);
        let mut editor = lock(&EDITOR);
        // Closed in the meantime, or another one is wanted.
        if editor.opening.as_ref() != Some(&path) {
            return;
        }
        editor.opening = None;
        let (reader, closed) = match opened {
            Ok(open) => {
                let kept = (Arc::clone(&open.reader), Arc::clone(&open.closed));
                editor.open = Some(open);
                kept
            }
            Err(error) => {
                tracing::warn!(%error, "can't open a recording");
                editor.said = Some(tr!("ScreenRecordings", "This recording can't be opened."));
                drop(editor);
                changed();
                return;
            }
        };
        drop(editor);
        changed();
        let going = || !closed.load(Ordering::Relaxed);
        let track = reader.pictures.track;
        let count = wide * f64::from(track.height) / f64::from(track.width);
        let count = count.round().clamp(*STRIP_PICTURES.start(), *STRIP_PICTURES.end()) as u32;
        if let Some(small) = small::strip(&reader, count, STRIP_HEIGHT, going) {
            strip(&small);
        }
    });
}

fn open_now(path: &Path, show: Show) -> Result<Open, String> {
    let read = |path: &Path| Reader::open(path).map(Arc::new).map_err(|error| error.to_string());
    let file = read(path)?;
    let note = Note::from_bytes(&file.pictures.sights);
    let original = note.and_then(|note| {
        let kept = original::find(path.parent()?, &note.original)?;
        Some((read(&kept).ok()?, note))
    });
    let (reader, note) = original.map_or((file, None), |(reader, note)| (reader, Some(note)));
    let length = reader.pictures.samples.end();
    let track = Track::from_bytes(&reader.pictures.sights).unwrap_or_default().complete();
    let mut saved = Edits::new(length);
    if let Some(note) = &note {
        (saved.auto, saved.zooms) = (note.auto, note.zooms(length));
    }
    let left = lock(&EDITOR).left.take(path, length);
    let steps = left.unwrap_or_else(|| {
        let mut edits = saved.clone();
        if note.is_none() && super::options().auto_zoom && !track.is_empty() {
            edits.auto = true;
            edits.zooms.fill(planned(&reader, &track));
        }
        Steps::of(edits)
    });
    let original = note.map(|note| note.original);
    let (cuts, seen) = (steps.now.cuts.clone(), steps.now.path(&track));
    let player = Player::open(Arc::clone(&reader), cuts, seen, show, changed)?;
    Ok(Open {
        path: path.to_path_buf(),
        reader,
        track,
        steps,
        original,
        saved,
        player,
        closed: Arc::default(),
    })
}

/// How deep a zoom in this recording is by itself.
fn depth(reader: &Reader) -> f32 {
    let track = reader.pictures.track;
    sharp_depth(track.width.min(track.height))
}

/// The zooms that come by themselves.
fn planned(reader: &Reader, track: &Track) -> Vec<Zoom> {
    let millis = scale(reader.pictures.samples.end(), 1000, VIDEO_TIMESCALE);
    plan(track, u32::try_from(millis).unwrap_or(u32::MAX), depth(reader))
}

/// Closes it. A video that's being made is finished.
pub(crate) fn close() {
    let mut editor = lock(&EDITOR);
    editor.opening = None;
    if let Some(open) = editor.open.take() {
        open.closed.store(true, Ordering::Relaxed);
        editor.left.keep(open.path, open.steps);
    }
    editor.said = None;
    drop(editor);
    changed();
}

fn with_open(act: impl FnOnce(&mut Open)) {
    if let Some(open) = &mut lock(&EDITOR).open {
        act(open);
    }
}

pub(crate) fn play(on: bool) {
    with_open(|open| if on { open.player.play() } else { open.player.pause() });
    changed();
}

pub(crate) fn go(at: f64) {
    with_open(|open| open.player.go(ticks(at).min(open.reader.pictures.samples.end())));
}

/// Goes this many pictures on, or back.
pub(crate) fn go_by(pictures: i32) {
    with_open(|open| {
        open.player.pause();
        let samples = &open.reader.pictures.samples;
        let now = samples.at(open.player.at()) as i64;
        let to = (now + i64::from(pictures)).clamp(0, samples.len() as i64 - 1);
        if let Some(sample) = samples.get(to as usize) {
            open.player.go(sample.time);
        }
    });
    changed();
}

/// A change to what's cut out, or to a zoom: those are told by their place in
/// the row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Change {
    /// From, to.
    Cut(f64, f64),
    PutBack(f64),
    BeginAt(f64),
    EndAt(f64),
    /// Zooms come by themselves, or there are none.
    Auto(bool),
    /// From, to; one of the usual length when that's the same.
    Zoom(f64, f64),
    Unzoom(usize),
    /// Moves it, or one of its ends.
    PutZoom(usize, f64, f64),
    Deepen(usize, f32),
    /// Moves what it shows, by a share of what's seen now.
    Pan(usize, f32, f32),
    /// It has been panned as far as it should be.
    LetGo,
    Follow(usize),
    Undo,
    Redo,
}

pub(crate) fn change(change: Change) {
    let mut said = None;
    let mut news = true;
    with_open(|open| {
        let could = open.steps.can_undo();
        said = open.change(change);
        if change != Change::LetGo {
            let now = &open.steps.now;
            open.player.skip(now.cuts.clone(), now.path(&open.track));
        }
        // While it's dragged the window has nothing new to show.
        news = !matches!(change, Change::Pan(..) | Change::LetGo) || !could;
    });
    if news || said.is_some() {
        say(said);
    }
}

impl Open {
    /// What there's to say if it can't be done.
    fn change(&mut self, change: Change) -> Option<String> {
        let length = self.reader.pictures.samples.end();
        let part = |from: f64, to: f64| ticks(from).min(length)..ticks(to).min(length);
        let stays = || tr!("ScreenRecordings", "Something has to stay in the video.");
        let steps = &mut self.steps;
        let mut fine = true;
        match change {
            Change::Cut(from, to) => fine = steps.step(|now| now.cuts.cut(part(from, to))),
            Change::BeginAt(at) => fine = steps.step(|now| now.cuts.begin_at(ticks(at))),
            Change::EndAt(at) => fine = steps.step(|now| now.cuts.end_at(ticks(at))),
            Change::PutBack(at) => {
                steps.step(|now| {
                    if let Some(gone) = now.cuts.gone_at(ticks(at)) {
                        now.cuts.put_back(gone);
                    }
                    true
                });
            }
            Change::Auto(on) => {
                let planned = if on { planned(&self.reader, &self.track) } else { Vec::new() };
                steps.step(|now| {
                    now.auto = on;
                    if on {
                        now.zooms.fill(planned)
                    } else {
                        now.zooms.clear()
                    }
                    true
                });
                if on && steps.now.zooms.all().is_empty() {
                    return Some(tr!("ScreenRecordings", "There's nothing to zoom in on in this recording."));
                }
            }
            Change::Zoom(from, to) => {
                let aim = if self.track.is_empty() { Aim::At(Spot::MIDDLE) } else { Aim::Pointer };
                let depth = depth(&self.reader).min(USUAL_DEPTH);
                if !steps.step(|now| now.zooms.add(part(from, to), depth, aim)) {
                    return Some(tr!("ScreenRecordings", "There's no room for a zoom here."));
                }
            }
            Change::Unzoom(n) => {
                steps.step(|now| {
                    now.zooms.remove(n);
                    true
                });
            }
            Change::PutZoom(n, from, to) => {
                steps.step(|now| {
                    now.zooms.put(n, ticks(from)..ticks(to));
                    true
                });
            }
            Change::Deepen(n, depth) => {
                steps.step(|now| {
                    now.zooms.deepen(n, depth);
                    true
                });
            }
            Change::Pan(n, x, y) => {
                let seen = steps.now.path(&self.track).at(self.player.at());
                steps.nudge(n, |now| now.zooms.pan(n, Spot { x, y }, seen.middle));
            }
            Change::LetGo => steps.let_go(),
            Change::Follow(n) => {
                steps.step(|now| {
                    now.zooms.follow(n);
                    true
                });
            }
            Change::Undo => steps.undo(),
            Change::Redo => steps.redo(),
        }
        (!fine).then(stays)
    }
}

/// The open recording has another name now.
pub(crate) fn renamed(from: &Path, to: &Path) {
    with_open(|open| {
        if open.path == from {
            open.path = to.to_path_buf();
        }
    });
    if let Some(making) = &lock(&EDITOR).making {
        making.renamed(from, to);
    }
    super::renamed(from, to);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_that_is_none_does_no_harm() {
        assert_eq!((ticks(-3.0), ticks(f64::NAN)), (0, 0));
        assert_eq!(ticks(f64::INFINITY), u64::MAX);
    }
}
