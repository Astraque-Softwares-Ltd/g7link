// SPDX-License-Identifier: GPL-3.0-or-later
//! The recordings in the Videos folder. Ours are told from other videos by
//! what's kept in them, wherever they were renamed to; nothing else in the
//! folder is listed or touched.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use crate::{
    atomic_file,
    sys::{
        files::move_file,
        fmp4::read::{self, Reader},
    },
};

use super::{
    changed, data_dir, desk, lock,
    original::{self, Id, Note},
    small,
};

const SEEN: &str = "recorder-seen.json";
/// Files looked at in the folder. Whoever has more keeps them elsewhere.
const MOST: usize = 5000;
/// The size of a recording's picture in the list.
const COVER: (u32, u32) = (480, 270);
/// How a file that's being saved ends, while it's hidden.
pub(super) const SAVING: &str = ".saving";

/// A video in the folder, and what it was when it was looked at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Seen {
    name: String,
    bytes: u64,
    /// When it was changed, in milliseconds since 1970.
    changed: i64,
    /// `None` for one that isn't ours.
    ours: Option<Ours>,
    /// The recording it was made from, if it's zoomed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Ours {
    millis: u64,
    width: u32,
    height: u32,
    sound: bool,
}

/// One of our recordings.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    pub(crate) bytes: u64,
    /// In milliseconds since 1970.
    pub(crate) changed: i64,
    pub(crate) millis: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) sound: bool,
    /// A picture of it, once there is one.
    pub(crate) cover: Option<PathBuf>,
    original: Option<Id>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Library {
    /// The newest first.
    pub(crate) entries: Vec<Entry>,
    /// The folder has been looked at.
    pub(crate) known: bool,
}

static LIBRARY: Mutex<Option<Library>> = Mutex::new(None);
/// Whether it's being looked at, and has to be again after that.
static LOOKING: Mutex<Option<bool>> = Mutex::new(None);

pub(crate) fn library() -> Library {
    lock(&LIBRARY).clone().unwrap_or_default()
}

/// Looks at the folder again, in the background.
pub(crate) fn look() {
    {
        let mut looking = lock(&LOOKING);
        if let Some(again) = &mut *looking {
            *again = true;
            return;
        }
        *looking = Some(false);
    }
    let run = || {
        loop {
            look_now(&desk::videos(), data_dir(), covers().as_deref());
            let mut looking = lock(&LOOKING);
            if *looking == Some(true) {
                *looking = Some(false);
            } else {
                *looking = None;
                break;
            }
        }
    };
    if let Err(error) = std::thread::Builder::new().name("recorder-library".into()).spawn(run) {
        tracing::warn!(%error, "can't look for recordings");
        *lock(&LOOKING) = None;
    }
}

fn covers() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("g7link").join("recordings"))
}

fn show(entries: Vec<Entry>) {
    *lock(&LIBRARY) = Some(Library { entries, known: true });
    changed();
}

fn look_now(folder: &Path, data: &Path, covers: Option<&Path>) {
    let before: Vec<Seen> = atomic_file::read_json(&data.join(SEEN));
    let seen = scan(folder, &before);
    if seen != before
        && let Err(error) = atomic_file::write_json(&data.join(SEEN), &seen)
    {
        tracing::warn!(%error, "can't keep what was seen of the recordings");
    }
    let wanted: HashSet<Id> = seen.iter().filter_map(|seen| seen.original.clone()).collect();
    original::tidy(folder, &wanted, SystemTime::now());
    let mut entries: Vec<Entry> = seen.iter().filter_map(|seen| entry(folder, seen, covers)).collect();
    entries.sort_by(|a, b| b.changed.cmp(&a.changed).then_with(|| b.path.cmp(&a.path)));
    show(entries.clone());
    let Some(covers) = covers else { return };
    forget_covers(covers, &entries);
    for Entry { path, bytes, changed, .. } in entries.iter().filter(|entry| entry.cover.is_none()) {
        let cover = cover_path(covers, path, *bytes, *changed);
        if let Err(error) = draw_cover(path, &cover) {
            tracing::debug!(%error, "a recording has no picture");
            continue;
        }
        // The user may have deleted some of them by now.
        let mut library = lock(&LIBRARY);
        let shown = library.iter_mut().flat_map(|library| &mut library.entries);
        for entry in shown.filter(|entry| entry.path == *path) {
            entry.cover = Some(cover.clone());
        }
        drop(library);
        super::changed();
    }
}

