// SPDX-License-Identifier: GPL-3.0-or-later
//! Crashes at every byte, full disks and failing ones.

use super::*;

fn script(codec: VideoCodec) -> Script {
    Script::new(codec, true, 5, 3, 6)
}

/// Everything recorded before a crash must come back, and only what was recorded.
fn check_prefix(bytes: &[u8], script: &Script, at_least: usize) -> usize {
    let (pictures, sound) = read_back(bytes);
    let (all, all_sound) = script.expected();
    assert!(pictures.len() >= at_least, "{} of {at_least} pictures", pictures.len());
    assert_eq!(pictures[..], all[..pictures.len()]);
    assert_eq!(sound[..], all_sound[..sound.len()]);
    pictures.len()
}

/// Recovers `left`, a file a crash left with at least `synced` pictures on the disk.
fn check_crash(left: &[u8], script: &Script, synced: usize) {
    let disk = Memory::of(left);
    match recover::mend(&mut disk.clone()) {
        Ok(Some((size, end))) => {
            let bytes = disk.bytes();
            assert_eq!(size, bytes.len() as u64);
            check_prefix(&bytes, script, synced.max(1));
            assert_eq!(Reader::new(disk.boxed()).unwrap().pictures.samples.end(), end);
            assert!(matches!(recover::mend(&mut disk.clone()), Ok(None)), "recovered twice");
        }
        // It was finished after all.
        Ok(None) => {
            assert_eq!(disk.bytes(), left);
            check_prefix(left, script, synced.max(1));
        }
        Err(error) => {
            assert_eq!((error.kind(), synced), (io::ErrorKind::UnexpectedEof, 0), "{error}");
            assert_eq!(disk.bytes(), left, "a file without pictures stays as it is");
        }
    }
}

/// Crashes after every byte of every change made to `file`.
fn crash_everywhere(mut file: Vec<u8>, changes: &[Change], script: &Script, mut synced: usize) -> usize {
    let mut crashes = 0;
    for change in changes {
        match change {
            Change::Write(at, bytes) => {
                for written in 0..bytes.len() {
                    let mut left = file.clone();
                    apply(&mut left, *at, &bytes[..written]);
                    check_crash(&left, script, synced);
                    crashes += 1;
                }
                apply(&mut file, *at, bytes);
            }
            Change::Cut(size) => file.resize(*size as usize, 0),
            Change::Sync => {
                synced = Reader::new(Memory::of(&file).boxed()).unwrap().pictures.samples.len();
            }
        }
        check_crash(&file, script, synced);
    }
    crashes
}

#[test]
fn a_crash_at_any_byte_of_a_recording() {
    for codec in BOTH {
        let script = script(codec);
        let disk = Memory::logging();
        script.record(&disk);
        let changes = disk.changes();
        let crashes = crash_everywhere(Vec::new(), &changes, &script, 0);
        assert!(crashes > disk.bytes().len(), "{crashes} crashes");
        // The finishing writes: the index, then the header that makes it count.
        let last: Vec<_> = changes.iter().rev().take(4).collect();
        assert!(matches!(last[..], [Change::Sync, Change::Write(32, _), Change::Sync, Change::Write(..)]));
    }
}

#[test]
fn a_file_cut_at_any_byte() {
    for codec in BOTH {
        let script = script(codec);
        let disk = Memory::default();
        let mut writer = script.start(&disk).unwrap();
        script.feed(&mut writer).unwrap();
        writer.flush(Some(script.end)).unwrap();
        let file = disk.bytes();
        for size in 0..=file.len() {
            check_crash(&file[..size], &script, 0);
        }
        // Finished, then cut: the fragments are still there.
        writer.finish(script.end).unwrap();
        let finished = disk.bytes();
        for size in file.len()..finished.len() {
            check_crash(&finished[..size], &script, script.expected().0.len());
        }
    }
}

#[test]
fn a_crash_while_recovering() {
    let script = script(VideoCodec::H264);
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    script.feed(&mut writer).unwrap();
    writer.flush(Some(script.end)).unwrap();
    let whole = disk.bytes();
    let all = script.expected().0.len();
    // Once cleanly after the last fragment, once in the middle of it.
    for (left, synced) in [(&whole[..], all), (&whole[..whole.len() - 9], all - 3)] {
        let disk = Memory::of(left).with(|state| state.keep_changes = true);
        recover::mend(&mut disk.clone()).unwrap().unwrap();
        assert!(crash_everywhere(left.to_vec(), &disk.changes(), &script, synced) > 500);
    }
}

#[test]
fn a_last_fragment_that_never_reached_the_disk() {
    let script = script(VideoCodec::H265);
    let disk = Memory::logging();
    script.record(&disk);
    let changes = disk.changes();
    // Up to the first write of the last fragment, then its size without all of its bytes.
    let syncs: Vec<_> =
        (0..changes.len()).filter(|&change| matches!(changes[change], Change::Sync)).collect();
    let (before, after) = (syncs[syncs.len() - 4], syncs[syncs.len() - 3]);
    let replay = |changes: &[Change]| {
        let mut file = Vec::new();
        for change in changes {
            if let Change::Write(at, bytes) = change {
                apply(&mut file, *at, bytes);
            }
        }
        file
    };
    let (synced, whole) = (replay(&changes[..=before]), replay(&changes[..=after]));
    let count = Reader::new(Memory::of(&synced).boxed()).unwrap().pictures.samples.len();

    let mut unwritten = whole.clone();
    unwritten[synced.len()..].fill(0);
    check_crash(&unwritten, &script, count);
    // The boxes are there but the samples aren't.
    let reader = Reader::new(Memory::of(&whole).boxed()).unwrap();
    let first = reader.pictures.samples.get(count).unwrap().offset as usize;
    let mut hollow = whole.clone();
    hollow[first..].fill(0);
    let disk = Memory::of(&hollow);
    recover::mend(&mut disk.clone()).unwrap().unwrap();
    assert_eq!(check_prefix(&disk.bytes(), &script, count), count);
}

