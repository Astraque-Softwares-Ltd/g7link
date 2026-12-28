// SPDX-License-Identifier: GPL-3.0-or-later
//! Screen recordings as MP4 files that survive a crash ("hybrid MP4").
//!
//! While recording, the file is a fragmented MP4: everything up to its last
//! whole fragment is on the disk and plays. Stopping appends one ordinary index
//! and turns all that came before it into a single `mdat`, so the result is an
//! ordinary MP4 and no sample is copied. [`recover`] does the same for a file
//! that a crash left behind.
//!
//! ```text
//! ftyp | free (16 bytes) | moov (opens the fragments) | moof mdat | ...  while recording
//! ftyp | mdat (64-bit size, reaches up to the index)             | moov  finished
//! ```

use std::{
    fmt,
    fs::{self, File},
    io,
    ops::Range,
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::Duration,
};

mod boxes;
mod finalize;
pub mod read;
mod recover;
#[cfg(test)]
mod tests;

use finalize::{Pictures, Sound, Table};
pub use recover::recover;

pub const VIDEO_TIMESCALE: u32 = 90_000;
/// Samples in one AAC-LC frame.
pub const AAC_FRAME: u32 = 1024;

const SECOND: u64 = VIDEO_TIMESCALE as u64;
/// A fragment ends at the first keyframe after this long; a crash costs about as much.
const CLOSE_AFTER: u64 = 2 * SECOND;
/// It ends without a keyframe once it holds any of these.
const MOST_TIME: u64 = 4 * SECOND;
const MOST_BYTES: usize = 32 << 20;
const MOST_SAMPLES: usize = 100_000;
/// Pictures and sound take turns this often inside a fragment.
const INTERLEAVE: u64 = SECOND;
/// The largest picture or sound frame, for the writer and the reader alike.
const MAX_SAMPLE: usize = 64 << 20;
/// Sound that may wait for the first picture.
const MOST_SOUND_AHEAD: u64 = 60 * SECOND;
/// How long the last picture of a fragment lasts while the next one isn't known.
const USUAL_PICTURE: u32 = VIDEO_TIMESCALE / 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
}

#[derive(Debug, Clone, Copy)]
pub struct VideoTrack {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
}

/// AAC-LC, 1024 samples a frame. `priming` is how many samples the encoder puts
/// before the real sound; an edit list hides them.
#[derive(Debug, Clone, Copy)]
pub struct AudioTrack {
    pub sample_rate: u32,
    pub channels: u8,
    pub priming: u32,
}

impl AudioTrack {
    /// When `sample` (counted with the priming) is heard, in 90 kHz ticks.
    fn heard_at(&self, sample: u64) -> u64 {
        let heard = u128::from(sample.saturating_sub(u64::from(self.priming)));
        let ticks = heard * u128::from(VIDEO_TIMESCALE) / u128::from(self.sample_rate.max(1));
        u64::try_from(ticks).unwrap_or(u64::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub path: PathBuf,
    pub bytes: u64,
    pub duration: Duration,
    /// What went wrong when the newest samples couldn't be written.
    pub lost: Option<io::ErrorKind>,
}

impl Finished {
    fn new(path: &Path, bytes: u64, ticks: u64) -> Self {
        let nanos = (ticks % SECOND) * 1_000_000_000 / SECOND;
        let duration = Duration::new(ticks / SECOND, nanos as u32);
        Finished { path: path.to_path_buf(), bytes, duration, lost: None }
    }
}

/// What the writer, the reader and the recovery need from a file; the tests put
/// one that fails in its place.
trait Disk: fmt::Debug + Send + Sync {
    fn size(&self) -> io::Result<u64>;
    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()>;
    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;
    fn cut(&mut self, size: u64) -> io::Result<()>;
    fn sync_data(&mut self) -> io::Result<()>;
    fn sync_all(&mut self) -> io::Result<()>;
    /// Removes the file from `path`, if that is still where it is.
    fn remove(&self, path: &Path) -> io::Result<()>;
}

impl Disk for File {
    fn size(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        self.read_exact_at(into, at)
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.write_all_at(bytes, at)
    }

    fn cut(&mut self, size: u64) -> io::Result<()> {
        self.set_len(size)
    }

    fn sync_data(&mut self) -> io::Result<()> {
        File::sync_data(self)
    }

    fn sync_all(&mut self) -> io::Result<()> {
        File::sync_all(self)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let (ours, there) = (self.metadata()?, fs::symlink_metadata(path)?);
        if (ours.dev(), ours.ino()) == (there.dev(), there.ino()) { fs::remove_file(path) } else { Ok(()) }
    }
}

/// Sets `bytes` of the disk aside for `file`. `false` where that can't be done.
pub fn set_aside(file: &File, bytes: i64) -> bool {
    // SAFETY: the descriptor is open for the call, which keeps nothing.
    unsafe { libc::fallocate64(file.as_raw_fd(), 0, 0, bytes) == 0 }
}

fn no_pictures() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "no picture was recorded")
}

