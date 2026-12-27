// SPDX-License-Identifier: GPL-3.0-or-later
//! The recording that's open for cutting: what plays, what's cut out, and
//! making the new video. The file itself stays as it is until it's saved, and
//! goes to the trash then.

use std::{
    fs, io,
    ops::{Range, RangeInclusive},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use crate::{
    i18n::tr,
    sys::{
        files::move_file,
        fmp4::{VIDEO_TIMESCALE, read::Reader},
    },
};

use super::{
    changed, desk,
    edit::{
        Cuts,
        save::{Failed, Part, save},
        tools::HERE,
    },
    library::{self, SAVING},
    lock,
    playback::{Player, Show},
    small::{self, Small},
};

/// Steps that can be taken back.
const MOST_STEPS: usize = 200;
/// How high the pictures in the strip under the video are, and how many there
/// can be.
const STRIP_HEIGHT: u32 = 72;
const STRIP_PICTURES: RangeInclusive<f64> = 4.0..=40.0;
/// Left free on the disk when a video was saved.
const SPARE: u64 = 64 << 20;

/// Recordings whose cuts are kept after they're closed.
const MOST_LEFT: usize = 20;

/// Shows the strip.
pub(crate) type ShowStrip = fn(&Small);

/// What has been cut, and what it was before each step.
#[derive(Debug, Default)]
struct Steps {
    cuts: Cuts,
    past: Vec<Cuts>,
    undone: Vec<Cuts>,
}

impl Steps {
    fn of(length: u64) -> Self {
        Self { cuts: Cuts::new(length), ..Self::default() }
    }

    /// Takes a step. False if it can't be: nothing would be left.
    fn step(&mut self, change: impl FnOnce(&mut Cuts) -> bool) -> bool {
        let before = self.cuts.clone();
        if !change(&mut self.cuts) {
            self.cuts = before;
            return false;
        }
        if self.cuts != before {
            self.undone.clear();
            self.past.push(before);
            if self.past.len() > MOST_STEPS {
                self.past.remove(0);
            }
        }
        true
    }

    fn undo(&mut self) {
        if let Some(before) = self.past.pop() {
            self.undone.push(std::mem::replace(&mut self.cuts, before));
        }
    }

    fn redo(&mut self) {
        if let Some(after) = self.undone.pop() {
            self.past.push(std::mem::replace(&mut self.cuts, after));
        }
    }
}

struct Open {
    path: PathBuf,
    reader: Arc<Reader>,
    steps: Steps,
    player: Player,
    /// Its strip isn't wanted any more once this is set.
    closed: Arc<AtomicBool>,
}

/// A video that's being made.
#[derive(Clone, Default)]
struct Making {
    /// In thousandths.
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}

/// Cuts that weren't saved when their recording was closed: they're there
/// again when it's opened.
#[derive(Debug, Default)]
struct Left(Vec<(PathBuf, Steps)>);

impl Left {
    fn keep(&mut self, path: PathBuf, steps: Steps) {
        if steps.past.is_empty() && steps.undone.is_empty() {
            return;
        }
        if self.0.len() >= MOST_LEFT {
            self.0.remove(0);
        }
        self.0.push((path, steps));
    }

    /// Those of this recording, unless it's another one by now.
    fn take(&mut self, path: &Path, length: u64) -> Option<Steps> {
        let n = self.0.iter().position(|(left, _)| left == path)?;
        let (_, steps) = self.0.remove(n);
        (steps.cuts.length() == length).then_some(steps)
    }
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
    left: Left(Vec::new()),
    open: None,
    opening: None,
    making: None,
    said: None,
});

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
        making: editor.making.as_ref().map(|m| m.done.load(Ordering::Relaxed) as f32 / 1000.0),
        said: editor.said.clone(),
        ..Shown::default()
    };
    if let Some(open) = &editor.open {
        let (track, cuts) = (open.reader.pictures.track, &open.steps.cuts);
        shown.path = Some(open.path.clone());
        shown.size = (track.width, track.height);
        shown.length = secs(open.reader.pictures.samples.end());
        shown.kept = secs(cuts.kept_length());
        shown.gone = cuts.gone().iter().map(|gone| secs(gone.start)..secs(gone.end)).collect();
        shown.sound = open.reader.sound.is_some();
        shown.playing = open.player.is_playing();
        shown.can_undo = !open.steps.past.is_empty();
        shown.can_redo = !open.steps.undone.is_empty();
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
    let reader = Arc::new(Reader::open(path).map_err(|error| error.to_string())?);
    let length = reader.pictures.samples.end();
    let steps = lock(&EDITOR).left.take(path, length).unwrap_or_else(|| Steps::of(length));
    let player = Player::open(Arc::clone(&reader), steps.cuts.clone(), show, changed)?;
    Ok(Open { path: path.to_path_buf(), reader, steps, player, closed: Arc::default() })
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

/// A change to what's cut out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Change {
    /// From, to.
    Cut(f64, f64),
    PutBack(f64),
    BeginAt(f64),
    EndAt(f64),
    Undo,
    Redo,
}

