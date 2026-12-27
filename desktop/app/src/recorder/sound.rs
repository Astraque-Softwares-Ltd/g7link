// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds a recording takes, what the PC plays and a microphone, and the
//! track they make. Read with `parec` or `pw-record`, whichever this PC has,
//! from the chosen microphone or the desktop's default devices, also when
//! those change.

use std::{
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::{pc_mirror::monotonic_us, sys::mp4::LiveAac};

use super::{
    devices::{Device, Kind},
    mix::{BLOCK, Edges, Pcm, RATE, Voice, mix},
    take::SOUND_BITRATE,
    timeline::{BLOCK_US, Block, Timeline},
};

/// How often the programs that read are looked after.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Every so many looks, whether the default device is still the same.
const DEVICE_EVERY: u32 = 3;
/// What's read at a time: 10 ms of 16-bit stereo.
const PIECE: usize = BLOCK * 4;

pub(crate) type SharedVoice = Arc<Mutex<Voice>>;

pub(crate) fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

const TOOLS: [&str; 2] = ["parec", "pw-record"];

/// Whether this PC can record sound: it has an encoder for it, and a program
/// that reads it.
pub(crate) fn available() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let installed = |tool: &&str| std::env::split_paths(&path).any(|folder| folder.join(tool).is_file());
    TOOLS.iter().any(installed) && LiveAac::new(RATE, SOUND_BITRATE).is_ok()
}

/// The arguments for one of [`TOOLS`]. "Passive" lets the sound card sleep
/// while the PC plays nothing.
fn arguments(tool: &str, kind: Kind, device: &Device) -> Vec<String> {
    let own = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    if tool == "parec" {
        let mut args = own(&["--raw", "--format=s16le", "--rate=48000", "--channels=2", "--latency-msec=20"]);
        let device = match (kind, device) {
            (Kind::Pc, Device::Named(sink)) if sink.ends_with(".monitor") => sink.clone(),
            (Kind::Pc, Device::Named(sink)) => format!("{sink}.monitor"),
            (Kind::Pc, _) => "@DEFAULT_MONITOR@".to_owned(),
            (Kind::Microphone, Device::Named(source)) => source.clone(),
            (Kind::Microphone, _) => "@DEFAULT_SOURCE@".to_owned(),
        };
        if kind == Kind::Pc {
            args.push("--property=node.passive=true".to_owned());
        }
        args.push(format!("--device={device}"));
        return args;
    }
    let mut args = own(&["--raw", "--format=s16", "--rate=48000", "--channels=2", "--latency=20ms"]);
    if kind == Kind::Pc {
        args.extend(own(&["-P", "stream.capture.sink=true", "-P", "node.passive=true"]));
    }
    if let Device::Named(name) = device {
        args.extend(["--target".to_owned(), name.strip_suffix(".monitor").unwrap_or(name).to_owned()]);
    }
    args.push("-".to_owned());
    args
}

/// A program that reads a sound now.
struct Reading {
    child: Child,
    reader: Option<JoinHandle<()>>,
    /// It has delivered something.
    heard: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// One sound, kept coming: a program that ends is started again, and a
/// changed default device is followed.
struct Tap {
    kind: Kind,
    voice: SharedVoice,
    /// The microphone the user chose.
    wanted: Option<String>,
    /// Bluetooth microphones aren't opened.
    spares_headsets: bool,
    device: Device,
    tool: usize,
    reading: Option<Reading>,
}

impl Tap {
    fn look_after(&mut self, ask_device: bool) {
        if ask_device {
            let mut device = Device::ask(self.kind, self.wanted.as_deref());
            if self.spares_headsets && device.is_bluetooth() {
                device = Device::Missing;
            }
            if device != self.device {
                if self.reading.take().is_some() {
                    tracing::info!(kind = ?self.kind, "the recording follows another sound device");
                }
                self.device = device;
            }
        }
        if let Some(reading) = &mut self.reading
            && !matches!(reading.child.try_wait(), Ok(None))
        {
            // One that never worked gives way to the other program.
            if !reading.heard.load(Ordering::Relaxed) {
                self.tool = (self.tool + 1) % TOOLS.len();
            }
            self.reading = None;
        }
        if self.reading.is_none() && self.device != Device::Missing {
            self.reading = self.start();
        }
    }