/// The parameter sets of a stream, kept in the index and not in the samples.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParameterSets {
    /// H.265 only.
    pub vps: Vec<Vec<u8>>,
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
}

impl ParameterSets {
    /// The list `nal` belongs in, if it is a parameter set.
    fn list_for(&mut self, codec: VideoCodec, nal: &[u8]) -> Option<&mut Vec<Vec<u8>>> {
        match (codec, nal_type(codec, nal)) {
            (VideoCodec::H265, 32) => Some(&mut self.vps),
            (VideoCodec::H264, 7) | (VideoCodec::H265, 33) => Some(&mut self.sps),
            (VideoCodec::H264, 8) | (VideoCodec::H265, 34) => Some(&mut self.pps),
            _ => None,
        }
    }

    fn complete(&self, codec: VideoCodec) -> bool {
        !self.sps.is_empty() && !self.pps.is_empty() && (codec == VideoCodec::H264 || !self.vps.is_empty())
    }
}

fn nal_type(codec: VideoCodec, nal: &[u8]) -> u8 {
    let first = nal.first().copied().unwrap_or(0);
    match codec {
        VideoCodec::H264 => first & 0x1F,
        VideoCodec::H265 => (first >> 1) & 0x3F,
    }
}

/// Whether an MP4 keeps `nal` in the sample: not parameter sets, nor the mark where an access unit starts.
fn is_sample_data(codec: VideoCodec, nal: &[u8]) -> bool {
    let delimiter = if codec == VideoCodec::H264 { 9 } else { 35 };
    nal_type(codec, nal) != delimiter && ParameterSets::default().list_for(codec, nal).is_none()
}

/// The NAL units of an Annex-B access unit, without start codes and padding.
fn split_annexb(data: &[u8]) -> Vec<&[u8]> {
    let mut nals = Vec::new();
    let mut start: Option<usize> = None;
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i + 2] > 1 {
            i += 3;
        } else if data[i..i + 3] == [0, 0, 1] {
            nals.extend(start.map(|from| &data[from..i]));
            i += 3;
            start = Some(i);
        } else {
            i += 1;
        }
    }
    nals.extend(start.map(|from| &data[from..]));
    // A NAL unit never ends in a zero byte: those belong to the next start code.
    for nal in &mut nals {
        *nal = &nal[..nal.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1)];
    }
    nals.retain(|nal| !nal.is_empty());
    nals
}

#[derive(Debug, Clone, Copy)]
struct Picture {
    time: u64,
    duration: u32,
    size: u32,
    keyframe: bool,
}

/// Samples of one track that lie together in a fragment.
#[derive(Debug)]
struct Run {
    sound: bool,
    samples: Range<usize>,
    bytes: Range<usize>,
}