pub(crate) fn change(change: Change) {
    let mut fine = true;
    with_open(|open| {
        let steps = &mut open.steps;
        match change {
            Change::Cut(from, to) => fine = steps.step(|cuts| cuts.cut(ticks(from)..ticks(to))),
            Change::BeginAt(at) => fine = steps.step(|cuts| cuts.begin_at(ticks(at))),
            Change::EndAt(at) => fine = steps.step(|cuts| cuts.end_at(ticks(at))),
            Change::PutBack(at) => {
                steps.step(|cuts| {
                    if let Some(gone) = cuts.gone_at(ticks(at)) {
                        cuts.put_back(gone);
                    }
                    true
                });
            }
            Change::Undo => steps.undo(),
            Change::Redo => steps.redo(),
        }
        open.player.skip(open.steps.cuts.clone());
    });
    say((!fine).then(|| tr!("ScreenRecordings", "Something has to stay in the video.")));
}

/// Stops making a video; nothing of it is left.
pub(crate) fn stop_making() {
    if let Some(making) = &lock(&EDITOR).making {
        making.stop.store(true, Ordering::Relaxed);
    }
}

/// Begins to make one, unless one is made already.
fn begin(editor: &mut Editor) -> Option<Making> {
    if editor.making.is_some() {
        return None;
    }
    editor.said = None;
    Some(editor.making.insert(Making::default()).clone())
}

/// Saves the open recording without what's cut out: in its place, or beside
/// it.
pub(crate) fn save_cut(beside: bool) {
    let mut editor = lock(&EDITOR);
    let Some((path, reader, cuts)) = editor.open.as_ref().map(|open| {
        open.player.pause();
        (open.path.clone(), Arc::clone(&open.reader), open.steps.cuts.clone())
    }) else {
        return;
    };
    let Some(making) = begin(&mut editor) else { return };
    drop(editor);
    changed();
    thread("recorder-save", move || {
        let parts: Vec<Part<'_>> = cuts.kept().into_iter().map(|kept| Part { of: &reader, kept }).collect();
        let name = path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let to = if beside {
            Place::Beside(tr!("ScreenRecordings", "%1 (trimmed)", name))
        } else {
            Place::Instead
        };
        let made = make(&parts, &path, to, &making);
        ended(made, (!beside).then_some(path.as_path()));
    });
}

/// Makes one video of several recordings, in this order.
pub(crate) fn join(paths: Vec<PathBuf>) {
    let Some(first) = paths.first().cloned() else { return };
    let Some(making) = begin(&mut lock(&EDITOR)) else { return };
    changed();
    thread("recorder-save", move || {
        let made = (|| {
            let readers: Vec<Reader> =
                paths.iter().map(|path| Reader::open(path)).collect::<Result<_, _>>()?;
            let whole = |of| Part { of, kept: 0..of.pictures.samples.end() };
            let parts: Vec<Part<'_>> = readers.iter().map(whole).collect();
            let name = first.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            make(&parts, &first, Place::Beside(tr!("ScreenRecordings", "%1 (joined)", name)), &making)
        })();
        ended(made, None);
    });
}

enum Place {
    /// Where the recording was, which goes to the trash.
    Instead,
    /// In the same folder, with a name like this.
    Beside(String),
}

