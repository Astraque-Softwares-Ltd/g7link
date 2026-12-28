// SPDX-License-Identifier: GPL-3.0-or-later
use std::os::unix::fs::PermissionsExt;

use crate::sys::fmp4::read::Reader;

use super::super::{
    camera::Eye,
    fakes::{FakeEncoder, FakeScreen, HEIGHT, WIDTH, plain_picture},
    quality::Shape,
    source::Source,
    timeline::BLOCK_US,
};
use super::*;

const START: u64 = 1_000_000;

/// Runs `Pictures` over a simulated stretch of time, a look every 5 ms.
struct Simulation {
    pictures: Pictures,
    timeline: Mutex<Timeline>,
    shown: Vec<(u64, bool)>,
    now: u64,
    /// How long reading and encoding a picture take.
    costs: (u64, u64),
    rates: Vec<u32>,
}

impl Simulation {
    fn new(fps: u32, behind: bool) -> Self {
        let encoder = Box::new(FakeEncoder { behind, ..FakeEncoder::default() });
        let shape = Shape { width: 2, height: 2, fps, codec: Codec::H264 };
        let pictures = Pictures::new(encoder, &shape, Some(vec![7; 6]), None);
        let timeline = Mutex::default();
        Self { pictures, timeline, shown: Vec::new(), now: START, costs: (0, 0), rates: Vec::new() }
    }

    /// `every` is how often the screen changes, in microseconds.
    fn run(&mut self, for_us: u64, every: Option<u64>) {
        let until = self.now + for_us;
        while self.now < until {
            if let Some(every) = every
                && self.now / every != (self.now - 5_000) / every
            {
                let took_us = self.costs.0;
                self.pictures.take(Frame { nv12: vec![1; 6], at_us: self.now - 2_000, took_us });
            }
            let before = self.pictures.encoded;
            let shown = &mut self.shown;
            self.pictures
                .step(self.now, &self.timeline, &mut |piece| {
                    if let Piece::Picture { time_us, keyframe, .. } = piece {
                        shown.push((time_us, keyframe));
                    }
                })
                .expect("nothing fails here");
            if self.pictures.encoded != before {
                self.rates.extend(self.pictures.worked(self.costs.1, self.now));
            }
            self.now += 5_000;
        }
    }

    fn forward(&self) -> bool {
        self.shown.is_sorted_by(|a, b| a.0 < b.0)
    }
}

#[test]
fn a_busy_screen_is_recorded_at_the_rate_chosen() {
    for (fps, every) in [(30, 6_944), (60, 6_944), (30, 16_667), (60, 16_667), (30, 33_333)] {
        let mut simulation = Simulation::new(fps, false);
        lock(&simulation.timeline).start(START);
        simulation.run(4_000_000, Some(every));
        let expected = 4 * fps as usize;
        let count = simulation.shown.len();
        assert!(simulation.forward());
        assert!(count.abs_diff(expected) <= expected / 10, "{count} of {expected} at {fps}, {every}");
    }
}

#[test]
fn reading_the_screen_counts_only_while_recording() {
    let mut simulation = Simulation::new(60, false);
    simulation.costs = (10_000, 5_000);
    simulation.run(5_000_000, Some(16_667));
    lock(&simulation.timeline).start(simulation.now);
    simulation.run(6_000_000, Some(16_667));
    lock(&simulation.timeline).pause(simulation.now);
    simulation.run(5_000_000, Some(16_667));
    lock(&simulation.timeline).resume(simulation.now);
    simulation.run(6_000_000, Some(16_667));
    assert!(simulation.rates.is_empty(), "it keeps up: {:?}", simulation.rates);
    simulation.costs = (25_000, 5_000);
    simulation.run(6_000_000, Some(16_667));
    assert_eq!(simulation.rates.first(), Some(&30));
}

#[test]
fn a_still_screen_is_there_from_the_first_moment_and_costs_little() {
    let mut simulation = Simulation::new(60, false);
    simulation.run(100_000, None);
    assert!(simulation.shown.is_empty(), "not recording yet");
    lock(&simulation.timeline).start(simulation.now);
    simulation.run(3_000_000, None);
    assert_eq!(simulation.shown[0], (0, true));
    assert_eq!(simulation.shown.len(), 6, "twice a second");
    assert!(simulation.forward());
}

