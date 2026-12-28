// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads recordings back, unfinished ones too. It knows only the layout this
//! writer makes, and trusts nothing in the file: every length and count is
//! checked before it is used.

use std::{
    fs::{self, TryLockError},
    io,
    ops::Range,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::Duration,
};

pub use super::finalize::{Pictures, Sample, Sound, Table};
use super::{
    AAC_FRAME, AudioTrack, Disk, MAX_SAMPLE, ParameterSets, VIDEO_TIMESCALE, VideoCodec, VideoTrack,
    boxes::{self, FTYP, PLACEHOLDER, PLACEHOLDER_AT},
    no_pictures,
};

/// The index of a finished recording: 256 MB is two days of 120 pictures a second.
const MAX_INDEX: u64 = 256 << 20;
/// The `moov` that opens the fragments, and the `moof` of one.
const MAX_HEAD: u64 = 8 << 20;
/// What the app keeps with a recording.
pub(super) const MAX_ABOUT: usize = 4096;
/// What was noted while recording.
pub(super) const MAX_SIGHTS: usize = 8 << 20;
/// Later than this is no time but a broken file; sums of times stay far from overflowing.
const MAX_TIME: u64 = 1 << 60;

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("a broken recording: {what}"))
}

/// A recording, finished or not.
#[derive(Debug)]
pub struct Reader {
    file: Box<dyn Disk>,
    pub pictures: Pictures,
    pub sound: Option<Sound>,
}

impl Reader {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::new(open_file(path, false)?)
    }

    pub(super) fn new(file: Box<dyn Disk>) -> io::Result<Self> {
        let size = file.size()?;
        let (pictures, sound) = match index(&*file, size)? {
            Some(moov) => {
                let samples = PLACEHOLDER_AT + PLACEHOLDER.len() as u64..moov.at;
                parse_moov(&read_body(&*file, &moov, MAX_INDEX)?, &samples)?
            }
            None => {
                let recorded = fragments(&*file, size)?;
                (recorded.pictures, recorded.sound)
            }
        };
        if pictures.samples.is_empty() {
            return Err(no_pictures());
        }
        Ok(Reader { file, pictures, sound })
    }

    /// The bytes of a sample: length-prefixed NAL units, or an AAC frame.
    pub fn read_sample(&self, sample: &Sample) -> io::Result<Vec<u8>> {
        read_sample(&*self.file, sample)
    }
}

/// What can be told about a finished recording without reading its index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub about: Vec<u8>,
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
    pub sound: bool,
    pub sights: Vec<u8>,
}

/// Looks at a file: `None` for one that isn't a finished recording of ours,
/// with something kept in it.
pub fn look(path: &Path) -> io::Result<Option<Brief>> {
    let file = open_file(path, false)?;
    let size = file.size()?;
    let mut start = [0; FTYP.len()];
    if size < PLACEHOLDER_AT + PLACEHOLDER.len() as u64 || file.read(0, &mut start).is_err() || start != FTYP
    {
        return Ok(None);
    }
    let Some(moov) = index(&*file, size)? else { return Ok(None) };
    let (mut about, mut sights) = (None, Vec::new());
    let mut ticks = 0;
    let (mut width, mut height, mut tracks) = (0, 0, 0);
    let mut at = moov.body;
    while let Some(child) = box_at(&*file, at, moov.end)? {
        at = child.end;
        match &child.kind {
            b"mvhd" => {
                let body = read_body(&*file, &child, MAX_HEAD)?;
                let mut fields = Fields(&body);
                let version = fields.version()?;
                fields.time(version)?;
                fields.time(version)?;
                if fields.u32()? != VIDEO_TIMESCALE {
                    return Ok(None);
                }
                ticks = fields.time(version)?;
            }
            b"trak" => {
                tracks += 1;
                let head = box_at(&*file, child.body, child.end)?.filter(|b| &b.kind == b"tkhd");
                if let Some(head) = head.filter(|_| tracks == 1) {
                    let body = read_body(&*file, &head, MAX_HEAD)?;
                    let (_, mut size) = body.split_at_checked(body.len().wrapping_sub(8)).unwrap_or_default();
                    let mut take = || -> io::Result<u32> {
                        let (now, rest) =
                            size.split_first_chunk().ok_or_else(|| broken("a box ends early"))?;
                        size = rest;
                        Ok(u32::from_be_bytes(*now) >> 16)
                    };
                    (width, height) = (take()?, take()?);
                }
            }
            b"udta" => {
                let body = read_body(&*file, &child, MAX_HEAD)?;
                about = find(&body, boxes::ABOUT)?.map(|about| about.0.to_vec());
            }
            b"uuid" if child.end - child.body <= MAX_HEAD => {
                let body = read_body(&*file, &child, MAX_HEAD)?;
                sights = body.strip_prefix(boxes::SIGHTS).map(<[u8]>::to_vec).unwrap_or(sights);
            }
            _ => {}
        }
    }
    let duration = Duration::from_micros(ticks / 9 * 100);
    Ok(about.map(|about| Brief { about, duration, width, height, sound: tracks > 1, sights }))
}