    fn start(&mut self) -> Option<Reading> {
        for _ in TOOLS {
            let tool = TOOLS[self.tool];
            let mut command = Command::new(tool);
            command
                .args(arguments(tool, self.kind, &self.device))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            crate::sys::ends_with_app(&mut command);
            match command.spawn() {
                Ok(child) => return self.read(child),
                Err(error) => {
                    tracing::debug!(%error, tool, "can't read sound with this program");
                    self.tool = (self.tool + 1) % TOOLS.len();
                }
            }
        }
        None
    }

    fn read(&self, mut child: Child) -> Option<Reading> {
        let stdout = child.stdout.take();
        let heard = Arc::new(AtomicBool::new(false));
        let mut reading = Reading { child, reader: None, heard: Arc::clone(&heard) };
        let (mut stdout, voice) = (stdout?, Arc::clone(&self.voice));
        let read = move || {
            let mut piece = [0u8; PIECE];
            while stdout.read_exact(&mut piece).is_ok() {
                heard.store(true, Ordering::Relaxed);
                let at_us = monotonic_us();
                lock(&voice).push(&piece, at_us);
            }
        };
        reading.reader = std::thread::Builder::new().name("recorder-tap".into()).spawn(read).ok();
        reading.reader.is_some().then_some(reading)
    }
}

/// Which sounds are read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Wanted {
    pub(crate) pc: bool,
    pub(crate) microphone: bool,
    /// The chosen microphone; `None` is the desktop's default one.
    pub(crate) device: Option<String>,
    /// Without the noise around it.
    pub(crate) cleaned: bool,
    /// Only to see how loud the microphone is: a Bluetooth headset is left
    /// alone, as opening it spoils what it plays.
    pub(crate) only_level: bool,
}

/// The sounds being read, from when it's opened until it's dropped.
pub(crate) struct Ears {
    pc: Option<SharedVoice>,
    microphone: Option<SharedVoice>,
    stop: Option<Sender<()>>,
    keeper: Option<JoinHandle<()>>,
}

impl Ears {
    /// `None` when neither is wanted, or no thread could be started.
    pub(crate) fn open(wanted: Wanted) -> Option<Ears> {
        let shared = |voice| Arc::new(Mutex::new(voice));
        let pc = wanted.pc.then(|| shared(Voice::new()));
        let microphone = if wanted.cleaned { Voice::cleaned } else { Voice::new };
        let microphone = wanted.microphone.then(|| shared(microphone()));
        let tap = |kind, voice: &Option<SharedVoice>, device: Option<String>| {
            Some(Tap {
                kind,
                voice: Arc::clone(voice.as_ref()?),
                wanted: device,
                spares_headsets: wanted.only_level,
                device: Device::Default,
                tool: 0,
                reading: None,
            })
        };
        let taps = [tap(Kind::Pc, &pc, None), tap(Kind::Microphone, &microphone, wanted.device.clone())];
        let mut taps: Vec<Tap> = taps.into_iter().flatten().collect();
        if taps.is_empty() {
            return None;
        }
        let (stop, stopped) = channel();
        // The programs end with the thread that starts them, so it's this one's.
        let keep = move || keep_reading(&mut taps, &stopped);
        let keeper = std::thread::Builder::new().name("recorder-sound".into()).spawn(keep).ok()?;
        Some(Ears { pc, microphone, stop: Some(stop), keeper: Some(keeper) })
    }

    /// How loud the microphone was since this was asked last, from 0 to 1.
    pub(crate) fn level(&self) -> f32 {
        self.microphone.as_ref().map_or(0.0, |voice| shown_level(lock(voice).loudest()))
    }