#[test]
fn a_face_moves_on_a_screen_that_stands_still() {
    let eye = Eye::for_tests();
    let mut simulation = Simulation::new(60, false);
    simulation.pictures.latest = Some(Frame { nv12: vec![7; 64 * 64 * 3 / 2], at_us: 0, took_us: 0 });
    simulation.pictures.stage = Some(Stage::new(Arc::clone(&eye), Arc::default(), (64, 64)));
    lock(&simulation.timeline).start(simulation.now);
    simulation.run(1_000_000, None);
    assert_eq!(simulation.shown.len(), 2, "the camera sent nothing yet");
    for _ in 0..30 {
        eye.show_for_tests(plain_picture((64, 48), [200; 3], simulation.now - 1_000));
        simulation.run(35_000, None);
    }
    assert_eq!(simulation.shown.len(), 32);
    assert!(simulation.forward());
    // While it's paused it isn't even drawn.
    lock(&simulation.timeline).pause(simulation.now);
    eye.show_for_tests(plain_picture((64, 48), [200; 3], simulation.now + 9_000));
    simulation.run(100_000, None);
    assert_eq!(simulation.shown.len(), 32);
}

#[test]
fn a_pause_shows_nothing_and_the_time_goes_on_after_it() {
    let mut simulation = Simulation::new(30, false);
    lock(&simulation.timeline).start(START);
    simulation.run(1_000_000, Some(16_667));
    lock(&simulation.timeline).pause(simulation.now);
    let before = simulation.shown.len();
    simulation.run(5_000_000, Some(16_667));
    assert!(simulation.shown.len() <= before + 1, "at most what came before the pause");
    let before = simulation.shown.len();
    lock(&simulation.timeline).resume(simulation.now);
    simulation.run(1_000_000, Some(16_667));
    let (time, keyframe) = simulation.shown[before];
    assert!(keyframe, "a new scene can be sought to");
    assert!((1_000_000..1_050_000).contains(&time), "{time}");
    assert!(simulation.forward());
    assert!(simulation.shown.last().is_some_and(|(time, _)| *time < 2_000_000));
}

#[test]
fn the_recorders_own_windows_are_not_in_the_picture() {
    let mut simulation = Simulation::new(30, false);
    let begin = |simulation: &Simulation, how: fn(&mut Timeline, u64)| {
        let mut timeline = lock(&simulation.timeline);
        how(&mut timeline, simulation.now);
        timeline.hide(simulation.now + 2_000_000);
        timeline.clear(simulation.now, 400_000);
        // They went the first time.
        timeline.clear(simulation.now + 100_000, 400_000);
    };
    begin(&simulation, Timeline::start);
    simulation.run(395_000, Some(16_667));
    assert!(simulation.shown.is_empty(), "the countdown may still be there");
    simulation.run(605_000, Some(16_667));
    assert_eq!(simulation.shown[0], (0, true), "the first one stands for the time before it");
    assert!((395_000..450_000).contains(&simulation.shown[1].0), "{:?}", simulation.shown[1]);

    lock(&simulation.timeline).pause(simulation.now);
    simulation.run(1_000_000, Some(16_667));
    let before = simulation.shown.len();
    begin(&simulation, Timeline::resume);
    simulation.run(395_000, Some(16_667));
    assert_eq!(simulation.shown.len(), before);
    simulation.run(605_000, Some(16_667));
    assert_eq!(simulation.shown[before], (1_000_000, true));
    assert!(simulation.forward());
}