impl Table {
    /// Sample `index`, found through its chunk.
    pub fn get(&self, index: usize) -> Option<Sample> {
        let chunk = self.chunks.partition_point(|chunk| chunk.first as usize <= index).checked_sub(1)?;
        self.samples_in(chunk).nth(index - self.chunks[chunk].first as usize)
    }

    /// The index of the sample at `time`: the first one before it all, the
    /// last one after it.
    pub fn at(&self, time: u64) -> usize {
        let chunk = self.chunks.partition_point(|chunk| chunk.time <= time).saturating_sub(1);
        let Some(first) = self.chunks.get(chunk).map(|chunk| chunk.first as usize) else { return 0 };
        first + self.samples_in(chunk).skip(1).take_while(|sample| sample.time <= time).count()
    }

    /// The keyframe that the picture `index` is decoded from.
    pub fn key_of(&self, index: usize) -> usize {
        let after = self.keys.partition_point(|key| *key as usize <= index);
        after.checked_sub(1).map_or(0, |key| self.keys[key] as usize)
    }
}

/// Opens a regular file; anything else could block or never end. To change one, never through a link.
pub(super) fn open_file(path: &Path, change: bool) -> io::Result<Box<dyn Disk>> {
    let flags = libc::O_NONBLOCK | if change { libc::O_NOFOLLOW } else { 0 };
    let file = fs::OpenOptions::new().read(true).write(change).custom_flags(flags).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    if change && matches!(file.try_lock(), Err(TryLockError::WouldBlock)) {
        return Err(io::Error::new(io::ErrorKind::WouldBlock, "it's still being recorded"));
    }
    Ok(Box::new(file))
}

/// Whether a recording is being written to `path` now.
pub fn is_in_use(path: &Path) -> bool {
    open_file(path, true).is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
}

pub(super) fn read_sample(file: &dyn Disk, sample: &Sample) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; sample.size as usize];
    file.read(sample.offset, &mut bytes)?;
    Ok(bytes)
}

/// Where a whole box lies in the file.
#[derive(Debug)]
pub(super) struct Placed {
    pub(super) kind: [u8; 4],
    pub(super) at: u64,
    pub(super) body: u64,
    pub(super) end: u64,
}

/// The box at `at`, if it ends by `limit`.
pub(super) fn box_at(file: &dyn Disk, at: u64, limit: u64) -> io::Result<Option<Placed>> {
    let mut header = [0; 16];
    let room = limit.saturating_sub(at);
    if room < 8 {
        return Ok(None);
    }
    let read = room.min(16) as usize;
    file.read(at, &mut header[..read])?;
    let mut fields = Fields(&header);
    let (size, kind) = (u64::from(fields.u32()?), fields.array()?);
    let (size, body) = match size {
        0 => (room, 8),
        1 if read == 16 => (fields.u64()?, 16),
        _ => (size, 8),
    };
    let whole = (body..=room).contains(&size);
    Ok(whole.then(|| Placed { kind, at, body: at + body, end: at + size }))
}

fn read_body(file: &dyn Disk, placed: &Placed, most: u64) -> io::Result<Vec<u8>> {
    let size = placed.end - placed.body;
    if size > most {
        return Err(broken("an index is too large"));
    }
    let mut bytes = vec![0; size as usize];
    file.read(placed.body, &mut bytes)?;
    Ok(bytes)
}

/// The index of a finished recording: what the `mdat` header in place of the placeholder leads to.
pub(super) fn index(file: &dyn Disk, size: u64) -> io::Result<Option<Placed>> {
    let samples = box_at(file, PLACEHOLDER_AT, size)?;
    let Some(samples) = samples.filter(|b| &b.kind == b"mdat" && b.body - b.at == 16) else {
        return Ok(None);
    };
    Ok(box_at(file, samples.end, size)?.filter(|b| &b.kind == b"moov"))
}

