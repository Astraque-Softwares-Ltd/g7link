// SPDX-License-Identifier: GPL-3.0-or-later
//! The open view's items and rows.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use g7_agents::api::{self, Item, ItemKind, Origin, ToolStatus};
use g7_agents_render as render;
use serde_json::json;

use super::*;

#[test]
fn a_plan_is_a_card_with_a_foot_after_its_blocks() {
    let mut view = OpenView::new(4, OpenKind::Thread, "t".into());
    let mut render = Render::default();
    render.reset(4);
    view.apply(entry(&Item {
        text: Some("Plan it first.".into()),
        turn: Some(1),
        origin: Some(Origin::launcher()),
        ..Item::new(1, "u1", ItemKind::User, 100)
    }));
    view.apply(entry(&Item {
        text: Some("Each side logs its reason.\n\n1. Add `DropReason`.\n2. Log it.".into()),
        turn: Some(1),
        plan_state: Some(api::PlanState::Proposed),
        end_ms: Some(2_000),
        ..Item::new(2, "plan1", ItemKind::Plan, 1_000)
    }));
    render.update(&snap(&view, render::ThreadState::Done)).expect("its own view");
    let keys: Vec<&str> = render.shown.iter().map(|r| r.key()).collect();
    assert_eq!(keys.first(), Some(&"i:u1"));
    let head = keys.iter().position(|k| *k == "p:plan1").expect("the card's head");
    let foot = keys.iter().position(|k| *k == "pf:plan1").expect("the card's foot");
    assert!(foot > head + 1, "its blocks between: {keys:?}");
    let part = |i: usize| render.shown[i].text(Role::PlanPart).to_owned();
    assert_eq!(part(head), "head");
    assert!((head + 1..foot).all(|i| part(i) == "body"));
    assert_eq!(part(foot), "foot");
    assert_eq!(render.shown[foot].text(Role::Status), "proposed");
    assert_eq!(render.shown[foot].key(), "pf:plan1");
}

#[test]
fn items_stay_in_order_and_newer_revisions_win() {
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    assert!(view.apply(entry(&text_item(5, 0, "five"))));
    assert!(view.apply(entry(&text_item(3, 0, "three"))));
    assert!(view.apply(entry(&text_item(5, 1, "five, done"))));
    assert!(!view.apply(entry(&text_item(5, 0, "five"))), "an older revision is stale");
    assert!(!view.apply(entry(&text_item(5, 1, "five, done"))), "the same item changes nothing");
    let seqs: Vec<_> = view.entries.iter().map(|e| e.item.seq).collect();
    assert_eq!(seqs, [3, 5]);
    assert_eq!(view.entries[1].text(), "five, done");
}

#[test]
fn a_long_transcript_keeps_the_newest_items() {
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    let message = |seq: u64| {
        let mut said = text_item(seq, 0, "x");
        said.kind = ItemKind::User;
        said
    };
    let last = OPEN_ITEMS as u64 + 200;
    for seq in 101..=last {
        view.apply(entry(&message(seq)));
    }
    view.fit(render::ThreadState::Done);
    assert_eq!((view.entries.len(), view.entries[0].item.seq), (OPEN_ITEMS + 100, 101), "not for each one");
    view.apply(entry(&message(last + 1)));
    view.fit(render::ThreadState::Done);
    assert_eq!((view.entries.len(), view.entries[0].item.seq), (OPEN_ITEMS, 202));
    assert!(view.more);
    // Earlier ones read again stay: only what's added at the end pushes them out.
    for seq in 1..=201 {
        view.apply(entry(&message(seq)));
    }
    view.fit(render::ThreadState::Done);
    assert_eq!(view.entries.len(), OPEN_ITEMS + 201);
    // Nor do any go while they're being read.
    view.reading_at = Some(1);
    view.apply(entry(&message(last + 2)));
    view.fit(render::ThreadState::Done);
    assert_eq!(view.entries[0].item.seq, 1);
}

#[test]
fn an_items_text_is_capped() {
    let long = "é".repeat(ROW_TEXT);
    let capped = entry(&text_item(1, 0, &long));
    assert!(capped.text().len() <= ROW_TEXT && capped.item.truncated);
    let mut streaming = entry(&text_item(1, 0, &"a".repeat(ROW_TEXT - 1)));
    assert!(append(&mut streaming, ROW_TEXT - 1, "bcd"));
    assert!(streaming.item.truncated && streaming.text().len() == ROW_TEXT);
}

