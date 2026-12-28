// SPDX-License-Identifier: GPL-3.0-or-later
//! One recording being made: a thread that encodes pictures, one that mixes
//! and encodes the sound, and one that writes the file, held together by the
//! recording's clock.

use std::{
    collections::VecDeque,
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::{
    pc_mirror::{ScreenEncoder, monotonic_us},
    sys::{
        fmp4::{self, AudioTrack, Finished, HybridWriter, VideoCodec, VideoTrack},
        mp4::LiveAac,
    },
};

use super::{
    hand::Hand,
    mix::RATE,
    pace::Effort,
    quality::{Codec, Recipe, Shape, open_encoder},
    sound::{SharedVoice, Track, lock},
    source::{Frame, Slot, Taken},
    stage::Stage,
    timeline::Timeline,
};

/// The sound's bits a second.
pub(crate) const SOUND_BITRATE: u32 = 160_000;
/// The longest the screen thread sleeps: it notices a start, a pause and the
/// end this fast.
const LOOK_EVERY: Duration = Duration::from_millis(20);
const SOUND_EVERY: Duration = Duration::from_millis(40);
/// A screen that stands still is encoded again this often, so that the file
/// keeps growing and can be sought in.
const STILL_US: u64 = 500_000;
/// Pictures and sound that may wait for the disk: some ten seconds.
const WAITING: usize = 1024;
/// Kept free beside the recording for the end of the file.
const RESERVE: i64 = 8 << 20;

/// Why a recording can't go on. What was recorded is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The disk is full.
    Full,
    ScreenGone,
    Failed(String),
}

pub(crate) type OnFault = Arc<dyn Fn(Fault) + Send + Sync>;

/// Encodes pictures: this computer's encoder, or a test's.
pub(crate) trait Encode {
    /// Gives the packets that came out, each with whether it's a keyframe.
    fn encode(&mut self, nv12: &[u8], time_us: u64) -> Result<Vec<(bool, Vec<u8>)>, String>;
    fn request_keyframe(&mut self);
    /// Whether a packet may be an earlier picture's.
    fn runs_behind(&self) -> bool;
}

struct Screen {
    encoder: ScreenEncoder,
    never: AtomicBool,
}

impl Encode for Screen {
    fn encode(&mut self, nv12: &[u8], time_us: u64) -> Result<Vec<(bool, Vec<u8>)>, String> {
        let hns = i64::try_from(time_us.saturating_mul(10)).unwrap_or(i64::MAX);
        self.encoder.encode(nv12, hns, 0, &self.never)
    }

    fn request_keyframe(&mut self) {
        self.encoder.request_keyframe();
    }

    fn runs_behind(&self) -> bool {
        !self.encoder.is_software()
    }
}

/// Makes the encoder on the thread that uses it.
pub(crate) type MakeEncoder = Box<dyn FnOnce() -> Result<Box<dyn Encode>, String> + Send>;

/// This computer's encoder.
pub(crate) fn open_screen_encoder(recipe: Recipe) -> Result<Box<dyn Encode>, String> {
    let screen = screen(recipe)?;
    if !screen.encoder.keep_every_picture() {
        tracing::warn!("the encoder may leave pictures out");
    }
    Ok(Box::new(screen))
}

fn screen(Recipe { shape, bitrate }: Recipe) -> Result<Screen, String> {
    let encoder = open_encoder(shape, bitrate)?;
    // The file has room for one set only.
    if !encoder.keep_parameter_sets() {
        return Err("the encoder changes its parameter sets".into());
    }
    Ok(Screen { encoder, never: AtomicBool::new(false) })
}

/// `named` hears which encoder it is.
pub(crate) fn screen_encoder(recipe: Recipe, named: impl FnOnce(&str) + Send + 'static) -> MakeEncoder {
    Box::new(move || {
        let screen = screen(recipe)?;
        let name = screen.encoder.name();
        tracing::info!(encoder = name, ?recipe, "recording the screen");
        named(&name);
        Ok(Box::new(screen))
    })
}

/// What goes to the file.
enum Piece {
    Picture {
        time_us: u64,
        keyframe: bool,
        annexb: Vec<u8>,
    },
    Sound(Vec<u8>),
    /// What was noted about it, once it's over.
    Sights(Vec<u8>),
}