/// What the whole fragments of an unfinished recording hold.
#[derive(Debug)]
pub(super) struct Recorded {
    pub(super) pictures: Pictures,
    pub(super) sound: Option<Sound>,
    /// Where the last whole fragment ends.
    pub(super) whole: u64,
}

pub(super) fn fragments(file: &dyn Disk, size: u64) -> io::Result<Recorded> {
    let mut start = vec![0; size.min(PLACEHOLDER_AT) as usize];
    file.read(0, &mut start)?;
    if !FTYP.starts_with(&start) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not one of our recordings"));
    }
    // What the placeholder holds doesn't matter: a crash can leave it half overwritten.
    let first = box_at(file, PLACEHOLDER_AT + PLACEHOLDER.len() as u64, size)?;
    let Some(moov) = first.filter(|b| &b.kind == b"moov") else { return Err(no_pictures()) };
    let (pictures, sound) = parse_moov(&read_body(file, &moov, MAX_HEAD)?, &(0..0))?;
    let mut recorded = Recorded { pictures, sound, whole: moov.end };

    let mut sequence = 1;
    let mut next = fragment(file, moov.end, size, sequence)?;
    while let Some(this) = next {
        sequence += 1;
        next = fragment(file, this.end, size, sequence)?;
        // Each fragment was on the disk before the next one was written. Only the last can have holes.
        if next.is_none() && !is_filled(file, recorded.pictures.track.codec, &this.pictures)? {
            break;
        }
        let no_sound = Table::sound();
        let heard = recorded.sound.as_ref().map_or(&no_sound, |sound| &sound.samples);
        if !recorded.pictures.samples.can_append(&this.pictures) || !heard.can_append(&this.sound) {
            break;
        }
        recorded.pictures.samples.append(&this.pictures);
        if let Some(sound) = &mut recorded.sound {
            sound.samples.append(&this.sound);
        }
        recorded.whole = this.end;
    }
    // The last picture stays while there is sound.
    let heard = recorded.sound.as_ref().map_or(0, |sound| sound.track.heard_at(sound.samples.end()));
    let end = recorded.pictures.samples.end().max(heard);
    recorded.pictures.samples.last_until(end);
    Ok(recorded)
}

/// Whether every picture is made of whole NAL units, not of what a power cut left unwritten.
fn is_filled(file: &dyn Disk, codec: VideoCodec, pictures: &Table) -> io::Result<bool> {
    let header = if codec == VideoCodec::H264 { 1 } else { 2 };
    for sample in pictures.iter() {
        let bytes = read_sample(file, &sample)?;
        let mut rest = Fields(&bytes);
        while !rest.0.is_empty() {
            let Ok(nal) = rest.u32().and_then(|size| rest.bytes(size as usize)) else { return Ok(false) };
            // A NAL unit starts with its type and never ends in a zero byte.
            if nal.len() < header || nal.last() == Some(&0) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

struct FoundFragment {
    pictures: Table,
    sound: Table,
    end: u64,
}

/// The fragment at `at`; `None` where no whole one lies.
fn fragment(file: &dyn Disk, at: u64, size: u64, sequence: u32) -> io::Result<Option<FoundFragment>> {
    let Some(moof) = box_at(file, at, size)?.filter(|b| &b.kind == b"moof") else { return Ok(None) };
    let Some(mdat) = box_at(file, moof.end, size)?.filter(|b| &b.kind == b"mdat") else { return Ok(None) };
    if moof.end - moof.at > MAX_HEAD {
        return Ok(None);
    }
    let body = read_body(file, &moof, MAX_HEAD)?;
    Ok(parse_moof(&body, sequence, at, &(mdat.body..mdat.end)).ok().map(|(pictures, sound)| FoundFragment {
        pictures,
        sound,
        end: mdat.end,
    }))
}

/// Fields of a box, taken from the front.
#[derive(Clone, Copy)]
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn bytes(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or_else(|| broken("a box ends early"))?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (taken, rest) = self.0.split_first_chunk().ok_or_else(|| broken("a box ends early"))?;
        self.0 = rest;
        Ok(*taken)
    }

    fn u8(&mut self) -> io::Result<u8> {
        self.array().map(u8::from_be_bytes)
    }

    fn u16(&mut self) -> io::Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> io::Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn u64(&mut self) -> io::Result<u64> {
        self.array().map(u64::from_be_bytes)
    }

    /// A time: 64 bits in a box of version 1, else 32.
    fn time(&mut self, version: u32) -> io::Result<u64> {
        let time = if version == 1 { self.u64()? } else { u64::from(self.u32()?) };
        if time > MAX_TIME { Err(broken("a time is out of range")) } else { Ok(time) }
    }

    /// The version of a box that has no flags.
    fn version(&mut self) -> io::Result<u32> {
        Ok(self.u32()? >> 24)
    }

    /// `count` rows of N bytes, which must be all that is left.
    fn rows<const N: usize>(&mut self, count: u32) -> io::Result<&'a [[u8; N]]> {
        let (rows, rest) = self.0.as_chunks::<N>();
        if rows.len() != count as usize || !rest.is_empty() {
            return Err(broken("a table has the wrong size"));
        }
        self.0 = &[];
        Ok(rows)
    }
}

/// The boxes in `bytes`, one after the other; ends after the first broken one.
fn children(mut bytes: &[u8]) -> impl Iterator<Item = io::Result<([u8; 4], &[u8])>> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let mut fields = Fields(std::mem::take(&mut bytes));
        let mut next = || {
            let (size, kind) = (fields.u32()? as usize, fields.array()?);
            let body = fields.bytes(size.checked_sub(8).ok_or_else(|| broken("a box is too small"))?)?;
            Ok((kind, body))
        };
        let child = next();
        if child.is_ok() {
            bytes = fields.0;
        }
        Some(child)
    })
}

