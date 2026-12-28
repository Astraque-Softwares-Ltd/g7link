// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, Mutex};

use super::{read::Reader, *};

mod crash;
mod hostile;
mod layout;

/// One change to a file, as a crash would find it.
#[derive(Debug, Clone)]
enum Change {
    Write(u64, Vec<u8>),
    Cut(u64),
    Sync,
}

#[derive(Debug, Default)]
struct State {
    bytes: Vec<u8>,
    changes: Vec<Change>,
    keep_changes: bool,
    /// How much the file may still grow; past that the disk is full.
    room: Option<usize>,
    /// The calls, counted from 0, that fail.
    fail: Range<usize>,
    calls: usize,
    removed: bool,
}

/// A file in memory that can run out of room or fail.
#[derive(Debug, Clone, Default)]
struct Memory(Arc<Mutex<State>>);

impl Memory {
    fn of(bytes: &[u8]) -> Self {
        let memory = Memory::default();
        memory.0.lock().unwrap().bytes = bytes.to_vec();
        memory
    }

    fn logging() -> Self {
        let memory = Memory::default();
        memory.0.lock().unwrap().keep_changes = true;
        memory
    }

    fn with(self, set: impl FnOnce(&mut State)) -> Self {
        set(&mut self.0.lock().unwrap());
        self
    }

    fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().bytes.clone()
    }

    fn changes(&self) -> Vec<Change> {
        self.0.lock().unwrap().changes.clone()
    }

    fn boxed(&self) -> Box<dyn Disk> {
        Box::new(self.clone())
    }
}

impl State {
    fn call(&mut self, change: Change) -> io::Result<()> {
        let call = self.calls;
        self.calls += 1;
        if self.fail.contains(&call) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        if self.keep_changes {
            self.changes.push(change);
        }
        Ok(())
    }
}

impl Disk for Memory {
    fn size(&self) -> io::Result<u64> {
        Ok(self.0.lock().unwrap().bytes.len() as u64)
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let state = self.0.lock().unwrap();
        let from = usize::try_from(at).map_err(|_| io::ErrorKind::UnexpectedEof)?;
        let end = from.checked_add(into.len()).ok_or(io::ErrorKind::UnexpectedEof)?;
        into.copy_from_slice(state.bytes.get(from..end).ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        state.call(Change::Write(at, bytes.to_vec()))?;
        let grows = (at as usize + bytes.len()).saturating_sub(state.bytes.len());
        let missing = state.room.map_or(0, |room| grows.saturating_sub(room));
        state.room = state.room.map(|room| room.saturating_sub(grows));
        apply(&mut state.bytes, at, &bytes[..bytes.len() - missing]);
        if missing > 0 { Err(io::Error::from_raw_os_error(libc::ENOSPC)) } else { Ok(()) }
    }

    fn cut(&mut self, size: u64) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        state.call(Change::Cut(size))?;
        let freed = state.bytes.len().saturating_sub(size as usize);
        state.room = state.room.map(|room| room + freed);
        state.bytes.resize(size as usize, 0);
        Ok(())
    }

    fn sync_data(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().call(Change::Sync)
    }

    fn sync_all(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().call(Change::Sync)
    }

    fn remove(&self, _path: &Path) -> io::Result<()> {
        self.0.lock().unwrap().removed = true;
        Ok(())
    }
}

fn apply(file: &mut Vec<u8>, at: u64, bytes: &[u8]) {
    let (at, end) = (at as usize, at as usize + bytes.len());
    if file.len() < end {
        file.resize(end, 0);
    }
    file[at..end].copy_from_slice(bytes);
}

/// Writes bits into a parameter set.
#[derive(Default)]
struct BitWriter(Vec<bool>);

impl BitWriter {
    fn bits(mut self, value: u64, count: u32) -> Self {
        self.0.extend((0..count).rev().map(|bit| (value >> bit) & 1 == 1));
        self
    }

    fn golomb(self, value: u64) -> Self {
        let size = 64 - (value + 1).leading_zeros();
        self.bits(value + 1, 2 * size - 1)
    }

