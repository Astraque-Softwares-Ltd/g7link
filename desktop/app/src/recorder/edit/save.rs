// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes a new video of the parts that stay, of one recording or of several.
//!
//! Pictures are copied as they are. Only a part that doesn't begin with a
//! keyframe has its first pictures encoded again, up to the next keyframe (two
//! seconds at most), so that it begins exactly where it was cut in every
//! player. So are those that are zoomed in, with more of them where the screen
//! stood still and the view moves. That takes an encoder with the very same
//! parameter sets, which the one that made the recording has. Another one has
//! to encode everything.

use std::{collections::VecDeque, fmt, io, ops::Range, path::Path};

use crate::{
    recorder::{
        edit::scale,
        take::Encode,
        zoom::{Track, View, lens::Lens, path::Path as Seen},
    },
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
    /// The pictures a second it was made with.
    pub(crate) fps: &'a dyn Fn(&Reader) -> u32,
    /// An AAC frame with nothing in it.
    pub(crate) silence: &'a dyn Fn(AudioTrack) -> Result<Vec<u8>, String>,
}

/// A part of a recording, in ticks.
pub(crate) struct Part<'a> {
    pub(crate) of: &'a Reader,
    pub(crate) kept: Range<u64>,
    /// What's seen of its pictures; all of them without it.
    pub(crate) seen: Option<&'a Seen>,
}

impl Part<'_> {
    fn view(&self, at: u64) -> View {
        self.seen.map_or(View::WHOLE, |seen| seen.at(at))
    }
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

