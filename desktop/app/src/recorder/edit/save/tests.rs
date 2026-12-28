// SPDX-License-Identifier: GPL-3.0-or-later
use std::{cell::Cell, path::PathBuf};

use super::*;
use crate::recorder::{
    edit::Cuts,
    fakes::{FakeEncoder, HEIGHT, WIDTH},
    source::nv12_len,
    zoom::{Aim, Spot, Zoom},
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

    fn with(self, first: u8, pictures: u8, group: u8, sound: bool, sets: &[u8]) -> Self {
        self.every(PICTURE, first, pictures, group, sound, sets, &Track::default())
    }

    #[allow(clippy::too_many_arguments)]
    fn every(
        mut self,
        picture_ticks: u64,
        first: u8,
        pictures: u8,
        group: u8,
        sound: bool,
        sets: &[u8],
        track: &Track,
    ) -> Self {
        let path = self.path(&format!("{}.mp4", self.readers.len()));
        let video = VideoTrack { codec: VideoCodec::H264, width: WIDTH, height: HEIGHT };
        let audio = AudioTrack { sample_rate: 48_000, channels: 2, priming: PRIMING };
        let mut writer = HybridWriter::create(&path, video, sound.then_some(audio)).expect("a file");
        writer.keep_about(b"made for a test".to_vec());
        writer.keep_sights(track.to_bytes());
        for picture in 0..pictures {
            let keyframe = picture % group == 0;
            let mut bytes = if keyframe { sets.to_vec() } else { Vec::new() };
            // Another reference mark than the fake encoder's: it tells them apart.
            bytes.extend([0, 0, 0, 1, if keyframe { 0x25 } else { 0x21 }, 0x80 | (first + picture), 0x80]);
            writer.video(u64::from(picture) * picture_ticks, keyframe, &bytes).expect("written");
        }
        let end = u64::from(pictures) * picture_ticks;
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
        Part { of: &self.readers[of], kept, seen: None }
    }
}

struct FakeDecoder;

impl Decode for FakeDecoder {
    fn decode(&mut self, annexb: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        let number = annexb[annexb.len() - 2] & 0x7F;
        Ok(vec![vec![number; nv12_len(WIDTH, HEIGHT)]])
    }
}