/// Decides which pictures are encoded, and when each is shown.
struct Pictures {
    encoder: Box<dyn Encode>,
    effort: Effort,
    /// Spent on reading the screen since the last picture was encoded.
    reading_us: u64,
    /// The newest picture, and when it came.
    latest: Option<Frame>,
    /// It isn't encoded yet.
    fresh: bool,
    hand: Hand,
    /// The camera in the video.
    stage: Option<Stage>,
    recording: bool,
    /// The next picture isn't due before this, in the recording's time.
    due_us: u64,
    last_us: Option<u64>,
    /// The times of pictures whose packets are still to come.
    times: VecDeque<u64>,
    keyed: bool,
    encoded: u64,
}

impl Pictures {
    fn new(encoder: Box<dyn Encode>, shape: &Shape, latest: Option<Vec<u8>>, stage: Option<Stage>) -> Self {
        Self {
            encoder,
            effort: Effort::new(shape.fps),
            reading_us: 0,
            latest: latest.map(|nv12| Frame { nv12, at_us: 0, took_us: 0 }),
            fresh: false,
            hand: Hand::new(shape.width, shape.height),
            stage,
            recording: false,
            due_us: 0,
            last_us: None,
            times: VecDeque::new(),
            keyed: false,
            encoded: 0,
        }
    }

    /// Takes a new picture and gives back the buffer of the one before.
    fn take(&mut self, frame: Frame) -> Option<Vec<u8>> {
        self.fresh = true;
        // The screen is read before the recording starts and in a pause too.
        self.reading_us = if self.recording { self.reading_us + frame.took_us } else { 0 };
        self.latest.replace(frame).map(|before| before.nv12)
    }

    /// The last picture took `encoding_us` to encode. Pictures are read and
    /// encoded side by side: the slower of the two counts.
    fn worked(&mut self, encoding_us: u64, now_us: u64) -> Option<u32> {
        let took_us = encoding_us.max(std::mem::take(&mut self.reading_us));
        self.effort.worked(took_us, now_us)
    }

    /// Encodes what is due at `now_us`.
    fn step(
        &mut self,
        now_us: u64,
        timeline: &Mutex<Timeline>,
        out: &mut impl FnMut(Piece),
    ) -> Result<(), String> {
        let came_us = self.latest.as_ref().filter(|_| self.fresh).map(|frame| frame.at_us);
        let came_us = came_us.max(self.stage.as_ref().and_then(|stage| stage.news(now_us)));
        let came_us = came_us.max(self.hand.news(now_us));
        let fresh = came_us.is_some();
        let (newest_us, took_us) = self.latest.as_ref().map_or((0, 0), |f| (f.at_us, f.took_us));
        let (now, came, began, shows, over) = {
            let mut timeline = lock(timeline);
            let came = came_us.and_then(|at| timeline.time_of(at));
            let shows = timeline.shows(now_us, newest_us, took_us);
            self.hand.note(&timeline);
            (timeline.time_of(now_us), came, timeline.stretch_at(now_us), shows, timeline.is_over())
        };
        let Some(now) = now else {
            self.effort.rest();
            let stops = std::mem::take(&mut self.recording);
            if stops {
                self.hand.rests(self.last_us.unwrap_or(0));
            }
            let last = stops && over;
            // The last picture before the end still belongs to it.
            return match came {
                Some(came) if last => self.encode(came, out),
                // It was over before a picture could be in it.
                _ if over && self.encoded == 0 => self.encode(0, out),
                _ => Ok(()),
            };
        };
        if !shows {
            self.recording = false;
            return Ok(());
        }
        let interval_us = self.effort.interval_us();
        if !std::mem::replace(&mut self.recording, true) {
            // What's on the screen when a stretch of recording begins: a
            // desktop that stands still sends no picture by itself. It also
            // stands for the time before it.
            self.encoder.request_keyframe();
            self.due_us = now + interval_us;
            return self.encode(began.unwrap_or(now), out);
        }
        // A little early is on time: pictures don't come in even steps.
        if fresh && now + interval_us / 4 >= self.due_us {
            self.due_us = if now > self.due_us + interval_us { now } else { self.due_us } + interval_us;
            return self.encode(came.unwrap_or(now), out);
        }
        if !fresh && self.last_us.is_none_or(|last| now >= last + STILL_US) {
            return self.encode(now, out);
        }
        Ok(())
    }

