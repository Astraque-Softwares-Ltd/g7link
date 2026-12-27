// SPDX-License-Identifier: GPL-3.0-or-later
//! Low-latency 16-bit signed little-endian PCM playback on Linux via
//! PulseAudio (`pacat`), PipeWire (`pw-play`), or ALSA (`aplay`).
//!
//! What plays comes over the network in its own time, so some of it is held
//! back: [`voice`] keeps a microphone as close as it can, [`media`] holds as
//! much of a phone's sound as the link needs and never breaks it off in the
//! middle of a wave. [`figures`] counts how the second went.

mod direct;
mod figures;
mod media;
mod restarts;
mod voice;

use std::{
    io::{Result, Write},
    os::fd::AsRawFd,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(crate) use direct::Direct;
use figures::Backend;
pub use figures::{GAPS_MS, LATE_MS, PlayFigures, ReportWhy};
use restarts::Restarts;

/// Packets that wait here while the player's thread is busy.
const QUEUE: usize = 64;
/// How long a player that's dropped may take to end. The program must be hanging
/// when it takes longer: its thread can't finish writing to it.
const END_WITHIN: Duration = Duration::from_secs(1);

/// Told how playing goes. It's called on the player's thread, so it must not
/// wait for anything.
pub type Report = Box<dyn Fn(ReportWhy, &PlayFigures) + Send + 'static>;

fn spawn_pcm_sink(rate: u32, channels: u16, device_id: Option<&str>) -> Option<(Child, Backend)> {
    let rate_s = rate.to_string();
    let ch_s = channels.to_string();
    let dev = device_id.map(str::trim).filter(|s| {
        !s.is_empty() && *s != "default" && !s.starts_with('-') && !s.chars().any(char::is_control)
    });

    let mut pacat = Command::new("pacat");
    pacat.args([
        "--playback",
        "--raw",
        "--format=s16le",
        &format!("--rate={rate_s}"),
        &format!("--channels={ch_s}"),
        "--latency-msec=20",
    ]);
    if let Some(d) = dev {
        pacat.arg(format!("--device={d}"));
    }
    if let Ok(child) = pacat.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        return Some((child, Backend::Pacat));
    }

    let mut pw = Command::new("pw-play");
    pw.args(["--raw", "--format=s16", &format!("--rate={rate_s}"), &format!("--channels={ch_s}")]);
    if let Some(d) = dev {
        pw.arg(format!("--target={d}"));
    }
    pw.arg("-");
    if let Ok(child) = pw.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        return Some((child, Backend::PwPlay));
    }

    Command::new("aplay")
        .args(["-q", "-t", "raw", "-f", "S16_LE", "-r", &rate_s, "-c", &ch_s, "--buffer-size=1920", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .map(|child| (child, Backend::Aplay))
}

/// Starts a program for a rate, a number of channels and a device.
type Spawn = fn(u32, u16, Option<&str>) -> Option<(Child, Backend)>;

/// The program that plays, reading its sound from a pipe.
#[derive(Debug)]
struct Output {
    spawn: Spawn,
    /// None while the program waits to be started again.
    pipe: Option<ChildStdin>,
    process: Arc<Process>,
    restarts: Restarts,
    /// The one that plays, or played last.
    backend: Backend,
    rate: u32,
    channels: u16,
    device: Option<String>,
}

/// The program's process. The pipe to it isn't in here, so that another thread
/// can end a program that hangs while the player's waits to write to it.
#[derive(Debug)]
struct Process(Mutex<Option<Child>>);

impl Process {
    fn is_running(&self) -> bool {
        let mut child = self.0.lock().unwrap_or_else(|e| e.into_inner());
        child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// Ends it, unless it's gone already.
    fn end(&self) {
        let mut child = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut child) = child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn replace(&self, child: Child) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    }
}

impl Output {
    fn start(spawn: Spawn, rate: u32, channels: u16, device: Option<String>) -> Result<Output> {
        let (mut child, backend) = spawn(rate, channels, device.as_deref()).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no audio playback backend (pacat, pw-play, or aplay) available",
            )
        })?;
        let pipe = child.stdin.take();
        let process = Arc::new(Process(Mutex::new(Some(child))));
        let restarts = Restarts::new(Instant::now());
        Ok(Output { spawn, pipe, process, restarts, backend, rate, channels, device })
    }

    /// Writes some sound. Once the program has ended, that's lost until it's
    /// time to start it again; whether that was now.
    fn write(&mut self, pcm: &[u8], now: Instant) -> bool {
        let Some(pipe) = self.pipe.as_mut() else { return self.start_again(now) };
        if pipe.write_all(pcm).is_ok() {
            return false;
        }
        self.pipe = None;
        self.process.end();
        self.restarts.ended(now);
        false
    }

    fn start_again(&mut self, now: Instant) -> bool {
        if !self.restarts.start(now) {
            return false;
        }
        let started = (self.spawn)(self.rate, self.channels, self.device.as_deref());
        let Some((mut child, backend)) = started else {
            self.restarts.ended(now);
            return false;
        };
        self.pipe = child.stdin.take();
        self.process.replace(child);
        self.backend = backend;
        true
    }

    /// Bytes in the pipe that the program hasn't read; 0 when that can't be told.
    fn waiting(&self) -> usize {
        let Some(pipe) = &self.pipe else { return 0 };
        let mut waiting: libc::c_int = 0;
        // SAFETY: the pipe stays open while `pipe` is borrowed, and `FIONREAD`
        // only writes one `c_int` to the address given, which is `waiting`.
        let done = unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD, &raw mut waiting) };
        if done == 0 { usize::try_from(waiting).unwrap_or(0) } else { 0 }
    }

    /// Ends the program, after the `last` sound and up to `patience` to play
    /// what it has.
    fn finish(mut self, last: &[u8], patience: Duration) {
        if let Some(mut pipe) = self.pipe.take() {
            let _ = pipe.write_all(last);
        }
        let until = Instant::now() + patience;
        while self.process.is_running() && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        self.process.end();
    }
}