fn find<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> io::Result<Option<Fields<'a>>> {
    for child in children(bytes) {
        let (found, body) = child?;
        if &found == kind {
            return Ok(Some(Fields(body)));
        }
    }
    Ok(None)
}

fn need<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> io::Result<Fields<'a>> {
    find(bytes, kind)?.ok_or_else(|| broken("a box is missing"))
}

/// The tracks of a `moov`. Their samples must lie inside `samples`.
fn parse_moov(moov: &[u8], samples: &Range<u64>) -> io::Result<(Pictures, Option<Sound>)> {
    let (mut pictures, mut sound) = (None, None);
    for child in children(moov) {
        let (kind, trak) = child?;
        if &kind != b"trak" {
            continue;
        }
        let media = need(trak, b"mdia")?.0;
        let mut mdhd = need(media, b"mdhd")?;
        let version = mdhd.version()?;
        mdhd.time(version)?;
        mdhd.time(version)?;
        let timescale = mdhd.u32()?;
        let mut hdlr = need(media, b"hdlr")?;
        hdlr.bytes(8)?;
        let handler: [u8; 4] = hdlr.array()?;
        let stbl = need(need(media, b"minf")?.0, b"stbl")?.0;
        let mut stsd = need(stbl, b"stsd")?;
        stsd.bytes(8)?;
        let (entry, body) = children(stsd.0).next().ok_or_else(|| broken("a track has no format"))??;
        match &handler {
            b"vide" if pictures.is_none() && timescale == VIDEO_TIMESCALE => {
                let (track, sets) = parse_visual_entry(entry, Fields(body))?;
                let samples = parse_table(stbl, false, samples)?;
                pictures = Some(Pictures { track, sets, about: Vec::new(), sights: Vec::new(), samples });
            }
            b"soun" if sound.is_none() && &entry == b"mp4a" => {
                let track = parse_sound_entry(Fields(body), timescale, parse_priming(trak)?)?;
                sound = Some(Sound { track, samples: parse_table(stbl, true, samples)? });
            }
            _ => return Err(broken("an unknown track")),
        }
    }
    let mut pictures = pictures.ok_or_else(|| broken("there is no picture track"))?;
    if let Some(about) = find(moov, b"udta")?.and_then(|udta| find(udta.0, boxes::ABOUT).ok().flatten())
        && about.0.len() <= MAX_ABOUT
    {
        pictures.about = about.0.to_vec();
    }
    if let Some(sights) = find(moov, b"uuid")?.and_then(|uuid| uuid.0.strip_prefix(boxes::SIGHTS))
        && sights.len() <= MAX_SIGHTS
    {
        pictures.sights = sights.to_vec();
    }
    Ok((pictures, sound))
}

fn parse_priming(trak: &[u8]) -> io::Result<u32> {
    let Some(edts) = find(trak, b"edts")? else { return Ok(0) };
    let mut elst = need(edts.0, b"elst")?;
    let version = elst.version()?;
    if elst.u32()? != 1 {
        return Err(broken("an edit list has several parts"));
    }
    elst.time(version)?;
    u32::try_from(elst.time(version)?).map_err(|_| broken("an edit list starts too late"))
}

