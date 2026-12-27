// SPDX-License-Identifier: GPL-3.0-or-later
use std::{cell::Cell, path::PathBuf};

use super::*;
use crate::recorder::{
    fakes::{FakeEncoder, HEIGHT, WIDTH},
    source::nv12_len,
};
use crate::sys::fmp4::VideoTrack;

/// A thirtieth of a second, in ticks and in samples.
const PICTURE: u64 = 3000;
const HEARD: u64 = 1600;
const PRIMING: u32 = 1024;

/// What `FakeEncoder` puts before its keyframes.
fn sets() -> Vec<u8> {
    let mut encoder = FakeEncoder::default();
    let picture = vec![0; nv12_len(WIDTH, HEIGHT)];
    let mut packet = encoder.encode(&picture, 0).expect("encoded").remove(0).1;
    packet.truncate(packet.len() - 7);
    packet
}

/// A recording of `pictures`, each with its number in it and a keyframe every
/// `group`, with a sound frame for each 1024 samples that holds its own number.
struct Made {
    folder: tempfile::TempDir,
    readers: Vec<Reader>,
}

impl Made {
    fn new() -> Self {
        Self { folder: tempfile::tempdir().expect("a folder"), readers: Vec::new() }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn with(mut self, first: u8, pictures: u8, group: u8, sound: bool, sets: &[u8]) -> Self {
        let path = self.path(&format!("{}.mp4", self.readers.len()));
        let video = VideoTrack { codec: VideoCodec::H264, width: WIDTH, height: HEIGHT };
        let audio = AudioTrack { sample_rate: 48_000, channels: 2, priming: PRIMING };
        let mut writer = HybridWriter::create(&path, video, sound.then_some(audio)).expect("a file");
        writer.keep_about(b"made for a test".to_vec());
        for picture in 0..pictures {
            let keyframe = picture % group == 0;
            let mut bytes = if keyframe { sets.to_vec() } else { Vec::new() };
            // Another reference mark than the fake encoder's: it tells them apart.
            bytes.extend([0, 0, 0, 1, if keyframe { 0x25 } else { 0x21 }, 0x80 | (first + picture), 0x80]);
            writer.video(u64::from(picture) * PICTURE, keyframe, &bytes).expect("written");
        }
        let end = u64::from(pictures) * PICTURE;
        if sound {
            let frames = (u64::from(pictures) * HEARD + u64::from(PRIMING)).div_ceil(1024);
            for frame in 0..frames {
                writer.audio(&(frame as u32 + 1).to_be_bytes()).expect("written");
            }
        }
        writer.finish(end).expect("finished");
        self.readers.push(Reader::open(&path).expect("read back"));
        self
    }

    fn part(&self, of: usize, kept: Range<u64>) -> Part<'_> {
        Part { of: &self.readers[of], kept }
    }
}

struct FakeDecoder;

impl Decode for FakeDecoder {
    fn decode(&mut self, annexb: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        let number = annexb[annexb.len() - 2] & 0x7F;
        Ok(vec![vec![number; nv12_len(WIDTH, HEIGHT)]])
    }
}

