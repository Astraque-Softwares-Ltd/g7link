// SPDX-License-Identifier: GPL-3.0-or-later
//! The boxes of a recording: `moov`, both the one that opens the fragments and
//! the whole index, and the `moof` of each fragment.

use std::io;

use super::{
    AAC_FRAME, AudioTrack, Fragment, Run, VIDEO_TIMESCALE, VideoCodec, VideoTrack,
    finalize::{Pictures, Sound, Table},
};

pub(super) const FTYP: [u8; 32] = *b"\0\0\0\x20ftypisom\0\0\x02\0isomiso5iso6mp41";
/// Right behind `ftyp`: room for the `mdat` header of the finished file.
pub(super) const PLACEHOLDER: [u8; 16] = *b"\0\0\0\x10free\0\0\0\0\0\0\0\0";
pub(super) const PLACEHOLDER_AT: u64 = FTYP.len() as u64;

/// Holds what the app keeps with a recording.
pub(super) const ABOUT: &[u8; 4] = b"g7lk";
/// What a `uuid` box with [`Pictures::sights`] begins with.
pub(super) const SIGHTS: &[u8; 16] = b"g7link:sights:v1";

pub(super) const VIDEO_ID: u32 = 1;
pub(super) const SOUND_ID: u32 = 2;

/// `tfhd`: offsets count from the `moof`; for sound also a duration and flags for every sample.
pub(super) const TFHD_VIDEO: u32 = 0x02_0000;
pub(super) const TFHD_SOUND: u32 = 0x02_0028;
/// `trun`: a data offset, then duration, size and flags of each picture, or the size of each sound frame.
pub(super) const TRUN_VIDEO: u32 = 0x701;
pub(super) const TRUN_SOUND: u32 = 0x201;
/// Sample flags: needs no other sample, or needs others and can't be started from.
pub(super) const KEYFRAME: u32 = 0x0200_0000;
pub(super) const NO_KEYFRAME: u32 = 0x0101_0000;

fn be16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn be32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn be64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn zeros(out: &mut Vec<u8>, count: usize) {
    out.resize(out.len() + count, 0);
}

fn put(out: &mut Vec<u8>, kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    zeros(out, 4);
    out.extend_from_slice(kind);
    body(out);
    let size = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&size.to_be_bytes());
}

fn put_full(out: &mut Vec<u8>, kind: &[u8; 4], version: u8, flags: u32, body: impl FnOnce(&mut Vec<u8>)) {
    put(out, kind, |out| {
        be32(out, (u32::from(version) << 24) | flags);
        body(out);
    });
}

/// A box with times in it: version 1, with 64-bit ones, only when `longest` needs it.
fn put_timed(
    out: &mut Vec<u8>,
    kind: &[u8; 4],
    flags: u32,
    longest: u64,
    body: impl FnOnce(&mut Vec<u8>, &dyn Fn(&mut Vec<u8>, u64)),
) {
    if longest > u64::from(u32::MAX) {
        put_full(out, kind, 1, flags, |out| body(out, &be64));
    } else {
        put_full(out, kind, 0, flags, |out| body(out, &|out, time| be32(out, time as u32)));
    }
}

/// The header of an `mdat` that starts at the placeholder and ends at `end`.
pub(super) fn mdat_up_to(end: u64) -> [u8; 16] {
    let mut header = *b"\0\0\0\x01mdat\0\0\0\0\0\0\0\0";
    header[8..].copy_from_slice(&(end - PLACEHOLDER_AT).to_be_bytes());
    header
}

