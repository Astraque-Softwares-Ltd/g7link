// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes a new video of the parts that stay, of one recording or of several.
//!
//! Pictures are copied as they are. Only a part that doesn't begin with a
//! keyframe has its first pictures encoded again, up to the next keyframe (two
//! seconds at most), so that it begins exactly where it was cut in every
//! player. That takes an encoder with the very same parameter sets, which the
//! one that made the recording has. Another one has to encode everything.

use std::{collections::VecDeque, fmt, io, ops::Range, path::Path};

use crate::{
    recorder::{edit::scale, take::Encode},
    sys::fmp4::{
        AAC_FRAME, AudioTrack, Finished, HybridWriter, VIDEO_TIMESCALE, VideoCodec,
        read::{Reader, Sample},
    },
};

/// Extra pictures an encoder may take before it gives its last ones out.
const MOST_EXTRA: usize = 16;

/// Decodes pictures: this computer's decoder, or a test's.
pub(crate) trait Decode {
    /// The pictures an Annex-B access unit gives, as NV12 without padding.
    fn decode(&mut self, annexb: &[u8]) -> Result<Vec<Vec<u8>>, String>;
}

/// An encoder, or why there's none.
pub(crate) type Encoding = Result<Box<dyn Encode>, String>;

/// What a video is made with.
pub(crate) struct Tools<'a> {
    pub(crate) decoder: &'a dyn Fn(VideoCodec) -> Result<Box<dyn Decode>, String>,
    /// One like that which made the recording, as far as can be.
    pub(crate) encoder: &'a dyn Fn(&Reader) -> Encoding,
    /// An AAC frame with nothing in it.
    pub(crate) silence: &'a dyn Fn(AudioTrack) -> Result<Vec<u8>, String>,
}

/// A part of a recording, in ticks.
pub(crate) struct Part<'a> {
    pub(crate) of: &'a Reader,
    pub(crate) kept: Range<u64>,
}

#[derive(Debug)]
pub(crate) enum Failed {
    /// The user stopped it.
    Stopped,
    /// The recordings have different sizes.
    Unlike,
    /// The encoder has other parameter sets than the recording.
    OtherSets,
    Coding(String),
    File(io::Error),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::Stopped => f.write_str("stopped"),
            Failed::Unlike => f.write_str("the recordings have different sizes"),
            Failed::OtherSets => f.write_str("the encoder has other parameter sets"),
            Failed::Coding(error) => f.write_str(error),
            Failed::File(error) => error.fmt(f),
        }
    }
}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Self {
        Failed::File(error)
    }
}

/// Writes `parts` to `to`, which mustn't exist yet. `going` hears how far it
/// is, from 0 to 1, and says whether to go on.
pub(crate) fn save(
    parts: &[Part<'_>],
    to: &Path,
    tools: &Tools<'_>,
    going: &dyn Fn(f32) -> bool,
) -> Result<Finished, Failed> {
    let first = parts.first().ok_or_else(|| Failed::Coding("there's nothing to save".into()))?.of;
    let size = |reader: &Reader| (reader.pictures.track.width, reader.pictures.track.height);
    if parts.iter().any(|part| size(part.of) != size(first)) {
        return Err(Failed::Unlike);
    }
    let alike = |part: &Part<'_>| {
        part.of.pictures.track.codec == first.pictures.track.codec
            && part.of.pictures.sets == first.pictures.sets
    };
    let copy = parts.iter().all(alike);
    let mut result = write(parts, to, tools, going, copy);
    if copy && matches!(result, Err(Failed::OtherSets)) {
        tracing::info!("this PC's encoder isn't the recording's: all of it is encoded again");
        result = write(parts, to, tools, going, false);
    }
    result
}

fn write(
    parts: &[Part<'_>],
    to: &Path,
    tools: &Tools<'_>,
    going: &dyn Fn(f32) -> bool,
    copy: bool,
) -> Result<Finished, Failed> {
    let mut output = Output::create(parts, to, tools, going, copy)?;
    let done = parts.iter().try_for_each(|part| output.add(part));
    match done {
        Ok(()) => Ok(output.writer.finish(output.base)?),
        Err(error) => {
            // Dropped first: it's an unfinished recording that's left.
            drop(output);
            let _ = std::fs::remove_file(to);
            Err(error)
        }
    }
}

struct Output<'a> {
    writer: HybridWriter,
    tools: &'a Tools<'a>,
    going: &'a dyn Fn(f32) -> bool,
    copy: bool,
    /// Where the part that's added begins in it.
    base: u64,
    /// How long it will be.
    length: u64,
    sound: Option<SoundOut>,
}

