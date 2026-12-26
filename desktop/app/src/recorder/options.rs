// SPDX-License-Identifier: GPL-3.0-or-later
//! What the recorder keeps between recordings: the user's choices, what this
//! computer was measured to keep up with, and which files a crash would leave
//! unfinished.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    atomic_file,
    sys::fmp4::{self, Finished},
};

use super::{
    quality::{Level, Shape},
    take::reserve_path,
};

const OPTIONS: &str = "recorder.json";
const JOURNAL: &str = "recorder-journal.json";
/// Screens remembered with what they were measured at.
const MOST_MEASURED: usize = 8;

/// How often a screen is measured at most.
const TIMES: u8 = 3;

/// The countdowns offered, in seconds.
pub(crate) const COUNTDOWNS: [u8; 4] = [0, 3, 5, 10];

/// What a screen is recorded at by itself, found with one encoder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Measured {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) encoder: String,
    pub(crate) shape: Shape,
    /// How often it was measured.
    #[serde(default)]
    pub(crate) times: u8,
}

impl Measured {
    pub(crate) fn new(width: u32, height: u32, encoder: String, shape: Shape) -> Self {
        Self { width, height, encoder, shape, times: 1 }
    }

    /// Less than the best is measured again the next few times: the computer
    /// may only have been busy.
    pub(crate) fn stands(&self) -> bool {
        self.times >= TIMES || self.shape.rank() >= Shape::best(self.width, self.height).rank()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub(crate) microphone: bool,
    pub(crate) pc_sound: bool,
    pub(crate) pointer: bool,
    pub(crate) countdown: u8,
    /// The shorter side to record at; `None` picks what this PC keeps up with.
    pub(crate) side: Option<u32>,
    pub(crate) fps: Option<u32>,
    pub(crate) level: Level,
    pub(crate) measured: Vec<Measured>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            microphone: true,
            pc_sound: true,
            pointer: true,
            countdown: 3,
            side: None,
            fps: None,
            level: Level::default(),
            measured: Vec::new(),
        }
    }
}

impl Options {
    pub(crate) fn load(folder: &Path) -> Options {
        let mut options: Options = atomic_file::read_json(&folder.join(OPTIONS));
        if !COUNTDOWNS.contains(&options.countdown) {
            options.countdown = Options::default().countdown;
        }
        options
    }

    pub(crate) fn save(&self, folder: &Path) -> io::Result<()> {
        atomic_file::write_json(&folder.join(OPTIONS), self)
    }

    pub(crate) fn measured_for(&self, width: u32, height: u32) -> Option<&Measured> {
        self.measured.iter().find(|m| (m.width, m.height) == (width, height))
    }

    /// Keeps the best shape found with the same encoder.
    pub(crate) fn remember(&mut self, mut measured: Measured) {
        let before = self.measured_for(measured.width, measured.height);
        if let Some(before) = before.filter(|b| b.encoder == measured.encoder) {
            measured.times = before.times.saturating_add(1);
            if before.shape.rank() > measured.shape.rank() {
                measured.shape = before.shape;
            }
        }
        self.forget(measured.width, measured.height);
        self.measured.push(measured);
        if self.measured.len() > MOST_MEASURED {
            self.measured.remove(0);
        }
    }

    /// The screen is measured again the next time.
    pub(crate) fn forget(&mut self, width: u32, height: u32) {
        self.measured.retain(|m| (m.width, m.height) != (width, height));
    }
}

/// The recordings that aren't finished yet, for the next start to finish
/// should this one be cut short.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Journal {
    unfinished: Vec<PathBuf>,
}

/// Notes that `recording` is about to be made.
pub(crate) fn note(folder: &Path, recording: &Path) -> io::Result<()> {
    let path = folder.join(JOURNAL);
    let mut journal: Journal = atomic_file::read_json(&path);
    journal.unfinished.push(recording.to_path_buf());
    atomic_file::write_json(&path, &journal)
}

/// `recording` is finished, or gone.
pub(crate) fn strike(folder: &Path, recording: &Path) {
    let path = folder.join(JOURNAL);
    let mut journal: Journal = atomic_file::read_json(&path);
    journal.unfinished.retain(|p| p != recording);
    if let Err(error) = atomic_file::write_json(&path, &journal) {
        tracing::warn!(%error, "can't note that a recording is finished");
    }
}