fn save_with(
    parts: &[Part<'_>],
    to: &Path,
    behind: bool,
    going: &dyn Fn(f32) -> bool,
) -> Result<Finished, Failed> {
    save_leaving_out(parts, to, behind, None, going)
}

/// Saves with the fakes, of which the encoder leaves one picture out.
fn save_leaving_out(
    parts: &[Part<'_>],
    to: &Path,
    behind: bool,
    leaves_out: Option<usize>,
    going: &dyn Fn(f32) -> bool,
) -> Result<Finished, Failed> {
    let tools = Tools {
        decoder: &|_| Ok(Box::new(FakeDecoder)),
        encoder: &|_| Ok(Box::new(FakeEncoder { behind, leaves_out, ..FakeEncoder::default() })),
        fps: &|_| 30,
        silence: &|_| Ok(vec![0; 4]),
    };
    save(parts, to, b"a note", &tools, going)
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
        fps: &|_| 30,
        silence: &|_| Err("none here".into()),
    };
    assert!(matches!(save(&[kept()], &to, &[], &tools, &|_| true), Err(Failed::Coding(_))));
    assert!(!to.exists());
    std::fs::write(&to, "somebody's").expect("written");
    let taken = save_with(&[kept()], &to, false, &|_| true);
    assert!(matches!(taken, Err(Failed::File(error)) if error.kind() == io::ErrorKind::AlreadyExists));
    assert_eq!(std::fs::read(&to).expect("still there"), b"somebody's");
}

fn zoomed(when: Range<u64>, length: u64) -> Seen {
    let zoom = Zoom { when, depth: 2.0, aim: Aim::At(Spot { x: 0.2, y: 0.3 }) };
    Seen::new(&[zoom], &Track::default(), &Cuts::new(length))
}

#[test]
fn only_what_is_zoomed_is_encoded_again() {
    let made = Made::new().with(0, 120, 20, true, &sets());
    let to = made.path("zoomed.mp4");
    let seen = zoomed(22 * PICTURE..40 * PICTURE, 120 * PICTURE);
    let part = Part { seen: Some(&seen), ..made.part(0, 0..120 * PICTURE) };
    save_with(&[part], &to, false, &|_| true).expect("saved");
    let reader = Reader::open(&to).expect("read back");
    // It takes a second to be all the way out, and copying begins at a keyframe.
    let expected = (0..120).map(|n| (u64::from(n) * PICTURE, n, !(23..80).contains(&n)));
    assert_eq!(pictures(&reader), expected.collect::<Vec<_>>());
    assert_eq!(sounds(&reader), sounds(&made.readers[0]));
    assert_eq!(reader.pictures.samples.end(), 120 * PICTURE);
}

#[test]
fn a_zoom_moves_smoothly_over_a_screen_that_stands_still() {
    // Two pictures a second.
    const STILL: u64 = 15 * PICTURE;
    let made = Made::new().every(STILL, 0, 20, 4, false, &sets(), &Track::default());
    for behind in [false, true] {
        let to = made.path(&format!("zoomed {behind}.mp4"));
        let seen = zoomed(33 * PICTURE..95 * PICTURE, 20 * STILL);
        let part = Part { seen: Some(&seen), ..made.part(0, 0..20 * STILL) };
        save_with(&[part], &to, behind, &|_| true).expect("saved");
        let reader = Reader::open(&to).expect("read back");
        let shown = pictures(&reader);
        for (time, number, _) in &shown {
            assert_eq!(u64::from(*number), time / STILL, "the picture that was there then");
        }
        let gaps = |from: u64, to: u64| {
            let times = shown.iter().map(|(time, ..)| *time).filter(|time| (from..to).contains(time));
            let times: Vec<_> = times.collect();
            times.windows(2).map(|two| (two[1] - two[0]) / PICTURE).collect::<Vec<_>>()
        };
        for (from, to) in [(34, 60), (96, 120)] {
            assert!(gaps(from * PICTURE, to * PICTURE).iter().all(|gap| *gap == 1), "{from}: {shown:?}");
        }
        assert_eq!(gaps(75 * PICTURE, 95 * PICTURE), [15], "it stands still in between");
        assert!(shown.iter().filter(|(.., copied)| *copied).all(|(time, ..)| time % STILL == 0));
        assert!(shown.iter().filter(|(time, ..)| *time >= 180 * PICTURE).all(|(.., copied)| *copied));
        assert_eq!(reader.pictures.samples.end(), 20 * STILL);
    }
}

#[test]
fn a_picture_the_encoder_leaves_out_moves_no_other() {
    let made = Made::new().with(0, 60, 20, true, &sets());
    let to = made.path("fewer.mp4");
    let seen = zoomed(PICTURE..30 * PICTURE, 60 * PICTURE);
    let part = Part { seen: Some(&seen), ..made.part(0, 0..60 * PICTURE) };
    save_leaving_out(&[part], &to, false, Some(9), &|_| true).expect("saved");
    let shown = pictures(&Reader::open(&to).expect("read back"));
    assert_eq!(shown.len(), 59);
    assert!(shown.iter().all(|(time, number, _)| *time == u64::from(*number) * PICTURE), "{shown:?}");
}

#[test]
fn what_was_noted_goes_along_until_it_is_zoomed() {
    let spot = |x: f32| Spot { x, y: 0.0 };
    let track = Track {
        pointer: vec![(0, spot(0.0)), (1500, spot(1.0))],
        clicks: vec![(1600, spot(1.0)), (3000, spot(1.0))],
        knows_clicks: true,
        stirs: Vec::new(),
    };
    let made = Made::new().every(PICTURE, 0, 120, 20, false, &sets(), &track);
    let to = made.path("cut.mp4");
    let second = 30 * PICTURE;
    save_with(&[made.part(0, second..2 * second)], &to, false, &|_| true).expect("saved");
    let kept = Track::from_bytes(&Reader::open(&to).expect("read back").pictures.sights).expect("a track");
    assert_eq!(kept.pointer, [(0, spot(0.0)), (500, spot(1.0))]);
    assert_eq!((kept.clicks, kept.knows_clicks), (vec![(600, spot(1.0))], true));

    let to = made.path("zoomed.mp4");
    let seen = zoomed(second..2 * second, 4 * second);
    let part = Part { seen: Some(&seen), ..made.part(0, 0..4 * second) };
    save_with(&[part], &to, false, &|_| true).expect("saved");
    assert_eq!(Reader::open(&to).expect("read back").pictures.sights, b"a note");
}
