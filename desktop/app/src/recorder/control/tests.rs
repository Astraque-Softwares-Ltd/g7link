// SPDX-License-Identifier: GPL-3.0-or-later
use std::{
    fs,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::channel,
    },
    thread::JoinHandle,
};

use super::super::{
    camera::On,
    fakes::{FakeEncoder, FakeScreen, HEIGHT, WIDTH, plain_picture},
    quality::Shape,
    sound::lock,
};
use super::*;

const PLENTY: u64 = 100 << 30;

/// A fake screen's two flags.
type Flags = (Arc<AtomicBool>, Arc<AtomicBool>);

/// What a test sees and turns.
#[derive(Clone)]
struct Knobs {
    locked: Arc<AtomicBool>,
    free: Arc<AtomicU64>,
    views: Arc<Mutex<Vec<View>>>,
    noted: Arc<Mutex<Vec<PathBuf>>>,
    /// Stops the screen, and whether it may still be seen.
    screen: Arc<Mutex<Option<Flags>>>,
}

struct FakeDesk {
    knobs: Knobs,
    folder: PathBuf,
    refuses: Option<PcCaptureError>,
    camera: Option<Over>,
    no_encoder: bool,
    /// The encoder fails at this picture.
    breaks_at: Option<usize>,
    /// What a picture takes to encode, and to read off the screen.
    takes: Duration,
    reading: Duration,
    files: u32,
}

impl Desk for FakeDesk {
    fn open(&mut self) -> Result<Opened, Refusal> {
        if let Some(error) = self.refuses.take() {
            return Err(error.into());
        }
        let screen = FakeScreen::slow(self.reading.max(Duration::from_millis(8)), self.reading);
        *lock(&self.knobs.screen) = Some((screen.plug(), Arc::clone(&screen.allowed)));
        let (no_encoder, breaks_at, takes) = (self.no_encoder, self.breaks_at, self.takes);
        Ok(Opened {
            source: Box::new(screen),
            recipe: Recipe { shape: Shape::new(WIDTH, HEIGHT, 60), bitrate: 8_000_000 },
            bitrate: 8_000_000,
            encoder: Box::new(move || {
                Box::new(move || match no_encoder {
                    true => Err("none here".into()),
                    false => Ok(Box::new(FakeEncoder { breaks_at, takes, ..FakeEncoder::default() })),
                })
            }),
            ears: None,
            camera: self.camera.take(),
            filmed: false,
            apart: false,
        })
    }

    fn locked(&self) -> bool {
        self.knobs.locked.load(Ordering::Relaxed)
    }

    fn free(&self) -> Option<u64> {
        Some(self.knobs.free.load(Ordering::Relaxed))
    }

    fn new_file(&mut self) -> io::Result<PathBuf> {
        self.files += 1;
        let path = self.folder.join(format!("{}.mp4", self.files));
        lock(&self.knobs.noted).push(path.clone());
        Ok(path)
    }

    fn finished(&mut self, path: &Path) {
        lock(&self.knobs.noted).retain(|p| p != path);
    }

    fn show(&mut self, view: &View) {
        lock(&self.knobs.views).push(view.clone());
    }
}

struct Running {
    knobs: Knobs,
    commands: Sender<Command>,
    session: JoinHandle<Outcome>,
    folder: tempfile::TempDir,
}

fn start(countdown: u8, change: impl FnOnce(&mut FakeDesk)) -> Running {
    let folder = tempfile::tempdir().expect("a folder");
    let knobs = Knobs {
        locked: Arc::default(),
        free: Arc::new(AtomicU64::new(PLENTY)),
        views: Arc::default(),
        noted: Arc::default(),
        screen: Arc::default(),
    };
    let mut desk = FakeDesk {
        knobs: knobs.clone(),
        folder: folder.path().to_path_buf(),
        refuses: None,
        camera: None,
        no_encoder: false,
        breaks_at: None,
        takes: Duration::ZERO,
        reading: Duration::ZERO,
        files: 0,
    };
    change(&mut desk);
    let (commands, received) = channel();
    let sender = commands.clone();
    let pace = Pace { countdown, second: Duration::from_millis(40), settle: Duration::from_millis(10) };
    let session = std::thread::spawn(move || run(&mut desk, pace, sender, &received));
    Running { knobs, commands, session, folder }
}

impl Running {
    fn send(&self, command: Command) {
        self.commands.send(command).expect("it's running");
    }