    /// The microphone sends sound without anything in it: it's switched off
    /// somewhere. Not known before it sent a few seconds' worth.
    pub(crate) fn hears_nothing(&self) -> bool {
        self.microphone.as_ref().is_some_and(|voice| lock(voice).is_dead())
    }

    pub(crate) fn has_microphone(&self) -> bool {
        self.microphone.is_some()
    }

    pub(crate) fn voices(&self) -> Vec<SharedVoice> {
        self.pc.iter().chain(&self.microphone).cloned().collect()
    }

    pub(crate) fn mute_microphone(&self, muted: bool) {
        if let Some(voice) = &self.microphone {
            lock(voice).set_muted(muted);
        }
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(keeper) = self.keeper.take() {
            let _ = keeper.join();
        }
    }
}

/// Where a loudness is on a meter, from 0 to 1: 60 dB below full is nothing.
fn shown_level(loudness: f32) -> f32 {
    (loudness.max(1e-6).log10() * 20.0 / 60.0 + 1.0).clamp(0.0, 1.0)
}

fn keep_reading(taps: &mut [Tap], stopped: &Receiver<()>) {
    let mut look = 0u32;
    loop {
        for tap in taps.iter_mut() {
            tap.look_after(look.is_multiple_of(DEVICE_EVERY));
        }
        look = look.wrapping_add(1);
        if stopped.recv_timeout(LOOK_EVERY) != Err(RecvTimeoutError::Timeout) {
            return;
        }
    }
}

/// How long after its time a block is mixed. By then every source has sent
/// it, also one that comes in large pieces, and a pause or the end that
/// touches it is known.
const DELAY_US: u64 = 250_000;

/// The recording's sound, made one block for each recorded one.
pub(crate) struct Track {
    timeline: Arc<Mutex<Timeline>>,
    voices: Vec<SharedVoice>,
    /// The next block, counted from the recording's start, pauses included.
    next: u64,
}

impl Track {
    pub(crate) fn new(timeline: Arc<Mutex<Timeline>>, voices: Vec<SharedVoice>) -> Self {
        Self { timeline, voices, next: 0 }
    }