    /// Behind `header`, ended and escaped as a NAL unit is.
    fn nal(mut self, header: &[u8]) -> Vec<u8> {
        self.0.push(true);
        let mut nal = header.to_vec();
        let mut zeros = 0;
        for byte in self.0.chunks(8) {
            let byte = (0..8).fold(0, |value, bit| (value << 1) | u8::from(byte.get(bit) == Some(&true)));
            if zeros >= 2 && byte <= 3 {
                nal.push(3);
                zeros = 0;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            nal.push(byte);
        }
        nal
    }
}

/// Baseline or High, 64x64.
fn h264_sets(high: bool) -> Vec<Vec<u8>> {
    let mut sps =
        BitWriter::default().bits(if high { 100 } else { 66 }, 8).bits(0xC0, 8).bits(31, 8).golomb(0);
    if high {
        sps = sps.golomb(1).golomb(0).golomb(0).bits(0, 2);
    }
    let sps = sps.golomb(0).golomb(2).golomb(1).bits(0, 1).golomb(3).golomb(3).bits(0b1100, 4);
    vec![sps.nal(&[0x67]), vec![0x68, 0xCE, 0x3C, 0x80]]
}

/// Main profile, 64x64, with `sub_layers` temporal layers above the first.
fn h265_sets(sub_layers: u64) -> Vec<Vec<u8>> {
    let mut sps = BitWriter::default().bits(0, 4).bits(sub_layers, 3).bits(1, 1);
    sps = sps.bits(1, 8).bits(0x6000_0000, 32).bits(0x9000_0000_0000, 48).bits(93, 8);
    for _ in 0..sub_layers {
        sps = sps.bits(0b01, 2);
    }
    if sub_layers > 0 {
        sps = sps.bits(0, 2 * (8 - sub_layers as u32));
    }
    for _ in 0..sub_layers {
        sps = sps.bits(90, 8);
    }
    let sps =
        sps.golomb(0).golomb(1).golomb(64).golomb(64).bits(1, 1).golomb(0).golomb(0).golomb(0).golomb(0);
    let sps = sps.golomb(2).golomb(2).golomb(4);
    vec![vec![0x40, 1, 0x0C, 1, 0xFF], sps.nal(&[0x42, 1]), vec![0x44, 1, 0xC1, 0x73]]
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    time: u64,
    keyframe: bool,
    /// As the MP4 has it, each NAL unit behind its size.
    bytes: Vec<u8>,
}

/// What goes into a recording, in the order the recorder gives it.
#[derive(Debug, Clone)]
enum Step {
    Picture { time: u64, keyframe: bool },
    Sound,
}

#[derive(Debug, Clone)]
struct Script {
    video: VideoTrack,
    audio: Option<AudioTrack>,
    sets: Vec<Vec<u8>>,
    steps: Vec<Step>,
    end: u64,
}

impl Script {
    /// `seconds` of `rate` pictures a second with a keyframe every `gop` pictures.
    fn new(codec: VideoCodec, audio: bool, seconds: u64, rate: u64, gop: u64) -> Self {
        let track = AudioTrack { sample_rate: 8_000, channels: 1, priming: 1024 };
        let mut steps = Vec::new();
        let mut frames = 0;
        for picture in 0..seconds * rate {
            let time = picture * SECOND / rate;
            steps.push(Step::Picture { time, keyframe: picture % gop == 0 });
            while audio && track.heard_at((frames + 1) * 1024) < time + SECOND / rate {
                steps.push(Step::Sound);
                frames += 1;
            }
        }
        Script {
            video: VideoTrack { codec, width: 64, height: 64 },
            audio: audio.then_some(track),
            sets: if codec == VideoCodec::H264 { h264_sets(false) } else { h265_sets(0) },
            steps,
            end: seconds * SECOND,
        }
    }

    fn picture(&self, index: usize, keyframe: bool) -> Vec<Vec<u8>> {
        let header: &[u8] = match (self.video.codec, keyframe) {
            (VideoCodec::H264, true) => &[0x65],
            (VideoCodec::H264, false) => &[0x41],
            (VideoCodec::H265, true) => &[0x26, 1],
            (VideoCodec::H265, false) => &[0x02, 1],
        };
        let slice = |part: usize| {
            let mut nal = header.to_vec();
            nal.extend((0..3 + (index * 7 + part) % 11).map(|n| (index + n * 5 + part) as u8 | 0x10));
            nal
        };
        // Some have two slices.
        if index.is_multiple_of(5) { vec![slice(0), slice(1)] } else { vec![slice(0)] }
    }

