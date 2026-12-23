// SPDX-License-Identifier: GPL-3.0-or-later
//! The worker behind "Phone as speaker": a thread that sleeps until the
//! switch, the phone that asked or the paired devices change, and a recorder
//! with a reader of its own while there is a phone to play the sound.
//!
//! The recorder is passive: the sound server doesn't run the sound card for
//! its sake. With nothing playing it delivers nothing and nothing here wakes.
//! It is never stopped for silence: a recorder started when sound begins has
//! already missed the beginning.

use std::{
    io::Read,
    os::unix::process::CommandExt,
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, LinkState};
use tokio::sync::mpsc::{self, error::TrySendError};

use super::imp::{
    SpeakerEnhancer, is_enabled, pw_record_loopback_args, resolve_default_monitor_source, target,
};
use crate::{core_host, state::Changes};

const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
/// Stereo `f32` frames read at a time: 10 ms, 3840 bytes.
const FRAMES_PER_READ: usize = 480;
/// Silent blocks still sent after the last sound: 500 ms.
const SILENT_TAIL: u32 = 50;
/// Bytes of 16-bit stereo sent at a time: 5 ms.
const PIECE_BYTES: usize = 960;
/// Blocks waiting to be sent. More than this and the newest is dropped.
const QUEUE: usize = 64;
/// A recorder that ends by itself sooner than this isn't started again at once.
const TOO_SHORT: Duration = Duration::from_secs(1);
const RETRY_AFTER: Duration = Duration::from_secs(3);

/// What the worker does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Off,
    NoPhone,
    Phone(DeviceId),
}

fn wanted(enabled: bool, target: Option<DeviceId>, online: &[DeviceId]) -> Wanted {
    if !enabled {
        return Wanted::Off;
    }
    super::pick_target(target, online).map_or(Wanted::NoPhone, Wanted::Phone)
}

/// The phone to look for: the one that asked, else the one playing while it's
/// still there, so another phone coming online doesn't take the sound over.
fn asked_or_playing(
    asked: Option<DeviceId>,
    playing: Option<DeviceId>,
    online: &[DeviceId],
) -> Option<DeviceId> {
    asked.or(playing.filter(|phone| online.contains(phone)))
}

/// Wakes the worker. A ring while it's busy counts for its next wait.
struct Bell {
    rung: Mutex<bool>,
    heard: Condvar,
}

impl Bell {
    const fn new() -> Bell {
        Bell { rung: Mutex::new(false), heard: Condvar::new() }
    }

    fn ring(&self) {
        *self.rung.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.heard.notify_one();
    }

    /// Returns once rung, or after `at_most`.
    fn wait(&self, at_most: Option<Duration>) {
        let rung = self.rung.lock().unwrap_or_else(|e| e.into_inner());
        let mut rung = match at_most {
            None => self.heard.wait_while(rung, |rung| !*rung).unwrap_or_else(|e| e.into_inner()),
            Some(time) => {
                self.heard.wait_timeout_while(rung, time, |rung| !*rung).unwrap_or_else(|e| e.into_inner()).0
            }
        };
        *rung = false;
    }
}

static BELL: Bell = Bell::new();
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Has the worker look again at what it should do. Never blocks, so the GUI
/// thread and the hub's listeners can call it.
pub(super) fn wake() {
    BELL.ring();
}

