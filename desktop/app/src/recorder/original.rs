// SPDX-License-Identifier: GPL-3.0-or-later
//! Recordings as they were made, kept for a while when what's in the Videos
//! folder is zoomed in: so the zooms can still be changed, or taken out again.
//! They're in a hidden folder beside it, on the same disk, and a zoomed one
//! says in its file which is its own.

use std::{
    collections::HashSet,
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use super::zoom::{Aim, Spot, Zoom, blocks::Zooms};

const FOLDER: &str = ".g7link-originals";
/// So long the zooms of a recording can be changed.
const KEPT: Duration = Duration::from_secs(30 * 24 * 3600);
/// And so long one is kept whose zoomed one isn't there: it may come back from
/// the trash.
const ALONE: Duration = Duration::from_secs(7 * 24 * 3600);

/// A name for one that no other has.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Id(String);

impl TryFrom<String> for Id {
    type Error = &'static str;

    /// It becomes a file's name, and comes from a file anybody may have made.
    fn try_from(id: String) -> Result<Self, Self::Error> {
        let fine = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if fine { Ok(Self(id)) } else { Err("not the name of a recording") }
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0
    }
}

impl Id {
    pub(super) fn new() -> Self {
        Self(format!("{:032x}", rand::random::<u128>()))
    }

    fn path(&self, videos: &Path) -> PathBuf {
        videos.join(FOLDER).join(format!("{}.mp4", self.0))
    }
}

/// What a zoomed recording says about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Note {
    pub(super) original: Id,
    /// The zooms came by themselves.
    pub(super) auto: bool,
    zooms: Vec<Kept>,
}

/// A zoom, in ticks of the original.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Kept {
    from: u64,
    to: u64,
    depth: f32,
    /// Where it looks, unless it follows the pointer.
    at: Option<(f32, f32)>,
}

impl Note {
    pub(super) fn new(original: Id, auto: bool, zooms: &Zooms) -> Self {
        let kept = |zoom: &Zoom| Kept {
            from: zoom.when.start,
            to: zoom.when.end,
            depth: zoom.depth,
            at: match zoom.aim {
                Aim::Pointer => None,
                Aim::At(spot) => Some((spot.x, spot.y)),
            },
        };
        Self { original, auto, zooms: zooms.all().iter().map(kept).collect() }
    }

    pub(super) fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// `None` for what isn't one, such as where the pointer went.
    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes.starts_with(b"{").then(|| serde_json::from_slice(bytes).ok()).flatten()
    }

    /// The zooms, in an original that's `length` long.
    pub(super) fn zooms(&self, length: u64) -> Zooms {
        let mut zooms = Zooms::new(length);
        for kept in self.zooms.iter().filter(|kept| kept.from < kept.to) {
            let share = |at: f32| if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.5 };
            let aim = kept.at.map_or(Aim::Pointer, |(x, y)| Aim::At(Spot { x: share(x), y: share(y) }));
            zooms.add(kept.from..kept.to, kept.depth, aim);
        }
        zooms
    }
}

/// Where the original of a recording in `videos` is, if it's still there.
pub(super) fn find(videos: &Path, id: &Id) -> Option<PathBuf> {
    Some(id.path(videos)).filter(|path| path.symlink_metadata().is_ok_and(|meta| meta.is_file()))
}

/// Puts `zoomed` in the place of `recording`, which is kept as `id`. When it
/// fails, the recording is where it was.
pub(super) fn replace(recording: &Path, zoomed: &Path, id: &Id) -> io::Result<()> {
    let videos = recording.parent().unwrap_or(Path::new("."));
    let kept = id.path(videos);
    if let Some(folder) = kept.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    // With a second name for it there's no moment without a recording. Not all
    // disks have those.
    if fs::hard_link(recording, &kept).is_err() {
        crate::sys::files::move_file(recording, &kept)?;
    }
    fs::rename(zoomed, recording).inspect_err(|_| {
        let _ = fs::rename(&kept, recording);
        // Two names of one file: renaming does nothing then.
        if recording.exists() {
            let _ = fs::remove_file(&kept);
        }
    })
}

/// Puts the original back in the place of the zoomed `recording`.
pub(super) fn give_back(recording: &Path, id: &Id) -> io::Result<()> {
    let videos = recording.parent().unwrap_or(Path::new("."));
    fs::rename(id.path(videos), recording)
}

/// Deletes it, now that nobody can want it.
pub(super) fn forget(videos: &Path, id: &Id) {
    let _ = fs::remove_file(id.path(videos));
}

