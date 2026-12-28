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
    sys::{
        fmp4::{self, Finished},
        picture::Area,
    },
};

use super::{
    camera::Wish,
    floating::Dock,
    pen::COLORS,
    quality::{Format, Level, Shape},
    source::{Part, What},
    stage::Bubble,
    take::reserve_path,
};

const OPTIONS: &str = "recorder.json";
const JOURNAL: &str = "recorder-journal.json";
/// Screens remembered with what they were measured at.
const MOST_MEASURED: usize = 8;

/// How often a screen is measured at most.
const TIMES: u8 = 3;

/// So many recordings in a row that couldn't be kept up with mean it.
const SLOW_TIMES: u8 = 2;

/// The countdowns offered, in seconds.
pub(crate) const COUNTDOWNS: [u8; 4] = [0, 3, 5, 10];

/// What a screen is recorded at by itself, found with one encoder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Measured {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// What the user wanted then.
    #[serde(default)]
    pub(crate) format: Format,
    pub(crate) encoder: String,
    pub(crate) shape: Shape,
    /// How often it was measured.
    #[serde(default)]
    pub(crate) times: u8,
    /// Recordings in a row that had to be slowed down.
    #[serde(default)]
    pub(crate) slow: u8,
}

impl Measured {
    pub(crate) fn new(width: u32, height: u32, format: Format, encoder: String, shape: Shape) -> Self {
        Self { width, height, format, encoder, shape, times: 1, slow: 0 }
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
    pub(crate) what: What,
    /// The part of a screen recorded last.
    pub(crate) part: Option<Part>,
    /// The monitor to record, where the desktop has no dialog for it.
    pub(crate) monitor: Option<Area>,
    pub(crate) microphone: bool,
    /// The sound server's name of the chosen one; `None` is its default.
    pub(crate) microphone_device: Option<String>,
    /// Steady noise is taken out of it.
    pub(crate) less_noise: bool,
    pub(crate) pc_sound: bool,
    pub(crate) pointer: bool,
    /// Shows where it's clicked.
    pub(crate) clicks: bool,
    /// Recordings are zoomed in where it was clicked.
    pub(crate) auto_zoom: bool,
    /// The controls stay in front while something is recorded.
    pub(crate) bar: bool,
    /// The edge of the screen they're at, and how far along it, from 0 to 1.
    pub(crate) bar_at: Dock,
    /// Notifications are hidden while they'd be in the video.
    pub(crate) quiet: bool,
    /// The camera over what's recorded.
    pub(crate) camera: bool,
    /// The chosen one; `None` is the first there is.
    pub(crate) camera_device: Option<String>,
    /// It's shown as in a mirror.
    pub(crate) mirrored: bool,
    pub(crate) bubble: Bubble,
    /// Which colour is drawn with.
    pub(crate) pen: u8,
    /// How large the speaker's notes are, and how fast they roll by.
    pub(crate) notes_size: u8,
    pub(crate) notes_speed: u8,
    pub(crate) countdown: u8,
    /// The shorter side to record at; `None` picks what this PC keeps up with.
    pub(crate) side: Option<u32>,
    pub(crate) fps: Option<u32>,
    pub(crate) level: Level,
    pub(crate) format: Format,
    pub(crate) measured: Vec<Measured>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            what: What::default(),
            part: None,
            monitor: None,
            microphone: true,
            microphone_device: None,
            less_noise: true,
            pc_sound: true,
            pointer: true,
            clicks: false,
            auto_zoom: true,
            bar: true,
            bar_at: Dock::default(),
            quiet: true,
            camera: false,
            camera_device: None,
            mirrored: false,
            bubble: Bubble::default(),
            pen: 0,
            notes_size: 20,
            notes_speed: 0,
            countdown: 3,
            side: None,
            fps: None,
            level: Level::default(),
            format: Format::default(),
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
        options.pen = options.pen.min(COLORS - 1);
        options
    }

    /// The camera these need, if they need one. Alone in the picture it's to
    /// be larger.
    pub(crate) fn wish(&self) -> Option<Wish> {
        let alone = self.what == What::Camera;
        let id = self.camera_device.clone();
        (alone || self.camera).then_some(Wish { id, height: if alone { 1080 } else { 720 } })
    }

    pub(crate) fn save(&self, folder: &Path) -> io::Result<()> {
        atomic_file::write_json(&folder.join(OPTIONS), self)
    }

    pub(crate) fn measured_for(&self, width: u32, height: u32) -> Option<&Measured> {
        self.measured.iter().find(|m| (m.width, m.height, m.format) == (width, height, self.format))
    }

    /// Keeps the best shape found with the same encoder.
    pub(crate) fn remember(&mut self, mut measured: Measured) {
        let before = self.measured_for(measured.width, measured.height);
        if let Some(before) = before.filter(|b| b.encoder == measured.encoder) {
            measured.times = before.times.saturating_add(1);
            measured.slow = before.slow;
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
        let format = self.format;
        self.measured.retain(|m| (m.width, m.height, m.format) != (width, height, format));
    }

    /// A recording of this screen is over that did, or didn't, have to be
    /// `slowed` down. After two in a row the next one begins with less.
    pub(crate) fn lived_through(&mut self, width: u32, height: u32, slowed: bool) {
        let format = self.format;
        let same = |m: &&mut Measured| (m.width, m.height, m.format) == (width, height, format);
        let Some(measured) = self.measured.iter_mut().find(same) else { return };
        measured.slow = if slowed { measured.slow + 1 } else { 0 };
        if measured.slow >= SLOW_TIMES {
            measured.shape = measured.shape.easier(width, height);
            measured.times = TIMES;
            measured.slow = 0;
        }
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
        let shape = Shape::new(1920, 1080, 60);
        for width in 1..=10 {
            let encoder = "test".to_owned();
            options.remember(Measured::new(width, 9, Format::Automatic, encoder, shape));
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
    fn a_camera_is_wished_for_only_when_its_seen() {
        let mut options = Options::default();
        assert_eq!(options.wish(), None);
        options.camera = true;
        let height = |options: &Options| options.wish().map(|wish| wish.height);
        assert_eq!(height(&options), Some(720));
        (options.camera, options.what) = (false, What::Camera);
        assert_eq!(height(&options), Some(1080), "it's all there is in the picture");
    }

    #[test]
    fn a_pc_that_was_busy_once_is_measured_again() {
        let shape = |width, height, fps| Shape::new(width, height, fps);
        let mut options = Options::default();
        let mut found = |encoder: &str, shape| {
            options.remember(Measured::new(1600, 900, Format::Automatic, encoder.into(), shape));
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
    fn what_cant_be_kept_up_with_twice_isnt_tried_again() {
        let mut options = Options::default();
        let format = Format::Automatic;
        options.remember(Measured::new(1920, 1080, format, "a".into(), Shape::new(1920, 1080, 60)));
        let mut over = |slowed| {
            options.lived_through(1920, 1080, slowed);
            let kept = options.measured_for(1920, 1080).expect("it's there");
            assert!(kept.stands());
            (kept.shape.height, kept.shape.fps)
        };
        assert_eq!(over(true), (1080, 60));
        assert_eq!(over(false), (1080, 60), "it was only busy");
        assert_eq!(over(true), (1080, 60));
        assert_eq!(over(true), (1080, 30));
        assert_eq!((over(true), over(true)), ((1080, 30), (720, 30)));
        options.format = Format::Hevc;
        assert!(options.measured_for(1920, 1080).is_none(), "that's another question");
        options.lived_through(1920, 1080, true);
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
