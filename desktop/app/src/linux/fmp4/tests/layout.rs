// SPDX-License-Identifier: GPL-3.0-or-later
//! The boxes themselves, walked without the reader.

use super::*;

/// The boxes in `range`: kind, body, and nothing left over.
fn boxes_in(file: &[u8], range: Range<usize>) -> Vec<([u8; 4], Range<usize>)> {
    let mut at = range.start;
    let mut found = Vec::new();
    while at < range.end {
        let field = |from: usize| u32::from_be_bytes(file[from..from + 4].try_into().unwrap());
        let (size, header) = match field(at) {
            1 => (((field(at + 8) as usize) << 32) | field(at + 12) as usize, 16),
            size => (size as usize, 8),
        };
        assert!(size >= header && at + size <= range.end, "a box of {size} bytes at {at}");
        found.push((file[at + 4..at + 8].try_into().unwrap(), at + header..at + size));
        at += size;
    }
    found
}

fn kinds(boxes: &[([u8; 4], Range<usize>)]) -> Vec<&str> {
    boxes.iter().map(|(kind, _)| std::str::from_utf8(kind).unwrap()).collect()
}

/// The body of the box at `path`, taking the first of each kind.
fn dig(file: &[u8], range: Range<usize>, path: &[&str]) -> Range<usize> {
    path.iter().fold(range, |range, kind| {
        let found = boxes_in(file, range).into_iter().find(|(found, _)| found == kind.as_bytes());
        found.unwrap_or_else(|| panic!("no {kind}")).1
    })
}

/// Walks every box that holds others.
fn walk(file: &[u8], range: Range<usize>) -> usize {
    boxes_in(file, range).into_iter().fold(0, |count, (kind, body)| {
        let inside = match &kind {
            b"moov" | b"trak" | b"edts" | b"mdia" | b"minf" | b"dinf" | b"stbl" | b"mvex" | b"moof"
            | b"traf" => walk(file, body),
            b"stsd" | b"dref" => walk(file, body.start + 8..body.end),
            b"avc1" | b"hvc1" => walk(file, body.start + 78..body.end),
            b"mp4a" => walk(file, body.start + 28..body.end),
            _ => 0,
        };
        count + 1 + inside
    })
}

#[test]
fn a_finished_file_is_an_ordinary_mp4() {
    for codec in BOTH {
        let script = Script::new(codec, true, 7, 10, 20);
        let disk = Memory::default();
        script.record(&disk);
        let file = disk.bytes();
        let top = boxes_in(&file, 0..file.len());
        assert_eq!(kinds(&top), ["ftyp", "mdat", "moov"]);
        assert!(walk(&file, 0..file.len()) > 40);
        let moov = top[2].1.clone();
        assert_eq!(kinds(&boxes_in(&file, moov.clone())), ["mvhd", "trak", "trak"]);

        // Each sample lies in the mdat, and no two share a byte.
        let reader = Reader::new(disk.boxed()).unwrap();
        let sound = reader.sound.as_ref().unwrap();
        let mut places: Vec<_> =
            reader.pictures.samples.iter().chain(sound.samples.iter()).map(|s| (s.offset, s.size)).collect();
        places.sort_unstable();
        assert!(places[0].0 >= top[1].1.start as u64);
        assert!(places.windows(2).all(|two| two[0].0 + u64::from(two[0].1) <= two[1].0));
        let last = places.last().unwrap();
        assert!(last.0 + u64::from(last.1) <= top[1].1.end as u64);
    }
}

#[test]
fn an_unfinished_file_is_a_fragmented_mp4() {
    let script = Script::new(VideoCodec::H265, true, 7, 10, 20);
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    script.feed(&mut writer).unwrap();
    drop(writer);
    let file = disk.bytes();
    let top = boxes_in(&file, 0..file.len());
    // Keyframes at 0, 2, 4 and 6 s: the last fragment was still waiting.
    assert_eq!(kinds(&top), ["ftyp", "free", "moov", "moof", "mdat", "moof", "mdat", "moof", "mdat"]);
    assert_eq!(top[1].1.len(), 8);
    assert_eq!(kinds(&boxes_in(&file, top[2].1.clone())), ["mvhd", "trak", "trak", "mvex"]);
    assert_eq!(kinds(&boxes_in(&file, top[5].1.clone())), ["mfhd", "traf", "traf"]);
    walk(&file, 0..file.len());
}