    fn encode(&mut self, time_us: u64, out: &mut impl FnMut(Piece)) -> Result<(), String> {
        let Some(frame) = &mut self.latest else { return Ok(()) };
        self.encoded += 1;
        // At least a tick of the file's clock after the one before.
        let time_us = self.last_us.map_or(time_us, |last| time_us.max(last + 12));
        self.last_us = Some(time_us);
        if std::mem::take(&mut self.fresh) {
            self.hand.sees(time_us, &frame.nv12);
        }
        let (encoder, stage) = (&mut self.encoder, &mut self.stage);
        let packets = self.hand.play(&mut frame.nv12, time_us, |nv12| match stage {
            Some(stage) => stage.play(nv12, |nv12| encoder.encode(nv12, time_us)),
            None => encoder.encode(nv12, time_us),
        })?;
        if !self.encoder.runs_behind() {
            self.times.clear();
        }
        self.times.push_back(time_us);
        for (keyframe, annexb) in packets {
            let time_us = self.times.pop_front().unwrap_or(time_us);
            // A file begins with a keyframe.
            self.keyed |= keyframe;
            if self.keyed {
                out(Piece::Picture { time_us, keyframe, annexb });
            }
        }
        // An encoder that dropped a picture would run ever further behind.
        while self.times.len() > 4 {
            self.times.pop_front();
        }
        Ok(())
    }
}

/// Space on the disk, let go when the file needs its end written.
struct Reserve(PathBuf);

/// The reserve's name beside the recording at `path`.
pub(crate) fn reserve_path(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.reserve")))
}

impl Reserve {
    /// Where the disk can't set space aside there's none.
    fn beside(path: &Path) -> Option<Self> {
        let path = reserve_path(path)?;
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&path)
            .ok()?;
        let reserve = Self(path);
        fmp4::set_aside(&file, RESERVE).then_some(reserve)
    }
}

impl Drop for Reserve {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// What a recording is made from.
pub(crate) struct Parts {
    pub(crate) path: PathBuf,
    pub(crate) recipe: Recipe,
    pub(crate) encoder: MakeEncoder,
    pub(crate) slot: Arc<Slot>,
    /// What's on the screen now.
    pub(crate) latest: Option<Vec<u8>>,
    pub(crate) stage: Option<Stage>,
    /// Empty for a recording without sound.
    pub(crate) voices: Vec<SharedVoice>,
    pub(crate) on_fault: OnFault,
}

/// A recording: everything runs from the start, but nothing is recorded
/// before [`Take::begin`].
pub(crate) struct Take {
    timeline: Arc<Mutex<Timeline>>,
    bytes: Arc<AtomicU64>,
    discard: Arc<AtomicBool>,
    pictures: Option<JoinHandle<Option<Vec<u8>>>>,
    sound: Option<JoinHandle<()>>,
    writer: Option<JoinHandle<io::Result<Option<Finished>>>>,
}

/// How a recording ended.
pub(crate) struct Ended {
    /// The file, or `None` when it was thrown away.
    pub(crate) file: io::Result<Option<Finished>>,
    /// What was on the screen last, to start another one from.
    pub(crate) latest: Option<Vec<u8>>,
}

fn thread<T: Send + 'static>(
    name: &str,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>, String> {
    std::thread::Builder::new().name(name.into()).spawn(run).map_err(|e| e.to_string())
}

impl Take {
    pub(crate) fn start(parts: Parts) -> Result<Take, Fault> {
        let Parts { path, recipe, encoder, slot, latest, stage, voices, on_fault } = parts;
        // Without a sound encoder here it's a recording without sound.
        let aac = (!voices.is_empty())
            .then(|| LiveAac::new(RATE, SOUND_BITRATE))
            .and_then(|aac| aac.inspect_err(|error| tracing::warn!(%error, "recording without sound")).ok());
        let codec = match recipe.shape.codec {
            Codec::H264 => VideoCodec::H264,
            Codec::Hevc => VideoCodec::H265,
        };
        let shape = recipe.shape;
        let video = VideoTrack { codec, width: shape.width, height: shape.height };
        let audio = AudioTrack { sample_rate: RATE, channels: 2, priming: LiveAac::PRIMING };
        let mut file =
            HybridWriter::create(&path, video, aac.is_some().then_some(audio)).map_err(fault_of)?;
        file.keep_about(recipe.to_bytes());
        let reserve = Reserve::beside(&path);

        let (pieces, waiting) = sync_channel(WAITING);
        let mut take = Take {
            timeline: Arc::default(),
            bytes: Arc::default(),
            discard: Arc::default(),
            pictures: None,
            sound: None,
            writer: None,
        };
        let writer = Writer {
            path,
            file,
            reserve,
            timeline: Arc::clone(&take.timeline),
            bytes: Arc::clone(&take.bytes),
            discard: Arc::clone(&take.discard),
            on_fault: Arc::clone(&on_fault),
        };
        take.writer = Some(thread("recorder-file", move || writer.run(&waiting)).map_err(Fault::Failed)?);
        let sound = aac.map(|aac| (voices, aac));
        let pictures = move |encoder| {
            let mut pictures = Pictures::new(encoder, &shape, latest, stage);
            pictures.effort.go_on_at(slot.fps());
            (pictures, slot)
        };
        match take.start_encoding(encoder, pictures, sound, pieces, on_fault) {
            Ok(()) => Ok(take),
            Err(error) => {
                take.end(false);
                Err(Fault::Failed(error))
            }
        }
    }