#[test]
fn a_picture_from_before_the_windows_were_gone_is_not_the_first_one() {
    let shows_at = |pictures: &[(u64, u64)], took_us: u64, closed: Option<u64>| {
        let mut timeline = Timeline::default();
        timeline.start(0);
        timeline.hide(2_000_000);
        // Every 5 ms: the newest of `pictures` that has been read by then.
        (0..=400).map(|n| n * 5_000).find(|&now| {
            if closed.is_some_and(|at| now >= at) {
                timeline.clear(now, 400_000);
            }
            let newest = pictures.iter().rev().find(|(_, read)| *read <= now);
            timeline.shows(now, newest.map_or(0, |(at, _)| *at), took_us)
        })
    };
    // Reading takes half a second: the one from 300 ms is read at 800.
    let slow = [(0, 100_000), (300_000, 800_000), (800_000, 1_300_000)];
    assert_eq!(shows_at(&slow, 500_000, Some(50_000)), Some(1_300_000));
    // Nothing moves once the windows are gone.
    assert_eq!(shows_at(&[(0, 0), (150_000, 155_000)], 5_000, Some(50_000)), Some(460_000));
    // They were on a screen that isn't recorded, or nobody says they're closed.
    assert_eq!(shows_at(&[(0, 0)], 5_000, Some(50_000)), Some(2_000_000));
    assert_eq!(shows_at(&[(0, 0), (900_000, 905_000)], 5_000, None), Some(2_000_000));
}

#[test]
fn a_recording_that_ends_at_once_has_a_picture() {
    let mut simulation = Simulation::new(30, false);
    lock(&simulation.timeline).start(simulation.now);
    lock(&simulation.timeline).hide(simulation.now + 2_000_000);
    simulation.run(300_000, Some(16_667));
    lock(&simulation.timeline).stop(simulation.now);
    simulation.run(5_000, None);
    assert_eq!(simulation.shown, [(0, true)]);
}

#[test]
fn the_last_change_before_the_end_is_kept() {
    let mut simulation = Simulation::new(30, false);
    lock(&simulation.timeline).start(START);
    simulation.run(1_000_000, None);
    let before = simulation.shown.len();
    // Too soon after another to be encoded at once, and then it's over.
    let at_us = simulation.now - 1_000;
    simulation.pictures.due_us = 9_000_000;
    simulation.pictures.take(Frame { nv12: vec![9; 6], at_us, took_us: 0 });
    lock(&simulation.timeline).stop(simulation.now);
    simulation.now += 50_000;
    simulation.run(20_000, None);
    assert_eq!(simulation.shown.len(), before + 1);
    assert_eq!(simulation.shown[before].0, at_us - START);
}

#[test]
fn an_encoder_that_runs_behind_keeps_each_pictures_time() {
    let mut simulation = Simulation::new(30, true);
    lock(&simulation.timeline).start(START);
    simulation.run(2_000_000, None);
    let (mut late, behind) = (Simulation::new(30, false), simulation.shown);
    lock(&late.timeline).start(START);
    late.run(2_000_000, None);
    assert_eq!(behind, late.shown[..late.shown.len() - 1], "all but the one it still holds");
}

fn parts(folder: &Path, screen: &FakeScreen, encoder: FakeEncoder, on_fault: OnFault) -> Parts {
    Parts {
        path: folder.join("a.mp4"),
        recipe: Recipe { shape: Shape::new(WIDTH, HEIGHT, 60), bitrate: 500_000 },
        encoder: Box::new(move || Ok(Box::new(encoder))),
        slot: screen.slot(),
        latest: Some(vec![0; 6]),
        stage: None,
        voices: Vec::new(),
        on_fault,
    }
}

fn no_faults() -> OnFault {
    Arc::new(|fault| panic!("nothing goes wrong here: {fault:?}"))
}