/// The time and the keyframe mark of the first picture of each fragment.
fn starts(disk: &Memory) -> Vec<(u64, bool)> {
    let file = disk.bytes();
    let moofs = boxes_in(&file, 0..file.len()).into_iter().filter(|(kind, _)| kind == b"moof");
    let start = |(_, body): ([u8; 4], Range<usize>)| {
        let time = dig(&file, body.clone(), &["traf", "tfdt"]);
        let run = dig(&file, body, &["traf", "trun"]);
        let time = u64::from_be_bytes(file[time.start + 4..time.end].try_into().unwrap());
        (time, file[run.start + 20..run.start + 24] == 0x0200_0000_u32.to_be_bytes())
    };
    moofs.map(start).collect()
}

fn fragments_of(script: &Script) -> Vec<(u64, bool)> {
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    script.feed(&mut writer).unwrap();
    assert_eq!(writer.fragment.from.max(1), writer.fragment.pictures[0].time.max(1));
    drop(writer);
    starts(&disk)
}

#[test]
fn fragments_close_at_a_keyframe_or_when_they_are_full() {
    let every = |gop| fragments_of(&Script::new(VideoCodec::H264, false, 13, 10, gop));
    let at = |times: &[u64], keyframes| -> Vec<_> { times.iter().map(|t| (t * SECOND, keyframes)).collect() };
    assert_eq!(every(20), at(&[0, 2, 4, 6, 8, 10], true));
    // A keyframe a second: every other one closes a fragment.
    assert_eq!(every(10), at(&[0, 2, 4, 6, 8, 10], true));
    assert_eq!(every(30), at(&[0, 3, 6, 9], true));
    // No other keyframe: 4 s each, and only the first starts with one.
    assert_eq!(every(1000), [at(&[0], true), at(&[4, 8], false)].concat());
}

#[test]
fn large_pictures_close_a_fragment_early() {
    let script = Script::new(VideoCodec::H264, false, 1, 1, 1);
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    writer.video(0, true, &script.annexb(0, true)).unwrap();
    let large = [vec![0, 0, 1, 0x41], vec![0x55; 9 << 20]].concat();
    for picture in 1..=7 {
        writer.video(picture * 900, false, &large).unwrap();
        assert!(writer.fragment.bytes() <= MOST_BYTES);
    }
    assert_eq!(starts(&disk), [(0, true), (4 * 900, false)]);
    writer.finish(SECOND).unwrap();
    let sizes: Vec<_> = read_back(&disk.bytes()).0.iter().map(|shown| shown.bytes.len()).collect();
    assert_eq!(sizes[1..], [(9 << 20) + 5; 7]);
}

#[test]
fn pictures_and_sound_take_turns() {
    let disk = Memory::default();
    Script::new(VideoCodec::H264, true, 4, 10, 20).record(&disk);
    let reader = Reader::new(disk.boxed()).unwrap();
    let chunks = |table: &read::Table, sound: bool| -> Vec<_> {
        table.chunks.iter().map(|chunk| (chunk.offset, sound)).collect()
    };
    let mut order = chunks(&reader.pictures.samples, false);
    order.extend(chunks(&reader.sound.as_ref().unwrap().samples, true));
    order.sort_unstable();
    assert_eq!(order.len(), 8);
    assert!(order.windows(2).all(|two| two[0].1 != two[1].1));
}

#[test]
fn the_edit_list_hides_the_priming_and_what_comes_after_the_end() {
    let mut script = Script::new(VideoCodec::H264, true, 3, 10, 20);
    let elst = |file: &[u8]| -> Vec<u32> {
        let moov = boxes_in(file, 0..file.len()).into_iter().rfind(|(kind, _)| kind == b"moov").unwrap().1;
        let trak = boxes_in(file, moov).into_iter().rfind(|(kind, _)| kind == b"trak").unwrap().1;
        let body = dig(file, trak, &["edts", "elst"]);
        file[body].as_chunks::<4>().0.iter().map(|word| u32::from_be_bytes(*word)).collect()
    };
    script.steps.extend(vec![Step::Sound; 30]);
    let disk = Memory::default();
    script.record(&disk);
    assert_eq!(elst(&disk.bytes()), [0, 1, 3 * VIDEO_TIMESCALE, 1024, 0x0001_0000]);

    // Sound that ends early isn't stretched.
    script.steps.truncate(20);
    let heard = script.steps.iter().filter(|step| matches!(step, Step::Sound)).count() as u32 - 1;
    let disk = Memory::default();
    script.record(&disk);
    assert_eq!(elst(&disk.bytes()), [0, 1, heard * 1024 * 90 / 8, 1024, 0x0001_0000]);
}