/// The index of the recording, which lasts `end` ticks. With no samples yet, the
/// one that opens the fragments.
pub(super) fn moov(video: &Pictures, sound: Option<&Sound>, end: u64) -> io::Result<Vec<u8>> {
    let fragmented = video.samples.is_empty();
    let entry = visual_entry(video)?;
    let samples = video.samples.len() + sound.map_or(0, |sound| sound.samples.len());
    let mut out = Vec::with_capacity(2048 + samples * 8);
    put(&mut out, b"moov", |out| {
        put_timed(out, b"mvhd", 0, end, |out, time| {
            time(out, 0); // created
            time(out, 0); // modified
            be32(out, VIDEO_TIMESCALE);
            time(out, end);
            be32(out, 0x0001_0000); // speed 1.0
            be16(out, 0x0100); // volume 1.0
            zeros(out, 10);
            matrix(out);
            zeros(out, 24);
            be32(out, SOUND_ID + 1); // the next track's id
        });
        Track {
            id: VIDEO_ID,
            handler: b"vide",
            name: b"VideoHandler\0",
            size: (video.track.width, video.track.height),
            shown: end,
            edit: None,
            timescale: VIDEO_TIMESCALE,
            entry: &entry,
            samples: &video.samples,
        }
        .put(out);
        if let Some(sound) = sound {
            let priming = u64::from(sound.track.priming);
            let shown = sound.track.heard_at(sound.samples.end()).min(end);
            Track {
                id: SOUND_ID,
                handler: b"soun",
                name: b"SoundHandler\0",
                size: (0, 0),
                shown,
                // While there are fragments, a length of 0 means all of them.
                edit: (!fragmented || priming > 0).then_some((shown, priming)),
                timescale: sound.track.sample_rate,
                entry: &sound_entry(&sound.track),
                samples: &sound.samples,
            }
            .put(out);
        }
        if !video.about.is_empty() {
            put(out, b"udta", |out| put(out, ABOUT, |out| out.extend_from_slice(&video.about)));
        }
        if !video.sights.is_empty() {
            put(out, b"uuid", |out| {
                out.extend_from_slice(SIGHTS);
                out.extend_from_slice(&video.sights);
            });
        }
        if fragmented {
            put(out, b"mvex", |out| {
                trex(out, VIDEO_ID);
                if sound.is_some() {
                    trex(out, SOUND_ID);
                }
            });
        }
    });
    if u32::try_from(out.len()).is_err() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the recording is too long for an MP4"));
    }
    Ok(out)
}

fn matrix(out: &mut Vec<u8>) {
    for value in [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
        be32(out, value);
    }
}

fn trex(out: &mut Vec<u8>, id: u32) {
    put_full(out, b"trex", 0, 0, |out| {
        be32(out, id);
        be32(out, 1); // sample description
        zeros(out, 12); // no defaults: each fragment has its own
    });
}

struct Track<'a> {
    id: u32,
    handler: &'a [u8; 4],
    name: &'a [u8],
    size: (u32, u32),
    /// How long it plays, in ticks.
    shown: u64,
    /// The part that plays: its length in ticks, and the sample it starts at.
    edit: Option<(u64, u64)>,
    timescale: u32,
    entry: &'a [u8],
    samples: &'a Table,
}

impl Track<'_> {
    fn is_video(&self) -> bool {
        self.id == VIDEO_ID
    }

    fn put(&self, out: &mut Vec<u8>) {
        put(out, b"trak", |out| {
            put_timed(out, b"tkhd", 3, self.shown, |out, time| {
                time(out, 0); // created
                time(out, 0); // modified
                be32(out, self.id);
                zeros(out, 4);
                time(out, self.shown);
                zeros(out, 12); // reserved, layer, alternate group
                be16(out, if self.is_video() { 0 } else { 0x0100 }); // volume
                zeros(out, 2);
                matrix(out);
                be32(out, self.size.0 << 16);
                be32(out, self.size.1 << 16);
            });
            if let Some((length, start)) = self.edit {
                put(out, b"edts", |out| {
                    // The start is signed, so its 32-bit form holds one bit less.
                    put_timed(out, b"elst", 0, length.max(start * 2), |out, time| {
                        be32(out, 1);
                        time(out, length);
                        time(out, start);
                        be32(out, 0x0001_0000); // speed 1.0
                    });
                });
            }
            put(out, b"mdia", |out| self.put_media(out));
        });
    }

    fn put_media(&self, out: &mut Vec<u8>) {
        let length = self.samples.end();
        put_timed(out, b"mdhd", 0, length, |out, time| {
            time(out, 0); // created
            time(out, 0); // modified
            be32(out, self.timescale);
            time(out, length);
            be16(out, 0x55C4); // no language
            be16(out, 0);
        });
        put_full(out, b"hdlr", 0, 0, |out| {
            zeros(out, 4);
            out.extend_from_slice(self.handler);
            zeros(out, 12);
            out.extend_from_slice(self.name);
        });
        put(out, b"minf", |out| {
            if self.is_video() {
                put_full(out, b"vmhd", 0, 1, |out| zeros(out, 8));
            } else {
                put_full(out, b"smhd", 0, 0, |out| zeros(out, 4));
            }
            put(out, b"dinf", |out| {
                put_full(out, b"dref", 0, 0, |out| {
                    be32(out, 1);
                    put_full(out, b"url ", 0, 1, |_| ()); // in this file
                });
            });
            put(out, b"stbl", |out| {
                put_full(out, b"stsd", 0, 0, |out| {
                    be32(out, 1);
                    out.extend_from_slice(self.entry);
                });
                put_samples(out, self.samples, self.is_video());
            });
        });
    }
}