/// Saves with the fakes. `ours` is whether the encoder has the recording's
/// parameter sets.
fn save_with(
    parts: &[Part<'_>],
    to: &Path,
    behind: bool,
    going: &dyn Fn(f32) -> bool,
) -> Result<Finished, Failed> {
    let tools = Tools {
        decoder: &|_| Ok(Box::new(FakeDecoder)),
        encoder: &|_| Ok(Box::new(FakeEncoder { behind, ..FakeEncoder::default() })),
        silence: &|_| Ok(vec![0; 4]),
    };
    save(parts, to, &tools, going)
}

/// Each picture's time, its number, and whether it was copied.
fn pictures(reader: &Reader) -> Vec<(u64, u8, bool)> {
    let one = |sample: Sample| {
        let bytes = reader.read_sample(&sample).expect("read");
        assert_eq!(bytes.len(), 7, "one NAL unit: {bytes:?}");
        assert_eq!(sample.keyframe, bytes[4] & 0x1F == 5);
        (sample.time, bytes[5] & 0x7F, bytes[4] & 0x60 == 0x20)
    };
    reader.pictures.samples.iter().map(one).collect()
}

/// The numbers of its sound frames; 0 for silence.
fn sounds(reader: &Reader) -> Vec<u32> {
    let sound = reader.sound.as_ref().expect("it has sound");
    let one = |sample: Sample| {
        let bytes = reader.read_sample(&sample).expect("read");
        u32::from_be_bytes(bytes.try_into().expect("four bytes"))
    };
    sound.samples.iter().map(one).collect()
}

#[test]
fn only_the_pictures_before_the_next_keyframe_are_encoded_again() {
    let made = Made::new().with(0, 100, 20, true, &sets());
    for behind in [false, true] {
        let to = made.path(&format!("cut {behind}.mp4"));
        let parts = [made.part(0, 25 * PICTURE..50 * PICTURE), made.part(0, 60 * PICTURE..70 * PICTURE)];
        let saved = save_with(&parts, &to, behind, &|_| true).expect("saved");
        assert_eq!(saved.duration.as_millis(), 35 * 1000 / 30);
        let reader = Reader::open(&to).expect("read back");
        assert_eq!(reader.pictures.about, b"made for a test");
        let expected = (25..50)
            .map(|n| (u64::from(n - 25) * PICTURE, n, n >= 40))
            .chain((60..70).map(|n| (u64::from(n - 60 + 25) * PICTURE, n, true)));
        assert_eq!(pictures(&reader), expected.collect::<Vec<_>>(), "behind: {behind}");
        assert!(reader.pictures.samples.get(0).expect("one").keyframe);
        assert_eq!(reader.pictures.samples.end(), 35 * PICTURE);
    }
}

#[test]
fn the_sound_stays_with_the_pictures_after_many_cuts() {
    let made = Made::new().with(0, 120, 20, true, &sets());
    let to = made.path("cut.mp4");
    let kept: Vec<_> =
        (0..12).map(|n| (n * 10 + 3) * PICTURE + 7 * n..(n * 10 + 8) * PICTURE + 91 * n).collect();
    let parts: Vec<_> = kept.iter().map(|kept| made.part(0, kept.clone())).collect();
    save_with(&parts, &to, false, &|_| true).expect("saved");
    let reader = Reader::open(&to).expect("read back");
    let heard_at = |frame: u64| (frame * 1024) as i64 - i64::from(PRIMING);
    let samples = |ticks: u64| (ticks * 8 / 15) as i64;
    let mut base = 0;
    let mut told = 0;
    for kept in &kept {
        let until = base + kept.end - kept.start;
        for (n, number) in sounds(&reader).into_iter().enumerate() {
            let now = heard_at(n as u64);
            if now < samples(base) || now >= samples(until) {
                continue;
            }
            // Where it was heard in the recording, and where it should be.
            let was = heard_at(u64::from(number) - 1);
            let off = (was - samples(kept.start)) - (now - samples(base));
            assert!(off.abs() <= 513, "frame {n} is {off} samples off");
            told += 1;
        }
        base = until;
    }
    let length = samples(base);
    assert!(told as i64 * 1024 >= length - 1024, "none is missing");
    let all = sounds(&reader).len() as i64 * 1024 - i64::from(PRIMING);
    assert!((length..length + 1024).contains(&all), "{all} of {length}");
}

#[test]
fn a_cut_between_two_pictures_shows_the_one_before() {
    let made = Made::new().with(0, 40, 20, false, &sets());
    let to = made.path("cut.mp4");
    let kept = 5 * PICTURE + 1000..22 * PICTURE + 1;
    save_with(&[made.part(0, kept)], &to, false, &|_| true).expect("saved");
    let reader = Reader::open(&to).expect("read back");
    let shown = pictures(&reader);
    assert_eq!(shown[..2], [(0, 5, false), (2000, 6, false)]);
    assert_eq!(shown[shown.len() - 3..], [(44_000, 20, true), (47_000, 21, true), (50_000, 22, true)]);
    assert_eq!(reader.pictures.samples.end(), 50_001);
    assert!(reader.sound.is_none());
}

#[test]
fn another_encoder_encodes_all_of_it() {
    // The recording's sets differ in the last byte from the fake encoder's.
    let mut theirs = sets();
    *theirs.last_mut().expect("bytes") ^= 0x40;
    let made = Made::new().with(0, 60, 20, true, &theirs);
    let to = made.path("cut.mp4");
    let kept = || made.part(0, 30 * PICTURE..60 * PICTURE);
    save_with(&[kept()], &to, false, &|_| true).expect("saved");
    let shown = pictures(&Reader::open(&to).expect("read back"));
    let expected: Vec<_> = (30..60).map(|n| (u64::from(n - 30) * PICTURE, n, false)).collect();
    assert_eq!(shown, expected);

    // From a keyframe on nothing needs to be encoded, whoever made it.
    let to = made.path("from a keyframe.mp4");
    save_with(&[made.part(0, 20 * PICTURE..60 * PICTURE)], &to, false, &|_| true).expect("saved");
    assert!(pictures(&Reader::open(&to).expect("read back")).iter().all(|(.., copied)| *copied));
}

#[test]
fn recordings_can_be_joined() {
    let mut theirs = sets();
    *theirs.last_mut().expect("bytes") ^= 0x40;
    let made = Made::new()
        .with(0, 30, 10, true, &sets())
        .with(30, 30, 10, false, &sets())
        .with(60, 30, 10, true, &theirs);
    let whole = |n| made.part(n, 0..30 * PICTURE);
    let to = made.path("joined.mp4");
    save_with(&[whole(0), whole(1)], &to, false, &|_| true).expect("saved");
    let reader = Reader::open(&to).expect("read back");
    let expected: Vec<_> = (0..60).map(|n| (u64::from(n) * PICTURE, n, true)).collect();
    assert_eq!(pictures(&reader), expected);
    let heard = sounds(&reader);
    assert_eq!(heard[..47], (1..=47).collect::<Vec<u32>>());
    assert!(heard[48..].iter().all(|n| *n == 0) && heard.len() > 90, "the other one is silent");

    let to = made.path("all.mp4");
    save_with(&[whole(1), whole(2), whole(0)], &to, false, &|_| true).expect("saved");
    let shown = pictures(&Reader::open(&to).expect("read back"));
    let numbers: Vec<_> = shown.iter().map(|(_, n, _)| *n).collect();
    assert_eq!(numbers, (30..90).chain(0..30).collect::<Vec<_>>());
    assert!(shown.iter().all(|(.., copied)| !copied), "their formats differ");
}

#[test]
fn one_thats_stopped_or_fails_leaves_nothing() {
    let made = Made::new().with(0, 60, 20, true, &sets());
    let kept = || made.part(0, 30 * PICTURE..60 * PICTURE);
    let to = made.path("cut.mp4");
    let most = Cell::new(0.0f32);
    let stop = |done| {
        assert!(done >= most.replace(done), "it only grows");
        done < 0.5
    };
    assert!(matches!(save_with(&[kept()], &to, false, &stop), Err(Failed::Stopped)));
    assert!((0.4..0.6).contains(&most.get()));
    assert!(!to.exists());

    let tools = Tools {
        decoder: &|_| Err("none here".into()),
        encoder: &|_| Err("none here".into()),
        silence: &|_| Err("none here".into()),
    };
    assert!(matches!(save(&[kept()], &to, &tools, &|_| true), Err(Failed::Coding(_))));
    assert!(!to.exists());
    std::fs::write(&to, "somebody's").expect("written");
    let taken = save_with(&[kept()], &to, false, &|_| true);
    assert!(matches!(taken, Err(Failed::File(error)) if error.kind() == io::ErrorKind::AlreadyExists));
    assert_eq!(std::fs::read(&to).expect("still there"), b"somebody's");
}