/// What waits in memory until it goes to the file as one fragment.
#[derive(Debug, Default)]
struct Fragment {
    /// The newest time there was when its first sample came.
    from: u64,
    pictures: Vec<Picture>,
    video: Vec<u8>,
    /// The sizes of the sound frames.
    frames: Vec<u32>,
    sound: Vec<u8>,
}

impl Fragment {
    fn is_empty(&self) -> bool {
        self.pictures.is_empty() && self.frames.is_empty()
    }

    fn clear(&mut self) {
        self.pictures.clear();
        self.video.clear();
        self.frames.clear();
        self.sound.clear();
    }

    fn bytes(&self) -> usize {
        self.video.len() + self.sound.len()
    }

    /// The order the samples go to the file in. `heard_at` gives the time of a sound frame.
    fn runs(&self, heard_at: impl Fn(usize) -> u64) -> Vec<Run> {
        let mut runs = Vec::new();
        let (mut picture, mut video) = (0, 0);
        let (mut frame, mut sound) = (0, 0);
        loop {
            let next_picture = self.pictures.get(picture).map(|p| p.time);
            let next_frame = (frame < self.frames.len()).then(|| heard_at(frame));
            let Some(next) = next_picture.into_iter().chain(next_frame).min() else { return runs };
            let until = next.saturating_add(INTERLEAVE);

            let taken = self.pictures[picture..].iter().take_while(|p| p.time < until);
            let (count, size) = taken.fold((0, 0), |(n, size), p| (n + 1, size + p.size as usize));
            if count > 0 {
                runs.push(Run {
                    sound: false,
                    samples: picture..picture + count,
                    bytes: video..video + size,
                });
                (picture, video) = (picture + count, video + size);
            }

            let count = (frame..self.frames.len()).take_while(|&n| heard_at(n) < until).count();
            if count > 0 {
                let size = self.frames[frame..frame + count].iter().map(|&size| size as usize).sum::<usize>();
                runs.push(Run { sound: true, samples: frame..frame + count, bytes: sound..sound + size });
                (frame, sound) = (frame + count, sound + size);
            }
        }
    }
}

/// Writes a recording as it happens. After any error it takes nothing more, and
/// `finish` saves what is there. Dropped without `finish`, it leaves a file that
/// [`recover`] finishes.
#[derive(Debug)]
pub struct HybridWriter {
    path: PathBuf,
    file: Box<dyn Disk>,
    /// Where the last whole fragment ends.
    whole: u64,
    pictures: Pictures,
    sound: Option<Sound>,
    /// Every fragment is on the disk before the next one is written.
    careful: bool,
    fragment: Fragment,
    /// Fragments in the file.
    fragments: u32,
    /// The `moov` that opens the fragments is in the file.
    opened: bool,
    last_picture: Option<u64>,
    /// The newest time of any sample.
    now: u64,
    stopped: Option<io::ErrorKind>,
    /// Where the samples began that a failed write lost.
    lost_from: Option<u64>,
}