/// Counted rows of a sample table; `rows` returns how many it wrote.
fn put_rows(out: &mut Vec<u8>, kind: &[u8; 4], rows: impl FnOnce(&mut Vec<u8>) -> u32) {
    put_full(out, kind, 0, 0, |out| {
        let at = out.len();
        zeros(out, 4);
        let count = rows(out);
        out[at..at + 4].copy_from_slice(&count.to_be_bytes());
    });
}

/// Writes `values` as runs of (count, value).
fn put_runs(out: &mut Vec<u8>, values: impl Iterator<Item = u32>) -> u32 {
    let mut runs = 0;
    let mut run: Option<(u32, u32)> = None;
    for value in values {
        match &mut run {
            Some((count, same)) if *same == value => *count += 1,
            _ => {
                if let Some((count, value)) = run.replace((1, value)) {
                    be32(out, count);
                    be32(out, value);
                    runs += 1;
                }
            }
        }
    }
    if let Some((count, value)) = run {
        be32(out, count);
        be32(out, value);
        runs += 1;
    }
    runs
}

fn put_samples(out: &mut Vec<u8>, samples: &Table, video: bool) {
    let count = samples.len() as u32;
    if video {
        put_rows(out, b"stts", |out| put_runs(out, samples.durations.iter().copied()));
        put_rows(out, b"stss", |out| {
            samples.keys.iter().for_each(|key| be32(out, key + 1));
            samples.keys.len() as u32
        });
    } else {
        put_rows(out, b"stts", |out| {
            if count > 0 {
                be32(out, count);
                be32(out, AAC_FRAME);
            }
            u32::from(count > 0)
        });
    }
    put_rows(out, b"stsc", |out| {
        let mut rows = 0;
        let mut before = None;
        for (index, chunk) in samples.chunks.iter().enumerate() {
            let held = samples.chunks.get(index + 1).map_or(count, |next| next.first) - chunk.first;
            if before != Some(held) {
                be32(out, index as u32 + 1);
                be32(out, held);
                be32(out, 1); // sample description
                before = Some(held);
                rows += 1;
            }
        }
        rows
    });
    put_full(out, b"stsz", 0, 0, |out| {
        be32(out, 0); // not all the same
        be32(out, count);
        samples.sizes.iter().for_each(|&size| be32(out, size));
    });
    let chunks = samples.chunks.len() as u32;
    if samples.chunks.last().is_some_and(|last| last.offset > u64::from(u32::MAX)) {
        put_rows(out, b"co64", |out| {
            samples.chunks.iter().for_each(|chunk| be64(out, chunk.offset));
            chunks
        });
    } else {
        put_rows(out, b"stco", |out| {
            samples.chunks.iter().for_each(|chunk| be32(out, chunk.offset as u32));
            chunks
        });
    }
}

/// `avc1` or `hvc1` with the decoder's configuration.
fn visual_entry(video: &Pictures) -> io::Result<Vec<u8>> {
    let VideoTrack { codec, width, height } = video.track;
    let (entry, kind, config) = match codec {
        VideoCodec::H264 => (b"avc1", b"avcC", avc_config(video)),
        VideoCodec::H265 => (b"hvc1", b"hvcC", hevc_config(video)),
    };
    let config = config
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the video's parameter sets are broken"))?;
    let mut out = Vec::new();
    put(&mut out, entry, |out| {
        zeros(out, 6);
        be16(out, 1); // data reference
        zeros(out, 16);
        be16(out, width as u16);
        be16(out, height as u16);
        be32(out, 0x0048_0000); // 72 dpi
        be32(out, 0x0048_0000);
        zeros(out, 4);
        be16(out, 1); // pictures a sample
        zeros(out, 32); // compressor
        be16(out, 24); // depth
        be16(out, u16::MAX);
        put(out, kind, |out| out.extend_from_slice(&config));
    });
    Ok(out)
}

/// The parameter sets of one kind, each behind its 16-bit size.
fn put_sets(out: &mut Vec<u8>, sets: &[Vec<u8>]) -> Option<()> {
    for set in sets {
        be16(out, u16::try_from(set.len()).ok()?);
        out.extend_from_slice(set);
    }
    Some(())
}