/// The video that was made.
struct Made {
    path: PathBuf,
    /// The recording it should have replaced is still there.
    both: bool,
}

/// Bytes a video of these parts takes, about.
fn size(parts: &[Part<'_>]) -> u64 {
    let of = |part: &Part<'_>| {
        let samples = &part.of.pictures.samples;
        let sound = part.of.sound.as_ref();
        let sound: u64 = sound.map_or(0, |s| s.samples.iter().map(|sample| u64::from(sample.size)).sum());
        let all = samples.iter().map(|sample| u64::from(sample.size)).sum::<u64>() + sound;
        (all as f64 * secs(part.kept.end - part.kept.start) / secs(samples.end().max(1))) as u64
    };
    parts.iter().map(of).sum()
}

fn make(parts: &[Part<'_>], from: &Path, place: Place, making: &Making) -> Result<Made, Failed> {
    let folder = from.parent().unwrap_or(Path::new("."));
    if desk::free(folder).is_some_and(|free| free < size(parts) + SPARE) {
        return Err(io::Error::from(io::ErrorKind::StorageFull).into());
    }
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    // Hidden until it's whole.
    let hidden = folder.join(format!(".{name}{SAVING}"));
    if !crate::sys::fmp4::read::is_in_use(&hidden) {
        let _ = fs::remove_file(&hidden);
    }
    let going = |done: f32| {
        let done = (done * 1000.0) as u32;
        if making.done.swap(done, Ordering::Relaxed) / 10 != done / 10 {
            changed();
        }
        !making.stop.load(Ordering::Relaxed)
    };
    save(parts, &hidden, &HERE, &going)?;
    put(&hidden, from, place).inspect_err(|_| {
        let _ = fs::remove_file(&hidden);
    })
}

/// Puts the finished video where it belongs.
fn put(hidden: &Path, from: &Path, place: Place) -> Result<Made, Failed> {
    let mut both = false;
    let name = match place {
        Place::Beside(name) => name,
        Place::Instead => {
            let when = fs::metadata(from).and_then(|meta| meta.modified()).ok();
            match crate::sys::shell::to_trash(from) {
                Ok(()) => {
                    // It stays where it was in the list.
                    if let Some(when) = when {
                        let file = fs::File::options().write(true).open(hidden);
                        let _ = file.and_then(|file| file.set_modified(when));
                    }
                    if move_file(hidden, from).is_ok() {
                        return Ok(Made { path: from.to_path_buf(), both });
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "can't move the old recording to the trash");
                    both = true;
                }
            }
            tr!("ScreenRecordings", "%1 (trimmed)", from.file_stem().unwrap_or_default().to_string_lossy())
        }
    };
    let folder = from.parent().unwrap_or(Path::new("."));
    loop {
        let path = crate::photos::free_path(folder, &format!("{}.mp4", name.replace('/', "-")));
        match move_file(hidden, &path) {
            Ok(()) => return Ok(Made { path, both }),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// `replaced` is the recording that should have been.
fn ended(made: Result<Made, Failed>, replaced: Option<&Path>) {
    let said = match &made {
        Ok(Made { both: true, .. }) => {
            Some(tr!("ScreenRecordings", "The recording couldn't go to the trash, so both are there."))
        }
        Ok(made) if replaced.is_none() => {
            let name = made.path.file_name().unwrap_or_default().to_string_lossy();
            Some(tr!("ScreenRecordings", "Saved as %1", name))
        }
        Ok(_) => None,
        Err(Failed::Stopped) => None,
        Err(Failed::Unlike) => {
            Some(tr!("ScreenRecordings", "Only recordings of the same size can be joined."))
        }
        Err(Failed::File(error)) if error.kind() == io::ErrorKind::StorageFull => {
            Some(tr!("ScreenRecordings", "There isn't enough room on the disk."))
        }
        Err(error) => {
            tracing::warn!(%error, "can't make a video of recordings");
            Some(tr!("ScreenRecordings", "The video couldn't be made. The recording is as it was."))
        }
    };
    {
        let mut editor = lock(&EDITOR);
        editor.making = None;
        editor.said = said;
        // It isn't what's in the file any more.
        if let (Ok(_), Some(replaced)) = (&made, replaced)
            && editor.open.as_ref().is_some_and(|open| open.path == replaced)
            && let Some(open) = editor.open.take()
        {
            open.closed.store(true, Ordering::Relaxed);
        }
    }
    changed();
    library::look();
}

/// The open recording has another name now.
pub(crate) fn renamed(from: &Path, to: &Path) {
    with_open(|open| {
        if open.path == from {
            open.path = to.to_path_buf();
        }
    });
    changed();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::fakes::write_recording;

    #[test]
    fn every_step_can_be_taken_back_and_again() {
        let mut steps = Steps::of(ticks(100.0));
        assert!(steps.step(|cuts| cuts.cut(ticks(10.0)..ticks(20.0))));
        assert!(steps.step(|cuts| cuts.begin_at(ticks(5.0))));
        assert!(!steps.step(|cuts| cuts.cut(0..u64::MAX)));
        assert!(steps.step(|cuts| cuts.cut(ticks(12.0)..ticks(13.0))), "it's gone already");
        assert_eq!((steps.cuts.gone().len(), steps.past.len()), (2, 2));
        steps.undo();
        assert_eq!(steps.cuts.gone(), [Range { start: ticks(10.0), end: ticks(20.0) }]);
        steps.undo();
        steps.undo();
        assert_eq!(steps.cuts, Cuts::new(ticks(100.0)));
        steps.redo();
        assert_eq!(steps.cuts.gone().len(), 1);
        assert!(steps.step(|cuts| cuts.end_at(ticks(90.0))));
        assert!(steps.undone.is_empty(), "another way was taken");
    }

    #[test]
    fn cuts_that_were_not_saved_wait_for_their_recording() {
        let mut left = Left::default();
        left.keep("/a.mp4".into(), Steps::of(ticks(9.0)));
        assert!(left.0.is_empty(), "nothing was done");
        let cut = || {
            let mut steps = Steps::of(ticks(9.0));
            assert!(steps.step(|cuts| cuts.begin_at(ticks(2.0))));
            steps
        };
        left.keep("/a.mp4".into(), cut());
        assert_eq!(left.take(Path::new("/a.mp4"), ticks(9.0)).expect("kept").cuts, cut().cuts);
        assert!(left.take(Path::new("/a.mp4"), ticks(9.0)).is_none(), "only once");
        left.keep("/a.mp4".into(), cut());
        assert!(left.take(Path::new("/a.mp4"), ticks(8.0)).is_none(), "it's another recording now");
        for n in 0..2 * MOST_LEFT {
            left.keep(format!("/{n}.mp4").into(), cut());
        }
        assert_eq!(left.0.len(), MOST_LEFT);
    }

    #[test]
    fn a_time_that_is_none_does_no_harm() {
        assert_eq!((ticks(-3.0), ticks(f64::NAN)), (0, 0));
        assert_eq!(ticks(f64::INFINITY), u64::MAX);
    }

    #[test]
    fn a_new_video_never_replaces_another_one() {
        let folder = tempfile::tempdir().expect("a folder");
        let at = |name: &str| folder.path().join(name);
        fs::write(at("Demo (trimmed).mp4"), "another").expect("written");
        fs::write(at(".hidden"), "new").expect("written");
        write_recording(&at("Demo.mp4"), 60, true);
        let made = put(&at(".hidden"), &at("Demo.mp4"), Place::Beside("Demo (trimmed)".into())).expect("put");
        assert_eq!((made.path, made.both), (at("Demo (trimmed) (2).mp4"), false));
        assert!(at("Demo.mp4").exists());
        assert_eq!(fs::read(at("Demo (trimmed).mp4")).expect("there"), b"another");

        let reader = Reader::open(&at("Demo.mp4")).expect("opened");
        let whole = size(&[Part { of: &reader, kept: 0..ticks(2.0) }]);
        let half = size(&[Part { of: &reader, kept: ticks(1.0)..ticks(2.0) }]);
        assert!(whole > 60 * 7 && (whole / 2).abs_diff(half) <= 1, "{whole} {half}");
    }
}