/// Writes `parts` to `to`, which mustn't exist yet. `note` is kept in it if
/// it's zoomed in. `going` hears how far it is, from 0 to 1, and says whether
/// to go on.
pub(crate) fn save(
    parts: &[Part<'_>],
    to: &Path,
    note: &[u8],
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
    let mut result = write(parts, to, note, tools, going, copy);
    if copy && matches!(result, Err(Failed::OtherSets)) {
        tracing::info!("this PC's encoder isn't the recording's: all of it is encoded again");
        result = write(parts, to, note, tools, going, false);
    }
    result
}

fn write(
    parts: &[Part<'_>],
    to: &Path,
    note: &[u8],
    tools: &Tools<'_>,
    going: &dyn Fn(f32) -> bool,
    copy: bool,
) -> Result<Finished, Failed> {
    let mut output = Output::create(parts, to, note, tools, going, copy)?;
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
    lens: Lens,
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

/// The pictures that are seen in a part. The first one is there already when it
/// begins.
fn pictures(part: &Part<'_>) -> Range<usize> {
    let (samples, kept) = (&part.of.pictures.samples, &part.kept);
    if kept.is_empty() || kept.start >= samples.end() || samples.is_empty() {
        return 0..0;
    }
    samples.at(kept.start)..samples.at(kept.end - 1) + 1
}

/// What was noted while the parts were recorded. Once a video is zoomed in that
/// says nothing about its pictures any more, and `note` takes its place.
fn sights(parts: &[Part<'_>], note: &[u8]) -> Vec<u8> {
    let millis = |ticks: u64| u32::try_from(scale(ticks, 1000, VIDEO_TIMESCALE)).unwrap_or(u32::MAX);
    if parts.iter().any(|part| part.seen.is_some_and(|seen| !seen.is_still())) {
        return note.to_vec();
    }
    let mut all = Track { knows_clicks: true, ..Track::default() };
    let mut from = 0u32;
    for part in parts {
        let kept = millis(part.kept.start)..millis(part.kept.end);
        if let Some(track) = Track::from_bytes(&part.of.pictures.sights) {
            all.add(&track.complete(), &kept, from);
        }
        from = from.saturating_add(kept.end - kept.start);
    }
    if all.is_empty() { Vec::new() } else { all.to_bytes() }
}

impl<'a> Output<'a> {
    fn create(
        parts: &[Part<'_>],
        to: &Path,
        note: &[u8],
        tools: &'a Tools<'a>,
        going: &'a dyn Fn(f32) -> bool,
        copy: bool,
    ) -> Result<Self, Failed> {
        let first = parts[0].of;
        let track = first.pictures.track;
        let sound = parts.iter().find_map(|part| part.of.sound.as_ref()).map(|sound| sound.track);
        let mut writer = HybridWriter::create(to, track, sound)?;
        writer.keep_about(first.pictures.about.clone());
        writer.keep_sights(sights(parts, note));
        writer.hurry();
        let length = parts.iter().map(|part| part.kept.end - part.kept.start).sum();
        let sound = sound.map(|track| SoundOut { track, next: 0, silence: None });
        let lens = Lens::new(track.width, track.height);
        Ok(Self { writer, tools, going, lens, copy, base: 0, length, sound })
    }

    fn add(&mut self, part: &Part<'_>) -> Result<(), Failed> {
        let Part { of: reader, kept, .. } = part;
        let pictures = pictures(part);
        if pictures.is_empty() {
            return Ok(());
        }
        let step = self.step(part);
        // Copying can begin at a keyframe only, and goes on until it's zoomed.
        let mut copies = false;
        let mut waiting = pictures.start;
        for index in pictures.clone() {
            let sample = self.sample(reader, index)?;
            let whole = |seen: &Seen| seen.is_whole(self.shown(part, index, &sample), step);
            let as_it_is = self.copy && part.seen.is_none_or(whole);
            let copied = as_it_is && (copies || sample.keyframe);
            if copied {
                if !copies {
                    self.encode(part, waiting..index)?;
                }
                let time = self.time(part, sample.time);
                self.go_on(part, time)?;
                let bytes = annexb(reader, &sample, sample.keyframe)?;
                self.picture(time, sample.keyframe, &bytes)?;
                waiting = index + 1;
            }
            copies = copied;
        }
        self.encode(part, waiting..pictures.end)?;
        let end = self.base + (kept.end - kept.start);
        self.sound_until(part, end)?;
        self.base = end;
        Ok(())
    }

    /// Ticks from one picture to the next while the view moves.
    fn step(&self, part: &Part<'_>) -> u64 {
        u64::from(VIDEO_TIMESCALE / (self.tools.fps)(part.of).clamp(1, 240))
    }

    /// When a picture is seen, in the recording.
    fn shown(&self, part: &Part<'_>, index: usize, sample: &Sample) -> Range<u64> {
        let next = part.of.pictures.samples.get(index + 1).map_or(part.kept.end, |next| next.time);
        sample.time.max(part.kept.start)..next.min(part.kept.end)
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

    /// When it is in the new video what's `at` in the recording of this part.
    fn time(&self, part: &Part<'_>, at: u64) -> u64 {
        self.base + at.saturating_sub(part.kept.start)
    }

    /// Brings the sound up to a picture at `time`, and says how far it is.
    fn go_on(&mut self, part: &Part<'_>, time: u64) -> Result<(), Failed> {
        if !(self.going)(time as f32 / self.length.max(1) as f32) {
            return Err(Failed::Stopped);
        }
        self.sound_until(part, time)
    }

    /// Encodes `pictures` again, as they're seen.
    fn encode(&mut self, part: &Part<'_>, pictures: Range<usize>) -> Result<(), Failed> {
        if pictures.is_empty() {
            return Ok(());
        }
        let reader = part.of;
        let step = self.step(part);
        let mut decoder = (self.tools.decoder)(reader.pictures.track.codec).map_err(Failed::Coding)?;
        let mut encoder = (self.tools.encoder)(reader).map_err(Failed::Coding)?;
        // Of pictures that are still in the decoder, and in the encoder.
        let mut decoding = VecDeque::new();
        let mut encoding = VecDeque::new();
        let mut latest = Vec::new();
        let key = reader.pictures.samples.key_of(pictures.start);
        for index in key..pictures.end {
            let sample = self.sample(reader, index)?;
            decoding.push_back((index >= pictures.start).then(|| self.shown(part, index, &sample)));
            let bytes = annexb(reader, &sample, index == key)?;
            for nv12 in decoder.decode(&bytes).map_err(Failed::Coding)? {
                let Some(Some(shown)) = decoding.pop_front() else { continue };
                let mut view = part.view(shown.start);
                let mut at = shown.start;
                loop {
                    let time = self.time(part, at);
                    self.go_on(part, time)?;
                    if !encoder.runs_behind() {
                        // One that's still there was left out.
                        encoding.clear();
                    }
                    encoding.push_back(time);
                    let packets = encoder.encode(self.lens.look(&nv12, view), micros(time));
                    self.put(packets, &mut encoding)?;
                    // It's shown for longer than one picture is, and the view moves.
                    let later = (at..shown.end.saturating_sub(step / 2)).step_by(step as usize).skip(1);
                    let moved = |at: &u64| !part.view(*at).is_like(&view);
                    let Some(next) = later.into_iter().find(moved).filter(|_| part.seen.is_some()) else {
                        break;
                    };
                    (at, view) = (next, part.view(next));
                }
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
