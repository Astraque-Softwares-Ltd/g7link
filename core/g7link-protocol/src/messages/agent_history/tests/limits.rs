// SPDX-License-Identifier: MPL-2.0
//! What each request, page and event may hold.

use crate::messages::AgentItem;

use super::*;

#[test]
fn a_range_is_a_turn_or_from_to() {
    let at = |turn, from, to| AgentDiffRequest { thread: THREAD.into(), turn, from, to };
    assert!(at(Some(1), None, None).is_valid());
    assert!(at(None, Some(2), Some(2)).is_valid());
    assert!(at(None, Some(1), Some(4)).is_valid());
    assert!(!at(Some(0), None, None).is_valid());
    assert!(!at(None, Some(3), Some(2)).is_valid());
    assert!(!at(None, Some(1), None).is_valid());
    assert!(!at(Some(1), Some(1), Some(2)).is_valid());
    assert!(!at(None, None, None).is_valid());
}

#[test]
fn a_patch_splits_at_line_ends_and_joins_back_byte_for_byte() {
    let line = "+ fn é() { /* ünïcödé */ }\n";
    let patch = line.repeat(history::MAX_PATCH_BYTES / line.len());
    let body = AgentPatch { patch: patch.clone(), truncated: true, binary: false };
    assert!(body.is_valid());
    let parts = body.clone().split(RPC_PART_TARGET);
    assert!(parts.len() >= 4, "{} parts", parts.len());
    for part in &parts {
        let len = Envelope::new(types::PART, part).unwrap().to_cbor().len();
        assert!(len <= RPC_PART_TARGET, "{len}");
        assert!(part.patch.ends_with('\n'), "a part ends at a line end");
        assert!(part.truncated);
    }
    let mut parts = parts.into_iter();
    let mut whole = parts.next().unwrap();
    parts.for_each(|p| whole.append(p));
    assert_eq!(whole, body);

    // One long line with no line end: cut on character boundaries.
    let wide = "ü".repeat(200_000);
    let pieces = AgentPatch::pieces(&wide);
    assert!(pieces.iter().all(|p| p.len() <= history::PATCH_PIECE_BYTES));
    assert_eq!(pieces.concat(), wide);
    assert_eq!(AgentPatch::default().split(RPC_PART_TARGET).len(), 1, "an empty patch is one ok");
}

/// Splits at `target` and appends the parts back together, checking each
/// part repeats what it must.
fn split_and_join<B: Paged + Clone + PartialEq + std::fmt::Debug>(body: B, target: usize) -> (Vec<B>, B) {
    let parts = body.clone().split(target);
    let mut rest = parts.clone().into_iter();
    let mut whole = rest.next().unwrap();
    rest.for_each(|p| whole.append(p));
    assert_eq!(whole, body);
    (parts, whole)
}

#[test]
fn lists_keep_their_totals_and_flags_across_parts() {
    let files = AgentTurnFiles {
        files: (0..300)
            .map(|i| AgentTurnFile { path: format!("src/{i}/{}.rs", "f".repeat(60)), ..Default::default() })
            .collect(),
        more: true,
        adds: 900,
        dels: 12,
    };
    let (parts, _) = split_and_join(files, 4096);
    assert!(parts.len() > 2);
    assert!(parts.iter().all(|p| p.adds == 900 && p.dels == 12));
    assert!(parts.iter().any(|p| p.more));

    let hits = AgentHits {
        hits: (0..50).map(|_| AgentHit { snippet: "x".repeat(240), ..hit() }).collect(),
        next: Some("c9".into()),
        titles_only: true,
    };
    let (parts, _) = split_and_join(hits, 4096);
    assert!(parts.len() > 2);
    assert!(parts.iter().all(|p| p.next.as_deref() == Some("c9")));

    let list = AgentFoundList {
        found: (0..100).map(|_| found()).collect(),
        next_ms: Some(7),
        total: 330,
        scanning: true,
        partial: true,
    };
    let (parts, whole) = split_and_join(list, 4096);
    assert!(parts.len() > 2);
    assert!(parts.iter().all(|p| p.total == 330 && p.next_ms == Some(7)));
    assert!(whole.scanning && whole.partial);

    let turns = AgentTurns { turns: (1..=100).rev().map(turn).collect() };
    assert!(split_and_join(turns, 1024).0.len() > 2);
}

#[test]
fn a_patch_is_cleaned_and_cut() {
    let dirty = AgentPatch { patch: "-a\r\n+b\u{1b}[31m\u{202E}\n".into(), ..Default::default() };
    assert!(!dirty.is_valid());
    let clean = dirty.sanitized();
    assert_eq!(clean.patch, "-a\n+b[31m\n");
    assert!(!clean.truncated);
    let big =
        AgentPatch { patch: "x".repeat(history::MAX_PATCH_BYTES + 1), ..Default::default() }.sanitized();
    assert_eq!(big.patch.len(), history::MAX_PATCH_BYTES);
    assert!(big.truncated);
}