/// Finishes the recordings a crash cut short. Never while one is being made.
pub(crate) fn recover(folder: &Path) -> Vec<Finished> {
    let path = folder.join(JOURNAL);
    if !path.exists() {
        return Vec::new();
    }
    let journal: Journal = atomic_file::read_json(&path);
    let mut recovered = Vec::new();
    let mut later = Vec::new();
    for recording in journal.unfinished {
        let found = fmp4::recover(&recording);
        if let Err(error) = &found
            && error.kind() == io::ErrorKind::WouldBlock
        {
            // Another G7 Link is making it now.
            later.push(recording);
            continue;
        }
        if let Some(reserve) = reserve_path(&recording) {
            let _ = fs::remove_file(reserve);
        }
        match found {
            Ok(Some(finished)) => recovered.push(finished),
            Ok(None) => {}
            // Moved, deleted, or nothing in it: nothing to do now or later.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData
                ) => {}
            Err(error) => {
                // A disk that isn't there or is full now may be all right later.
                tracing::warn!(%error, "can't finish an interrupted recording yet");
                later.push(recording);
            }
        }
    }
    if let Err(error) = atomic_file::write_json(&path, &Journal { unfinished: later }) {
        tracing::warn!(%error, "can't write the recorder's journal");
    }
    recovered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_kept_and_old_files_stay_readable() {
        let folder = tempfile::tempdir().expect("a folder");
        assert_eq!(Options::load(folder.path()), Options::default());
        let mut options = Options { microphone: false, side: Some(1080), ..Options::default() };
        let shape = Shape { width: 1920, height: 1080, fps: 60 };
        for width in 1..=10 {
            let encoder = "test".to_owned();
            options.remember(Measured::new(width, 9, encoder, shape));
        }
        assert_eq!(options.measured.len(), MOST_MEASURED);
        assert!(options.measured_for(1, 9).is_none() && options.measured_for(10, 9).is_some());
        options.save(folder.path()).expect("saved");
        assert_eq!(Options::load(folder.path()), options);

        let path = folder.path().join(OPTIONS);
        fs::write(&path, r#"{"microphone":false,"countdown":77,"later":[1]}"#).expect("written");
        let options = Options::load(folder.path());
        assert!(!options.microphone && options.pc_sound);
        assert_eq!(options.countdown, 3, "not a countdown there is");
    }

    #[test]
    fn a_pc_that_was_busy_once_is_measured_again() {
        let shape = |width, height, fps| Shape { width, height, fps };
        let mut options = Options::default();
        let mut found = |encoder: &str, shape| {
            options.remember(Measured::new(1600, 900, encoder.into(), shape));
            let kept = options.measured_for(1600, 900).expect("it's there");
            (kept.shape, kept.stands())
        };
        let (small, medium) = (shape(1280, 720, 30), shape(1600, 900, 30));
        assert_eq!(found("a", small), (small, false));
        assert_eq!(found("a", medium), (medium, false));
        assert_eq!(found("a", small), (medium, true), "the best of three");
        assert_eq!(found("b", small), (small, false), "another encoder begins anew");
        assert_eq!(found("b", shape(1600, 900, 60)), (shape(1600, 900, 60), true), "there's no better one");
    }

    #[test]
    fn whats_left_of_a_crash_is_cleared_once() {
        let folder = tempfile::tempdir().expect("a folder");
        assert!(recover(folder.path()).is_empty());
        let (done, foreign) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
        note(folder.path(), &done).expect("noted");
        note(folder.path(), &foreign).expect("noted");
        note(folder.path(), &folder.path().join("deleted.mp4")).expect("noted");
        strike(folder.path(), &done);
        fs::write(&foreign, b"not a recording").expect("written");
        let reserve = reserve_path(&foreign).expect("a name");
        fs::write(&reserve, b"space").expect("written");
        assert!(recover(folder.path()).is_empty());
        assert!(!reserve.exists());
        assert_eq!(fs::read(&foreign).expect("still there"), b"not a recording");
        let journal: Journal = atomic_file::read_json(&folder.path().join(JOURNAL));
        assert!(journal.unfinished.is_empty());
    }

    #[test]
    fn a_recording_someone_still_makes_is_left_alone() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("now.mp4");
        note(folder.path(), &path).expect("noted");
        let video = fmp4::VideoTrack { codec: fmp4::VideoCodec::H264, width: 64, height: 64 };
        let writer = fmp4::HybridWriter::create(&path, video, None).expect("created");
        let reserve = reserve_path(&path).expect("a name");
        fs::write(&reserve, b"space").expect("written");
        assert!(recover(folder.path()).is_empty());
        let unfinished = || atomic_file::read_json::<Journal>(&folder.path().join(JOURNAL)).unfinished;
        assert!(reserve.exists() && unfinished() == [path.clone()]);
        drop(writer);
        assert!(recover(folder.path()).is_empty(), "there's no picture in it");
        assert!(!reserve.exists() && unfinished().is_empty());
    }
}