#[test]
fn a_sound_track_without_sound_is_left_out() {
    let mut script = Script::new(VideoCodec::H264, true, 1, 10, 20);
    script.steps.retain(|step| !matches!(step, Step::Sound));
    let disk = Memory::default();
    script.record(&disk);
    assert!(Reader::new(disk.boxed()).unwrap().sound.is_none());
}

#[test]
fn places_past_4_gb() {
    let path = std::env::temp_dir().join(format!("g7link-fmp4-far-{}.mp4", std::process::id()));
    let script = Script::new(VideoCodec::H264, true, 5, 10, 20);
    let mut writer = HybridWriter::create(&path, script.video, script.audio).unwrap();
    script.feed(&mut writer).unwrap();
    // A hole, which takes no room, in place of an hour of recording.
    writer.whole = 5 << 30;
    let done = writer.finish(script.end).unwrap();
    assert!(done.bytes > 5 << 30);
    let read = Reader::open(&path).map(|reader| read_all(&reader));
    let again = recover(&path);
    fs::remove_file(&path).unwrap();
    assert_eq!(read.unwrap(), script.expected());
    assert_eq!(again.unwrap(), None);
}

/// The decoder configuration in the index of a recording with these parameter sets.
fn config(codec: VideoCodec, sets: Vec<Vec<u8>>) -> Vec<u8> {
    let mut script = Script::new(codec, false, 1, 2, 2);
    script.sets = sets;
    let disk = Memory::default();
    script.record(&disk);
    let file = disk.bytes();
    let stsd = dig(&file, 0..file.len(), &["moov", "trak", "mdia", "minf", "stbl", "stsd"]);
    let (_, entry) = boxes_in(&file, stsd.start + 8..stsd.end).remove(0);
    file[boxes_in(&file, entry.start + 78..entry.end).remove(0).1].to_vec()
}

fn sized(set: &[u8]) -> Vec<u8> {
    [&(set.len() as u16).to_be_bytes(), set].concat()
}

#[test]
fn h264_configuration() {
    for high in [false, true] {
        let sets = h264_sets(high);
        let mut expected = vec![1, if high { 100 } else { 66 }, 0xC0, 31, 0xFF, 0xE1];
        expected.extend(sized(&sets[0]));
        expected.push(1);
        expected.extend(sized(&sets[1]));
        if high {
            expected.extend([0xFD, 0xF8, 0xF8, 0]);
        }
        assert_eq!(config(VideoCodec::H264, sets), expected);
    }
}

#[test]
fn h265_configuration() {
    for sub_layers in [0, 2] {
        let sets = h265_sets(sub_layers);
        let mut expected = vec![1, 1, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 93];
        expected.extend([0xF0, 0, 0xFC, 0xFD, 0xFA, 0xFA, 0, 0, ((sub_layers as u8 + 1) << 3) | 7, 3]);
        for (kind, set) in [0xA0, 0xA1, 0xA2].into_iter().zip(&sets) {
            expected.extend([kind, 0, 1]);
            expected.extend(sized(set));
        }
        assert_eq!(config(VideoCodec::H265, sets), expected);
    }
}

#[test]
fn sound_configurations() {
    let config = |sample_rate, channels| AudioTrack { sample_rate, channels, priming: 0 }.config();
    assert_eq!(config(48_000, 2), [0x11, 0x90]);
    assert_eq!(config(44_100, 2), [0x12, 0x10]);
    assert_eq!(config(96_000, 8), [0x10, 0x38]);
    // A rate that isn't in the list is written out.
    assert_eq!(config(47_999, 2), [0x17, 0x80, 0x5D, 0xBF, 0x90]);
}

#[test]
fn start_codes_and_padding_stay_out_of_the_nal_units() {
    let data = [0, 0, 0, 1, 9, 0xF0, 0, 0, 1, 0x67, 0, 0, 3, 1, 0, 0, 0, 0, 1, 0x65, 5, 0, 0, 0, 1, 0, 0, 1];
    assert_eq!(split_annexb(&data), [&[9, 0xF0][..], &[0x67, 0, 0, 3, 1], &[0x65, 5]]);
    assert!(split_annexb(&[0, 0]).is_empty());
    assert!(split_annexb(&[0, 0, 0, 4, 0x65, 1, 2, 3]).is_empty());
}