#[test]
fn deltas_reach_the_rows_at_most_ten_times_a_second() {
    let start = Instant::now();
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    assert_eq!(view.delta(7, "m1", 0, "Hel", start), DeltaOutcome::New);
    assert!(view.entries[0].streaming);
    assert_eq!(view.delta(7, "m1", 3, "lo", start), DeltaOutcome::Text(Some(Duration::ZERO)));
    assert_eq!(view.delta(7, "m1", 5, " there", start), DeltaOutcome::Text(None), "with the first");
    assert_eq!(view.delta(7, "m1", 2, "l", start), DeltaOutcome::Ignored, "text it already has");
    assert_eq!(view.delta(7, "m1", 40, "x", start), DeltaOutcome::Gap);
    assert_eq!(view.delta(9, "m2", 4, "x", start), DeltaOutcome::Gap, "an item whose start is missing");
    assert_eq!(view.entries[0].text(), "Hello there");
    view.gate.flush(start);
    // Within 100 ms of a flush the next waits for the rest of it.
    let soon = start + Duration::from_millis(30);
    assert_eq!(view.delta(7, "m1", 11, "!", soon), DeltaOutcome::Text(Some(Duration::from_millis(70))));
    assert_eq!(view.delta(7, "m1", 12, "!", soon), DeltaOutcome::Text(None));
    // The finished item replaces the text.
    let mut finished = text_item(7, 1, "Hello there!!");
    finished.id = "m1".into();
    assert!(view.apply(entry(&finished)));
    assert!(!view.entries[0].streaming);
}

#[test]
fn a_full_queue_gives_way_to_one_reset() {
    let mut feed = Feed::default();
    assert!(feed.push(UiUpdate::Reset(Vec::new()), &[]), "the first update wakes the GUI");
    assert!(!feed.push(UiUpdate::Reset(Vec::new()), &[]), "later ones wait for it");
    feed.take();
    for _ in 0..(UI_QUEUE + 40) {
        feed.push(UiUpdate::Ops(Vec::new()), &[]);
    }
    let updates = feed.take();
    assert_eq!(updates.iter().filter(|u| matches!(u, UiUpdate::Reset(_))).count(), 1);
    assert!(matches!(updates[0], UiUpdate::Reset(_)));
    assert_eq!(updates.len(), 40);
    assert!(feed.push(UiUpdate::Reset(Vec::new()), &[]), "after taking, the next update wakes it again");
}

#[test]
fn steps_and_changes_come_from_the_finished_edits() {
    let entries: Vec<Arc<Entry>> = [
        tool_item(1, "Bash", "Run command", "cargo test"),
        tool_item(2, "Edit", "Edit src/hold.rs", "-a\n+b\n+c"),
        tool_item(
            3,
            "apply_patch",
            "Edit files",
            "a.rs (update)\n@@ -1,1 +1,1 @@\n-x\n+y\nb.rs (add)\nnew\n",
        ),
        tool_item(4, "Write", "Write src/hold.rs", "+d"),
    ]
    .iter()
    .map(|i| Arc::new(entry(i)))
    .collect();
    let changes = changes_json(&entries, &[]);
    let find = |path: &str| changes.as_array().unwrap().iter().find(|c| c["path"] == path).cloned();
    assert_eq!(find("src/hold.rs"), Some(json!({ "path": "src/hold.rs", "added": 3, "removed": 1 })));
    assert_eq!(find("a.rs"), Some(json!({ "path": "a.rs", "added": 1, "removed": 1 })));
    assert_eq!(find("b.rs"), Some(json!({ "path": "b.rs", "added": 1, "removed": 0 })));
    let steps = steps_json(&entries);
    assert_eq!(steps.as_array().unwrap().len(), 4);
    assert_eq!(steps[0]["seq"], "1");
    assert_eq!(steps[3]["title"], "Write src/hold.rs");
}

pub(super) fn snap(view: &OpenView, state: render::ThreadState) -> Snapshot {
    Snapshot {
        generation: view.generation,
        entries: view.entries.clone(),
        left_out: view.left_out.clone(),
        reading: view.reading.clone(),
        state,
        since_ms: 1,
        marks: view.marks(),
        open: view.open_keys.clone(),
        wraps: view.wraps.clone(),
        turns: view.turns.clone(),
        turn_paths: view.turn_paths.clone(),
        undo: false,
        left: Vec::new(),
    }
}