fn avc_config(video: &Pictures) -> Option<Vec<u8>> {
    let (sps, pps) = (&video.sets.sps, &video.sets.pps);
    let &[_, profile, compatible, level, ..] = sps.first()?.as_slice() else { return None };
    let sps_count = u8::try_from(sps.len()).ok().filter(|&count| count < 32)?;
    // Sizes in the samples take 4 bytes.
    let mut out = vec![1, profile, compatible, level, 0xFF, 0xE0 | sps_count];
    put_sets(&mut out, sps)?;
    out.push(u8::try_from(pps.len()).ok()?);
    put_sets(&mut out, pps)?;
    if !matches!(profile, 66 | 77 | 88) {
        let mut bits = Bits::new(sps.first()?.get(4..)?);
        bits.golomb()?; // id
        let chroma = bits.golomb()?;
        if chroma == 3 {
            bits.skip(1)?;
        }
        let format = ColorFormat::new(chroma, bits.golomb()?, bits.golomb()?)?;
        out.extend_from_slice(&[0xFC | format.chroma, 0xF8 | format.luma_bits, 0xF8 | format.chroma_bits, 0]);
    }
    Some(out)
}

fn hevc_config(video: &Pictures) -> Option<Vec<u8>> {
    let sets = &video.sets;
    let mut bits = Bits::new(sets.sps.first()?.get(2..)?);
    bits.take(4)?; // the VPS's id
    let sub_layers = bits.take(3).filter(|&count| count < 7)?;
    let nested = bits.take(1)?;
    // Profile, tier, level and their flags, which the configuration repeats as they are.
    let general = bits.bytes.get(1..13)?.to_vec();
    bits.skip(12 * 8)?;
    let mut present = Vec::new();
    for _ in 0..sub_layers {
        present.push((bits.take(1)?, bits.take(1)?));
    }
    if sub_layers > 0 {
        bits.skip(2 * (8 - sub_layers as usize))?;
    }
    for (profile, level) in present {
        bits.skip(88 * profile as usize + 8 * level as usize)?;
    }
    bits.golomb()?; // id
    let chroma = bits.golomb()?;
    if chroma == 3 {
        bits.skip(1)?;
    }
    bits.golomb()?; // width
    bits.golomb()?; // height
    if bits.take(1)? == 1 {
        for _ in 0..4 {
            bits.golomb()?; // cropping
        }
    }
    let format = ColorFormat::new(chroma, bits.golomb()?, bits.golomb()?)?;

    let mut out = vec![1];
    out.extend_from_slice(&general);
    // No minimum for slices, and nothing said about parallel decoding.
    out.extend_from_slice(&[0xF0, 0, 0xFC, 0xFC | format.chroma]);
    out.extend_from_slice(&[0xF8 | format.luma_bits, 0xF8 | format.chroma_bits, 0, 0]);
    // Sizes in the samples take 4 bytes.
    out.push(((sub_layers as u8 + 1) << 3) | ((nested as u8) << 2) | 3);
    out.push(3);
    for (kind, list) in [(32, &sets.vps), (33, &sets.sps), (34, &sets.pps)] {
        out.push(0x80 | kind); // all of them are here, none in the samples
        be16(&mut out, u16::try_from(list.len()).ok()?);
        put_sets(&mut out, list)?;
    }
    Some(out)
}

/// 0 to 3 for grey, 4:2:0, 4:2:2 and 4:4:4, and the bits a sample has above 8.
struct ColorFormat {
    chroma: u8,
    luma_bits: u8,
    chroma_bits: u8,
}

impl ColorFormat {
    fn new(chroma: u32, luma_bits: u32, chroma_bits: u32) -> Option<Self> {
        (chroma <= 3 && luma_bits <= 7 && chroma_bits <= 7).then_some(ColorFormat {
            chroma: chroma as u8,
            luma_bits: luma_bits as u8,
            chroma_bits: chroma_bits as u8,
        })
    }
}

/// Reads a parameter set bit by bit; `None` past its end.
struct Bits {
    bytes: Vec<u8>,
    at: usize,
}

