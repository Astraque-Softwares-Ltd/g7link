// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes the new videos: of the recording that's open, of several, and of one
//! that was just made and is zoomed in by itself. One at a time.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use crate::{
    i18n::tr,
    recorder::{
        self, changed, desk,
        edit::{
            save::{Failed, Part, save},
            tools::HERE,
        },
        library::{self, SAVING},
        lock,
        original::{self, Id, Note},
        zoom::Track,
        zoomed,
    },
    sys::{files::move_file, fmp4::read::Reader},
};

use super::{EDITOR, Editor, planned, secs, steps::Edits, thread, with_open};

/// Left free on the disk when a video was saved.
const SPARE: u64 = 64 << 20;
/// How often it's looked whether it can go on.
const LOOKS: Duration = Duration::from_millis(200);

/// A video that's being made.
#[derive(Clone, Default)]
pub(super) struct Making {
    /// In thousandths.
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    /// The recording it's made from, wherever that's renamed to.
    from: Arc<Mutex<PathBuf>>,
}

impl Making {
    pub(super) fn done(&self) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub(super) fn renamed(&self, from: &Path, to: &Path) {
        let mut path = lock(&self.from);
        if *path == from {
            *path = to.to_path_buf();
        }
    }

    fn from(&self) -> PathBuf {
        lock(&self.from).clone()
    }

    /// It's this far. Whether to go on.
    fn is_at(&self, done: f32) -> bool {
        let done = (done * 1000.0) as u32;
        if self.done.swap(done, Ordering::Relaxed) / 10 != done / 10 {
            changed();
        }
        !self.stop.load(Ordering::Relaxed)
    }
}

/// Stops making a video; nothing of it is left.
pub(crate) fn stop_making() {
    if let Some(making) = &lock(&EDITOR).making {
        making.stop.store(true, Ordering::Relaxed);
    }
}

/// These recordings are in the trash: nothing goes where they were.
pub(crate) fn discarded(paths: &[PathBuf]) {
    if let Some(making) = &lock(&EDITOR).making
        && paths.contains(&making.from())
    {
        making.stop.store(true, Ordering::Relaxed);
    }
}

/// Begins to make one, unless one is made already.
fn begin(editor: &mut Editor, from: &Path) -> Option<Making> {
    if editor.making.is_some() {
        return None;
    }
    editor.said = None;
    let from = Arc::new(Mutex::new(from.to_path_buf()));
    Some(editor.making.insert(Making { from, ..Making::default() }).clone())
}

/// Saves the open recording as it's shown: in its place, or beside it.
pub(crate) fn save_cut(beside: bool) {
    let mut editor = lock(&EDITOR);
    let Some((path, reader, edits, seen, original)) = editor.open.as_ref().map(|open| {
        open.player.pause();
        let now = open.steps.now.clone();
        let seen = now.path(&open.track);
        (open.path.clone(), Arc::clone(&open.reader), now, seen, open.original.clone())
    }) else {
        return;
    };
    let Some(making) = begin(&mut editor, &path) else { return };
    drop(editor);
    changed();
    thread("recorder-save", move || {
        let kept = edits.cuts.kept().into_iter();
        let parts: Vec<Part<'_>> = kept.map(|kept| Part { of: &reader, kept, seen: Some(&seen) }).collect();
        let name = path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let is_whole = edits.cuts.gone().is_empty();
        let name = match is_whole {
            true => tr!("ScreenRecordings", "%1 (zoomed)", name),
            false => tr!("ScreenRecordings", "%1 (trimmed)", name),
        };
        let made = match (beside, original) {
            (true, _) => make(&parts, &path, Place::Beside(name), &making),
            // Nothing is left of what was done to it.
            (false, Some(id)) if edits.is_nothing() => {
                let back = original::give_back(&path, &id).map_err(Failed::from);
                back.map(|()| Made { path: path.clone(), both: false })
            }
            (false, original) if is_whole => make(&parts, &path, over(original, &edits), &making),
            (false, original) => make(&parts, &path, Place::Instead { name, original }, &making),
        };
        ended(made, (!beside).then_some(path.as_path()));
    });
}