/// Deletes those that are old, or that no recording there is made from.
/// `wanted` are the others.
pub(super) fn tidy(videos: &Path, wanted: &HashSet<Id>, now: SystemTime) {
    let folder = videos.join(FOLDER);
    let Ok(files) = fs::read_dir(&folder) else { return };
    let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    for file in files.flatten() {
        let Ok(name) = file.file_name().into_string() else { continue };
        let Some(id) = name.strip_suffix(".mp4").and_then(|id| Id::try_from(id.to_owned()).ok()) else {
            continue;
        };
        // Since it's kept here: how old the recording is doesn't count.
        let Ok(since) = file.metadata().map(|meta| Duration::from_secs(meta.ctime().max(0) as u64)) else {
            continue;
        };
        let most = if wanted.contains(&id) { KEPT } else { ALONE };
        if now.saturating_sub(since) > most {
            forget(videos, &id);
        }
    }
    // Only when it's empty.
    let _ = fs::remove_dir(&folder);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::fmp4::VIDEO_TIMESCALE;

    const S: u64 = VIDEO_TIMESCALE as u64;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn a_note_keeps_the_zooms_and_nothing_else_passes_for_one() {
        let mut zooms = Zooms::new(60 * S);
        assert!(zooms.add(3 * S..8 * S, 1.5, Aim::Pointer));
        assert!(zooms.add(20 * S..25 * S, 2.25, Aim::At(Spot { x: 0.25, y: 0.75 })));
        let note = Note::new(Id::new(), true, &zooms);
        let read = Note::from_bytes(&note.to_bytes()).expect("a note");
        assert_eq!((&read, read.zooms(60 * S)), (&note, zooms));
        assert_eq!(read.zooms(10 * S).all().len(), 1, "it's of a shorter one");

        assert_eq!(Note::from_bytes(&super::super::zoom::Track::default().to_bytes()), None);
        for id in [
            "",
            "../../../etc/passwd",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcde/",
        ] {
            let bytes = format!(r#"{{"original":"{id}","auto":true,"zooms":[]}}"#);
            assert_eq!(Note::from_bytes(bytes.as_bytes()), None, "{id}");
        }
    }

    #[test]
    fn the_original_is_kept_and_comes_back() {
        let videos = tempfile::tempdir().expect("a folder");
        let at = |name: &str| videos.path().join(name);
        fs::write(at("a.mp4"), "as it was").expect("written");
        fs::write(at(".new"), "zoomed").expect("written");
        let id = Id::new();
        assert_eq!(find(videos.path(), &id), None);
        replace(&at("a.mp4"), &at(".new"), &id).expect("replaced");
        assert_eq!((read(&at("a.mp4")).as_str(), at(".new").exists()), ("zoomed", false));
        assert_eq!(read(&find(videos.path(), &id).expect("kept")), "as it was");

        // Zoomed in another way: the original stays the same.
        fs::write(at(".new"), "zoomed again").expect("written");
        fs::rename(at(".new"), at("a.mp4")).expect("renamed");
        give_back(&at("a.mp4"), &id).expect("given back");
        assert_eq!((read(&at("a.mp4")).as_str(), find(videos.path(), &id)), ("as it was", None));
    }

    #[test]
    fn what_can_not_be_replaced_stays() {
        let videos = tempfile::tempdir().expect("a folder");
        let at = |name: &str| videos.path().join(name);
        fs::write(at("a.mp4"), "as it was").expect("written");
        let id = Id::new();
        assert!(replace(&at("a.mp4"), &at(".not there"), &id).is_err());
        assert_eq!((read(&at("a.mp4")).as_str(), find(videos.path(), &id)), ("as it was", None));
        assert!(give_back(&at("a.mp4"), &id).is_err());
        assert_eq!(read(&at("a.mp4")), "as it was");
    }

    #[test]
    fn old_ones_go_and_so_do_those_nobody_needs() {
        let videos = tempfile::tempdir().expect("a folder");
        let folder = videos.path().join(FOLDER);
        fs::create_dir(&folder).expect("a folder");
        let (used, alone) = (Id::new(), Id::new());
        for id in [&used, &alone] {
            fs::write(id.path(videos.path()), "").expect("written");
        }
        fs::write(folder.join("holiday.mp4"), "not ours").expect("written");
        let wanted = HashSet::from([used.clone()]);
        let left = |days: u64| {
            tidy(videos.path(), &wanted, SystemTime::now() + Duration::from_secs(days * 24 * 3600));
            [&used, &alone].map(|id| find(videos.path(), id).is_some())
        };
        assert_eq!((left(6), left(8), left(29)), ([true, true], [true, false], [true, false]));
        assert_eq!(left(31), [false, false]);
        assert!(folder.join("holiday.mp4").exists());
        fs::remove_file(folder.join("holiday.mp4")).expect("deleted");
        left(31);
        assert!(!folder.exists());
    }
}