impl HybridWriter {
    /// Creates `path`, which must not exist yet.
    pub fn create(path: &Path, video: VideoTrack, audio: Option<AudioTrack>) -> io::Result<Self> {
        let sizes = 1..=u32::from(u16::MAX);
        if !sizes.contains(&video.width) || !sizes.contains(&video.height) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the picture size doesn't fit an MP4"));
        }
        if audio
            .is_some_and(|a| !matches!(a.channels, 1..=6 | 8) || !(7_350..=96_000).contains(&a.sample_rate))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the sound format doesn't fit AAC-LC"));
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(path)?;
        // Held while it's open: `recover` leaves the file alone. Some network
        // folders have no locks.
        let _ = file.try_lock();
        // So the name survives a power cut too.
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
        Self::start(Box::new(file), path, video, audio)
    }

    fn start(
        mut file: Box<dyn Disk>,
        path: &Path,
        video: VideoTrack,
        audio: Option<AudioTrack>,
    ) -> io::Result<Self> {
        let opening = [&boxes::FTYP[..], &boxes::PLACEHOLDER].concat();
        if let Err(error) = file.write(0, &opening) {
            let _ = file.remove(path);
            return Err(error);
        }
        Ok(HybridWriter {
            path: path.to_path_buf(),
            file,
            whole: opening.len() as u64,
            pictures: Pictures {
                track: video,
                sets: ParameterSets::default(),
                about: Vec::new(),
                sights: Vec::new(),
                samples: Table::pictures(),
            },
            sound: audio.map(|track| Sound { track, samples: Table::sound() }),
            careful: true,
            fragment: Fragment::default(),
            fragments: 0,
            opened: false,
            last_picture: None,
            now: 0,
            stopped: None,
            lost_from: None,
        })
    }

    /// Keeps a few bytes with the recording, for [`Reader`](read::Reader) to
    /// give back. Before the first picture.
    pub fn keep_about(&mut self, about: Vec<u8>) {
        if !self.opened && about.len() <= read::MAX_ABOUT {
            self.pictures.about = about;
        }
    }

    /// Keeps what was noted while recording, up to 8 MB. Any time before the
    /// end; a crash loses it.
    pub fn keep_sights(&mut self, sights: Vec<u8>) {
        if sights.len() <= read::MAX_SIGHTS {
            self.pictures.sights = sights;
        }
    }

    /// Writes a copy of something that's there already: a crash may cost all
    /// of it, so it needn't wait for the disk before the end.
    pub fn hurry(&mut self) {
        self.careful = false;
    }

    /// Adds an Annex-B access unit shown from `time`, in 90 kHz ticks since the
    /// recording's start. The first one must be a keyframe and is shown from 0.
    /// One that holds only parameter sets is no picture; they count for the next.
    pub fn video(&mut self, time: u64, keyframe: bool, annexb: &[u8]) -> io::Result<()> {
        self.still_going()?;
        let codec = self.pictures.track.codec;
        let mut nals = split_annexb(annexb);
        if nals.is_empty() {
            return Err(self.refuse(io::ErrorKind::InvalidData, "not an Annex-B access unit"));
        }
        self.take_parameter_sets(&nals)?;
        nals.retain(|nal| is_sample_data(codec, nal));
        if nals.is_empty() {
            return Ok(());
        }
        let size = nals.iter().map(|nal| nal.len() + 4).sum::<usize>();
        if size > MAX_SAMPLE {
            return Err(self.refuse(io::ErrorKind::InvalidData, "a picture is too large"));
        }
        if !self.opened {
            self.open_fragments(keyframe)?;
        }

        // A picture lasts at least a tick, and at most what 32 bits hold.
        let time = match self.last_picture {
            Some(last) => time.clamp(last + 1, last + u64::from(u32::MAX)),
            None => 0,
        };
        if self.is_due(time, keyframe, size) {
            self.flush(Some(time))?;
        }
        match self.fragment.pictures.last_mut() {
            Some(before) => before.duration = (time - before.time) as u32,
            None => self.pictures.samples.last_until(time),
        }
        self.begin_sample(time);
        for nal in nals {
            self.fragment.video.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            self.fragment.video.extend_from_slice(nal);
        }
        let picture = Picture { time, duration: USUAL_PICTURE, size: size as u32, keyframe };
        self.fragment.pictures.push(picture);
        self.last_picture = Some(time);
        Ok(())
    }

    /// Adds the next AAC frame; frames follow each other without gaps.
    pub fn audio(&mut self, frame: &[u8]) -> io::Result<()> {
        self.still_going()?;
        let Some(sound) = &self.sound else {
            return Err(self.refuse(io::ErrorKind::InvalidInput, "this recording has no sound track"));
        };
        if frame.is_empty() || frame.len() > MAX_SAMPLE {
            return Err(self.refuse(io::ErrorKind::InvalidData, "not an AAC frame"));
        }
        let index = (sound.samples.len() + self.fragment.frames.len()) as u64;
        let time = sound.track.heard_at(index * u64::from(AAC_FRAME));
        if self.opened {
            if self.is_due(time, false, frame.len()) {
                self.flush(None)?;
            }
        } else if time > MOST_SOUND_AHEAD || self.fragment.bytes() + frame.len() > MOST_BYTES {
            return Err(self.refuse(io::ErrorKind::InvalidInput, "there is sound but no picture yet"));
        }
        self.begin_sample(time);
        self.fragment.frames.push(frame.len() as u32);
        self.fragment.sound.extend_from_slice(frame);
        Ok(())
    }

    /// Bytes in the file so far, waiting ones included.
    pub fn bytes(&self) -> u64 {
        self.whole + self.fragment.bytes() as u64
    }

    /// Ends the recording at `end` (90 kHz): the last picture lasts until then,
    /// and sound after it isn't heard. Turns the file into an ordinary MP4.
    ///
    /// Where a failed write lost the newest samples, the recording ends before
    /// them, and `duration` and `lost` say so. With no picture in it the file is
    /// removed.
    /// Any other error leaves the file as a crash would.
    pub fn finish(mut self, end: u64) -> io::Result<Finished> {
        let last = self.last_picture.unwrap_or(0);
        let mut end = end.clamp(last + 1, last + u64::from(u32::MAX));
        let flushed = self.flush(Some(end));
        if self.pictures.samples.is_empty() {
            let _ = self.file.remove(&self.path);
            return Err(flushed.err().unwrap_or_else(no_pictures));
        }
        if let Some(lost) = self.lost_from {
            end = end.min(lost);
        }
        self.pictures.samples.last_until(end);
        let end = self.pictures.samples.end();
        let index = finalize::index(&self.pictures, self.sound.as_ref(), end)?;
        let bytes = finalize::finalize(&mut *self.file, self.whole, &index)?;
        let lost = self.lost_from.and(self.stopped);
        Ok(Finished { lost, ..Finished::new(&self.path, bytes, end) })
    }

    fn still_going(&self) -> io::Result<()> {
        match self.stopped {
            Some(kind) => Err(io::Error::new(kind, "the recording stopped at an earlier error")),
            None => Ok(()),
        }
    }

    fn refuse(&mut self, kind: io::ErrorKind, why: &'static str) -> io::Error {
        self.stopped = Some(kind);
        io::Error::new(kind, why)
    }

    /// Keeps the parameter sets among `nals`. Once the index holds them they can't change.
    fn take_parameter_sets(&mut self, nals: &[&[u8]]) -> io::Result<()> {
        let codec = self.pictures.track.codec;
        let mut brought = ParameterSets::default();
        for nal in nals {
            if let Some(list) = brought.list_for(codec, nal)
                && !list.iter().any(|set| set == nal)
            {
                list.push(nal.to_vec());
            }
        }
        let known = &mut self.pictures.sets;
        let pairs =
            [(&mut known.vps, brought.vps), (&mut known.sps, brought.sps), (&mut known.pps, brought.pps)];
        let mut changed = false;
        for (known, brought) in pairs {
            if !self.opened && !brought.is_empty() {
                *known = brought;
            } else {
                changed |= brought.iter().any(|set| !known.contains(set));
            }
        }
        if changed {
            return Err(self.refuse(io::ErrorKind::InvalidData, "the video's parameter sets changed"));
        }
        Ok(())
    }

    /// Writes the `moov` that says what the fragments hold.
    fn open_fragments(&mut self, keyframe: bool) -> io::Result<()> {
        if !keyframe {
            return Err(self.refuse(io::ErrorKind::InvalidInput, "the first picture isn't a keyframe"));
        }
        if !self.pictures.sets.complete(self.pictures.track.codec) {
            return Err(self.refuse(io::ErrorKind::InvalidData, "the first keyframe has no parameter sets"));
        }
        let written = boxes::moov(&self.pictures, self.sound.as_ref(), 0).and_then(|moov| {
            self.file.write(self.whole, &moov)?;
            Ok(moov.len() as u64)
        });
        match written {
            Ok(size) => {
                self.whole += size;
                self.opened = true;
                Ok(())
            }
            Err(error) => {
                let _ = self.file.cut(self.whole);
                self.stopped = Some(error.kind());
                Err(error)
            }
        }
    }

    fn begin_sample(&mut self, time: u64) {
        self.now = self.now.max(time);
        if self.fragment.is_empty() {
            self.fragment.from = self.now;
        }
    }

    /// Whether the fragment ends before a sample of `size` bytes at `time`.
    fn is_due(&self, time: u64, keyframe: bool, size: usize) -> bool {
        let fragment = &self.fragment;
        if fragment.is_empty() {
            return false;
        }
        let first = fragment.pictures.first().map_or(fragment.from, |picture| picture.time);
        (keyframe && time.saturating_sub(first) >= CLOSE_AFTER)
            || self.now.max(time) - fragment.from >= MOST_TIME
            || fragment.bytes() + size > MOST_BYTES
            || fragment.pictures.len() + fragment.frames.len() >= MOST_SAMPLES
    }

    /// Writes the waiting fragment. `until` is where its last picture ends, when that is known.
    fn flush(&mut self, until: Option<u64>) -> io::Result<()> {
        if self.fragment.is_empty() || !self.opened {
            return Ok(());
        }
        let before = self.fragment.pictures.iter().rev().nth(1).map(|picture| picture.duration);
        if let Some(last) = self.fragment.pictures.last_mut() {
            // Too short is only a gap that the next fragment's time fills; too long would overlap it.
            last.duration = until.map_or(before.unwrap_or(USUAL_PICTURE), |until| (until - last.time) as u32);
        }
        let written = self.write_fragment();
        if let Err(error) = &written {
            let _ = self.file.cut(self.whole);
            self.stopped = Some(error.kind());
            let first = self.fragment.pictures.first();
            self.lost_from = Some(first.map_or(self.fragment.from, |picture| picture.time));
        }
        self.fragment.clear();
        written
    }

    fn write_fragment(&mut self) -> io::Result<()> {
        let fragment = &self.fragment;
        let track = self.sound.as_ref().map(|sound| sound.track);
        let frames_before = self.sound.as_ref().map_or(0, |sound| sound.samples.len()) as u64;
        let sample_of = |frame: usize| (frames_before + frame as u64) * u64::from(AAC_FRAME);
        let runs = fragment.runs(|frame| track.map_or(0, |track| track.heard_at(sample_of(frame))));

        let head = boxes::fragment_head(self.fragments + 1, fragment, &runs, sample_of(0));
        let mut at = self.whole;
        self.file.write(at, &head)?;
        at += head.len() as u64;
        let first = at;
        for run in &runs {
            let bytes = if run.sound { &fragment.sound } else { &fragment.video };
            self.file.write(at, &bytes[run.bytes.clone()])?;
            at += run.bytes.len() as u64;
        }
        if self.careful {
            self.file.sync_data()?;
        }

        let mut offset = first;
        for run in &runs {
            if run.sound
                && let Some(sound) = &mut self.sound
            {
                sound.samples.start_chunk(offset, sample_of(run.samples.start));
                for &size in &fragment.frames[run.samples.clone()] {
                    sound.samples.push(size, AAC_FRAME, true);
                }
            } else {
                let pictures = &fragment.pictures[run.samples.clone()];
                self.pictures.samples.start_chunk(offset, pictures[0].time);
                for picture in pictures {
                    self.pictures.samples.push(picture.size, picture.duration, picture.keyframe);
                }
            }
            offset += run.bytes.len() as u64;
        }
        self.whole = at;
        self.fragments += 1;
        Ok(())
    }
}
