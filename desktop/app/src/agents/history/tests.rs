// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of history's data for the page and for phones.

use std::collections::{HashMap, HashSet};

use g7_agents::api::{
    self, AgentId, Checkpoint, FileStatus, Found, ItemKind, RewindAction, RewindBlock, RewindCut, RewindFile,
    RewindFiles, RewindPlan, SearchHit, SessionSource, SessionsScanResult, State, ThreadsSearchResult,
    TurnFile, TurnFilesResult, TurnInfo,
};
use serde_json::json;

use super::*;
use crate::agents::rows;

fn turn(n: u32, checkpoint: Checkpoint) -> TurnInfo {
    TurnInfo {
        turn: n,
        prompt_seq: u64::from(n) * 10,
        last_seq: None,
        started_ms: 1,
        ended_ms: None,
        ended: None,
        checkpoint,
        why: None,
        files: 2,
        adds: 3,
        dels: 1,
        more_files: false,
        skipped: 0,
        can_fork: true,
        can_rewind: true,
        can_restore: true,
    }
}

fn found(id: &str, folder: Option<&str>, thread: Option<&str>, damaged: bool) -> Found {
    Found {
        id: id.into(),
        agent: AgentId::Codex,
        title: format!("Session {id}"),
        folder_label: "shamba-api".into(),
        folder_id: folder.map(Into::into),
        cwd: "/home/me/kazi/shamba-api".into(),
        first_ms: None,
        updated_ms: 5,
        bytes: 10,
        packed: true,
        source: SessionSource::Terminal,
        open: false,
        thread_id: thread.map(Into::into),
        damaged,
    }
}