    fn wait_for(&self, phase: Phase) {
        let began = Instant::now();
        while lock(&self.knobs.views).last().map(|v| v.phase) != Some(phase) {
            assert!(began.elapsed() < Duration::from_secs(5), "never {phase:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_until(&self, seen: impl Fn(&View) -> bool) {
        let began = Instant::now();
        while !lock(&self.knobs.views).last().is_some_and(&seen) {
            assert!(began.elapsed() < Duration::from_secs(5), "{:?}", lock(&self.knobs.views).last());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn phases(&self) -> Vec<Phase> {
        let mut phases: Vec<Phase> = lock(&self.knobs.views).iter().map(|v| v.phase).collect();
        phases.dedup();
        phases
    }

    /// Waits for the end, and checks that nothing is left behind.
    fn end(self) -> (Outcome, usize) {
        let outcome = self.session.join().expect("it ends");
        assert!(lock(&self.knobs.noted).is_empty(), "every file is accounted for");
        (outcome, fs::read_dir(self.folder.path()).expect("the folder").count())
    }
}

fn after(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[test]
fn counts_down_records_and_saves() {
    let running = start(2, |_| {});
    running.wait_for(Phase::Recording);
    after(200);
    running.send(Command::Stop);
    running.wait_for(Phase::Idle);
    use Phase::{Arming, Countdown, Idle, Recording, Saving};
    assert_eq!(running.phases(), [Arming, Countdown(2), Countdown(1), Recording, Saving, Idle]);
    let (outcome, files) = running.end();
    let Outcome::Saved { file, why } = outcome else { panic!("{outcome:?}") };
    assert_eq!((why, files), (Why::Asked, 1));
    assert!((150..400).contains(&file.duration.as_millis()), "{:?}", file.duration);
}

#[test]
fn a_lock_pauses_and_the_user_goes_on_when_back() {
    let running = start(0, |_| {});
    running.wait_for(Phase::Recording);
    after(60);
    running.knobs.locked.store(true, Ordering::Relaxed);
    running.wait_for(Phase::Paused { locked: true });
    running.knobs.locked.store(false, Ordering::Relaxed);
    after(120);
    running.wait_for(Phase::Paused { locked: true });
    let paused = lock(&running.knobs.views).last().map(|v| v.recorded_secs);
    assert_eq!(paused, Some(0));
    running.send(Command::Resume);
    running.wait_for(Phase::Recording);
    after(60);
    running.send(Command::Stop);
    let (outcome, files) = running.end();
    let Outcome::Saved { file, .. } = outcome else { panic!("{outcome:?}") };
    assert_eq!(files, 1);
    assert!(file.duration < Duration::from_millis(400), "without the pause: {:?}", file.duration);
}

#[test]
fn the_camera_may_go_and_come_back_while_it_records() {
    let (on, scene) = (On::for_tests(), Arc::new(Mutex::new(Scene::default())));
    let eye = Arc::clone(on.eye());
    let running = start(0, |desk| desk.camera = Some(Over { on, scene: Arc::clone(&scene) }));
    running.wait_for(Phase::Recording);
    running.wait_until(|view| view.camera == Some(Shown::Bubble) && !view.unseen);
    let picture = || plain_picture((64, 48), [9; 3], crate::pc_mirror::monotonic_us());
    eye.show_for_tests(picture());
    running.send(Command::Show(Shown::Whole));
    running.wait_until(|view| view.camera == Some(Shown::Whole));
    let bubble = Bubble { x: 1.0, ..Bubble::default() };
    running.send(Command::Move(bubble));
    eye.end_for_tests();
    running.wait_until(|view| view.unseen);
    assert_eq!(*lock(&scene), Scene { shown: Shown::Whole, bubble });
    eye.show_for_tests(picture());
    running.wait_until(|view| !view.unseen);
    assert!(!On::is_off(&eye));
    running.send(Command::Stop);
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::Saved { why: Why::Asked, .. }), "{outcome:?}");
    assert_eq!(files, 1);
    assert!(On::is_off(&eye), "nobody needs it any more");
}

#[test]
fn a_screen_that_goes_away_ends_the_recording_and_keeps_it() {
    for unplugged in [true, false] {
        let running = start(0, |_| {});
        running.wait_for(Phase::Recording);
        after(80);
        let (stop, allowed) = lock(&running.knobs.screen).clone().expect("a screen");
        if unplugged {
            stop.store(true, Ordering::Relaxed);
        } else {
            allowed.store(false, Ordering::Relaxed);
        }
        let (outcome, files) = running.end();
        assert!(matches!(outcome, Outcome::Saved { why: Why::ScreenGone, .. }), "{outcome:?}");
        assert_eq!(files, 1);
    }
}

#[test]
fn a_disk_that_fills_up_ends_the_recording_in_time() {
    let running = start(0, |desk| desk.knobs.free.store(LEAST_FREE - 1, Ordering::Relaxed));
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::NoRoom), "{outcome:?}");
    assert_eq!(files, 0);

    let running = start(0, |_| {});
    running.wait_for(Phase::Recording);
    after(60);
    running.knobs.free.store(LEAST_FREE + 120 * 1_000_000, Ordering::Relaxed);
    after(100);
    let room = lock(&running.knobs.views).last().and_then(|v| v.room_secs);
    assert_eq!(room, Some(120), "said while there's still some");
    running.knobs.free.store(LEAST_FREE, Ordering::Relaxed);
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::Saved { why: Why::NoRoom, .. }), "{outcome:?}");
    assert_eq!(files, 1);
}