    fn start_encoding(
        &mut self,
        encoder: MakeEncoder,
        pictures: impl FnOnce(Box<dyn Encode>) -> (Pictures, Arc<Slot>) + Send + 'static,
        sound: Option<(Vec<SharedVoice>, LiveAac)>,
        pieces: SyncSender<Piece>,
        on_fault: OnFault,
    ) -> Result<(), String> {
        let (ready, made) = sync_channel(1);
        let run = {
            let (timeline, pieces) = (Arc::clone(&self.timeline), pieces.clone());
            let on_fault = Arc::clone(&on_fault);
            move || match encoder() {
                Ok(encoder) => {
                    let _ = ready.send(Ok(()));
                    let (pictures, slot) = pictures(encoder);
                    encode_pictures(pictures, &slot, &timeline, &pieces, &on_fault)
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                    None
                }
            }
        };
        self.pictures = Some(thread("recorder-video", run)?);
        made.recv().map_err(|_| "the encoder's thread ended".to_owned())??;
        if let Some((voices, aac)) = sound {
            let track = Track::new(Arc::clone(&self.timeline), voices);
            self.sound =
                Some(thread("recorder-audio", move || encode_sound(track, aac, &pieces, &on_fault))?);
        }
        Ok(())
    }

    /// The first moment of the recording is now. Its pictures come once the
    /// recorder's own windows are gone from the screen ([`Take::clear`]), and
    /// `longest` from now in any case.
    pub(crate) fn begin(&self, longest: Duration) {
        self.go_on(longest, Timeline::start);
    }

    fn go_on(&self, longest: Duration, how: fn(&mut Timeline, u64)) {
        let (now_us, mut timeline) = (monotonic_us(), lock(&self.timeline));
        how(&mut timeline, now_us);
        timeline.hide(now_us + longest.as_micros() as u64);
    }

    /// The recorder's own windows are closed. The desktop needs `settle` to
    /// take them off the screen.
    pub(crate) fn clear(&self, settle: Duration) {
        lock(&self.timeline).clear(monotonic_us(), settle.as_micros() as u64);
    }

    /// Whether they may still be in the newest picture.
    pub(crate) fn is_hidden(&self) -> bool {
        lock(&self.timeline).is_hidden()
    }

    pub(crate) fn pause(&self) {
        lock(&self.timeline).pause(monotonic_us());
    }

    /// Goes on now, with pictures as in [`Take::begin`].
    pub(crate) fn resume(&self, longest: Duration) {
        self.go_on(longest, Timeline::resume);
    }