/// One packet on its way to the player's thread.
#[derive(Debug)]
struct Sound {
    arrived: Instant,
    /// When it was captured, by the sender's clock.
    time_us: u64,
    /// Sound before this one was left out ([`Player::leave_out`]).
    after_mute: bool,
    data: Vec<u8>,
}

/// What a player and its thread both see.
#[derive(Debug, Default)]
struct Shared {
    stop: AtomicBool,
    muted: AtomicBool,
    /// Packets the queue had no room for.
    refused: AtomicU32,
    /// Packets longer than a second, shortened.
    cut: AtomicU32,
}

#[derive(Debug)]
pub struct Player {
    queue: SyncSender<Sound>,
    shared: Arc<Shared>,
    frame_bytes: usize,
    /// The most sound one packet may bring: a second.
    packet_max: usize,
    process: Arc<Process>,
    thread: Option<JoinHandle<()>>,
    /// Dropping it waits until it has ended.
    waited_for: bool,
}

impl Player {
    /// Plays a microphone on `device`, or on the default output.
    pub fn start_on(device: Option<String>, rate: u32, channels: u16) -> Result<Player> {
        let output = Output::start(spawn_pcm_sink, rate.max(8_000), channels.max(1), device)?;
        Self::start_microphone(output)
    }

    fn start_microphone(output: Output) -> Result<Player> {
        let mut player = Self::start(output, |output, sound, shared| voice::play(output, &sound, &shared))?;
        player.waited_for = true;
        Ok(player)
    }

    /// Plays a phone's sound on the default output, and says how it went:
    /// when it ends, and now and then while it's poor.
    pub fn start_reporting(rate: u32, channels: u16, report: Report) -> Result<Player> {
        let output = Output::start(spawn_pcm_sink, rate.max(8_000), channels.max(1), None)?;
        Self::start_sound(output, report)
    }

    fn start_sound(output: Output, report: Report) -> Result<Player> {
        Self::start(output, move |output, sound, shared| media::play(output, &sound, &shared, &report))
    }

