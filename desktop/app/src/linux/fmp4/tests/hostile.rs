// SPDX-License-Identifier: GPL-3.0-or-later
//! Files made to break the reader. It may refuse them; it must not panic, hang
//! or take more memory than the file is large.

use super::*;

/// Reads and recovers `file`, whatever is in it. Returns whether it could be read.
fn survive(file: &[u8]) -> bool {
    let small = |table: &read::Table| assert!(table.heap() <= 1024 + 16 * file.len(), "{}", table.heap());
    let read = |disk: &Memory| {
        let Ok(reader) = Reader::new(disk.boxed()) else { return false };
        small(&reader.pictures.samples);
        for sample in reader.pictures.samples.iter() {
            assert_eq!(reader.read_sample(&sample).unwrap().len(), sample.size as usize);
        }
        if let Some(sound) = &reader.sound {
            small(&sound.samples);
            sound.samples.iter().for_each(|sample| drop(reader.read_sample(&sample).unwrap()));
        }
        true
    };
    let disk = Memory::of(file);
    let could_read = read(&disk);
    match recover::mend(&mut disk.clone()) {
        Ok(Some(_)) => assert!(read(&disk), "recovered, but it can't be read"),
        _ => assert_eq!(disk.bytes(), file, "changed without being recovered"),
    }
    could_read
}

/// Unfinished and finished recordings of both codecs, with sound.
fn files() -> Vec<Vec<u8>> {
    let mut files = Vec::new();
    for codec in BOTH {
        let script = Script::new(codec, true, 5, 3, 6);
        let disk = Memory::default();
        let mut writer = script.start(&disk).unwrap();
        script.feed(&mut writer).unwrap();
        writer.flush(Some(script.end)).unwrap();
        files.push(disk.bytes());
        writer.finish(script.end).unwrap();
        files.push(disk.bytes());
    }
    files
}

#[test]
fn any_number_anywhere_in_the_file() {
    let files = files();
    assert!(files.iter().all(|file| survive(file)));
    for file in &files[..2] {
        for at in 0..file.len() - 4 {
            for value in [0, 1, 9, 0x7FFF_FFFF, u32::MAX] {
                let mut bad = file.clone();
                bad[at..at + 4].copy_from_slice(&value.to_be_bytes());
                survive(&bad);
            }
        }
    }
}

/// xorshift, so a failure comes back with its seed.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn thousands_of_random_changes() {
    let files = files();
    let mut read = 0;
    for seed in 1..=8_000_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut file = files[random.below(files.len())].clone();
        for _ in 0..=random.below(6) {
            let at = random.below(file.len());
            match random.below(6) {
                0 => file.truncate(at.max(1)),
                1 => {
                    let part = file[at..(at + random.below(200)).min(file.len())].to_vec();
                    let to = random.below(file.len());
                    file.splice(to..to, part);
                }
                2 => drop(file.drain(at..(at + random.below(40)).min(file.len() - 1).max(at))),
                3 => file[at] = random.below(256) as u8,
                _ => file[at] ^= 1 << random.below(8),
            }
        }
        read += usize::from(
            std::panic::catch_unwind(|| survive(&file)).unwrap_or_else(|_| panic!("seed {seed}")),
        );
    }
    // Enough of them still get past the first checks.
    assert!((500..7_500).contains(&read), "{read} could be read");
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32 + 8).to_be_bytes(), &kind[..], body].concat()
}

#[test]
fn files_that_are_something_else() {
    let refuse = |file: &[u8], kind| {
        assert!(!survive(file));
        assert_eq!(recover::mend(&mut Memory::of(file)).unwrap_err().kind(), kind);
    };
    // The start of a recording, before its first picture.
    refuse(b"", io::ErrorKind::UnexpectedEof);
    refuse(&boxes::FTYP[..20], io::ErrorKind::UnexpectedEof);
    refuse(&[&boxes::FTYP[..], &boxes::PLACEHOLDER].concat(), io::ErrorKind::UnexpectedEof);
    refuse(&[0; 4000], io::ErrorKind::InvalidData);
    refuse(b"not a video at all, just some text", io::ErrorKind::InvalidData);
    // Boxes in boxes in boxes, and more small ones than anybody needs.
    let deep = (0..5_000).fold(Vec::new(), |inside, _| boxed(b"moov", &inside));
    assert!(!survive(&deep));
    refuse(&boxed(b"free", &[]).repeat(50_000), io::ErrorKind::InvalidData);

    // Someone else's MP4, ordinary and in fragments.
    let theirs = |index: &[u8]| [boxed(b"ftyp", b"mp42\0\0\0\0"), boxed(b"moov", index)].concat();
    let ordinary = theirs(&[boxed(b"mvhd", &[0; 100]), boxed(b"trak", &[0; 9])].concat());
    assert!(matches!(recover::mend(&mut Memory::of(&ordinary)), Ok(None)));
    refuse(&theirs(&[boxed(b"trak", &[]), boxed(b"mvex", &[])].concat()), io::ErrorKind::InvalidData);
}

#[test]
fn an_index_that_is_mostly_a_hole() {
    // The sizes in it say gigabytes, and the file system agrees.
    let path = std::env::temp_dir().join(format!("g7link-fmp4-hole-{}.mp4", std::process::id()));
    let script = Script::new(VideoCodec::H264, false, 5, 3, 6);
    let disk = Memory::default();
    script.record(&disk);
    let recording = disk.bytes();
    let moov = u64::from_be_bytes(recording[40..48].try_into().unwrap()) as usize + 32;
    for size in [3_u32 << 30, 5 << 20] {
        let mut file = recording[..moov].to_vec();
        file.extend_from_slice(&size.to_be_bytes());
        file.extend_from_slice(&recording[moov + 4..]);
        fs::write(&path, &file).unwrap();
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(4 << 30).unwrap();
        let error = Reader::open(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
    fs::remove_file(&path).unwrap();
}