fn entry(folder: &Path, seen: &Seen, covers: Option<&Path>) -> Option<Entry> {
    let ours = seen.ours?;
    let path = folder.join(&seen.name);
    let cover = covers.map(|covers| cover_path(covers, &path, seen.bytes, seen.changed));
    Some(Entry {
        cover: cover.filter(|cover| cover.exists()),
        path,
        bytes: seen.bytes,
        changed: seen.changed,
        millis: ours.millis,
        width: ours.width,
        height: ours.height,
        sound: ours.sound,
        original: seen.original.clone(),
    })
}

/// The videos in the folder. Only those that changed are opened.
fn scan(folder: &Path, before: &[Seen]) -> Vec<Seen> {
    let known: HashMap<&str, &Seen> = before.iter().map(|seen| (seen.name.as_str(), seen)).collect();
    let Ok(files) = fs::read_dir(folder) else { return Vec::new() };
    let mut seen = Vec::new();
    for file in files.flatten().take(MOST) {
        let Ok(name) = file.file_name().into_string() else { continue };
        if name.starts_with('.') {
            if name.ends_with(SAVING) {
                clear_up(&file.path());
            }
            continue;
        }
        // Not through a link: it may lead anywhere.
        let Ok(meta) = file.metadata() else { continue };
        let is_mp4 = Path::new(&name).extension().is_some_and(|end| end.eq_ignore_ascii_case("mp4"));
        if !is_mp4 || !meta.is_file() {
            continue;
        }
        let (bytes, changed) = (meta.len(), meta.mtime() * 1000 + meta.mtime_nsec() / 1_000_000);
        if let Some(same) = known.get(name.as_str()).filter(|s| (s.bytes, s.changed) == (bytes, changed)) {
            seen.push((*same).clone());
            continue;
        }
        let brief = match read::look(&file.path()) {
            Ok(brief) => brief,
            // It may be all right the next time.
            Err(error) if error.kind() != io::ErrorKind::InvalidData => continue,
            Err(_) => None,
        };
        let original = brief.as_ref().and_then(|brief| Note::from_bytes(&brief.sights));
        let original = original.map(|note| note.original);
        let ours = brief.map(|brief| Ours {
            millis: brief.duration.as_millis() as u64,
            width: brief.width,
            height: brief.height,
            sound: brief.sound,
        });
        seen.push(Seen { name, bytes, changed, ours, original });
    }
    seen.sort_by(|a, b| a.name.cmp(&b.name));
    seen
}

/// Deletes what a crash left while it was being saved. The recording it was
/// made from is still there.
fn clear_up(path: &Path) {
    if !read::is_in_use(path) {
        let _ = fs::remove_file(path);
    }
}

/// Where a recording's picture is kept. A changed one gets another.
fn cover_path(covers: &Path, path: &Path, bytes: u64, changed: i64) -> PathBuf {
    let text = format!("{}\0{bytes}\0{changed}", path.display());
    // FNV-1a: it must stay the same from one start to the next.
    let hash = text
        .bytes()
        .fold(0xCBF2_9CE4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3));
    covers.join(format!("{hash:016x}.jpg"))
}

fn draw_cover(path: &Path, cover: &Path) -> io::Result<()> {
    let reader = Reader::open(path)?;
    let small = small::cover(&reader, COVER).ok_or_else(|| io::Error::other("it can't be decoded"))?;
    if let Some(folder) = cover.parent() {
        fs::create_dir_all(folder)?;
    }
    small.save(cover)
}