/// The sound track of the new video.
struct SoundOut {
    track: AudioTrack,
    /// Its next frame.
    next: u64,
    /// Made when a part has no sound.
    silence: Option<Vec<u8>>,
}

/// The bytes of a sample in Annex B, behind the parameter sets if they're
/// wanted.
pub(crate) fn annexb(reader: &Reader, sample: &Sample, with_sets: bool) -> io::Result<Vec<u8>> {
    const START: [u8; 4] = [0, 0, 0, 1];
    let mut bytes = reader.read_sample(sample)?;
    let mut at = 0;
    while at < bytes.len() {
        let size = bytes.get(at..at + 4).and_then(|size| size.try_into().ok()).map(u32::from_be_bytes);
        let next =
            size.and_then(|size| (at + 4).checked_add(size as usize)).filter(|end| *end <= bytes.len());
        let next = next.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a broken picture"))?;
        bytes[at..at + 4].copy_from_slice(&START);
        at = next;
    }
    if !with_sets {
        return Ok(bytes);
    }
    let sets = &reader.pictures.sets;
    let mut whole = Vec::with_capacity(bytes.len() + 256);
    for set in sets.vps.iter().chain(&sets.sps).chain(&sets.pps) {
        whole.extend_from_slice(&START);
        whole.extend_from_slice(set);
    }
    whole.append(&mut bytes);
    Ok(whole)
}

/// The pictures of a part, in the recording's order.
struct Span {
    /// The keyframe it's decoded from.
    key: usize,
    /// The picture that's shown when it begins.
    first: usize,
    /// The next keyframe, or the end.
    copied: usize,
    end: usize,
}

impl Span {
    fn of(reader: &Reader, kept: &Range<u64>) -> Option<Span> {
        let mut span: Option<Span> = None;
        let mut key = 0;
        for (index, sample) in reader.pictures.samples.iter().enumerate() {
            if sample.time >= kept.end {
                break;
            }
            if sample.keyframe {
                key = index;
            }
            if sample.time + u64::from(sample.duration) <= kept.start {
                continue;
            }
            let span = span.get_or_insert(Span { key, first: index, copied: usize::MAX, end: index });
            if sample.keyframe && span.copied == usize::MAX {
                span.copied = index;
            }
            span.end = index + 1;
        }
        if let Some(span) = &mut span {
            span.copied = span.copied.min(span.end);
        }
        span
    }
}