/// Makes one video of several recordings, in this order.
pub(crate) fn join(paths: Vec<PathBuf>) {
    let Some(first) = paths.first().cloned() else { return };
    let Some(making) = begin(&mut lock(&EDITOR), &first) else { return };
    changed();
    thread("recorder-save", move || {
        let made = (|| {
            let readers: Vec<Reader> =
                paths.iter().map(|path| Reader::open(path)).collect::<Result<_, _>>()?;
            let whole = |of| Part { of, kept: 0..of.pictures.samples.end(), seen: None };
            let parts: Vec<Part<'_>> = readers.iter().map(whole).collect();
            let name = first.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            make(&parts, &first, Place::Beside(tr!("ScreenRecordings", "%1 (joined)", name)), &making)
        })();
        ended(made, None);
    });
}

/// Zooms a recording that was just made in where it was clicked, in its place.
/// `tell` hears how far that is. Says where the recording is then; `None` when
/// there's nothing to zoom in on. It waits while something is recorded.
pub(crate) fn zoom_in(path: &Path, tell: &dyn Fn(&Path, f32)) -> Option<(PathBuf, Result<(), Failed>)> {
    zooms_of(path)?;
    tell(path, 0.0);
    let making = loop {
        if let Some(making) = begin(&mut lock(&EDITOR), path) {
            break making;
        }
        std::thread::sleep(LOOKS);
    };
    changed();
    let is_wanted = || !making.stop.load(Ordering::Relaxed) && !zoomed::is_leaving();
    let going = |done: f32| {
        tell(&making.from(), done);
        // The next recording needs this PC more.
        while recorder::is_running() && is_wanted() {
            std::thread::sleep(LOOKS);
        }
        making.is_at(done) && is_wanted()
    };
    // It may be another file by now.
    let made = zooms_of(path).map(|(reader, track, edits)| {
        let seen = edits.path(&track);
        let part = Part { of: &reader, kept: 0..reader.pictures.samples.end(), seen: Some(&seen) };
        let note = Note::new(Id::new(), true, &edits.zooms);
        let id = note.original.clone();
        make_while(&[part], path, Place::Over { note, is_new: true }, &making, &going).map(|made| {
            // Whoever has it open sees the same as before, and can still
            // change it.
            with_open(|open| {
                if open.path == made.path && open.original.is_none() {
                    (open.original, open.saved) = (Some(id), edits);
                }
            });
        })
    });
    {
        let mut editor = lock(&EDITOR);
        editor.making = None;
    }
    changed();
    library::look();
    let made = made.unwrap_or(Err(Failed::Stopped));
    if let Err(error) = &made {
        tracing::info!(%error, "a recording isn't zoomed in");
    }
    Some((making.from(), made))
}

/// A recording as it was made, and the zooms it gets by itself, if any.
fn zooms_of(path: &Path) -> Option<(Reader, Track, Edits)> {
    let reader = Reader::open(path).ok()?;
    let track = Track::from_bytes(&reader.pictures.sights)?.complete();
    let mut edits = Edits::new(reader.pictures.samples.end());
    edits.auto = true;
    edits.zooms.fill(planned(&reader, &track));
    (!edits.zooms.all().is_empty()).then_some((reader, track, edits))
}

enum Place {
    /// Where the recording was, which goes to the trash as it was made. If it
    /// can't, it's put beside it with this name.
    Instead { name: String, original: Option<Id> },
    /// Where the recording was, whose original is kept: `is_new` if that's
    /// what is there now.
    Over { note: Note, is_new: bool },
    /// In the same folder, with a name like this.
    Beside(String),
}

/// Where a recording goes that's only zoomed in.
fn over(original: Option<Id>, edits: &Edits) -> Place {
    let is_new = original.is_none();
    Place::Over { note: Note::new(original.unwrap_or_else(Id::new), edits.auto, &edits.zooms), is_new }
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
    make_while(parts, from, place, making, &|done| making.is_at(done))
}