#[test]
fn turns_stay_ordered_and_recorded_ones_are_read_once() {
    let mut turns = Vec::new();
    upsert_turn(&mut turns, turn(3, Checkpoint::Pending));
    upsert_turn(&mut turns, turn(1, Checkpoint::Ready));
    upsert_turn(&mut turns, turn(2, Checkpoint::Missing));
    upsert_turn(&mut turns, turn(3, Checkpoint::Ready));
    assert_eq!(turns.iter().map(|t| t.turn).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(turns[2].checkpoint, Checkpoint::Ready, "a newer word replaces the turn");
    let known = HashMap::from([(1, Vec::new())]);
    assert_eq!(paths_wanted(&turns, &known, &HashSet::new()), [3]);
    assert!(paths_wanted(&turns, &known, &HashSet::from([3])).is_empty(), "asked already");
    assert_eq!(whole_span(&turns), Some((3, 3)), "turn 2 breaks the run");
    turns[1].checkpoint = Checkpoint::Ready;
    assert_eq!(whole_span(&turns), Some((1, 3)));
    assert_eq!(whole_span(&[turn(1, Checkpoint::NotGit)]), None);
}

#[test]
fn ctrl_d_opens_the_newest_turn_that_changed_a_file() {
    let changed = |n, files| TurnInfo { files, ..turn(n, Checkpoint::Ready) };
    assert_eq!(last_changed_turn(&[]), None);
    assert_eq!(last_changed_turn(&[changed(1, 0), changed(2, 0)]), None, "nothing changed");
    assert_eq!(last_changed_turn(&[changed(1, 2), changed(2, 3), changed(3, 0)]), Some(2));
}

#[test]
fn a_turn_still_recording_is_drawn_again_a_second_after_it_ended() {
    let mut pending = turn(1, Checkpoint::Pending);
    assert_eq!(recording_due(&[pending.clone()], 5_000), None, "still running");
    pending.ended_ms = Some(4_500);
    assert_eq!(recording_due(&[pending.clone()], 5_000), Some(5_500));
    assert_eq!(recording_due(&[pending.clone()], 5_500), None, "the second has passed");
    let ready = TurnInfo { ended_ms: Some(4_900), ..turn(2, Checkpoint::Ready) };
    assert_eq!(recording_due(&[ready], 5_000), None);
}

#[test]
fn a_snooze_is_in_the_future_and_within_thirty_days() {
    assert!(snooze_ok(0, 100), "0 ends it");
    assert!(!snooze_ok(100, 100));
    assert!(snooze_ok(101, 100));
    assert!(snooze_ok(100 + api::MAX_SNOOZE_MS, 100));
    assert!(!snooze_ok(101 + api::MAX_SNOOZE_MS, 100));
}

fn hit(thread: &str, seq: u64, more: u32) -> SearchHit {
    SearchHit {
        thread_id: thread.into(),
        title: format!("Thread {thread}"),
        agent: AgentId::Claude,
        folder_label: "duka-pos".into(),
        state: State::Done,
        archived: false,
        seq,
        kind: Some(if seq.is_multiple_of(2) { ItemKind::User } else { ItemKind::Assistant }),
        ts_ms: 100 + seq,
        snippet: "the retry <waits>".into(),
        marks: vec![(4, 5)],
        more_in_thread: more,
    }
}

#[test]
fn a_newer_search_replaces_an_older_one() {
    let mut search = Search::default();
    let first = search.typed("re", false).unwrap();
    let second = search.typed("retry", false).unwrap();
    assert_eq!(search.typed(" retry ", false), None, "the same query asks nothing");
    let result = ThreadsSearchResult { hits: vec![hit("a", 2, 0)], next: None, titles_only: false };
    assert!(!search.answered(first, Some(ThreadsSearchResult { titles_only: true, ..Default::default() })));
    assert!(search.loading, "the newer one still runs");
    assert!(search.answered(second, Some(result)));
    assert!(!search.loading && !search.titles_only);
    assert_eq!(search.hits.len(), 1);
    assert!(search.typed("retry", true).is_some(), "archived on asks again");
    assert_eq!(search.typed("", true), None);
    assert!(search.hits.is_empty() && !search.loading, "an empty field shows the list");
}

#[test]
fn hits_are_grouped_by_thread_with_their_matches_marked_and_escaped() {
    let mut search = Search::default();
    let seq = search.typed("retry", false).unwrap();
    let hits = vec![hit("a", 2, 0), hit("b", 3, 0), hit("a", 5, 2), hit("a", 0, 0)];
    search.answered(seq, Some(ThreadsSearchResult { hits, next: None, titles_only: false }));
    let json = search.json(&HashMap::new());
    let groups = json["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["thread"], "a");
    assert_eq!(groups[0]["more"], 2);
    assert_eq!(groups[0]["hits"].as_array().unwrap().len(), 2, "the title match is the group itself");
    let first = &groups[0]["hits"][0];
    assert_eq!(first["who"], "you");
    assert_eq!(first["markup"], "the <b>retry</b> &lt;waits&gt;");
    assert_eq!(first["text"], "the retry <waits>");
    assert_eq!(groups[1]["hits"][0]["who"], "agent");
}

#[test]
fn sessions_are_picked_by_row_or_by_folder_and_never_twice() {
    let mut import = Import::default();
    let seq = import.rescan();
    let result = SessionsScanResult {
        found: vec![
            found("sx1", Some("f1"), None, false),
            found("sx2", Some("f1"), Some("t1"), false),
            found("sx3", Some("f1"), None, true),
            found("sx4", None, None, false),
        ],
        next_ms: Some(4),
        total: 9,
        scanning: true,
        partial: false,
    };
    assert!(import.scanned(seq, false, Some(result)));
    import.toggle("sx2");
    import.toggle("sx3");
    assert!(import.selected.is_empty(), "brought in or damaged: not picked");
    import.toggle_group("f:f1");
    assert_eq!(import.selected, ["sx1"]);
    import.toggle_group("f:f1");
    assert!(import.selected.is_empty(), "all picked: the group is left");
    import.toggle("sx4");
    let json = import.json(&[], Some(std::path::Path::new("/home/me")));
    assert_eq!(json["groups"].as_array().unwrap().len(), 2);
    assert_eq!(json["groups"][1]["path"], "~/kazi/shamba-api");
    let badges: Vec<&str> =
        json["groups"][0]["rows"].as_array().unwrap().iter().map(|r| r["badge"].as_str().unwrap()).collect();
    assert_eq!(badges, ["", "in", "damaged"]);
    assert_eq!(json["groups"][1]["rows"][0]["badge"], "outside");
    assert!(json.to_string().contains("shamba-api"));
    // Another scan answering late changes nothing.
    let newer = import.rescan();
    assert!(!import.scanned(seq, false, None));
    assert!(import.scanned(newer, false, None) && import.failed);
}

#[test]
fn at_most_fifty_are_brought_in_at_once() {
    let mut import = Import::default();
    let seq = import.rescan();
    let found: Vec<Found> = (0..60).map(|i| found(&format!("sx{i}"), Some("f1"), None, false)).collect();
    import.scanned(seq, false, Some(SessionsScanResult { found, ..Default::default() }));
    import.toggle_group("f:f1");
    assert_eq!(import.selected.len(), api::MAX_IMPORT_IDS);
    import.toggle("sx59");
    assert_eq!(import.selected.len(), api::MAX_IMPORT_IDS);
}

#[test]
fn a_finished_import_lists_what_couldnt_be_read() {
    let job = Job { id: "j".into(), ids: vec!["sx1".into(), "sx2".into()], done: 0, failed: 0, total: 2 };
    let mut import = Import { job: Some(job), ..Import::default() };
    assert!(!import.progress("other", 1, 0, 2));
    assert!(!import.progress("j", 1, 0, 2));
    assert!(import.progress("j", 1, 1, 2));
    let seq = import.rescan();
    let result = SessionsScanResult {
        found: vec![found("sx1", Some("f1"), Some("t1"), false), found("sx2", Some("f1"), None, false)],
        ..Default::default()
    };
    import.scanned(seq, false, Some(result));
    import.finish();
    let (brought, failed) = import.done.clone().unwrap();
    assert_eq!(brought, 1);
    assert_eq!(failed.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["sx2"]);
    assert!(import.job.is_none());
}

#[test]
fn the_diff_covers_a_turn_or_the_whole_thread_and_steps_through_files() {
    let mut diff = Diff { turn: 3, whole: Some((1, 3)), ..Default::default() };
    assert_eq!(diff.range(), api::TurnRange::One(3));
    diff.scope_whole = true;
    assert_eq!(diff.range(), api::TurnRange::Span { from: 1, to: 3 });
    diff.whole = Some((3, 3));
    assert_eq!(diff.range(), api::TurnRange::One(3), "one recorded turn is a span of one");
    diff.seq = 1;
    let file = |path: &str, status, binary| TurnFile {
        path: path.into(),
        status,
        from: None,
        adds: 1,
        dels: 0,
        binary,
    };
    let result = TurnFilesResult {
        files: vec![
            file("a.rs", FileStatus::Modified, false),
            file("logo.png", FileStatus::Added, true),
            file("big.json", FileStatus::Unrecorded, false),
        ],
        more: true,
        adds: 3,
        dels: 0,
    };
    assert!(!diff.listed(0, None, 0), "an older read");
    assert!(diff.listed(1, Some(result), 600));
    let json = diff.json();
    assert_eq!(json["more"], 597);
    assert!(diff.wants_patch().is_some());
    assert!(diff.step(1));
    assert!(diff.wants_patch().is_none(), "binary: no text to read");
    assert_eq!(diff.json()["patch"]["binary"], true);
    assert!(diff.step(1));
    assert_eq!(diff.json()["patch"]["unrecorded"], true);
    assert!(diff.step(1));
    assert_eq!(diff.selected, 0, "it wraps");
}

#[test]
fn a_cut_patch_says_so_and_a_binary_one_has_no_rows() {
    let patch =
        patch_doc("diff --git a/a b/a\n@@ -1 +1 @@\n-a\n+b\n", false, false, &rows::CodePalette::default());
    assert!(!patch.truncated && !patch.binary);
    assert!(patch.doc.contains("\"add\""));
    assert!(
        patch_doc("@@ -1,9 +1,9 @@\n-a\n", false, false, &rows::CodePalette::default()).truncated,
        "it stops inside a hunk"
    );
    assert!(patch_doc("", true, false, &rows::CodePalette::default()).truncated, "the host cut it");
    assert!(
        patch_doc(
            "diff --git a/x b/x\nBinary files a/x and b/x differ\n",
            false,
            false,
            &rows::CodePalette::default()
        )
        .binary
    );
}

fn plan(files: bool, cut: bool) -> RewindPlan {
    RewindPlan {
        token: "ab".repeat(16),
        expires_ms: 9,
        thread_id: "t".into(),
        turn: 2,
        cut: cut.then_some(RewindCut { turns: 2, messages: 5 }),
        files: files.then(|| RewindFiles {
            change: vec![
                RewindFile { path: "a.rs".into(), action: RewindAction::Restore, later: false },
                RewindFile { path: "new.rs".into(), action: RewindAction::Delete, later: false },
                RewindFile { path: "old.rs".into(), action: RewindAction::BringBack, later: false },
                RewindFile { path: "Cargo.lock".into(), action: RewindAction::Restore, later: true },
            ],
            more: 0,
            later: 1,
            skipped: 2,
            head_moved: true,
            tree: "0".repeat(40),
        }),
        blocked: (!files).then_some(RewindBlock::Shared),
    }
}

#[test]
fn the_rewind_dialog_offers_what_can_be_done_and_says_why_not() {
    let mut rewind = Rewind::new("t".into(), 2, "Ongeza backoff".into(), true, String::new());
    rewind.seq = 1;
    assert!(rewind.previewed(1, Ok(plan(false, true)), true));
    assert_eq!(rewind.choice, Choice::Conversation, "files blocked: conversation only");
    assert!(!rewind.allowed(Choice::Both) && !rewind.allowed(Choice::Files));
    let json = rewind.json("Claude", "duka-pos");
    assert_eq!(json["blocked"], "shared");
    assert_eq!(json["messages"], 5);
    assert_eq!(rewind.choose(Choice::Files), None, "a blocked choice can't be picked");

    let mut rewind = Rewind::new("t".into(), 2, String::new(), true, String::new());
    rewind.seq = 1;
    rewind.previewed(1, Ok(plan(true, true)), true);
    assert_eq!(rewind.choice, Choice::Both);
    let json = rewind.json("Claude", "duka-pos");
    assert_eq!(json["restore"], json!(["a.rs"]));
    assert_eq!(json["delete"], json!(["new.rs"]));
    assert_eq!(json["bringBack"], json!(["old.rs"]));
    assert_eq!(json["later"], json!(["Cargo.lock"]), "apart, and unticked");
    assert_eq!(json["includeLater"], false);
    assert_eq!((json["skipped"].as_u64(), json["headMoved"].as_bool()), (Some(2), Some(true)));
    let seq = rewind.choose(Choice::Files).unwrap();
    assert!(rewind.plan.is_none() && rewind.loading, "a new preview for the new choice");
    assert!(!rewind.previewed(seq - 1, Ok(plan(true, true)), false));
    assert!(rewind.previewed(seq, Ok(plan(true, false)), false));
}

#[test]
fn enter_never_confirms_a_rewind_unless_the_button_has_the_keyboard() {
    let mut rewind = Rewind::new("t".into(), 2, String::new(), true, String::new());
    rewind.seq = 1;
    assert_eq!(rewind.confirm(Confirm::Click), None, "nothing to rewind before the preview");
    rewind.previewed(1, Ok(plan(true, true)), true);
    assert_eq!(rewind.confirm(Confirm::Key), None, "a bare Enter does nothing");
    rewind.button_focused = true;
    rewind.include_later = true;
    assert_eq!(rewind.confirm(Confirm::Key), Some(("ab".repeat(16), true)));
    assert_eq!(rewind.confirm(Confirm::Click), None, "once");
    rewind.applying = false;
    rewind.button_focused = false;
    assert!(rewind.confirm(Confirm::Click).is_some(), "a click confirms");
}

#[test]
fn phones_never_get_files_or_a_folder_path() {
    let p = plan(true, true);
    let wire = wire_plan(&p).unwrap();
    assert_eq!((wire.turns, wire.messages, wire.blocked), (2, 5, None));
    assert!(wire_plan(&plan(true, false)).is_none(), "no conversation part: nothing for a phone");
    let mut blocked = plan(false, true);
    blocked.blocked = Some(RewindBlock::Agent);
    assert_eq!(wire_plan(&blocked).unwrap().blocked.as_deref(), Some("agent"));
    let mut t = turn(1, Checkpoint::Ready);
    t.can_restore = true;
    let wire = serde_json::to_value(wire_turn(&t)).unwrap();
    assert!(wire.get("can_restore").is_none());
    assert_eq!(wire["checkpoint"], "ready");
    let list =
        wire_found(SessionsScanResult { found: vec![found("sx1", None, None, false)], ..Default::default() });
    let json = serde_json::to_string(&list).unwrap();
    assert!(!json.contains("/home/me"), "{json}");
    assert_eq!(list.found[0].folder, "shamba-api");
}
