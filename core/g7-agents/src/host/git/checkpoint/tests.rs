// SPDX-License-Identifier: MPL-2.0

use super::stats::{NumPair, parse_meta, stats};
use super::*;
use crate::api::FileStatus;
use std::collections::HashSet;

fn sized(items: &[(&str, Option<u64>)]) -> Vec<(Vec<u8>, Option<u64>)> {
    items.iter().map(|(p, s)| (p.as_bytes().to_vec(), *s)).collect()
}

#[test]
fn large_files_and_the_49th_mib_are_left_out_smallest_first() {
    const MIB: u64 = 1 << 20;
    let out = leave_out(sized(&[
        ("big", Some(11 * MIB)),
        ("a", Some(9 * MIB)),
        ("b", Some(9 * MIB)),
        ("c", Some(9 * MIB)),
        ("d", Some(9 * MIB)),
        ("e", Some(9 * MIB)),
        ("small", Some(5 * MIB)),
        ("dir", None),
    ]));
    // 5 + 9 * 4 = 41 MiB taken; the fifth 9 MiB file would pass 48.
    assert_eq!(out, vec![b"e".to_vec(), b"big".to_vec()]);
    assert!(leave_out(sized(&[("x", Some(MAX_FILE_BYTES))])).is_empty());
    assert_eq!(leave_out(sized(&[("x", Some(MAX_FILE_BYTES + 1))])), vec![b"x".to_vec()]);
}

#[test]
fn raw_and_numstat_records_parse_and_stop_at_garbage() {
    let bytes = b":000000 100644 0000000000000000000000000000000000000000 87ae6b695deceaf160611414f7dcd5c7366b2e79 A\0sub/b.bin\0:100644 100644 4ae8ef021bf6fcfff43a13be5abfa52bb6fb5dbc 4ae8ef021bf6fcfff43a13be5abfa52bb6fb5dbc R100\0sub/new.txt\0sub/new2.txt\0-\t-\tsub/b.bin\x000\t0\t\0sub/new.txt\0sub/new2.txt\0";
    let (raw, num, cut) = parse_pairs(bytes);
    assert!(!cut);
    assert_eq!(raw.len(), 2);
    assert_eq!(raw[1].path, b"sub/new2.txt");
    assert_eq!(raw[1].from.as_deref(), Some(&b"sub/new.txt"[..]));
    assert_eq!(num[0], NumPair { adds: None, dels: None, path: b"sub/b.bin".to_vec() });
    assert_eq!(num[1].path, b"sub/new2.txt");
    let (_, _, cut) = parse_pairs(b":100644 100644 x\0a\0");
    assert!(cut);
    let (_, _, cut) = parse_pairs(b":100644 100644 a b R100\0only-one\0");
    assert!(cut);
}

#[test]
fn a_commit_message_round_trips_and_a_foreign_one_is_not_ours() {
    let body = format!(
        "tree {EMPTY_TREE}\nauthor G7 Agents <g7-agents@localhost> 1 +0000\n\n{MESSAGE}\n\ng7-top {}\ng7-prefix {}\ng7-head refs/heads/main unborn\ng7-skip {}\n",
        hex(b"/tmp/x"),
        hex(b"sub/"),
        hex(b"sub/\xffbig\nname")
    );
    let meta = parse_meta(EMPTY_TREE, body.as_bytes()).unwrap();
    assert_eq!(meta.top, b"/tmp/x");
    assert_eq!(meta.prefix, b"sub/");
    assert_eq!(meta.skipped, vec![b"sub/\xffbig\nname".to_vec()]);
    assert_eq!(meta.head, "refs/heads/main unborn");
    assert!(parse_meta(EMPTY_TREE, format!("tree {EMPTY_TREE}\n\nsomething else\n").as_bytes()).is_none());
}

#[test]
fn unrecorded_paths_come_last_and_are_not_counted() {
    let pair = |path: &str, status: u8| RawPair {
        old_mode: "100644".into(),
        new_mode: "100644".into(),
        old_oid: EMPTY_TREE.into(),
        new_oid: EMPTY_TREE.into(),
        status,
        path: path.as_bytes().to_vec(),
        from: None,
    };
    let raw = vec![pair("sub/a.txt", b'M'), pair("sub/big.bin", b'M'), pair("other/x", b'A')];
    let num = vec![
        NumPair { adds: Some(2), dels: Some(1), path: b"sub/a.txt".to_vec() },
        NumPair { adds: Some(9), dels: Some(9), path: b"sub/big.bin".to_vec() },
    ];
    let skipped: HashSet<&[u8]> = [&b"sub/big.bin"[..], &b"sub/huge.iso"[..]].into_iter().collect();
    let stats = stats(&raw, &num, &skipped, b"sub/", false);
    assert_eq!((stats.files, stats.adds, stats.dels, stats.skipped), (2, 2, 1, 2));
    let rows: Vec<(&str, FileStatus)> = stats.rows.iter().map(|r| (r.path.as_str(), r.status)).collect();
    assert_eq!(
        rows,
        vec![
            ("a.txt", FileStatus::Modified),
            ("big.bin", FileStatus::Unrecorded),
            ("huge.iso", FileStatus::Unrecorded)
        ]
    );
    // `other/x` is outside the folder: counted, not listed.
    assert!(stats.more);
}