    /// Mixes the blocks due at `now_us` and gives each recorded one to
    /// `block`. `false` once the recording is over and all of it was given.
    pub(crate) fn advance(
        &mut self,
        now_us: u64,
        mut block: impl FnMut(&Pcm) -> Result<(), String>,
    ) -> Result<bool, String> {
        let mut pcm: Pcm = [0; BLOCK * 2];
        loop {
            let (what, at_us) = {
                let timeline = lock(&self.timeline);
                let Some(origin) = timeline.origin_us() else { return Ok(!timeline.is_over()) };
                let what = timeline.block(self.next);
                let at_us = origin + self.next * BLOCK_US;
                if what != Block::Over && at_us + DELAY_US > now_us {
                    return Ok(true);
                }
                (what, at_us)
            };
            let edges = match what {
                Block::Over => return Ok(false),
                Block::Recorded { first, last } => Some(Edges { first, last }),
                Block::Skipped => None,
            };
            {
                let mut held: Vec<_> = self.voices.iter().map(|voice| lock(voice)).collect();
                let mut voices: Vec<&mut Voice> = held.iter_mut().map(|voice| &mut **voice).collect();
                // Taken in a pause as well, so that every source stays in step.
                mix(&mut voices, at_us, edges.unwrap_or_default(), &mut pcm);
            }
            if edges.is_some() {
                block(&pcm)?;
            }
            self.next += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_reads_the_same_sound() {
        let (sink, source) = (Device::Named("speakers".into()), Device::Named("yeti".into()));
        let args = |tool, kind, device: &Device| arguments(tool, kind, device).join(" ");
        let parec = args("parec", Kind::Pc, &sink);
        assert!(parec.ends_with("--property=node.passive=true --device=speakers.monitor"), "{parec}");
        assert!(args("parec", Kind::Pc, &Device::Default).ends_with("--device=@DEFAULT_MONITOR@"));
        let parec = args("parec", Kind::Microphone, &source);
        assert!(parec.ends_with("--device=yeti") && !parec.contains("passive"), "{parec}");
        assert!(args("parec", Kind::Microphone, &Device::Default).ends_with("--device=@DEFAULT_SOURCE@"));
        let pw = args("pw-record", Kind::Pc, &sink);
        assert!(pw.contains("stream.capture.sink=true") && pw.ends_with("--target speakers -"), "{pw}");
        let pw = args("pw-record", Kind::Microphone, &Device::Default);
        assert!(!pw.contains("capture.sink") && !pw.contains("--target") && pw.ends_with(" -"), "{pw}");
    }

    #[test]
    fn a_meter_shows_speech_in_its_middle() {
        assert_eq!(shown_level(0.0), 0.0);
        assert_eq!(shown_level(1.0), 1.0);
        assert!((0.5..0.7).contains(&shown_level(0.05)));
        assert!(shown_level(0.001) < 0.01);
    }

    #[test]
    fn one_block_is_written_for_each_recorded_one_whatever_the_sources_do() {
        const START: u64 = 5_000_000;
        let timeline = Arc::new(Mutex::new(Timeline::default()));
        let voice: SharedVoice = Arc::new(Mutex::new(Voice::new()));
        let mut track = Track::new(Arc::clone(&timeline), vec![Arc::clone(&voice)]);
        let mut written = 0u64;
        let mut going = true;
        for tick in 0..1_000u64 {
            let now = START + tick * 7_300;
            // The source stands still for a while in the middle.
            if !(300..400).contains(&tick) {
                lock(&voice).push(&[1; 350 * 4], now);
            }
            match tick {
                20 => lock(&timeline).start(now),
                200 => lock(&timeline).pause(now),
                350 => lock(&timeline).resume(now),
                800 => lock(&timeline).stop(now),
                _ => {}
            }
            going = track
                .advance(now, |_| {
                    written += 1;
                    Ok(())
                })
                .expect("nothing fails here");
            assert!(going || tick >= 800, "it doesn't end by itself");
        }
        assert!(!going, "it ends once the recording is over");
        assert_eq!(written * BLOCK_US, lock(&timeline).recorded_us(0));
    }

    #[test]
    fn begun_over_it_has_none_of_the_sound_before() {
        const START: u64 = 5_000_000;
        let voice: SharedVoice = Arc::new(Mutex::new(Voice::new()));
        let sound = |level: i16, ms: usize| level.to_le_bytes().repeat(ms * 48 * 2);
        let mut heard = Vec::new();
        for (from, level) in [(START, 8_000), (START + 10_000_000, 100)] {
            let timeline = Arc::new(Mutex::new(Timeline::default()));
            let mut track = Track::new(Arc::clone(&timeline), vec![Arc::clone(&voice)]);
            lock(&timeline).start(from);
            heard.clear();
            for tick in 1..100u64 {
                lock(&voice).push(&sound(level, 10), from + tick * BLOCK_US);
                let keep = |pcm: &Pcm| {
                    heard.extend_from_slice(pcm);
                    Ok(())
                };
                track.advance(from + tick * BLOCK_US, keep).expect("nothing fails here");
            }
            // What comes after a recording is kept until the next one.
            lock(&voice).push(&sound(level, 1_000), from + 2_000_000);
        }
        let loudest = heard.iter().map(|s| s.unsigned_abs()).max();
        assert!(loudest.is_some_and(|loudest| (90..=110).contains(&loudest)), "{loudest:?}");
    }

    #[test]
    fn a_recording_that_never_began_ends_too() {
        let timeline = Arc::new(Mutex::new(Timeline::default()));
        let mut track = Track::new(Arc::clone(&timeline), Vec::new());
        assert_eq!(track.advance(9_000_000, |_| Ok(())), Ok(true));
        lock(&timeline).stop(9_000_000);
        assert_eq!(track.advance(9_000_001, |_| Ok(())), Ok(false));
    }
}