    fn annexb(&self, index: usize, keyframe: bool) -> Vec<u8> {
        let delimiter =
            if self.video.codec == VideoCodec::H264 { vec![9, 0xF0] } else { vec![0x46, 1, 0x50] };
        let sets = if keyframe { self.sets.clone() } else { Vec::new() };
        let mut out = Vec::new();
        for nal in [vec![delimiter], sets, self.picture(index, keyframe)].concat() {
            // Both kinds of start code, and padding before some.
            out.extend_from_slice(if index.is_multiple_of(2) { &[0, 0, 0, 1] } else { &[0, 0, 1] });
            out.extend_from_slice(&nal);
        }
        out
    }

    fn sound(index: usize) -> Vec<u8> {
        (0..4 + index % 9).map(|n| (index * 3 + n) as u8).collect()
    }

    /// What a reader must find, all of it.
    fn expected(&self) -> (Vec<Shown>, Vec<Vec<u8>>) {
        let (mut pictures, mut sound) = (Vec::new(), Vec::new());
        for step in &self.steps {
            match *step {
                Step::Picture { time, keyframe } => {
                    let nals = self.picture(pictures.len(), keyframe);
                    let bytes = nals.iter().flat_map(|nal| {
                        (nal.len() as u32).to_be_bytes().into_iter().chain(nal.iter().copied())
                    });
                    pictures.push(Shown { time, keyframe, bytes: bytes.collect() });
                }
                Step::Sound => sound.push(Self::sound(sound.len())),
            }
        }
        (pictures, sound)
    }

    fn start(&self, disk: &Memory) -> io::Result<HybridWriter> {
        HybridWriter::start(disk.boxed(), Path::new("/nowhere"), self.video, self.audio)
    }

    fn feed(&self, writer: &mut HybridWriter) -> io::Result<()> {
        let (mut pictures, mut frames) = (0, 0);
        for step in &self.steps {
            match *step {
                Step::Picture { time, keyframe } => {
                    writer.video(time, keyframe, &self.annexb(pictures, keyframe))?;
                    pictures += 1;
                }
                Step::Sound => {
                    writer.audio(&Self::sound(frames))?;
                    frames += 1;
                }
            }
        }
        Ok(())
    }