#[test]
fn a_snippet_keeps_its_marks_in_place() {
    assert!(hit().is_valid());
    // A newline and a bidi control become spaces one for one: the marks still point at "login".
    let dirty = AgentHit { snippet: "the\nlogin\u{202E}test".into(), marks: vec![(4, 5)], ..hit() };
    assert!(!dirty.is_valid());
    let clean = dirty.sanitized().unwrap();
    assert_eq!(clean.snippet, "the login test");
    assert_eq!(clean.marks, [(4, 5)]);
    let utf16: Vec<u16> = clean.snippet.encode_utf16().collect();
    assert_eq!(String::from_utf16(&utf16[4..9]).unwrap(), "login");

    // Astral characters count two units each.
    let astral = AgentHit { snippet: "😀 login".into(), marks: vec![(3, 5)], ..hit() };
    assert!(astral.is_valid());
    let past = AgentHit { snippet: "😀 login".into(), marks: vec![(3, 6), (0, 0)], ..hit() };
    assert!(!past.is_valid());
    assert!(past.sanitized().unwrap().marks.is_empty());

    // At most 240 characters, and marks past the cut go.
    let long = AgentHit { snippet: "é".repeat(300), marks: vec![(0, 2), (250, 2)], ..hit() };
    let long = long.sanitized().unwrap();
    assert_eq!(long.snippet.chars().count(), history::MAX_SNIPPET_CHARS);
    assert_eq!(long.marks, [(0, 2)]);
    let many = AgentHit { marks: vec![(0, 1); 9], ..hit() }.sanitized().unwrap();
    assert_eq!(many.marks.len(), history::MAX_MARKS);

    // A folder path is cut to its name, an unknown kind goes, a bad state drops the hit.
    let odd = AgentHit { folder: "/home/me/g7linux".into(), kind: Some("hologram".into()), ..hit() };
    let odd = odd.sanitized().unwrap();
    assert_eq!((odd.folder.as_str(), odd.kind), ("g7linux", None));
    assert!(AgentHit { state: "asleep".into(), ..hit() }.sanitized().is_none());
}

#[test]
fn search_requests_are_one_line_and_bounded() {
    let query = |q: &str| AgentSearchRequest { query: q.into(), ..Default::default() };
    assert!(query("lo").is_valid(), "two letters search titles");
    assert!(query(&"x".repeat(200)).is_valid());
    assert!(!query(&"x".repeat(201)).is_valid());
    assert!(!query("   ").is_valid());
    assert!(!query("a\nb").is_valid());
    assert!(!query("\u{2066}x").is_valid());
    assert!(!AgentSearchRequest { limit: Some(51), ..query("x") }.is_valid());
    assert!(!AgentSearchRequest { limit: Some(0), ..query("x") }.is_valid());
    assert!(!AgentSearchRequest { cursor: Some("c".repeat(257)), ..query("x") }.is_valid());
    assert_eq!(query("x").limit(), history::DEFAULT_HITS);
    assert_eq!(one_line("a\nb\u{202E}c"), "a b c");
    let hits = AgentHits { next: Some("a\nb".into()), ..Default::default() };
    assert_eq!(hits.sanitized().next, None);
}

#[test]
fn marks_take_up_to_fifty_threads_and_a_month() {
    let ids = |n: usize| (0..n).map(|i| format!("{i:032x}")).collect::<Vec<_>>();
    let mark = |n| AgentMark { threads: ids(n), pinned: Some(true), ..Default::default() };
    assert!(mark(1).is_valid());
    assert!(mark(50).is_valid());
    assert!(!mark(51).is_valid());
    assert!(!mark(0).is_valid());
    assert!(!AgentMark { threads: ids(1), ..Default::default() }.is_valid(), "nothing to change");
    let twice =
        AgentMark { threads: vec![THREAD.into(), THREAD.into()], unread: Some(true), ..Default::default() };
    assert!(!twice.is_valid());
    let now = 1_795_000_000_000;
    let snooze = |until| AgentMark { snooze: Some(until), ..mark(1) };
    assert!(snooze(0).is_snooze_in_range(now), "0 brings it back");
    assert!(snooze(now + 3_600_000).is_snooze_in_range(now));
    assert!(snooze(now + history::MAX_SNOOZE_MS).is_snooze_in_range(now));
    assert!(!snooze(now + history::MAX_SNOOZE_MS + 1).is_snooze_in_range(now));
    assert!(!snooze(now - 1).is_snooze_in_range(now), "in the past");
}