#[test]
fn cancelled_or_begun_again_leaves_only_what_was_kept() {
    let running = start(0, |_| {});
    running.wait_for(Phase::Recording);
    after(60);
    running.send(Command::Cancel);
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::Nothing), "{outcome:?}");
    assert_eq!(files, 0);

    let running = start(1, |_| {});
    running.wait_for(Phase::Recording);
    after(300);
    running.send(Command::Restart);
    running.wait_for(Phase::Countdown(1));
    running.wait_for(Phase::Recording);
    after(60);
    running.send(Command::Pause);
    running.wait_for(Phase::Paused { locked: false });
    running.send(Command::Stop);
    let (outcome, files) = running.end();
    let Outcome::Saved { file, .. } = outcome else { panic!("{outcome:?}") };
    assert_eq!(files, 1);
    assert!(file.path.ends_with("2.mp4"));
    assert!(file.duration < Duration::from_millis(250), "only the second: {:?}", file.duration);
}

#[test]
fn what_cant_begin_says_why_and_leaves_nothing() {
    let running = start(3, |desk| desk.refuses = Some(PcCaptureError::Declined));
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::Refused(Refusal::Screen(PcCaptureError::Declined))), "{outcome:?}");
    assert_eq!(files, 0);

    let running = start(3, |desk| desk.knobs.locked.store(true, Ordering::Relaxed));
    let (outcome, _) = running.end();
    assert!(matches!(outcome, Outcome::Refused(Refusal::Screen(PcCaptureError::Locked))), "{outcome:?}");

    // It broke before there was a picture: that isn't an empty recording.
    let running = start(0, |desk| desk.breaks_at = Some(0));
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::Refused(Refusal::Screen(PcCaptureError::Failed(_)))), "{outcome:?}");
    assert_eq!(files, 0);

    let running = start(3, |desk| desk.no_encoder = true);
    let (outcome, files) = running.end();
    assert!(matches!(outcome, Outcome::Refused(Refusal::Screen(PcCaptureError::Failed(_)))), "{outcome:?}");
    assert_eq!(files, 0);
}

/// A computer that needs longer for a picture than there is time.
#[test]
fn a_computer_that_cant_keep_up_records_fewer_pictures_and_says_so() {
    slows_down(|desk| desk.takes = Duration::from_millis(24));
}

#[test]
fn a_screen_that_is_slow_to_read_slows_it_down_too() {
    slows_down(|desk| desk.reading = Duration::from_millis(24));
}

fn slows_down(change: impl FnOnce(&mut FakeDesk)) {
    let running = start(0, change);
    let slowed = || lock(&running.knobs.views).last().and_then(|view| view.slowed);
    running.wait_for(Phase::Recording);
    assert_eq!(slowed(), None);
    let began = Instant::now();
    while slowed().is_none() {
        assert!(began.elapsed() < Duration::from_secs(8), "it never slowed down");
        after(20);
    }
    assert_eq!(slowed(), Some(30));
    // Begun over, it doesn't have to find that out again.
    running.send(Command::Restart);
    after(200);
    assert_eq!(slowed(), Some(30));
    running.send(Command::Stop);
    let (outcome, files) = running.end();
    let Outcome::Saved { file, why } = outcome else { panic!("{outcome:?}") };
    assert_eq!((why, files), (Why::Asked, 1));
    assert!(file.duration >= Duration::from_millis(100));
}