/// Records on a disk that has `trouble`, and checks what is left of it.
fn record_with(script: &Script, trouble: impl FnOnce(&mut State)) -> (Memory, io::Result<Finished>) {
    let disk = Memory::default().with(trouble);
    let finished = script.start(&disk).and_then(|mut writer| {
        if let Err(error) = script.feed(&mut writer) {
            assert!(matches!(error.raw_os_error(), Some(libc::ENOSPC | libc::EIO)), "{error}");
            // What the caller does then: make room, and finish what there is.
            disk.0.lock().unwrap().room = None;
        }
        writer.finish(script.end)
    });
    (disk, finished)
}

/// Whatever happened, no whole fragment is lost and no broken file is left.
fn check_outcome(script: &Script, disk: &Memory, finished: io::Result<Finished>) {
    let bytes = disk.bytes();
    match finished {
        Ok(done) => {
            assert_eq!(done.bytes, bytes.len() as u64);
            check_prefix(&bytes, script, 1);
            let end = Reader::new(disk.boxed()).unwrap().pictures.samples.end();
            let lost = done.lost;
            assert_eq!(Finished { lost, ..Finished::new(&done.path, done.bytes, end) }, done);
            assert!(
                if lost.is_some() { end <= script.end } else { end == script.end },
                "nothing is lost silently"
            );
        }
        Err(_) if disk.0.lock().unwrap().removed => {}
        Err(_) => check_crash(&bytes, script, 1),
    }
}

#[test]
fn a_disk_that_is_full_after_any_byte() {
    let script = script(VideoCodec::H264);
    let disk = Memory::default();
    let whole = script.record(&disk);
    for room in 0..disk.bytes().len() {
        let (disk, finished) = record_with(&script, |state| state.room = Some(room));
        check_outcome(&script, &disk, finished);
    }
    let (_, finished) = record_with(&script, |state| state.room = Some(whole.bytes as usize));
    assert_eq!(finished.unwrap(), whole);
}

#[test]
fn a_full_disk_takes_the_file_back_to_the_last_whole_fragment() {
    let script = script(VideoCodec::H264);
    let good = Memory::default();
    let mut writer = script.start(&good).unwrap();
    script.feed(&mut writer).unwrap();
    let (whole, second) = (writer.whole as usize, writer.pictures.samples.len());
    writer.flush(Some(script.end)).unwrap();
    let end = writer.whole as usize;

    // Room for all but the last byte of the last fragment, which finishing writes.
    let disk = Memory::default().with(|state| state.room = Some(end - 1));
    let mut writer = script.start(&disk).unwrap();
    script.feed(&mut writer).unwrap();
    let error = writer.flush(None).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    assert_eq!(disk.bytes(), good.bytes()[..whole]);
    assert_eq!(writer.audio(&[1]).unwrap_err().kind(), io::ErrorKind::StorageFull);

    // It ends where the lost pictures began, not at a still picture until the end.
    disk.0.lock().unwrap().room = None;
    let done = writer.finish(script.end).unwrap();
    assert_eq!(done.duration, Duration::from_secs(4));
    assert_eq!(check_prefix(&disk.bytes(), &script, second), second);
}

#[test]
fn a_disk_that_fails_at_any_call() {
    let script = script(VideoCodec::H264);
    let disk = Memory::default();
    script.record(&disk);
    let calls = disk.0.lock().unwrap().calls;
    assert!(calls > 15);
    // One call, or a few in a row, so that taking a write back fails as well.
    for (call, count) in (0..calls).flat_map(|call| [(call, 1), (call, 2), (call, 4)]) {
        let (disk, finished) = record_with(&script, |state| state.fail = call..call + count);
        // Finishing itself is the last five; anything lost before that still ends in a good file.
        assert!(finished.is_ok() || count > 1 || call + 5 >= calls || disk.0.lock().unwrap().removed);
        check_outcome(&script, &disk, finished);
    }
}

#[test]
fn recovering_on_a_full_disk_can_be_tried_again() {
    let script = script(VideoCodec::H264);
    let disk = Memory::default();
    let mut writer = script.start(&disk).unwrap();
    script.feed(&mut writer).unwrap();
    drop(writer);
    let left = disk.bytes();
    for behind in [&[][..], &[0, 0, 1], &[0, 0, 9, 9, b'm', b'o', b'o', b'f', 1]] {
        for room in [0, 1, 500] {
            let left = [&left[..], behind].concat();
            let disk = Memory::of(&left).with(|state| state.room = Some(room));
            let error = recover::mend(&mut disk.clone()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::StorageFull);
            assert_eq!(disk.bytes().len(), left.len());
            check_crash(&disk.bytes(), &script, 12);
        }
    }
}
