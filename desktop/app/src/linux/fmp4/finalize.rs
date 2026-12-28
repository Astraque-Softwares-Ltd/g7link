// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a recording's samples lie, and the last writes that turn it into an
//! ordinary MP4.

use std::io;

use super::{AAC_FRAME, AudioTrack, Disk, ParameterSets, VideoTrack, boxes};

/// The picture track; its times are in 90 kHz ticks.
#[derive(Debug)]
pub struct Pictures {
    pub track: VideoTrack,
    pub sets: ParameterSets,
    /// What the app that made it keeps with it. Players skip it.
    pub about: Vec<u8>,
    /// What it noted while recording. Players skip that too.
    pub sights: Vec<u8>,
    pub samples: Table,
}

/// The sound track; its times are in samples, the priming counted.
#[derive(Debug)]
pub struct Sound {
    pub track: AudioTrack,
    pub samples: Table,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub offset: u64,
    pub size: u32,
    pub time: u64,
    pub duration: u32,
    pub keyframe: bool,
}

/// Samples that lie one after the other in the file.
#[derive(Debug, Clone, Copy)]
pub(super) struct Chunk {
    pub(super) offset: u64,
    /// The index and the time of its first sample.
    pub(super) first: u32,
    pub(super) time: u64,
}

/// A track's samples: 8 bytes a picture and 4 a sound frame, and a few chunks a second.
#[derive(Debug, Default)]
pub struct Table {
    pub(super) sizes: Vec<u32>,
    /// Empty for sound: each of its samples lasts `AAC_FRAME`.
    pub(super) durations: Vec<u32>,
    /// The indexes of the keyframes. Empty for sound, where every sample is one.
    pub(super) keys: Vec<u32>,
    pub(super) chunks: Vec<Chunk>,
    sound: bool,
    end: u64,
}

impl Table {
    pub(super) fn pictures() -> Self {
        Table::default()
    }

    pub(super) fn sound() -> Self {
        Table { sound: true, ..Table::default() }
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    /// When the last sample ends.
    pub fn end(&self) -> u64 {
        self.end
    }

    pub fn iter(&self) -> impl Iterator<Item = Sample> + '_ {
        (0..self.chunks.len()).flat_map(|chunk| self.samples_in(chunk))
    }

    pub(super) fn samples_in(&self, chunk: usize) -> impl Iterator<Item = Sample> + '_ {
        let Chunk { mut offset, first, mut time } = self.chunks[chunk];
        let until = self.chunks.get(chunk + 1).map_or(self.len(), |next| next.first as usize);
        (first as usize..until).map(move |index| {
            let sample = Sample {
                offset,
                size: self.sizes[index],
                time,
                duration: self.durations.get(index).copied().unwrap_or(AAC_FRAME),
                keyframe: self.sound || self.keys.binary_search(&(index as u32)).is_ok(),
            };
            offset += u64::from(sample.size);
            time += u64::from(sample.duration);
            sample
        })
    }

    /// The samples pushed next lie together from `offset`, the first one at `time`.
    pub(super) fn start_chunk(&mut self, offset: u64, time: u64) {
        self.chunks.push(Chunk { offset, first: self.sizes.len() as u32, time });
        self.end = time;
    }

    pub(super) fn push(&mut self, size: u32, duration: u32, keyframe: bool) {
        if !self.sound {
            self.durations.push(duration);
            if keyframe {
                self.keys.push(self.sizes.len() as u32);
            }
        }
        self.sizes.push(size);
        self.end += u64::from(duration);
    }

    /// When the last picture starts.
    fn last_start(&self) -> Option<u64> {
        Some(self.end - u64::from(*self.durations.last()?))
    }

    /// Makes the last picture end at `time`, or a tick after it starts.
    pub(super) fn last_until(&mut self, time: u64) {
        if let (Some(start), Some(last)) = (self.last_start(), self.durations.last_mut()) {
            *last = time.saturating_sub(start).clamp(1, u64::from(u32::MAX)) as u32;
            self.end = start + u64::from(*last);
        }
    }

    /// Whether the samples of the next fragment, `other`, can come after these.
    pub(super) fn can_append(&self, other: &Table) -> bool {
        let Some(next) = other.chunks.first() else { return true };
        match self.last_start() {
            Some(start) => next.time > start && next.time - start <= u64::from(u32::MAX),
            None => next.time == self.end,
        }
    }

    pub(super) fn append(&mut self, other: &Table) {
        let Some(next) = other.chunks.first() else { return };
        self.last_until(next.time);
        let before = self.sizes.len() as u32;
        self.chunks.extend(other.chunks.iter().map(|chunk| Chunk { first: before + chunk.first, ..*chunk }));
        self.keys.extend(other.keys.iter().map(|key| before + key));
        self.sizes.extend_from_slice(&other.sizes);
        self.durations.extend_from_slice(&other.durations);
        self.end = other.end;
    }

    #[cfg(test)]
    pub(super) fn heap(&self) -> usize {
        4 * (self.sizes.capacity() + self.durations.capacity() + self.keys.capacity())
            + size_of::<Chunk>() * self.chunks.capacity()
    }
}

/// The index of the whole recording, which lasts `end` ticks.
pub(super) fn index(video: &Pictures, sound: Option<&Sound>, end: u64) -> io::Result<Vec<u8>> {
    // A track nobody would hear only confuses players.
    let audible = |sound: &&Sound| sound.track.heard_at(sound.samples.end()) > 0;
    boxes::moov(video, sound.filter(audible), end)
}

/// Puts the index at `at`, then turns all that lies before it into one `mdat`.
/// Returns the size of the file.
///
/// The index is on the disk before the 16 bytes that make it count are written,
/// so a crash in between leaves a file that still plays or can be recovered.
pub(super) fn finalize(file: &mut dyn Disk, at: u64, index: &[u8]) -> io::Result<u64> {
    let appended = file.cut(at).and_then(|()| file.write(at, index)).and_then(|()| file.sync_all());
    if let Err(error) = appended {
        let _ = file.cut(at);
        return Err(error);
    }
    if let Err(error) = file.write(boxes::PLACEHOLDER_AT, &boxes::mdat_up_to(at)) {
        if file.write(boxes::PLACEHOLDER_AT, &boxes::PLACEHOLDER).is_ok() {
            let _ = file.cut(at);
        }
        return Err(error);
    }
    file.sync_all()?;
    Ok(at + index.len() as u64)
}