    fn record(&self, disk: &Memory) -> Finished {
        let mut writer = self.start(disk).unwrap();
        self.feed(&mut writer).unwrap();
        writer.finish(self.end).unwrap()
    }
}

/// Everything in a recording, checked against its tables on the way.
fn read_all(reader: &Reader) -> (Vec<Shown>, Vec<Vec<u8>>) {
    let pictures = &reader.pictures.samples;
    let (mut time, mut key) = (0, 0);
    let mut shown = Vec::new();
    for (index, sample) in pictures.iter().enumerate() {
        assert_eq!(pictures.get(index), Some(sample));
        assert_eq!(sample.time, time, "picture {index} starts where the one before ends");
        assert_eq!((pictures.at(time), pictures.at(time + u64::from(sample.duration) - 1)), (index, index));
        key = if sample.keyframe { index } else { key };
        assert_eq!(pictures.key_of(index), key);
        time += u64::from(sample.duration);
        let bytes = reader.read_sample(&sample).unwrap();
        shown.push(Shown { time: sample.time, keyframe: sample.keyframe, bytes });
    }
    assert_eq!((shown.len(), time), (pictures.len(), pictures.end()));
    assert_eq!(pictures.get(shown.len()), None);
    assert_eq!(pictures.at(u64::MAX), shown.len() - 1);

    let mut heard = Vec::new();
    if let Some(sound) = &reader.sound {
        for (index, sample) in sound.samples.iter().enumerate() {
            assert_eq!(sound.samples.get(index), Some(sample));
            assert_eq!((sample.time, sample.duration), (index as u64 * 1024, 1024));
            heard.push(reader.read_sample(&sample).unwrap());
        }
        assert_eq!(heard.len(), sound.samples.len());
    }
    (shown, heard)
}

fn read_back(bytes: &[u8]) -> (Vec<Shown>, Vec<Vec<u8>>) {
    read_all(&Reader::new(Memory::of(bytes).boxed()).unwrap())
}

const BOTH: [VideoCodec; 2] = [VideoCodec::H264, VideoCodec::H265];

#[test]
fn what_goes_in_comes_back() {
    for codec in BOTH {
        for audio in [false, true] {
            let script = Script::new(codec, audio, 9, 10, 20);
            let disk = Memory::default();
            let done = script.record(&disk);
            assert_eq!(done.duration, Duration::from_secs(9));
            assert_eq!(done.bytes, disk.bytes().len() as u64);

            let reader = Reader::new(disk.boxed()).unwrap();
            assert_eq!(read_all(&reader), script.expected());
            assert_eq!(reader.pictures.track.codec, codec);
            assert_eq!((reader.pictures.track.width, reader.pictures.track.height), (64, 64));
            let ParameterSets { vps, sps, pps } = reader.pictures.sets.clone();
            assert_eq!([vps, sps, pps].concat(), script.sets);
            assert_eq!(reader.pictures.samples.end(), 9 * SECOND);
            assert_eq!(reader.sound.is_some(), audio);
            if let Some(sound) = &reader.sound {
                let AudioTrack { sample_rate, channels, priming } = sound.track;
                assert_eq!((sample_rate, channels, priming), (8_000, 1, 1024));
                assert_eq!(sound.track.config(), [0x15, 0x88]);
            }
        }
    }
}

#[test]
fn an_unfinished_recording_reads_like_a_finished_one() {
    for codec in BOTH {
        let script = Script::new(codec, true, 9, 10, 20);
        let disk = Memory::default();
        let mut writer = script.start(&disk).unwrap();
        script.feed(&mut writer).unwrap();
        writer.flush(Some(script.end)).unwrap();
        assert_eq!(writer.bytes(), disk.bytes().len() as u64);
        drop(writer);
        assert_eq!(read_back(&disk.bytes()), script.expected());
    }
}

#[test]
fn files_on_the_disk() {
    let folder = std::env::temp_dir().join(format!("g7link-fmp4-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("a recording.mp4");
    let script = Script::new(VideoCodec::H264, true, 5, 10, 20);

    let mut writer = HybridWriter::create(&path, script.video, script.audio).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    let again = HybridWriter::create(&path, script.video, script.audio);
    assert_eq!(again.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    script.feed(&mut writer).unwrap();
    drop(writer);
    let left = fs::read(&path).unwrap();

    let done = recover(&path).unwrap().unwrap();
    assert_eq!((&done.path, done.bytes), (&path, fs::metadata(&path).unwrap().len()));
    assert!(done.bytes > left.len() as u64);
    assert_eq!(recover(&path).unwrap(), None);
    let (pictures, _) = read_all(&Reader::open(&path).unwrap());
    assert_eq!(pictures[..], script.expected().0[..pictures.len()]);
    fs::remove_file(&path).unwrap();

    // Never through a link, and never anything but a file.
    let link = folder.join("link.mp4");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(HybridWriter::create(&link, script.video, None).is_err());
    assert!(!path.exists());
    assert!(recover(&link).is_err());
    assert!(recover(&folder).is_err() && Reader::open(&folder).is_err());
    fs::remove_file(&link).unwrap();

    // Without a picture there is no file.
    let mut writer = HybridWriter::create(&path, script.video, script.audio).unwrap();
    writer.audio(&[1, 2, 3]).unwrap();
    assert_eq!(writer.finish(SECOND).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    assert!(!path.exists());

    // What someone put in its place meanwhile isn't ours to remove.
    let writer = HybridWriter::create(&path, script.video, None).unwrap();
    fs::rename(&path, folder.join("moved.mp4")).unwrap();
    fs::write(&path, b"theirs").unwrap();
    writer.finish(SECOND).unwrap_err();
    assert_eq!(fs::read(&path).unwrap(), b"theirs");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn times_that_do_not_go_forward_move_on_a_tick() {
    let mut script = Script::new(VideoCodec::H264, false, 0, 10, 20);
    let given = [7, 9_000, 9_000, 8_000, 0, 18_000, u64::MAX, u64::MAX, 3];
    script.steps = given.iter().map(|&time| Step::Picture { time, keyframe: time == 7 }).collect();
    script.end = 0;
    let disk = Memory::default();
    script.record(&disk);
    let far = 18_000 + u64::from(u32::MAX);
    let times: Vec<u64> = read_back(&disk.bytes()).0.iter().map(|shown| shown.time).collect();
    let far_again = far + u64::from(u32::MAX);
    assert_eq!(times, [0, 9_000, 9_001, 9_002, 9_003, 18_000, far, far_again, far_again + 1]);
}

#[test]
fn sound_alone_keeps_the_last_picture_and_the_file_going() {
    // A still screen: one picture, then only sound, then the picture changes once more.
    let mut script = Script::new(VideoCodec::H264, true, 0, 10, 20);
    script.steps = vec![Step::Picture { time: 0, keyframe: true }];
    script.steps.extend(vec![Step::Sound; 100]);
    script.steps.push(Step::Picture { time: 13 * SECOND, keyframe: false });
    script.end = 14 * SECOND;
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    script.feed(&mut writer).unwrap();
    assert!(writer.fragments >= 3, "sound alone must reach the disk too");

    // A crash here still has the still picture for as long as there is sound.
    let crashed = Memory::of(&disk.bytes());
    let (_, end) = recover::mend(&mut crashed.clone()).unwrap().unwrap();
    let reader = Reader::new(crashed.boxed()).unwrap();
    let sound = reader.sound.as_ref().unwrap();
    assert_eq!(end, sound.track.heard_at(sound.samples.end()));
    assert!(end > 8 * SECOND);

    assert_eq!(writer.finish(script.end).unwrap().duration, Duration::from_secs(14));
    assert_eq!(read_back(&disk.bytes()), script.expected());
}

#[test]
fn what_the_writer_refuses() {
    let script = Script::new(VideoCodec::H264, true, 3, 10, 20);
    let kinds = |feed: &dyn Fn(&mut HybridWriter) -> io::Result<()>| {
        let mut writer = script.start(&Memory::default()).unwrap();
        let kind = feed(&mut writer).unwrap_err().kind();
        // From then on it takes nothing more.
        assert_eq!(writer.audio(&[1]).unwrap_err().kind(), kind);
        assert_eq!(writer.video(0, true, &script.annexb(0, true)).unwrap_err().kind(), kind);
        kind
    };
    let first = script.annexb(0, true);
    let bare: Vec<u8> = [&[0, 0, 1][..], &[0x65, 1, 2, 3]].concat();
    assert_eq!(kinds(&|w| w.video(0, false, &first)), io::ErrorKind::InvalidInput);
    assert_eq!(kinds(&|w| w.video(0, true, &bare)), io::ErrorKind::InvalidData);
    assert_eq!(kinds(&|w| w.video(0, true, &[1, 2, 3, 4])), io::ErrorKind::InvalidData);
    assert_eq!(kinds(&|w| w.video(0, true, &[])), io::ErrorKind::InvalidData);
    assert_eq!(kinds(&|w| w.audio(&[])), io::ErrorKind::InvalidData);
    assert_eq!(kinds(&|w| (0..).try_for_each(|_| w.audio(&[1, 2]))), io::ErrorKind::InvalidInput);

    let wrong = |video: VideoTrack, audio| {
        let path = std::env::temp_dir().join(format!("g7link-fmp4-refused-{}", std::process::id()));
        let error = HybridWriter::create(&path, video, audio).unwrap_err();
        assert!(!path.exists());
        error.kind()
    };
    let sound = AudioTrack { sample_rate: 48_000, channels: 2, priming: 0 };
    assert_eq!(wrong(VideoTrack { width: 65_536, ..script.video }, None), io::ErrorKind::InvalidInput);
    assert_eq!(wrong(VideoTrack { height: 0, ..script.video }, None), io::ErrorKind::InvalidInput);
    assert_eq!(wrong(script.video, Some(AudioTrack { channels: 0, ..sound })), io::ErrorKind::InvalidInput);
    assert_eq!(
        wrong(script.video, Some(AudioTrack { sample_rate: 0, ..sound })),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn changed_parameter_sets_end_the_recording_before_them() {
    for codec in BOTH {
        let script = Script::new(codec, true, 3, 10, 20);
        let disk = Memory::default();
        let mut writer = script.start(&disk).unwrap();
        script.feed(&mut writer).unwrap();
        // The same ones again are fine, and alone they are no picture.
        let alone =
            |sets: &[Vec<u8>]| sets.iter().flat_map(|s| [&[0, 0, 1], &s[..]].concat()).collect::<Vec<_>>();
        writer.video(3 * SECOND, false, &alone(&script.sets)).unwrap();
        let mut other = script.clone();
        other.sets.last_mut().unwrap().push(0x55);
        let error = writer.video(3 * SECOND, true, &other.annexb(30, true)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        writer.finish(script.end).unwrap();
        assert_eq!(read_back(&disk.bytes()), script.expected());
    }
}

#[test]
fn parameter_sets_may_come_before_the_first_keyframe() {
    let script = Script::new(VideoCodec::H265, false, 1, 4, 20);
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    for set in &script.sets {
        writer.video(0, false, &[&[0, 0, 0, 1], &set[..]].concat()).unwrap();
    }
    let slice = [&[0, 0, 0, 1], &script.picture(1, true)[0][..]].concat();
    writer.video(0, true, &slice).unwrap();
    writer.finish(SECOND).unwrap();
    assert_eq!(read_back(&disk.bytes()).0.len(), 1);
}

/// Five hours of 60 uneven pictures a second, with sound.
#[test]
fn five_hours_stay_small_and_finish_at_once() {
    let script = Script::new(VideoCodec::H264, false, 1, 1, 1);
    let sound = AudioTrack { sample_rate: 48_000, channels: 2, priming: 1024 };
    let disk = Memory::default();
    let mut writer =
        HybridWriter::start(disk.boxed(), Path::new("/nowhere"), script.video, Some(sound)).unwrap();
    let (first, later) = (script.annexb(0, true), [0, 0, 1, 0x41, 7]);
    let count = 5 * 3600 * 60;
    let mut frames = 0;
    for picture in 0..count {
        let time = picture * 1500 + picture * 37 % 400;
        let keyframe = picture % 120 == 0;
        writer.video(time, keyframe, if keyframe { &first } else { &later }).unwrap();
        while sound.heard_at(frames * 1024) < time {
            writer.audio(&[1]).unwrap();
            frames += 1;
        }
    }
    let heap = writer.pictures.samples.heap() + writer.sound.as_ref().unwrap().samples.heap();
    assert!(heap < 30 << 20, "the tables take {heap} bytes");
    let started = std::time::Instant::now();
    let done = writer.finish(count * 1500).unwrap();
    assert!(started.elapsed() < Duration::from_secs(10), "finishing took {:?}", started.elapsed());
    assert_eq!(done.duration, Duration::from_secs(5 * 3600));
    let reader = Reader::new(disk.boxed()).unwrap();
    assert_eq!(reader.pictures.samples.len() as u64, count);
    assert_eq!(reader.sound.unwrap().samples.len() as u64, frames);
}

#[test]
fn a_recording_is_known_by_what_is_kept_with_it() {
    let folder = tempfile::tempdir().unwrap();
    let script = Script::new(VideoCodec::H264, true, 3, 30, 30);
    let record = |name: &str, about: &[u8], end: Option<u64>| {
        let path = folder.path().join(name);
        let mut writer = HybridWriter::create(&path, script.video, script.audio).unwrap();
        writer.keep_about(about.to_vec());
        script.feed(&mut writer).unwrap();
        writer.keep_about(b"too late".to_vec());
        writer.keep_sights(b"what was seen".to_vec());
        match end {
            Some(end) => drop(writer.finish(end).unwrap()),
            None => drop(writer),
        }
        path
    };
    let ours = record("ours.mp4", b"how it was made", Some(script.end));
    let brief = read::Brief {
        about: b"how it was made".to_vec(),
        duration: Duration::from_secs(3),
        width: 64,
        height: 64,
        sound: true,
        sights: b"what was seen".to_vec(),
    };
    assert_eq!(read::look(&ours).unwrap(), Some(brief));
    let pictures = Reader::open(&ours).unwrap().pictures;
    assert_eq!((pictures.about, pictures.sights), (b"how it was made".to_vec(), b"what was seen".to_vec()));

    let unfinished = record("unfinished.mp4", b"how it was made", None);
    assert_eq!(read::look(&unfinished).unwrap(), None);
    recover(&unfinished).unwrap();
    assert!(read::look(&unfinished).unwrap().is_some(), "it's kept from the beginning");
    let another = record("another.mp4", b"", Some(script.end));
    assert_eq!(read::look(&another).unwrap(), None);
    fs::write(&another, b"not a video").unwrap();
    assert_eq!(read::look(&another).unwrap(), None);
    let mut broken = fs::read(&ours).unwrap();
    for cut in (0..broken.len()).rev().step_by(7) {
        broken.truncate(cut);
        fs::write(&another, &broken).unwrap();
        assert!(matches!(read::look(&another), Ok(None) | Err(_)), "cut to {cut}");
    }
}