    /// How long the recording is so far.
    pub(crate) fn recorded(&self) -> Duration {
        Duration::from_micros(lock(&self.timeline).recorded_us(monotonic_us()))
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// Nothing after this moment belongs to the recording.
    pub(crate) fn stop(&self) {
        let mut timeline = lock(&self.timeline);
        if !timeline.is_over() {
            timeline.stop(monotonic_us());
        }
    }

    /// Ends the recording, and keeps the file or deletes it.
    pub(crate) fn end(&mut self, keep: bool) -> Ended {
        self.stop();
        self.discard.store(!keep, Ordering::Relaxed);
        let latest = self.pictures.take().and_then(|t| t.join().ok()).flatten();
        if let Some(sound) = self.sound.take() {
            let _ = sound.join();
        }
        let file = match self.writer.take().map(JoinHandle::join) {
            Some(Ok(file)) => file,
            _ => Err(io::Error::other("the file's thread ended")),
        };
        Ended { file, latest }
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        if self.writer.is_some() {
            // Never thrown away by accident.
            self.end(true);
        }
    }
}

fn fault_of(error: io::Error) -> Fault {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Fault::Full,
        _ => Fault::Failed(error.to_string()),
    }
}

/// Runs until the recording is over, and gives the last picture back.
fn encode_pictures(
    mut pictures: Pictures,
    slot: &Slot,
    timeline: &Mutex<Timeline>,
    pieces: &SyncSender<Piece>,
    on_fault: &OnFault,
) -> Option<Vec<u8>> {
    let mut gone = false;
    loop {
        match slot.take(LOOK_EVERY) {
            Taken::New(frame) => {
                if let Some(buffer) = pictures.take(frame) {
                    slot.give_back(buffer);
                }
            }
            Taken::Nothing => {}
            Taken::Ended => {
                if !std::mem::replace(&mut gone, true) {
                    on_fault(Fault::ScreenGone);
                }
                std::thread::sleep(LOOK_EVERY);
            }
        }
        if let Some(latest) = &pictures.latest {
            slot.lend(&latest.nv12);
        }
        pictures.hand.follow(&slot.mouse);
        let over = lock(timeline).is_over();
        let (began, before) = (monotonic_us(), pictures.encoded);
        let encoded = pictures.step(began, timeline, &mut |piece| {
            let _ = pieces.send(piece);
        });
        if pictures.encoded != before {
            let now = monotonic_us();
            if let Some(fps) = pictures.worked(now - began, now) {
                tracing::info!(fps, "the recording has another number of pictures a second now");
                slot.set_fps(fps);
            }
        }
        if let Err(error) = encoded {
            tracing::warn!(%error, "the recording's encoder failed");
            on_fault(Fault::Failed(error));
            break;
        }
        if over {
            break;
        }
    }
    if let Some(sights) = pictures.hand.report() {
        let _ = pieces.send(Piece::Sights(sights));
    }
    pictures.latest.map(|frame| frame.nv12)
}

fn encode_sound(mut track: Track, mut aac: LiveAac, pieces: &SyncSender<Piece>, on_fault: &OnFault) {
    let send = |frame: &[u8]| {
        let _ = pieces.send(Piece::Sound(frame.to_vec()));
    };
    loop {
        match track.advance(monotonic_us(), |pcm| aac.encode(pcm, send)) {
            Ok(true) => std::thread::sleep(SOUND_EVERY),
            Ok(false) => break,
            Err(error) => {
                tracing::warn!(%error, "the recording's sound encoder failed");
                return on_fault(Fault::Failed(error));
            }
        }
    }
    if let Err(error) = aac.encode(&[], send) {
        tracing::warn!(%error, "the end of the recording's sound is missing");
    }
}

/// The thread that owns the file.
struct Writer {
    path: PathBuf,
    file: HybridWriter,
    reserve: Option<Reserve>,
    timeline: Arc<Mutex<Timeline>>,
    bytes: Arc<AtomicU64>,
    discard: Arc<AtomicBool>,
    on_fault: OnFault,
}

/// Microseconds in the file's 90 kHz.
fn ticks(us: u64) -> u64 {
    us.saturating_mul(9) / 100
}

impl Writer {
    fn run(mut self, pieces: &Receiver<Piece>) -> io::Result<Option<Finished>> {
        let mut failed = false;
        // Taken to the end even when nothing more is written, so that the
        // threads that send never wait for a disk that's full.
        for piece in pieces {
            if failed || self.discard.load(Ordering::Relaxed) {
                continue;
            }
            let written = match piece {
                Piece::Picture { time_us, keyframe, annexb } => {
                    self.file.video(ticks(time_us), keyframe, &annexb)
                }
                Piece::Sound(frame) => self.file.audio(&frame),
                Piece::Sights(sights) => {
                    self.file.keep_sights(sights);
                    Ok(())
                }
            };
            if let Err(error) = written {
                failed = true;
                tracing::warn!(%error, "the recording can't be written on");
                (self.on_fault)(fault_of(error));
            }
            self.bytes.store(self.file.bytes(), Ordering::Relaxed);
        }
        self.reserve = None;
        if self.discard.load(Ordering::Relaxed) {
            drop(self.file);
            return fs::remove_file(&self.path).map(|()| None);
        }
        let end = lock(&self.timeline).recorded_us(monotonic_us());
        self.file.finish(ticks(end)).map(Some)
    }
}

#[cfg(test)]
mod tests;