/// Starts the worker if it isn't running yet. Once started it stays, asleep
/// while the switch is off or no phone is there.
pub(super) fn ensure_running() {
    // Tests have no core.
    if core_host::try_host().is_none() || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(error) = std::thread::Builder::new().name("g7link-pc-audio-loopback".into()).spawn(run) {
        tracing::warn!(%error, "can't start the PC sound worker");
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn run() {
    // Rings at once too, for whatever changed before this.
    core_host::host().hub.subscribe(Changes::DEVICES, || {
        wake();
        true
    });
    let mut worker = Worker::default();
    loop {
        BELL.wait(worker.retry_in(Instant::now()));
        worker.collect_ended(Instant::now());
        let next = decide(worker.phone());
        worker.turn_to(next, Instant::now(), Recording::start);
    }
}

fn decide(playing: Option<DeviceId>) -> Wanted {
    let enabled = is_enabled();
    // This reads the database, so only while the answer matters.
    let online = if enabled { online_phones() } else { Vec::new() };
    wanted(enabled, asked_or_playing(target(), playing, &online), &online)
}

/// The connected phones, in the order they were paired.
fn online_phones() -> Vec<DeviceId> {
    let Some(node) = core_host::node() else { return Vec::new() };
    let is_online = |link: &LinkState| matches!(link, LinkState::Online { .. });
    match node.paired_devices() {
        Ok(devices) => devices.into_iter().filter(|d| is_online(&d.link)).map(|d| d.id).collect(),
        // Nothing asks again until a device changes, so go by the ones on screen.
        Err(error) => {
            tracing::warn!(%error, "can't list paired devices for the PC's sound");
            core_host::host()
                .hub
                .read(|s| s.devices.iter().filter(|d| is_online(&d.link)).map(|d| d.id).collect())
        }
    }
}

#[derive(Default)]
struct Worker {
    playing: Option<Recording>,
    /// No new recorder before this: the last one failed.
    not_before: Option<Instant>,
}

impl Worker {
    fn phone(&self) -> Option<DeviceId> {
        self.playing.as_ref().map(|recording| recording.phone)
    }

    fn retry_in(&self, now: Instant) -> Option<Duration> {
        self.not_before.map(|at| at.saturating_duration_since(now))
    }

    /// Clears away a recorder that ended by itself.
    fn collect_ended(&mut self, now: Instant) {
        if let Some(ended) = self.playing.take_if(|recording| recording.has_ended()) {
            if now.saturating_duration_since(ended.started) < TOO_SHORT {
                self.not_before = Some(now + RETRY_AFTER);
            }
            ended.stop();
        }
    }

    /// Makes `next` so. The phone already playing keeps its recorder.
    fn turn_to(
        &mut self,
        next: Wanted,
        now: Instant,
        start: impl FnOnce(DeviceId) -> Result<Recording, String>,
    ) {
        if let Wanted::Phone(phone) = next
            && self.phone() == Some(phone)
        {
            return;
        }
        if let Some(recording) = self.playing.take() {
            recording.stop();
        }
        let Wanted::Phone(phone) = next else {
            self.not_before = None;
            return;
        };
        if self.not_before.is_some_and(|at| now < at) {
            return;
        }
        self.not_before = None;
        match start(phone) {
            Ok(recording) => self.playing = Some(recording),
            Err(error) => {
                tracing::debug!(%error, "PC audio loopback stream cycle ended");
                self.not_before = Some(now + RETRY_AFTER);
            }
        }
    }
}

/// The recorder's arguments for `parec`, which stays the first choice. A server
/// that doesn't know the property ignores it and delivers silence as well.
fn parec_loopback_args(monitor: &str) -> Vec<String> {
    vec![
        "--raw".to_owned(),
        "--format=float32le".to_owned(),
        "--rate=48000".to_owned(),
        "--channels=2".to_owned(),
        "--latency-msec=10".to_owned(),
        "--property=node.passive=true".to_owned(),
        format!("--device={monitor}"),
    ]
}

/// The same for `pw-record`: [`pw_record_loopback_args`], passive, and with
/// less than its usual 100 ms of delay.
fn pw_record_passive_args(monitor: &str) -> Vec<String> {
    let mut args = pw_record_loopback_args(monitor);
    // Before the last one, "-" for standard output.
    let end = args.len().saturating_sub(1);
    args.splice(end..end, ["-P", "node.passive=true", "--latency=10ms"].map(str::to_owned));
    args
}

fn spawn_recorder(monitor: &str) -> Result<(&'static str, Child), String> {
    let spawn = |program: &'static str, args: Vec<String>| {
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        // While nothing plays it writes nothing, so it wouldn't notice that G7 Link is gone.
        // SAFETY: `prctl(PR_SET_PDEATHSIG, SIGTERM)` is async-signal-safe.
        unsafe {
            command.pre_exec(|| {
                let _ = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        command.spawn().map(|child| (program, child))
    };
    spawn("parec", parec_loopback_args(monitor))
        .or_else(|_| spawn("pw-record", pw_record_passive_args(monitor)))
        .map_err(|e| format!("failed to spawn parec/pw-record: {e}"))
}

/// Blocks of 10 ms, counted from a recorder's start to its end. `silent` far
/// below the time it ran shows that the sound card was left to rest.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Figures {
    blocks: u64,
    silent: u64,
    sent: u64,
    /// Dropped, as the queue to the phone was full.
    full: u64,
}

/// Tells the worker that a reader is done, however it ended.
struct Ended(Arc<AtomicBool>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
        wake();
    }
}

/// A recorder and the thread that reads it. The read can wait for hours while
/// nothing plays; only [`Recording::stop`] ends it then.
struct Recording {
    phone: DeviceId,
    recorder: &'static str,
    child: Child,
    reader: JoinHandle<Figures>,
    ended: Arc<AtomicBool>,
    started: Instant,
}

impl Recording {
    fn start(phone: DeviceId) -> Result<Recording, String> {
        let node = core_host::node().ok_or_else(|| "core node not running".to_owned())?;
        let (recorder, child) = spawn_recorder(&resolve_default_monitor_source())?;
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(QUEUE);
        core_host::spawn(async move {
            while let Some(pcm) = rx.recv().await {
                for piece in pcm.chunks(PIECE_BYTES) {
                    let sent = node.send_pc_audio_pcm(&phone, RATE, CHANNELS as u8, piece.to_vec()).await;
                    if sent.is_err() {
                        return;
                    }
                }
            }
        });
        Recording::read_with(phone, recorder, child, move |sound| forward(sound, &tx))
    }

    fn read_with(
        phone: DeviceId,
        recorder: &'static str,
        mut child: Child,
        read: impl FnOnce(ChildStdout) -> Figures + Send + 'static,
    ) -> Result<Recording, String> {
        let ended = Arc::new(AtomicBool::new(false));
        let done = Ended(Arc::clone(&ended));
        let reader =
            child.stdout.take().ok_or_else(|| "loopback recorder stdout unavailable".to_owned()).and_then(
                |sound| {
                    std::thread::Builder::new()
                        .name("g7link-pc-audio-reader".into())
                        .spawn(move || {
                            let _done = done;
                            read(sound)
                        })
                        .map_err(|e| format!("can't read the loopback recorder: {e}"))
                },
            );
        match reader {
            Ok(reader) => Ok(Recording { phone, recorder, child, reader, ended, started: Instant::now() }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Ends the recorder, which ends a read that is waiting for sound.
    fn stop(mut self) {
        let by_itself = self.has_ended();
        let _ = self.child.kill();
        let _ = self.child.wait();
        let secs = self.started.elapsed().as_secs();
        let recorder = self.recorder;
        let Figures { blocks, silent, sent, full } = self.reader.join().unwrap_or_default();
        // One that never gave anything is tried again every few seconds.
        if by_itself && blocks == 0 {
            tracing::debug!(target: "g7link::sound", secs, %recorder, "the PC sound recorder gave nothing");
            return;
        }
        tracing::info!(
            target: "g7link::sound",
            secs, blocks, silent, sent, full, %recorder,
            "pc sound sent"
        );
    }
}

/// Reads until the recorder ends or the phone is gone, and passes on the blocks
/// with sound and the half second after it.
fn forward(mut sound: impl Read, to_phone: &mpsc::Sender<Vec<u8>>) -> Figures {
    let mut figures = Figures::default();
    let mut enhancer = SpeakerEnhancer::new(RATE);
    let mut raw = vec![0u8; FRAMES_PER_READ * CHANNELS * 4];
    let mut floats = vec![0.0_f32; FRAMES_PER_READ * CHANNELS];
    let mut silent_tail = 0;
    while sound.read_exact(&mut raw).is_ok() {
        figures.blocks += 1;
        for (dst, &chunk) in floats.iter_mut().zip(raw.as_chunks::<4>().0) {
            *dst = f32::from_le_bytes(chunk);
        }
        let has_signal = floats.iter().any(|&s| s.is_finite() && s.abs() > 1e-5);
        let pcm = if has_signal {
            silent_tail = SILENT_TAIL;
            enhancer.encode_stereo_f32(&floats, CHANNELS)
        } else {
            figures.silent += 1;
            if silent_tail == 0 {
                continue;
            }
            silent_tail -= 1;
            vec![0u8; FRAMES_PER_READ * 4]
        };
        match to_phone.try_send(pcm) {
            Ok(()) => figures.sent += 1,
            Err(TrySendError::Full(_)) => figures.full += 1,
            Err(TrySendError::Closed(_)) => break,
        }
    }
    figures
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: DeviceId = DeviceId([1; 32]);
    const B: DeviceId = DeviceId([2; 32]);

    /// A recorder that is `program`, read as the real one is, for `phone`.
    fn stand_in(phone: DeviceId, program: &str, args: &[&str]) -> Recording {
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the stand-in starts");
        Recording::read_with(phone, "stand-in", child, |sound| {
            let (tx, _rx) = mpsc::channel(QUEUE);
            forward(sound, &tx)
        })
        .expect("the stand-in is read")
    }

    fn never(_: DeviceId) -> Result<Recording, String> {
        panic!("no recorder may be started here")
    }

    /// `blocks` blocks as the recorder writes them, every sample `level`.
    fn recorded(blocks: usize, level: f32) -> Vec<u8> {
        level.to_le_bytes().repeat(blocks * FRAMES_PER_READ * CHANNELS)
    }

    #[test]
    fn what_is_wanted_follows_the_switch_the_phone_that_asked_and_who_is_there() {
        assert_eq!(wanted(false, None, &[]), Wanted::Off);
        assert_eq!(wanted(false, Some(A), &[A]), Wanted::Off);
        assert_eq!(wanted(true, None, &[]), Wanted::NoPhone);
        assert_eq!(wanted(true, Some(A), &[]), Wanted::NoPhone);
        assert_eq!(wanted(true, Some(A), &[B]), Wanted::NoPhone, "never to a phone that didn't ask");
        assert_eq!(wanted(true, Some(A), &[B, A]), Wanted::Phone(A));
        assert_eq!(wanted(true, None, &[B, A]), Wanted::Phone(B), "the first one online");
    }

    #[test]
    fn a_phone_coming_online_does_not_take_the_sound_from_the_one_playing() {
        assert_eq!(asked_or_playing(None, Some(A), &[B, A]), Some(A));
        assert_eq!(asked_or_playing(None, Some(A), &[B]), None, "it left: the first one online is next");
        assert_eq!(asked_or_playing(Some(B), Some(A), &[B, A]), Some(B), "another phone asked");
        assert_eq!(asked_or_playing(Some(B), Some(A), &[A]), Some(B), "and is waited for");
        assert_eq!(asked_or_playing(None, None, &[A]), None);
    }

    #[test]
    fn parec_gets_the_same_arguments_as_before_and_is_passive() {
        assert_eq!(
            parec_loopback_args("speakers.monitor"),
            [
                "--raw",
                "--format=float32le",
                "--rate=48000",
                "--channels=2",
                "--latency-msec=10",
                "--property=node.passive=true",
                "--device=speakers.monitor",
            ]
        );
    }

    #[test]
    fn pw_record_is_passive_here_and_unchanged_for_screen_recording() {
        assert_eq!(
            pw_record_passive_args("speakers.monitor"),
            [
                "--raw",
                "--format=f32",
                "--rate=48000",
                "--channels=2",
                "-P",
                "stream.capture.sink=true",
                "--target",
                "speakers",
                "-P",
                "node.passive=true",
                "--latency=10ms",
                "-",
            ]
        );
        assert_eq!(
            pw_record_loopback_args("speakers.monitor"),
            [
                "--raw",
                "--format=f32",
                "--rate=48000",
                "--channels=2",
                "-P",
                "stream.capture.sink=true",
                "--target",
                "speakers",
                "-",
            ]
        );
        let refused = pw_record_passive_args("--help.monitor");
        assert!(!refused.iter().any(|a| a.contains("help")), "a name that looks like an option");
        assert_eq!(refused.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn a_wake_that_changes_what_is_wanted_ends_a_read_that_waits_for_sound() {
        for next in [Wanted::Off, Wanted::NoPhone] {
            let mut worker = Worker { playing: Some(stand_in(A, "sleep", &["600"])), not_before: None };
            worker.turn_to(Wanted::Phone(A), Instant::now(), never);
            assert_eq!(worker.phone(), Some(A), "the same phone keeps its recorder");
            assert!(!worker.playing.as_ref().is_some_and(Recording::has_ended));

            let asked = Instant::now();
            worker.turn_to(next, asked, never);
            assert!(asked.elapsed() < Duration::from_millis(200), "took {:?}", asked.elapsed());
            assert_eq!(worker.phone(), None);
        }
    }

    #[test]
    fn another_phone_gets_a_recorder_of_its_own() {
        let mut worker = Worker { playing: Some(stand_in(A, "sleep", &["600"])), not_before: None };
        worker.turn_to(Wanted::Phone(B), Instant::now(), |phone| Ok(stand_in(phone, "sleep", &["600"])));
        assert_eq!(worker.phone(), Some(B));
        worker.turn_to(Wanted::Off, Instant::now(), never);
    }

    #[test]
    fn a_recorder_that_ends_at_once_is_not_started_over_and_over() {
        let mut worker = Worker { playing: Some(stand_in(A, "true", &[])), not_before: None };
        let give_up = Instant::now() + Duration::from_secs(5);
        while !worker.playing.as_ref().is_some_and(Recording::has_ended) {
            assert!(Instant::now() < give_up, "the reader never said it was done");
            std::thread::sleep(Duration::from_millis(5));
        }
        // As if noticed the moment it started, however slow this machine is.
        let now = worker.playing.as_ref().map_or_else(Instant::now, |recording| recording.started);
        worker.collect_ended(now);
        assert_eq!(worker.phone(), None);
        assert_eq!(worker.retry_in(now), Some(RETRY_AFTER));
        worker.turn_to(Wanted::Phone(A), now, never);
        assert_eq!(worker.phone(), None);

        let mut tried = 0;
        worker.turn_to(Wanted::Phone(A), now + RETRY_AFTER, |_| {
            tried += 1;
            Err("still no recorder".into())
        });
        assert_eq!(tried, 1);
        assert_eq!(worker.retry_in(now + RETRY_AFTER), Some(RETRY_AFTER), "a failed start waits too");

        worker.turn_to(Wanted::Off, now + RETRY_AFTER, never);
        assert_eq!(worker.retry_in(now + RETRY_AFTER), None, "asleep until something changes");
    }

    #[test]
    fn a_ring_before_the_wait_is_not_lost() {
        let bell = Bell::new();
        bell.ring();
        bell.wait(None);
        let begun = Instant::now();
        bell.wait(Some(Duration::from_millis(20)));
        assert!(begun.elapsed() >= Duration::from_millis(20), "one ring wakes once");
    }

    #[test]
    fn silence_is_sent_for_half_a_second_and_then_not() {
        let mut sound = recorded(3, 0.0);
        sound.extend(recorded(2, 0.25));
        sound.extend(recorded(60, 0.0));
        let (tx, mut rx) = mpsc::channel(200);
        let figures = forward(sound.as_slice(), &tx);
        assert_eq!(figures, Figures { blocks: 65, silent: 63, sent: 52, full: 0 });
        let first = rx.try_recv().expect("the first block with sound");
        assert_eq!(first.len(), FRAMES_PER_READ * 4);
        assert!(first.iter().any(|&b| b != 0), "the very first block of a sound is sent");
    }

    #[test]
    fn a_full_queue_is_counted_and_a_phone_that_left_ends_it() {
        let (tx, rx) = mpsc::channel(2);
        let figures = forward(recorded(5, 0.25).as_slice(), &tx);
        assert_eq!(figures, Figures { blocks: 5, silent: 0, sent: 2, full: 3 });
        drop(rx);
        let figures = forward(recorded(5, 0.25).as_slice(), &tx);
        assert_eq!(figures, Figures { blocks: 1, silent: 0, sent: 0, full: 0 });
    }
}