fn parse_sound_entry(mut entry: Fields, sample_rate: u32, priming: u32) -> io::Result<AudioTrack> {
    entry.bytes(16)?;
    let channels = u8::try_from(entry.u16()?).map_err(|_| broken("too many channels"))?;
    entry.bytes(10)?;
    let track = AudioTrack { sample_rate, channels, priming };
    // The configuration follows from the rest, so there is nothing to take from it.
    if sample_rate == 0 || entry.0 != boxes::esds(&track) {
        return Err(broken("the sound isn't AAC-LC as we write it"));
    }
    Ok(track)
}

fn parse_visual_entry(kind: [u8; 4], mut entry: Fields) -> io::Result<(VideoTrack, ParameterSets)> {
    entry.bytes(24)?;
    let (width, height) = (u32::from(entry.u16()?), u32::from(entry.u16()?));
    entry.bytes(50)?;
    let mut sets = ParameterSets::default();
    let codec = match &kind {
        b"avc1" => {
            let mut config = need(entry.0, b"avcC")?;
            config.bytes(5)?;
            let count = config.u8()? & 0x1F;
            sets.sps = parse_sets(&mut config, u16::from(count))?;
            let count = config.u8()?;
            sets.pps = parse_sets(&mut config, u16::from(count))?;
            VideoCodec::H264
        }
        b"hvc1" => {
            let mut config = need(entry.0, b"hvcC")?;
            config.bytes(22)?;
            for _ in 0..config.u8()? {
                let kind = config.u8()? & 0x3F;
                let count = config.u16()?;
                let list = parse_sets(&mut config, count)?;
                match kind {
                    32 => sets.vps = list,
                    33 => sets.sps = list,
                    34 => sets.pps = list,
                    _ => return Err(broken("an unknown parameter set")),
                }
            }
            VideoCodec::H265
        }
        _ => return Err(broken("an unknown video format")),
    };
    if width == 0 || height == 0 || !sets.complete(codec) {
        return Err(broken("the video format isn't complete"));
    }
    Ok((VideoTrack { codec, width, height }, sets))
}

fn parse_sets(config: &mut Fields, count: u16) -> io::Result<Vec<Vec<u8>>> {
    (0..count)
        .map(|_| {
            let size = config.u16()?;
            if size == 0 {
                return Err(broken("an empty parameter set"));
            }
            Ok(config.bytes(usize::from(size))?.to_vec())
        })
        .collect()
}

fn check_size(size: u32) -> io::Result<u32> {
    if size == 0 || size as usize > MAX_SAMPLE { Err(broken("a sample's size")) } else { Ok(size) }
}

/// The samples of a finished track. The tables grow only by what the file really holds.
fn parse_table(stbl: &[u8], sound: bool, within: &Range<u64>) -> io::Result<Table> {
    let mut stsz = need(stbl, b"stsz")?;
    stsz.bytes(4)?;
    if stsz.u32()? != 0 {
        return Err(broken("samples of one size"));
    }
    let count = stsz.u32()?;
    let sizes = stsz.rows::<4>(count)?;

    let mut stts = need(stbl, b"stts")?;
    stts.bytes(4)?;
    let rows = stts.u32()?;
    let rows = stts.rows::<8>(rows)?;
    let mut durations = rows.iter().flat_map(|row| {
        let (count, duration) = pair(row);
        std::iter::repeat_n(duration, count as usize)
    });

    let mut keys: &[[u8; 4]] = &[];
    if !sound {
        let mut stss = need(stbl, b"stss")?;
        stss.bytes(4)?;
        let rows = stss.u32()?;
        keys = stss.rows::<4>(rows)?;
    }
    let mut keys = keys.iter().map(|row| u32::from_be_bytes(*row)).peekable();

    let mut stsc = need(stbl, b"stsc")?;
    stsc.bytes(4)?;
    let rows = stsc.u32()?;
    let mut held = stsc.rows::<12>(rows)?.iter().map(pair);
    let (mut in_chunk, mut next_held) = (0, held.next());

    let mut offsets = Vec::new();
    if let Some(mut co64) = find(stbl, b"co64")? {
        co64.bytes(4)?;
        let rows = co64.u32()?;
        offsets.extend(co64.rows::<8>(rows)?.iter().map(|row| u64::from_be_bytes(*row)));
    } else {
        let mut stco = need(stbl, b"stco")?;
        stco.bytes(4)?;
        let rows = stco.u32()?;
        offsets.extend(stco.rows::<4>(rows)?.iter().map(|row| u64::from(u32::from_be_bytes(*row))));
    }

    let mut table = if sound { Table::sound() } else { Table::pictures() };
    let mut sizes = sizes.iter().map(|row| u32::from_be_bytes(*row));
    for (chunk, &offset) in offsets.iter().enumerate() {
        if let Some((first, held_there)) = next_held
            && first as usize == chunk + 1
        {
            in_chunk = held_there;
            next_held = held.next();
        }
        if in_chunk == 0 {
            return Err(broken("an empty chunk"));
        }
        table.start_chunk(offset, table.end());
        let mut end = offset;
        for _ in 0..in_chunk {
            let size = check_size(sizes.next().ok_or_else(|| broken("a chunk without samples"))?)?;
            let duration = durations.next().ok_or_else(|| broken("a sample without a duration"))?;
            if duration == 0 || (sound && duration != AAC_FRAME) {
                return Err(broken("a sample's duration"));
            }
            let keyframe = sound || keys.next_if_eq(&(table.len() as u32 + 1)).is_some();
            table.push(size, duration, keyframe);
            end = end.checked_add(u64::from(size)).ok_or_else(|| broken("a sample's place"))?;
        }
        if offset < within.start || end > within.end {
            return Err(broken("samples outside the recording"));
        }
    }
    if sizes.next().is_some() || durations.next().is_some() || keys.next().is_some() || next_held.is_some() {
        return Err(broken("tables that don't match"));
    }
    Ok(table)
}