#[test]
fn renames_forks_and_rewinds_check_their_fields() {
    assert!(!AgentRename { thread: THREAD.into(), title: " ".into() }.is_valid());
    assert!(!AgentRename { thread: THREAD.into(), title: "x".repeat(81) }.is_valid());
    assert!(!AgentRename { thread: THREAD.into(), title: "a\nb".into() }.is_valid());
    assert!(!AgentForkRequest { thread: THREAD.into(), turn: Some(0) }.is_valid());
    assert!(AgentForkRequest { thread: THREAD.into(), turn: None }.is_valid());
    assert!(!AgentRewindPreview { thread: THREAD.into(), turn: 0, files: false }.is_valid());
    // Asking for the files is well-formed; the PC refuses it (`DENIED`).
    assert!(AgentRewindPreview { thread: THREAD.into(), turn: 1, files: true }.is_valid());
    assert!(!AgentRewindApply { token: "NOPE".into(), ..Default::default() }.is_valid());
    assert!(!AgentRewindPlan { token: String::new(), ..Default::default() }.is_valid());
    let preview = AgentRewindPreview { thread: THREAD.into(), turn: 1, files: false };
    assert!(!keys(&preview).contains(&"files".to_owned()), "a phone's preview never names files");
}

#[test]
fn found_and_import_requests_check_their_fields() {
    let ok = AgentFoundRequest::default();
    assert!(ok.is_valid());
    assert_eq!(ok.limit(), history::DEFAULT_FOUND);
    assert!(!AgentFoundRequest { query: Some("x".repeat(129)), ..ok.clone() }.is_valid());
    assert!(!AgentFoundRequest { query: Some("a\tb".into()), ..ok.clone() }.is_valid());
    assert!(!AgentFoundRequest { show: Some("old".into()), ..ok.clone() }.is_valid());
    assert!(!AgentFoundRequest { limit: Some(101), ..ok.clone() }.is_valid());
    assert!(!AgentFoundRequest { agent: Some("Claude".into()), ..ok }.is_valid());
    assert!(!AgentFoundPreview { id: FOUND.into(), limit: Some(51) }.is_valid());

    let ids = |n: usize| (0..n).map(|i| format!("sc{i:032x}")).collect::<Vec<_>>();
    assert!(AgentImportRequest { ids: ids(50), cancel: None }.is_valid());
    assert!(!AgentImportRequest { ids: ids(51), cancel: None }.is_valid());
    assert!(!AgentImportRequest { ids: Vec::new(), cancel: None }.is_valid());
    assert!(!AgentImportRequest { ids: ids(1), cancel: Some(JOB.into()) }.is_valid(), "one or the other");
    assert!(!AgentImportRequest { ids: Vec::new(), cancel: Some("xyz".into()) }.is_valid());
    assert!(!AgentImportRequest { ids: vec![FOUND.into(), FOUND.into()], cancel: None }.is_valid());
    assert!(!AgentImportJob { job: "ABC".into(), total: 1 }.is_valid());
}

#[test]
fn events_check_their_fields() {
    assert!(AgentCut { thread: THREAD.into(), from_seq: 3, to_seq: 3, restored: false }.is_valid());
    assert!(!AgentCut { thread: THREAD.into(), from_seq: 4, to_seq: 3, restored: false }.is_valid());
    assert!(!AgentCut { thread: THREAD.into(), from_seq: 0, to_seq: 3, restored: false }.is_valid());
    let progress = AgentImportProgress { job: JOB.into(), done: 1, failed: 1, total: 2, thread: None };
    assert!(progress.is_valid() && progress.is_finished());
    assert!(!AgentImportProgress { done: 2, ..progress.clone() }.is_valid(), "more than total");
    assert!(
        !AgentImportProgress { done: u32::MAX, failed: u32::MAX, total: u32::MAX, ..progress }.is_valid()
    );
    let event = AgentTurnEvent { thread: THREAD.into(), turn: AgentTurn { turn: 0, ..turn(1) } };
    assert!(!event.is_valid());
    assert!(event.sanitized().is_none());
}

#[test]
fn a_notice_says_which_one_it_is() {
    let notice = AgentItem {
        seq: 5,
        id: "n:5".into(),
        kind: agent::item::NOTICE.into(),
        notice: Some(history::notice::REWOUND.into()),
        ..Default::default()
    };
    assert!(notice.is_valid());
    round_trip(types::AGENT_EVENT, &notice);
    assert_eq!(notice.clone().sanitized().unwrap().notice.as_deref(), Some("rewound"));
    let later = AgentItem { notice: Some("time_warp".into()), ..notice.clone() };
    assert_eq!(later.sanitized().unwrap().notice, None, "a word not known here reads as absent");
    let answer = AgentItem { kind: agent::item::ASSISTANT.into(), ..notice };
    assert_eq!(answer.sanitized().unwrap().notice, None, "only a notice says which one");
}

#[test]
fn a_fork_origin_is_cleaned_or_dropped() {
    let origin = AgentForkedFrom { thread: THREAD.into(), turn: Some(0), title: "a\u{1b}b".into() };
    assert!(!origin.is_valid());
    let origin = origin.sanitized().unwrap();
    assert_eq!((origin.turn, origin.title.as_str()), (None, "ab"));
}

#[test]
fn keys_and_jobs_are_sixteen_hex_digits() {
    assert!(is_send_key("0123456789abcdef"));
    assert!(!is_send_key("0123456789ABCDEF"));
    assert!(!is_send_key("0123456789abcde"));
    assert!(is_import_job(JOB));
    assert!(!is_import_job("g123456789abcdef"));
}