impl<'a> Output<'a> {
    fn create(
        parts: &[Part<'_>],
        to: &Path,
        tools: &'a Tools<'a>,
        going: &'a dyn Fn(f32) -> bool,
        copy: bool,
    ) -> Result<Self, Failed> {
        let first = parts[0].of;
        let track = first.pictures.track;
        let sound = parts.iter().find_map(|part| part.of.sound.as_ref()).map(|sound| sound.track);
        let mut writer = HybridWriter::create(to, track, sound)?;
        writer.keep_about(first.pictures.about.clone());
        writer.hurry();
        let length = parts.iter().map(|part| part.kept.end - part.kept.start).sum();
        let sound = sound.map(|track| SoundOut { track, next: 0, silence: None });
        Ok(Self { writer, tools, going, copy, base: 0, length, sound })
    }

    fn add(&mut self, part: &Part<'_>) -> Result<(), Failed> {
        let Part { of: reader, kept } = part;
        let Some(span) = Span::of(reader, kept) else { return Ok(()) };
        let copied = if self.copy { span.copied } else { span.end };
        if span.first < copied {
            self.encode(part, span.key, span.first..copied)?;
        }
        for index in copied..span.end {
            let sample = self.sample(reader, index)?;
            let time = self.time(part, &sample);
            self.go_on(part, time)?;
            let bytes = annexb(reader, &sample, sample.keyframe)?;
            self.picture(time, sample.keyframe, &bytes)?;
        }
        let end = self.base + (kept.end - kept.start);
        self.sound_until(part, end)?;
        self.base = end;
        Ok(())
    }

    fn picture(&mut self, time: u64, keyframe: bool, bytes: &[u8]) -> Result<(), Failed> {
        self.writer.video(time, keyframe, bytes).map_err(|error| {
            // What it refuses about a whole picture is that it doesn't go with
            // those before.
            let other = self.copy && error.kind() == io::ErrorKind::InvalidData;
            if other { Failed::OtherSets } else { error.into() }
        })
    }

    fn sample(&self, reader: &Reader, index: usize) -> io::Result<Sample> {
        let missing = || io::Error::new(io::ErrorKind::InvalidData, "a picture is missing");
        reader.pictures.samples.get(index).ok_or_else(missing)
    }

    /// When a picture of this part is shown in the new video.
    fn time(&self, part: &Part<'_>, sample: &Sample) -> u64 {
        self.base + sample.time.saturating_sub(part.kept.start)
    }

    /// Brings the sound up to a picture at `time`, and says how far it is.
    fn go_on(&mut self, part: &Part<'_>, time: u64) -> Result<(), Failed> {
        if !(self.going)(time as f32 / self.length.max(1) as f32) {
            return Err(Failed::Stopped);
        }
        self.sound_until(part, time)
    }

    /// Encodes `pictures` again, decoded from the keyframe `key` on.
    fn encode(&mut self, part: &Part<'_>, key: usize, pictures: Range<usize>) -> Result<(), Failed> {
        let reader = part.of;
        let mut decoder = (self.tools.decoder)(reader.pictures.track.codec).map_err(Failed::Coding)?;
        let mut encoder = (self.tools.encoder)(reader).map_err(Failed::Coding)?;
        // Of pictures that are still in the decoder, and in the encoder.
        let mut decoding = VecDeque::new();
        let mut encoding = VecDeque::new();
        let mut latest = Vec::new();
        for index in key..pictures.end {
            let sample = self.sample(reader, index)?;
            decoding.push_back((index >= pictures.start).then(|| self.time(part, &sample)));
            let bytes = annexb(reader, &sample, index == key)?;
            for nv12 in decoder.decode(&bytes).map_err(Failed::Coding)? {
                let Some(Some(time)) = decoding.pop_front() else { continue };
                self.go_on(part, time)?;
                encoding.push_back(time);
                self.put(encoder.encode(&nv12, micros(time)), &mut encoding)?;
                latest = nv12;
            }
        }
        if !decoding.is_empty() || latest.is_empty() {
            return Err(Failed::Coding("the decoder keeps pictures back".into()));
        }
        // The last one again, until those that wait in the encoder are out.
        let last = encoding.back().copied().unwrap_or(0);
        for extra in 1..=MOST_EXTRA as u64 {
            if encoding.is_empty() {
                return Ok(());
            }
            self.put(encoder.encode(&latest, micros(last) + extra * 1000), &mut encoding)?;
        }
        if encoding.is_empty() {
            Ok(())
        } else {
            Err(Failed::Coding("the encoder keeps pictures back".into()))
        }
    }

    /// Writes what came out of the encoder. More than was asked for isn't
    /// wanted.
    fn put(
        &mut self,
        packets: Result<Vec<(bool, Vec<u8>)>, String>,
        times: &mut VecDeque<u64>,
    ) -> Result<(), Failed> {
        for (keyframe, bytes) in packets.map_err(Failed::Coding)? {
            let Some(time) = times.pop_front() else { return Ok(()) };
            self.picture(time, keyframe, &bytes)?;
        }
        Ok(())
    }

    /// Writes the part's sound that's heard before `until` in the new video.
    ///
    /// Frames are copied whole, so a part's sound may begin up to half of one
    /// (11 ms) early or late. That never adds up: each part's place follows
    /// from the pictures'.
    fn sound_until(&mut self, part: &Part<'_>, until: u64) -> Result<(), Failed> {
        let Some(sound) = &mut self.sound else { return Ok(()) };
        let rate = sound.track.sample_rate;
        let samples = |ticks: u64| scale(ticks, rate, VIDEO_TIMESCALE);
        let frame = u64::from(AAC_FRAME);
        while sound.next * frame < samples(until) + u64::from(sound.track.priming) {
            let theirs = part.of.sound.as_ref();
            let same = theirs.filter(|t| {
                (t.track.sample_rate, t.track.channels) == (sound.track.sample_rate, sound.track.channels)
            });
            let copied = same.and_then(|theirs| {
                // The place in the recording of the frame's first sample.
                let at = (sound.next * frame + samples(part.kept.start) + u64::from(theirs.track.priming))
                    .checked_sub(samples(self.base) + u64::from(sound.track.priming))?;
                theirs.samples.get(((at + frame / 2) / frame) as usize)
            });
            let bytes = match (copied, &sound.silence) {
                (Some(sample), _) => part.of.read_sample(&sample)?,
                (None, Some(silence)) => silence.clone(),
                (None, None) => {
                    let silence = (self.tools.silence)(sound.track).map_err(Failed::Coding)?;
                    sound.silence.insert(silence).clone()
                }
            };
            sound.next += 1;
            self.writer.audio(&bytes)?;
        }
        Ok(())
    }
}

fn micros(ticks: u64) -> u64 {
    scale(ticks, 1_000_000, VIDEO_TIMESCALE)
}

#[cfg(test)]
mod tests;