fn pair<const N: usize>(row: &[u8; N]) -> (u32, u32) {
    let at =
        |from: usize| row.get(from..from + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_be_bytes);
    (at(0), at(4))
}

/// The samples of a `moof` that starts at `at` and whose samples lie in `mdat`.
fn parse_moof(moof: &[u8], sequence: u32, at: u64, mdat: &Range<u64>) -> io::Result<(Table, Table)> {
    let mut mfhd = need(moof, b"mfhd")?;
    mfhd.bytes(4)?;
    if mfhd.u32()? != sequence {
        return Err(broken("a fragment is out of order"));
    }
    let (mut pictures, mut sound) = (Table::pictures(), Table::sound());
    for child in children(moof) {
        let (kind, traf) = child?;
        if &kind != b"traf" {
            continue;
        }
        let mut tfhd = need(traf, b"tfhd")?;
        let (table, is_sound) = match (tfhd.u32()?, tfhd.u32()?) {
            (boxes::TFHD_VIDEO, boxes::VIDEO_ID) => (&mut pictures, false),
            (boxes::TFHD_SOUND, boxes::SOUND_ID) if tfhd.u32()? == AAC_FRAME => (&mut sound, true),
            _ => return Err(broken("an unknown track in a fragment")),
        };
        if !table.is_empty() {
            return Err(broken("a track twice in a fragment"));
        }
        let mut tfdt = need(traf, b"tfdt")?;
        let version = tfdt.version()?;
        let mut time = tfdt.time(version)?;
        for child in children(traf) {
            let (kind, body) = child?;
            if &kind != b"trun" {
                continue;
            }
            let mut trun = Fields(body);
            if trun.u32()? != if is_sound { boxes::TRUN_SOUND } else { boxes::TRUN_VIDEO } {
                return Err(broken("an unknown table in a fragment"));
            }
            let (count, offset) = (trun.u32()?, trun.u32()?);
            // MAX_SAMPLE and the fragment's own limit keep offsets far below 2 GB.
            let offset = at + u64::from(offset);
            table.start_chunk(offset, time);
            let mut end = offset;
            let mut add = |size: u32, duration: u32, keyframe: bool| {
                table.push(check_size(size)?, duration, keyframe);
                end += u64::from(size);
                Ok::<(), io::Error>(())
            };
            if is_sound {
                for row in trun.rows::<4>(count)? {
                    add(u32::from_be_bytes(*row), AAC_FRAME, true)?;
                }
            } else {
                for row in trun.rows::<12>(count)? {
                    let mut fields = Fields(row);
                    let (duration, size, flags) = (fields.u32()?, fields.u32()?, fields.u32()?);
                    if duration == 0 {
                        return Err(broken("a picture without a duration"));
                    }
                    add(size, duration, flags == boxes::KEYFRAME)?;
                }
            }
            if count == 0 || offset < mdat.start || end > mdat.end {
                return Err(broken("samples outside their fragment"));
            }
            time = table.end();
        }
    }
    Ok((pictures, sound))
}