impl Bits {
    fn new(nal: &[u8]) -> Self {
        // The 3 in 0 0 3 is only there so the payload never looks like a start code.
        let mut bytes = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &byte in nal {
            if zeros >= 2 && byte == 3 {
                zeros = 0;
                continue;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            bytes.push(byte);
        }
        Bits { bytes, at: 0 }
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        self.at += count;
        (self.at <= self.bytes.len() * 8).then_some(())
    }

    /// The next `count` bits, at most 32.
    fn take(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.bytes.get(self.at / 8)?;
            value = (value << 1) | u32::from((byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// An unsigned Exp-Golomb number.
    fn golomb(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.take(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1 << zeros) - 1 + self.take(zeros)?)
    }
}

fn sound_entry(track: &AudioTrack) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, b"mp4a", |out| {
        zeros(out, 6);
        be16(out, 1); // data reference
        zeros(out, 8);
        be16(out, u16::from(track.channels));
        be16(out, 16); // bits a sample
        zeros(out, 4);
        // 16.16; a rate that doesn't fit is only in the AAC configuration.
        be32(out, u16::try_from(track.sample_rate).map_or(0, |rate| u32::from(rate) << 16));
        out.extend_from_slice(&esds(track));
    });
    out
}

/// The AAC configuration in its descriptors.
pub(super) fn esds(track: &AudioTrack) -> Vec<u8> {
    let config = track.config();
    let size = config.len() as u8;
    let mut out = Vec::new();
    put_full(&mut out, b"esds", 0, 0, |out| {
        out.extend_from_slice(&[3, 23 + size, 0, SOUND_ID as u8, 0]);
        out.extend_from_slice(&[4, 15 + size, 0x40, 0x15]); // AAC, a sound stream
        zeros(out, 11); // buffer and bit rates: not said
        out.extend_from_slice(&[5, size]);
        out.extend_from_slice(&config);
        out.extend_from_slice(&[6, 1, 2]);
    });
    out
}

impl AudioTrack {
    /// What an AAC decoder needs to start (the AudioSpecificConfig).
    pub fn config(&self) -> Vec<u8> {
        const RATES: [u32; 13] = [
            96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
            7_350,
        ];
        let channels = u64::from(if self.channels == 8 { 7 } else { self.channels & 7 });
        // 5 bits AAC-LC, 4 bits rate, 4 bits channels, 3 bits left at zero.
        match RATES.iter().position(|&rate| rate == self.sample_rate) {
            Some(rate) => {
                ((2 << 11) | ((rate as u16) << 7) | ((channels as u16) << 3)).to_be_bytes().to_vec()
            }
            None => {
                let rate = u64::from(self.sample_rate & 0xFF_FFFF);
                let bits = (2 << 35) | (15 << 31) | (rate << 7) | (channels << 3);
                bits.to_be_bytes()[3..].to_vec()
            }
        }
    }
}

/// The `moof` of a fragment and the header of its `mdat`. `sound_from` is the
/// time of its first sound frame, in samples.
pub(super) fn fragment_head(sequence: u32, fragment: &Fragment, runs: &[Run], sound_from: u64) -> Vec<u8> {
    let mut out = Vec::new();
    put_moof(&mut out, sequence, fragment, runs, sound_from, 0);
    // The same again, now that its size says where the samples start.
    let first = out.len() + 8;
    out.clear();
    put_moof(&mut out, sequence, fragment, runs, sound_from, first);
    be32(&mut out, (fragment.bytes() + 8) as u32);
    out.extend_from_slice(b"mdat");
    out
}

fn put_moof(
    out: &mut Vec<u8>,
    sequence: u32,
    fragment: &Fragment,
    runs: &[Run],
    sound_from: u64,
    first: usize,
) {
    put(out, b"moof", |out| {
        put_full(out, b"mfhd", 0, 0, |out| be32(out, sequence));
        if let Some(picture) = fragment.pictures.first() {
            put(out, b"traf", |out| {
                put_full(out, b"tfhd", 0, TFHD_VIDEO, |out| be32(out, VIDEO_ID));
                put_full(out, b"tfdt", 1, 0, |out| be64(out, picture.time));
                put_truns(out, false, runs, first, |out, index| {
                    let picture = &fragment.pictures[index];
                    be32(out, picture.duration);
                    be32(out, picture.size);
                    be32(out, if picture.keyframe { KEYFRAME } else { NO_KEYFRAME });
                });
            });
        }
        if !fragment.frames.is_empty() {
            put(out, b"traf", |out| {
                put_full(out, b"tfhd", 0, TFHD_SOUND, |out| {
                    be32(out, SOUND_ID);
                    be32(out, AAC_FRAME);
                    be32(out, KEYFRAME);
                });
                put_full(out, b"tfdt", 1, 0, |out| be64(out, sound_from));
                put_truns(out, true, runs, first, |out, index| be32(out, fragment.frames[index]));
            });
        }
    });
}

/// One `trun` for each of the track's runs; `sample` writes the fields of one sample.
fn put_truns(
    out: &mut Vec<u8>,
    sound: bool,
    runs: &[Run],
    first: usize,
    sample: impl Fn(&mut Vec<u8>, usize),
) {
    let mut at = first;
    for run in runs {
        if run.sound == sound {
            put_full(out, b"trun", 0, if sound { TRUN_SOUND } else { TRUN_VIDEO }, |out| {
                be32(out, run.samples.len() as u32);
                be32(out, at as u32);
                run.samples.clone().for_each(|index| sample(out, index));
            });
        }
        at += run.bytes.len();
    }
}
