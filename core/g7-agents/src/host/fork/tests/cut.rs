// SPDX-License-Identifier: MPL-2.0
//! Finding a transcript and cutting it.

use super::*;

#[test]
fn project_folders() {
    assert_eq!(project_folder(Path::new("/home/u/src/g7")), "-home-u-src-g7");
    assert_eq!(project_folder(Path::new("/run/media/u/Local Disk/x_y.z")), "-run-media-u-Local-Disk-x-y-z");
    // One `-` per UTF-16 unit: "é" is one, "😀" two.
    assert_eq!(project_folder(Path::new("/tmp/é/😀")), "-tmp-----");
}

/// `<home>/projects/<folder>/<SESSION>.jsonl` with `bytes`.
pub(super) fn place(home: &Path, folder: &str, bytes: &[u8]) -> PathBuf {
    let dir = home.join("projects").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{SESSION}.jsonl"));
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn transcripts_are_found_by_name_and_never_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("claude");
    let cwd = Path::new("/work/g7");
    assert_eq!(find_transcript(&home, cwd, SESSION), None);
    let derived = place(&home, &project_folder(cwd), b"{}\n");
    assert_eq!(find_transcript(&home, cwd, SESSION), Some(derived.clone()));
    assert_eq!(find_transcript(&home, cwd, &SESSION.to_uppercase()), None);
    assert_eq!(find_transcript(&home, cwd, "../../x"), None);
    // A long path's folder is named otherwise: looked for by name.
    std::fs::remove_dir_all(derived.parent().unwrap()).unwrap();
    let elsewhere = place(&home, "-work-g7-1a2b3c", b"{}\n");
    assert_eq!(find_transcript(&home, cwd, SESSION), Some(elsewhere.clone()));
    // A linked folder or a linked file is not taken.
    std::fs::remove_dir_all(elsewhere.parent().unwrap()).unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join(format!("{SESSION}.jsonl")), b"{}\n").unwrap();
    std::os::unix::fs::symlink(&outside, home.join("projects").join(project_folder(cwd))).unwrap();
    assert_eq!(find_transcript(&home, cwd, SESSION), None);
    let real = home.join("projects").join("-real");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(
        outside.join(format!("{SESSION}.jsonl")),
        real.join(format!("{SESSION}.jsonl")),
    )
    .unwrap();
    assert_eq!(find_transcript(&home, cwd, SESSION), None);
}

#[test]
fn the_cut_is_every_byte_before_the_marks_line() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = fixture("claude-20-transcript.jsonl");
    let transcript = dir.path().join("t.jsonl");
    std::fs::write(&transcript, &bytes).unwrap();
    let cuts = dir.path().join("run").join(CUT_DIR);
    let lines = transcript_lines();
    // B1 is named in an earlier command and in the next line's
    // `parentUuid`: only its own line's `uuid` counts.
    for (m, kept) in [(A1, 3), (B1, 12), (C1, 17)] {
        let cut = make_cut(&transcript, &mark(m), &cuts).unwrap();
        let got = std::fs::read(cut.path()).unwrap();
        assert_eq!(got, lines[..kept].concat(), "{m}");
        assert_eq!(got, before_mark(&bytes, m), "{m}");
        assert_eq!(std::fs::metadata(cut.path()).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&cuts).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(cut.path().is_absolute());
    }
    assert!(cut_files(&cuts).is_empty(), "each cut went with its guard");
    assert_eq!(std::fs::read(&transcript).unwrap(), bytes, "the transcript is only read");
    // The mark's line last, without a newline.
    let short = dir.path().join("short.jsonl");
    let mut head = lines[..13].concat();
    head.pop();
    std::fs::write(&short, &head).unwrap();
    let cut = make_cut(&short, &mark(B1), &cuts).unwrap();
    assert_eq!(std::fs::read(cut.path()).unwrap(), lines[..12].concat());
}

#[test]
fn a_cut_past_a_multi_megabyte_line() {
    let dir = tempfile::tempdir().unwrap();
    let lines = transcript_lines();
    let big = format!(
        "{{\"type\":\"attachment\",\"uuid\":\"d1111111-1111-4111-8111-111111111111\",\"attachment\":{{\"content\":\"{} {B1} {}\"}}}}\n",
        "x".repeat(3 << 20),
        "y".repeat(2 << 20)
    );
    let mut bytes = lines[..5].concat();
    bytes.extend_from_slice(big.as_bytes());
    bytes.extend_from_slice(&lines[5..].concat());
    let transcript = dir.path().join("t.jsonl");
    std::fs::write(&transcript, &bytes).unwrap();
    let cut = make_cut(&transcript, &mark(B1), &dir.path().join("cut")).unwrap();
    let got = std::fs::read(cut.path()).unwrap();
    assert!(got.len() > 5 << 20);
    assert_eq!(got, [lines[..5].concat(), big.into_bytes(), lines[5..12].concat()].concat());
}