fn make_while(
    parts: &[Part<'_>],
    from: &Path,
    place: Place,
    making: &Making,
    going: &dyn Fn(f32) -> bool,
) -> Result<Made, Failed> {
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
    let note = if let Place::Over { note, .. } = &place { note.to_bytes() } else { Vec::new() };
    save(parts, &hidden, &note, &HERE, going)?;
    put(&hidden, &making.from(), place).inspect_err(|_| {
        let _ = fs::remove_file(&hidden);
    })
}

/// The new video takes the old one's place in the list.
fn as_old_as(hidden: &Path, from: &Path) {
    let when = fs::metadata(from).and_then(|meta| meta.modified());
    if let Ok(when) = when {
        let file = fs::File::options().write(true).open(hidden);
        let _ = file.and_then(|file| file.set_modified(when));
    }
}

/// Puts the finished video where it belongs.
fn put(hidden: &Path, from: &Path, place: Place) -> Result<Made, Failed> {
    let mut both = false;
    let name = match place {
        Place::Beside(name) => name,
        Place::Over { note, is_new } => {
            as_old_as(hidden, from);
            match is_new {
                true => original::replace(from, hidden, &note.original)?,
                false => fs::rename(hidden, from)?,
            }
            return Ok(Made { path: from.to_path_buf(), both });
        }
        Place::Instead { name, original } => {
            if let Some(id) = original
                && let Err(error) = original::give_back(from, &id)
            {
                tracing::warn!(%error, "a recording's original is gone");
            }
            as_old_as(hidden, from);
            match crate::sys::shell::to_trash(from) {
                Ok(()) => {
                    if move_file(hidden, from).is_ok() {
                        return Ok(Made { path: from.to_path_buf(), both });
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "can't move the old recording to the trash");
                    both = true;
                }
            }
            name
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

#[cfg(test)]
mod tests {
    use super::{super::ticks, *};
    use crate::recorder::{
        fakes::write_recording,
        zoom::{Aim, blocks::Zooms},
    };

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
        let whole = size(&[Part { of: &reader, kept: 0..ticks(2.0), seen: None }]);
        let half = size(&[Part { of: &reader, kept: ticks(1.0)..ticks(2.0), seen: None }]);
        assert!(whole > 60 * 7 && (whole / 2).abs_diff(half) <= 1, "{whole} {half}");
    }

    #[test]
    fn a_zoomed_one_takes_the_place_and_the_original_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let at = |name: &str| folder.path().join(name);
        let read = |path: PathBuf| fs::read_to_string(path).expect("there");
        fs::write(at("Demo.mp4"), "as it was").expect("written");
        let then = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let file = fs::File::options().write(true).open(at("Demo.mp4")).expect("opened");
        file.set_modified(then).expect("changed");

        let mut edits = Edits { zooms: Zooms::new(ticks(60.0)), ..Edits::new(ticks(60.0)) };
        assert!(edits.zooms.add(ticks(3.0)..ticks(8.0), 1.5, Aim::Pointer));
        let id = Id::new();
        for (text, is_new) in [("zoomed", true), ("zoomed another way", false)] {
            fs::write(at(".hidden"), text).expect("written");
            let place = Place::Over { note: Note::new(id.clone(), true, &edits.zooms), is_new };
            let made = put(&at(".hidden"), &at("Demo.mp4"), place).expect("put");
            assert_eq!((made.path, made.both), (at("Demo.mp4"), false));
            assert_eq!(read(at("Demo.mp4")), text);
            assert_eq!(read(original::find(folder.path(), &id).expect("kept")), "as it was");
            let when = fs::metadata(at("Demo.mp4")).and_then(|meta| meta.modified()).expect("known");
            assert_eq!(when, then, "it stays where it was in the list");
        }
    }

    #[test]
    fn it_goes_where_the_recording_is_by_then() {
        let making = Making { from: Arc::new(Mutex::new("/a.mp4".into())), ..Making::default() };
        let other = making.clone();
        other.renamed(Path::new("/b.mp4"), Path::new("/c.mp4"));
        assert_eq!(making.from(), Path::new("/a.mp4"));
        other.renamed(Path::new("/a.mp4"), Path::new("/Demo.mp4"));
        assert_eq!(making.from(), Path::new("/Demo.mp4"));
    }
}