#[test]
fn the_timeline_rows_follow_the_items_with_exact_changes() {
    let mut view = OpenView::new(4, OpenKind::Thread, "t".into());
    let mut render = Render::default();
    render.reset(4);
    let mut model: Vec<Arc<ModelRow>> = Vec::new();
    let mut step = |render: &mut Render, view: &OpenView, state| {
        let ops = render.update(&snap(view, state)).expect("its own view");
        let count = ops.len();
        rows::apply_ops(&mut model, ops);
        let keys = |rows: &[Arc<ModelRow>]| rows.iter().map(|r| r.key().to_owned()).collect::<Vec<_>>();
        assert_eq!(keys(&model), keys(&render.shown));
        assert!(model.iter().zip(&render.shown).all(|(a, b)| **a == **b));
        (count, keys(&model))
    };
    let user = Item {
        text: Some("Fix it".into()),
        turn: Some(1),
        origin: Some(Origin::launcher()),
        ..Item::new(1, "u1", ItemKind::User, 100)
    };
    view.apply(entry(&user));
    let (_, keys) = step(&mut render, &view, render::ThreadState::Working);
    assert_eq!(keys, ["i:u1", "live"], "\"Starting…\"");
    // Text streams: the live line goes, the blocks come.
    view.delta(2, "m1", 0, "First paragraph.\n\nSec", Instant::now());
    let (_, keys) = step(&mut render, &view, render::ThreadState::Working);
    assert_eq!(keys, ["i:u1", "b:m1:0", "b:m1:1"]);
    let first = render.shown[1].clone();
    view.delta(2, "m1", 21, "ond paragraph.", Instant::now());
    let (count, _) = step(&mut render, &view, render::ThreadState::Working);
    assert_eq!(count, 1, "only the last block changes");
    assert!(Arc::ptr_eq(&first, &render.shown[1]), "the finished block is reused as it is");
    // A command runs and ends; the turn ends with an answer.
    let mut bash = a_tool("Bash", "Run command", "cargo test", ToolStatus::Ok);
    bash.class = Some(api::ToolClass::Command);
    view.apply(entry(&Item {
        tool: Some(bash),
        turn: Some(1),
        end_ms: Some(4_000),
        ..Item::new(3, "toolu_1", ItemKind::Tool, 1_000)
    }));
    view.apply(entry(&Item {
        text: Some("Done: it **works**.".into()),
        turn: Some(1),
        phase: Some(api::Phase::Final),
        end_ms: Some(5_000),
        ..Item::new(4, "m2", ItemKind::Assistant, 4_500)
    }));
    let (_, keys) = step(&mut render, &view, render::ThreadState::Done);
    assert_eq!(keys, ["i:u1", "f:1", "b:m2:0"], "the work folds behind \"Worked for\"");
    let answer = &render.shown[2];
    assert_eq!(answer.text(Role::Styled), "Done: it <b>works</b>.");
    assert_eq!(answer.get(Role::WhenMs), &RoleValue::Real(5_000.0));
    // Opening the fold puts the work back, at depth 1.
    view.toggle("f:1");
    let (_, keys) = step(&mut render, &view, render::ThreadState::Done);
    assert_eq!(keys, ["i:u1", "f:1", "b:m1:0", "b:m1:1", "i:toolu_1", "b:m2:0"]);
    assert_eq!(render.shown[4].get(Role::Depth), &RoleValue::Int(1));
    assert_eq!(render.shown[4].copy_text(), "cargo test", "Copy on a tool line takes its command");
    view.toggle("f:1");
    let (_, keys) = step(&mut render, &view, render::ThreadState::Done);
    assert_eq!(keys, ["i:u1", "f:1", "b:m2:0"]);
    // Another view's snapshot is not applied.
    let other = OpenView::new(5, OpenKind::Thread, "u".into());
    assert!(render.update(&snap(&other, render::ThreadState::Done)).is_none());
}

#[test]
fn an_answer_is_copied_whole_and_its_link_by_number() {
    let mut render = Render::default();
    let mut view = OpenView::new(2, OpenKind::Thread, "t".into());
    render.reset(2);
    view.apply(entry(&Item {
        text: Some("See [the checklist](https://example.com/c?x=1).\n\n```sh\nmake test\n```".into()),
        phase: Some(api::Phase::Final),
        turn: Some(1),
        ..Item::new(1, "m1", ItemKind::Assistant, 1)
    }));
    render.update(&snap(&view, render::ThreadState::Done)).unwrap();
    let text = render.row("b:m1:0").unwrap();
    assert_eq!(text.text(Role::Styled), "See <a href=\"0\">the checklist</a>.");
    let link = text.link(0).unwrap();
    assert_eq!(
        (link.href.as_str(), link.text.as_str(), link.shown),
        ("https://example.com/c?x=1", "the checklist", false)
    );
    assert!(text.link(1).is_none());
    assert_eq!(render.row("b:m1:1").unwrap().copy_text(), "make test");
}