/// Deletes the pictures of recordings that are gone.
fn forget_covers(covers: &Path, entries: &[Entry]) {
    let wanted: Vec<PathBuf> =
        entries.iter().map(|e| cover_path(covers, &e.path, e.bytes, e.changed)).collect();
    for file in fs::read_dir(covers).into_iter().flatten().flatten() {
        let path = file.path();
        if path.extension().is_some_and(|end| end == "jpg") && !wanted.contains(&path) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Why a recording can't have a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadName {
    Taken,
    /// It's empty, too long, or has a slash in it.
    Impossible,
    Failed,
}

/// Gives a recording another name, and says where it is then.
pub(crate) fn rename(path: &Path, name: &str) -> Result<PathBuf, BadName> {
    let name = name.trim();
    let bad = |c: char| c == '/' || c.is_control();
    if name.is_empty() || name.len() > 240 || name.starts_with('.') || name.contains(bad) {
        return Err(BadName::Impossible);
    }
    let to = path.with_file_name(format!("{name}.mp4"));
    if to == path {
        return Ok(to);
    }
    match move_file(path, &to) {
        Ok(()) => {
            look();
            Ok(to)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(BadName::Taken),
        Err(error) => {
            tracing::warn!(%error, "can't rename a recording");
            Err(BadName::Failed)
        }
    }
}

/// Moves recordings to the trash. False if one of them wouldn't go.
pub(crate) fn discard(paths: &[PathBuf]) -> bool {
    let mut all = true;
    for path in paths {
        if let Err(error) = crate::sys::shell::to_trash(path) {
            tracing::warn!(%error, "can't move a recording to the trash");
            all = false;
            continue;
        }
        if let Some(library) = &mut *lock(&LIBRARY) {
            let gone = library.entries.extract_if(.., |entry| entry.path == *path);
            let originals: Vec<Id> = gone.filter_map(|entry| entry.original).collect();
            // A copy of it may still be there.
            let is_wanted = |id: &Id| library.entries.iter().any(|entry| entry.original.as_ref() == Some(id));
            for id in originals.iter().filter(|id| !is_wanted(id)) {
                original::forget(path.parent().unwrap_or(Path::new(".")), id);
            }
        }
    }
    super::editor::discarded(paths);
    changed();
    look();
    all
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::recorder::fakes::write_recording;

    #[test]
    fn only_our_recordings_are_listed_and_read_once() {
        let (folder, data) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        let at = |name: &str| folder.path().join(name);
        write_recording(&at("One.mp4"), 90, true);
        write_recording(&at("Zwei.MP4"), 30, false);
        fs::write(at("holiday.mp4"), "another program's").expect("written");
        fs::write(at("notes.txt"), "text").expect("written");
        fs::write(at(".hidden.mp4"), "hidden").expect("written");
        fs::write(at(".One.mp4.saving"), "left by a crash").expect("written");
        std::os::unix::fs::symlink(at("One.mp4"), at("link.mp4")).expect("a link");

        let seen = scan(folder.path(), &[]);
        let names: Vec<_> =
            seen.iter().map(|s| (s.name.as_str(), s.ours.map(|o| (o.millis, o.sound)))).collect();
        assert_eq!(
            names,
            [("One.mp4", Some((3000, true))), ("Zwei.MP4", Some((1000, false))), ("holiday.mp4", None)]
        );
        assert!(!at(".One.mp4.saving").exists() && at(".hidden.mp4").exists());

        // What's known isn't opened again: it would be found out here.
        let mut told = seen.clone();
        told[0].ours = None;
        assert_eq!(scan(folder.path(), &told), told);
        let later = fs::File::options().write(true).open(at("One.mp4")).expect("opened");
        later.set_modified(std::time::SystemTime::now() + Duration::from_secs(9)).expect("changed");
        assert!(scan(folder.path(), &told)[0].ours.is_some());

        look_now(folder.path(), data.path(), None);
        let kept: Vec<Seen> = atomic_file::read_json(&data.path().join(SEEN));
        assert_eq!(kept.len(), 3);
        assert!(scan(Path::new("/nowhere/at/all"), &kept).is_empty());
    }

    #[test]
    fn a_name_never_replaces_another_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let at = |name: &str| folder.path().join(name);
        fs::write(at("a.mp4"), "a").expect("written");
        fs::write(at("b.mp4"), "b").expect("written");
        assert_eq!(rename(&at("a.mp4"), "b"), Err(BadName::Taken));
        for name in ["", "  ", "../b", "a/b", ".a", "a\nb"] {
            assert_eq!(rename(&at("a.mp4"), name), Err(BadName::Impossible), "{name:?}");
        }
        assert_eq!(rename(&at("a.mp4"), " Demo 1.2 "), Ok(at("Demo 1.2.mp4")));
        assert_eq!(rename(&at("a.mp4"), "c"), Err(BadName::Failed), "it's gone");
        let read = |name: &str| fs::read(at(name)).expect("there");
        assert_eq!((read("Demo 1.2.mp4"), read("b.mp4")), (b"a".to_vec(), b"b".to_vec()));
    }

    #[test]
    fn pictures_of_lost_recordings_go() {
        let covers = tempfile::tempdir().expect("a folder");
        let entry = Entry {
            path: "/videos/a.mp4".into(),
            bytes: 5,
            changed: 7,
            millis: 0,
            width: 1,
            height: 1,
            sound: false,
            cover: None,
            original: None,
        };
        let cover = cover_path(covers.path(), &entry.path, 5, 7);
        assert_ne!(cover, cover_path(covers.path(), &entry.path, 5, 8));
        let old = covers.path().join("0000000000000000.jpg");
        for path in [&cover, &old] {
            fs::write(path, "a picture").expect("written");
        }
        forget_covers(covers.path(), &[entry]);
        assert!(cover.exists() && !old.exists());
    }
}