#[test]
fn a_recording_is_as_long_as_it_was_recorded() {
    let folder = tempfile::tempdir().expect("a folder");
    let screen = FakeScreen::new(Duration::from_millis(10));
    let mut take =
        Take::start(parts(folder.path(), &screen, FakeEncoder::default(), no_faults())).expect("it starts");
    let path = folder.path().join("a.mp4");
    let mode = fs::metadata(&path).expect("it's there").permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "nobody else may read it");
    std::thread::sleep(Duration::from_millis(60));
    take.begin(Duration::ZERO);
    std::thread::sleep(Duration::from_millis(300));
    take.pause();
    std::thread::sleep(Duration::from_millis(200));
    take.resume(Duration::ZERO);
    std::thread::sleep(Duration::from_millis(200));
    take.stop();
    let recorded = take.recorded();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(take.recorded(), recorded, "nothing after the stop");
    let ended = take.end(true);
    assert!(ended.latest.is_some());
    let file = ended.file.expect("saved").expect("kept");
    assert!((490..700).contains(&recorded.as_millis()), "{recorded:?}");
    assert!(file.duration.abs_diff(recorded) <= Duration::from_micros(BLOCK_US), "{:?}", file.duration);
    let reader = Reader::open(&path).expect("it reads back");
    let times: Vec<u64> = reader.pictures.samples.iter().map(|s| s.time).collect();
    assert!(times.is_sorted_by(|a, b| a < b) && times[0] == 0 && times.len() > 15, "{times:?}");
    let files: Vec<_> = fs::read_dir(folder.path()).expect("the folder").flatten().collect();
    assert_eq!(files.len(), 1, "the reserve is gone: {files:?}");
}

#[test]
fn thrown_away_means_gone() {
    let folder = tempfile::tempdir().expect("a folder");
    let screen = FakeScreen::new(Duration::from_millis(10));
    let mut take =
        Take::start(parts(folder.path(), &screen, FakeEncoder::default(), no_faults())).expect("it starts");
    take.begin(Duration::ZERO);
    std::thread::sleep(Duration::from_millis(80));
    assert!(matches!(take.end(false).file, Ok(None)));
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 0);
}

#[test]
fn what_was_recorded_before_a_failure_is_saved() {
    let folder = tempfile::tempdir().expect("a folder");
    let screen = FakeScreen::new(Duration::from_millis(10));
    let (told, faults) = std::sync::mpsc::channel();
    let on_fault: OnFault = Arc::new(move |fault| {
        let _ = told.send(fault);
    });
    let encoder = FakeEncoder { breaks_at: Some(10), ..FakeEncoder::default() };
    let mut take = Take::start(parts(folder.path(), &screen, encoder, on_fault)).expect("it starts");
    take.begin(Duration::ZERO);
    let fault = faults.recv_timeout(Duration::from_secs(5)).expect("it's told");
    assert_eq!(fault, Fault::Failed("the encoder broke".into()));
    let file = take.end(true).file.expect("saved").expect("kept");
    assert!(file.duration > Duration::from_millis(100));
    assert_eq!(Reader::open(&file.path).expect("it reads back").pictures.samples.len(), 10);
}

#[test]
fn without_an_encoder_nothing_is_left() {
    let folder = tempfile::tempdir().expect("a folder");
    let screen = FakeScreen::new(Duration::from_millis(10));
    let mut parts = parts(folder.path(), &screen, FakeEncoder::default(), no_faults());
    parts.encoder = Box::new(|| Err("none here".into()));
    assert!(matches!(Take::start(parts), Err(Fault::Failed(error)) if error == "none here"));
    assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 0);
}

/// Every keyframe names the parameter sets the file began with: a player
/// reads them once. Nothing to check on a computer without an encoder.
#[test]
fn a_real_encoder_makes_one_readable_file() {
    let folder = tempfile::tempdir().expect("a folder");
    let screen = FakeScreen::new(Duration::from_millis(10));
    let mut parts = parts(folder.path(), &screen, FakeEncoder::default(), no_faults());
    parts.recipe.shape.fps = 30;
    parts.encoder = screen_encoder(parts.recipe, |_| {});
    parts.latest = None;
    let Ok(mut take) = Take::start(parts) else { return };
    take.begin(Duration::ZERO);
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(150));
        take.pause();
        std::thread::sleep(Duration::from_millis(30));
        take.resume(Duration::ZERO);
    }
    std::thread::sleep(Duration::from_millis(100));
    let file = take.end(true).file.expect("saved").expect("kept");
    let reader = Reader::open(&file.path).expect("it reads back");
    let keyframes = reader.pictures.samples.iter().filter(|s| s.keyframe).count();
    assert!(keyframes >= 4, "one for each stretch: {keyframes}");
    assert!(reader.pictures.samples.len() > 10);
}