    fn start(
        output: Output,
        play: impl FnOnce(Output, Receiver<Sound>, Arc<Shared>) + Send + 'static,
    ) -> Result<Player> {
        let frame_bytes = usize::from(output.channels) * 2;
        let packet_max = output.rate as usize * frame_bytes;
        let process = Arc::clone(&output.process);
        let (queue, sound) = mpsc::sync_channel(QUEUE);
        let shared = Arc::<Shared>::default();
        let theirs = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("g7link-audio-out".into())
            .spawn(move || play(output, sound, theirs))?;
        let thread = Some(thread);
        Ok(Player { queue, shared, frame_bytes, packet_max, process, thread, waited_for: false })
    }

    /// A microphone's sound, which says nothing about its time.
    pub fn push(&self, data: Vec<u8>) {
        self.push_at(0, data);
    }

    /// Sound that was captured at `time_us` by the sender's clock.
    pub fn push_at(&self, time_us: u64, mut data: Vec<u8>) {
        if data.is_empty() {
            return;
        }
        if keep_last(&mut data, self.packet_max, self.frame_bytes) {
            self.shared.cut.fetch_add(1, Ordering::Relaxed);
        }
        let after_mute = self.shared.muted.swap(false, Ordering::Relaxed);
        let sound = Sound { arrived: Instant::now(), time_us, after_mute, data };
        if let Err(TrySendError::Full(_)) = self.queue.try_send(sound) {
            self.shared.refused.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Sound came that isn't to be heard here: the silence until the next
    /// [`push_at`](Self::push_at) is meant.
    pub fn leave_out(&self) {
        self.shared.muted.store(true, Ordering::Relaxed);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        let Some(thread) = self.thread.take() else { return };
        let process = Arc::clone(&self.process);
        // On a thread of its own: a phone's sound is dropped on threads that
        // must not wait for it to fall silent, and even less for a program
        // that hangs.
        let ending = thread::Builder::new().name("g7link-audio-end".into()).spawn(move || {
            let until = Instant::now() + END_WITHIN;
            while !thread.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
            if !thread.is_finished() {
                tracing::warn!("the sound program hangs, ending it");
                process.end();
            }
            let _ = thread.join();
        });
        if self.waited_for
            && let Ok(ending) = ending
        {
            let _ = ending.join();
        }
    }
}

/// Shortens `data` to the last `most` bytes (whole frames) of its whole
/// frames. Whether it was longer.
fn keep_last(data: &mut Vec<u8>, most: usize, frame_bytes: usize) -> bool {
    if data.len() <= most {
        return false;
    }
    data.truncate(data.len() / frame_bytes * frame_bytes);
    data.drain(..data.len() - most);
    true
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn player_starts_accepts_pushes_and_drops_cleanly() {
        let (said, says) = mpsc::channel();
        let report: Report = Box::new(move |why, figures| said.send((why, figures.packets)).unwrap());
        match Player::start_reporting(48_000, 2, report) {
            Ok(player) => {
                player.push_at(0, vec![0u8; 1920]);
                thread::sleep(Duration::from_millis(200));
                drop(player);
                let ended = says.recv_timeout(Duration::from_secs(5)).unwrap();
                assert_eq!(ended, (ReportWhy::Ended, 1));
            }
            Err(e) => {
                assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
            }
        }
    }

    #[test]
    fn a_huge_packet_keeps_its_last_second() {
        let second = 48_000 * 4;
        let mut data: Vec<u8> = (0..8 * 1024 * 1024 + 3).map(|i: u32| (i / 4) as u8).collect();
        let last = data[8 * 1024 * 1024 - second..8 * 1024 * 1024].to_vec();
        assert!(keep_last(&mut data, second, 4));
        assert_eq!(data, last);
        assert!(!keep_last(&mut data, second, 4), "a second is fine");
        let mut odd = vec![7; 3];
        assert!(!keep_last(&mut odd, second, 4));
        assert_eq!(odd, [7; 3]);
    }

    #[test]
    fn sound_waiting_in_the_pipe_is_seen() {
        let started = Instant::now();
        let mut output = output_of(|_, _, _| {
            let sleeper = Command::new("sleep").arg("60").stdin(Stdio::piped()).spawn().ok()?;
            Some((sleeper, Backend::Pacat))
        });
        assert_eq!(output.waiting(), 0);
        assert!(!output.write(&[0; 1_920], started));
        assert!(!output.write(&[0; 1_920], started));
        assert_eq!(output.waiting(), 3_840);
        output.finish(&[0; 1_920], Duration::from_millis(50));
        assert!(started.elapsed() < Duration::from_secs(10), "it isn't waited for");
    }

    /// An output that uses another program, which plays nothing.
    fn output_of(spawn: Spawn) -> Output {
        Output::start(spawn, 48_000, 2, None).unwrap()
    }

    /// When the program is started again in the first 30 s of sound (ms).
    fn starts_again(mut output: Output) -> Vec<u64> {
        let begin = Instant::now();
        (0..30_000)
            .step_by(10)
            .filter(|ms| output.write(&[0; 1_920], begin + Duration::from_millis(*ms)))
            .collect()
    }

    /// Starts a program that ends at once, as one does without a sound server,
    /// and waits until its pipe is broken.
    fn gone_at_once(_: u32, _: u16, _: Option<&str>) -> Option<(Child, Backend)> {
        let mut child = Command::new("true").stdin(Stdio::piped()).spawn().ok()?;
        while child.stdin.as_mut()?.write_all(&[0; 4]).is_ok() {
            thread::sleep(Duration::from_millis(1));
        }
        Some((child, Backend::Pacat))
    }

    #[test]
    fn a_program_that_keeps_ending_is_started_less_and_less_often() {
        // Each wait begins with the write after the start, which finds it gone.
        let expected = [250, 760, 1_770, 3_780, 8_790, 13_800, 18_810, 23_820, 28_830];
        assert_eq!(starts_again(output_of(gone_at_once)), expected);
    }

    #[test]
    fn a_program_that_cannot_start_is_tried_just_as_rarely() {
        static TRIES: AtomicU32 = AtomicU32::new(0);
        let mut output = output_of(gone_at_once);
        output.spawn = |_, _, _| {
            TRIES.fetch_add(1, Ordering::Relaxed);
            None
        };
        assert!(starts_again(output).is_empty());
        // At 250, 750, 1,750 and 3,750 ms, and every 5 s from then on.
        assert_eq!(TRIES.load(Ordering::Relaxed), 9);
    }

    /// A program that never reads, and has room for two turns.
    fn hanging() -> (Output, PathBuf) {
        let output = output_of(|_, _, _| {
            let sleeper = Command::new("sleep").arg("60").stdin(Stdio::piped()).spawn().ok()?;
            Some((sleeper, Backend::Pacat))
        });
        let pipe = output.pipe.as_ref().unwrap().as_raw_fd();
        // SAFETY: the pipe is open, and this only sets its size.
        assert!(unsafe { libc::fcntl(pipe, libc::F_SETPIPE_SZ, 4_096) } >= 4_096);
        let id = output.process.0.lock().unwrap().as_ref().unwrap().id();
        (output, PathBuf::from(format!("/proc/{id}")))
    }

    /// Sends `player` sound until its thread hangs in a write.
    fn send_until_stuck(player: &Player) {
        for _ in 0..500 {
            player.push_at(0, vec![1; 1_920]);
            thread::sleep(Duration::from_millis(2));
        }
        assert!(player.shared.refused.load(Ordering::Relaxed) > 0, "nothing takes the packets");
    }

    #[test]
    fn a_program_that_hangs_is_ended_and_nobody_waits() {
        let (output, process) = hanging();
        let (said, says) = mpsc::channel();
        let report: Report = Box::new(move |why, _| {
            let _ = said.send(why);
        });
        let player = Player::start_sound(output, report).unwrap();
        send_until_stuck(&player);
        assert!(process.exists());
        let dropped = Instant::now();
        drop(player);
        assert!(dropped.elapsed() < END_WITHIN / 2, "{:?}", dropped.elapsed());
        // The thread ends too, and leaves no process behind, not even a dead one.
        while says.recv_timeout(Duration::from_secs(10)).unwrap() != ReportWhy::Ended {}
        assert!(!process.exists());
    }

    #[test]
    fn a_microphone_is_not_waited_for_without_end() {
        let (output, process) = hanging();
        let player = Player::start_microphone(output).unwrap();
        send_until_stuck(&player);
        let dropped = Instant::now();
        drop(player);
        assert!(dropped.elapsed() < Duration::from_secs(10), "{:?}", dropped.elapsed());
        assert!(!process.exists());
    }
}