#[test]
fn no_cut_without_exactly_one_marked_line() {
    let dir = tempfile::tempdir().unwrap();
    let cuts = dir.path().join("cut");
    let lines = transcript_lines();
    let transcript = dir.path().join("t.jsonl");
    std::fs::write(&transcript, lines.concat()).unwrap();
    let missing = mark("e1111111-1111-4111-8111-111111111111");
    assert!(matches!(make_cut(&transcript, &missing, &cuts), Err(CutError::NoMark)));
    // Named only inside another line's text: not a mark.
    let nested = dir.path().join("nested.jsonl");
    std::fs::write(&nested, format!("{{\"message\":{{\"uuid\":\"{B1}\"}}}}\n{{\"text\":\"{B1}\"}}\n"))
        .unwrap();
    assert!(matches!(make_cut(&nested, &mark(B1), &cuts), Err(CutError::NoMark)));
    // Twice: which one is meant can't be told.
    let twice = dir.path().join("twice.jsonl");
    std::fs::write(&twice, [lines[..13].concat(), lines[12].clone(), lines[13..].concat()].concat()).unwrap();
    assert!(matches!(make_cut(&twice, &mark(B1), &cuts), Err(CutError::Twice)));
    assert!(matches!(
        make_cut(&dir.path().join("none.jsonl"), &mark(B1), &cuts),
        Err(CutError::NoTranscript)
    ));
    // A link is not followed.
    let link = dir.path().join("link.jsonl");
    std::os::unix::fs::symlink(&transcript, &link).unwrap();
    assert!(matches!(make_cut(&link, &mark(B1), &cuts), Err(CutError::Io(_))));
    // Past 1 GiB (a sparse file): refused before reading.
    let huge = dir.path().join("huge.jsonl");
    std::fs::File::create(&huge).unwrap().set_len(MAX_TRANSCRIPT + 1).unwrap();
    assert!(matches!(make_cut(&huge, &mark(B1), &cuts), Err(CutError::TooLarge)));
    assert!(cut_files(&cuts).is_empty(), "a failed cut leaves nothing");
    assert_eq!(CutError::NoMark.rpc().code, ErrorCode::NotFound);
    assert_eq!(CutError::NoTranscript.rpc().code, ErrorCode::NotFound);
}

#[test]
fn has_mark_reads_the_lines_own_uuid_only() {
    assert!(has_mark(format!("{{\"uuid\":\"{B1}\",\"x\":1}}\n").as_bytes(), B1));
    assert!(!has_mark(format!("{{\"parentUuid\":\"{B1}\"}}").as_bytes(), B1));
    assert!(!has_mark(format!("{{\"m\":{{\"uuid\":\"{B1}\"}}}}").as_bytes(), B1));
    assert!(!has_mark(format!("[\"{B1}\"]").as_bytes(), B1));
    assert!(!has_mark(format!("{{\"uuid\":\"{B1}\"").as_bytes(), B1), "a torn line");
    assert!(!has_mark(format!("{{\"uuid\":\"{B1}x\"}}").as_bytes(), B1));
    assert!(!has_mark(b"{\"uuid\":7}", B1));
}

#[test]
fn the_host_start_sweeps_only_its_own_files() {
    let dir = tempfile::tempdir().unwrap();
    let cuts = dir.path().join(CUT_DIR);
    crate::client::ensure_private_dir(&cuts).unwrap();
    let (cut, _) = CutFile::create(&cuts).unwrap();
    let left = cut.path().to_owned();
    std::mem::forget(cut);
    let config = check_config(&cuts).unwrap();
    let config_path = config.0.clone();
    std::mem::forget(config);
    std::fs::write(cuts.join("keep.txt"), b"x").unwrap();
    let outside = dir.path().join("outside.jsonl");
    std::fs::write(&outside, b"x").unwrap();
    std::os::unix::fs::symlink(&outside, cuts.join("fedcba9876543210.jsonl")).unwrap();
    sweep(dir.path());
    assert!(!left.exists() && !config_path.exists());
    assert!(cuts.join("keep.txt").exists());
    assert!(outside.exists() && std::fs::symlink_metadata(cuts.join("fedcba9876543210.jsonl")).is_ok());
    assert!(is_check_config_name("check-0123456789abcdef.json"));
    assert!(!is_check_config_name("check-0123456789abcdef.jsonl"));
    sweep(&dir.path().join("nothing-here"));
}
