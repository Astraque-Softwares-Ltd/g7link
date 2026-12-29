// SPDX-License-Identifier: MPL-2.0
//! Long turns shortened: what's kept, what's told of the rest, and that a
//! thread reads the same without its steps until one opens.

use g7_agents_render::{
    Ctx, ItemIn, ItemKind, LeftOut, Mark, MarkKind, Phase, Row, RowKind, ThreadState, Timeline, ToolClass,
    ToolIn, ToolStatus, Via, meet, shorten, trim, turn_starts,
};

/// Items with owned strings, as a client holds them.
#[derive(Clone)]
struct Item {
    seq: u64,
    id: String,
    kind: ItemKind,
    text: String,
    turn: u32,
    group: Option<String>,
    phase: Option<Phase>,
    class: ToolClass,
    path: String,
    status: ToolStatus,
    via: Via,
}

fn item(seq: u64, kind: ItemKind, text: &str, turn: u32) -> Item {
    Item {
        seq,
        id: format!("x{seq}"),
        kind,
        text: text.to_owned(),
        turn,
        group: None,
        phase: None,
        class: ToolClass::Command,
        path: String::new(),
        status: ToolStatus::Ok,
        via: Via::Turn,
    }
}

fn as_in(items: &[Item]) -> Vec<ItemIn<'_>> {
    items
        .iter()
        .map(|i| ItemIn {
            seq: i.seq,
            id: &i.id,
            kind: i.kind,
            ts_ms: i.seq * 1_000,
            end_ms: (i.kind == ItemKind::Tool).then_some(i.seq * 1_000 + 500),
            rev: 0,
            text: if i.kind == ItemKind::Tool { "" } else { &i.text },
            streaming: false,
            turn: i.turn,
            group: i.group.as_deref(),
            phase: i.phase,
            from: "",
            deny_of: None,
            tool: (i.kind == ItemKind::Tool).then_some(ToolIn {
                name: "",
                title: "",
                class: i.class,
                detail: &i.text,
                path: &i.path,
                status: i.status,
                output: "",
                by_rule: false,
                reviewed: false,
            }),
            truncated: false,
            via: i.via,
            plan_state: None,
            question: None,
            notice: None,
        })
        .collect()
}

/// One exchange: your message, `steps` steps with an edit in every tenth,
/// and the answer. `turn` 0 is a session's, which doesn't number them.
fn exchange(items: &mut Vec<Item>, turn: u32, steps: usize) {
    let next = |items: &Vec<Item>| items.last().map_or(1, |i| i.seq + 1);
    items.push(item(next(items), ItemKind::User, "Do it", turn));
    for k in 0..steps {
        let seq = next(items);
        items.push(match k % 10 {
            3 => item(seq, ItemKind::Reasoning, "Let me look", turn),
            6 => item(seq, ItemKind::Assistant, "Now the next part.", turn),
            9 => {
                let mut edit = item(seq, ItemKind::Tool, "@@ -1 +1,2 @@\n-a\n+b\n+c\n", turn);
                edit.class = ToolClass::Edit;
                edit.path = format!("src/{}.rs", k % 7);
                edit
            }
            _ => item(seq, ItemKind::Tool, "cargo test", turn),
        });
    }
    items.push(item(next(items), ItemKind::Assistant, "Done: it works.", turn));
}

fn ctx<'a>(state: ThreadState, open: &'a [String], left_out: &'a [LeftOut]) -> Ctx<'a> {
    Ctx { state, state_since_ms: 0, now_ms: 0, marks: &[], open, turns: &[], left_out }
}

fn rows(items: &[Item], state: ThreadState, open: &[String], left: &[LeftOut]) -> Vec<Row> {
    Timeline::new().rows(&as_in(items), &ctx(state, open, left))
}

fn kept(items: &[Item], keep: &[bool]) -> Vec<Item> {
    items.iter().zip(keep).filter(|(_, k)| **k).map(|(i, _)| i.clone()).collect()
}

/// Rows without what only says there are steps to read.
fn plain(mut rows: Vec<Row>) -> Vec<Row> {
    for row in &mut rows {
        match &mut row.kind {
            RowKind::Fold { left, hidden, .. } => {
                left.clear();
                *hidden = 0;
            }
            RowKind::Changes { left, .. } => left.clear(),
            _ => {}
        }
    }
    rows
}

#[test]
fn a_long_answer_reads_the_same_without_its_steps() {
    for turn in [0, 1] {
        let mut items = Vec::new();
        for k in 0..6 {
            exchange(&mut items, turn * (k + 1), 300);
        }
        let (keep, left) = shorten(&as_in(&items), None, 40, &[]);
        let short = kept(&items, &keep);
        assert_eq!(short.len(), 12, "your message and the answer of each");
        assert_eq!(left.len(), 6);
        assert!(left.iter().all(|l| l.steps == 300 && l.files.len() == 7), "{left:?}");
        let state = ThreadState::Done;
        assert_eq!(plain(rows(&short, state, &[], &left)), plain(rows(&items, state, &[], &[])));
        let folds = rows(&short, state, &[], &left);
        let told: Vec<u64> = folds
            .iter()
            .filter_map(
                |r| if let RowKind::Fold { left, .. } = &r.kind { left.first().copied() } else { None },
            )
            .collect();
        assert_eq!(told, left.iter().map(|l| l.from).collect::<Vec<_>>());
    }
}

#[test]
fn opening_a_fold_shows_where_its_steps_go() {
    let mut items = Vec::new();
    exchange(&mut items, 0, 500);
    let (keep, left) = shorten(&as_in(&items), None, 40, &[]);
    let mut short = kept(&items, &keep);
    let fold = "f:i:x1".to_owned();
    let open = vec![fold.clone()];
    let shown = rows(&short, ThreadState::Done, &open, &left);
    let at = shown.iter().position(|r| r.key == fold).expect("a fold");
    assert_eq!(shown[at + 1].kind, RowKind::LeftOut { from: 2, steps: 500 });
    assert_eq!((shown[at + 1].depth, shown[at + 1].seq), (1, 501));
    // The newest steps come first, above the answer and under what's left.
    short.splice(1..1, items[402..501].iter().cloned());
    let shown = rows(&short, ThreadState::Done, &open, &left);
    assert_eq!(shown[at + 1].kind, RowKind::LeftOut { from: 2, steps: 401 });
    assert_eq!((shown[at + 1].key.as_str(), shown[at + 1].seq), ("l:2", 402));
    // With all of them it reads as if none had been left out.
    let all = rows(&items, ThreadState::Done, &open, &left);
    assert_eq!(plain(all), plain(rows(&items, ThreadState::Done, &open, &[])));
}

#[test]
fn a_changed_file_says_its_edits_are_to_be_read() {
    let mut items = Vec::new();
    exchange(&mut items, 0, 300);
    let (keep, left) = shorten(&as_in(&items), None, 40, &[]);
    let short = kept(&items, &keep);
    let open = vec!["c:i:x1:0".to_owned()];
    let shown = rows(&short, ThreadState::Done, &open, &left);
    let changes = shown.iter().position(|r| r.key == "c:i:x1").expect("changes");
    let RowKind::Changes { files, left: told, .. } = &shown[changes].kind else { panic!("no changes") };
    assert!(files[0].open);
    assert_eq!(told, &[2]);
    assert_eq!(shown[changes + 1].kind, RowKind::LeftOut { from: 2, steps: 300 });
    assert_eq!(shown[changes + 1].key, "l:2:0");
    assert_eq!(
        plain(rows(&items, ThreadState::Done, &open, &left)),
        plain(rows(&items, ThreadState::Done, &open, &[]))
    );
}

#[test]
fn a_turn_that_runs_keeps_its_newest_steps() {
    let mut items = Vec::new();
    exchange(&mut items, 1, 20);
    exchange(&mut items, 2, 1_000);
    items.pop();
    // One of its first still runs, and a sub-agent's last step is new.
    let runs = 40;
    items[runs].kind = ItemKind::Tool;
    items[runs].status = ToolStatus::Running;
    let newest = items.len() - 1;
    items[newest].group = Some(items[30].id.clone());
    items[30].kind = ItemKind::Tool;
    let (keep, left) = shorten(&as_in(&items), Some(ThreadState::Working), 40, &[]);
    let short = kept(&items, &keep);
    let ids: Vec<&str> = short.iter().map(|i| i.id.as_str()).collect();
    for n in [0, 21, 22, 30, runs, newest - 38, newest] {
        assert!(ids.contains(&items[n].id.as_str()), "item {n} stays");
    }
    assert_eq!(short.len(), 2 + 1 + 40 + 2);
    assert_eq!(left.iter().map(|l| l.steps as usize).sum::<usize>() + short.len(), items.len());
    let shown = rows(&short, ThreadState::Working, &[], &left);
    assert!(shown.iter().any(|r| matches!(r.kind, RowKind::LeftOut { .. }) && r.depth == 0));
}

#[test]
fn the_newest_answer_keeps_steps_and_an_opened_turn_all() {
    let mut items = Vec::new();
    exchange(&mut items, 0, 300);
    exchange(&mut items, 0, 300);
    let (keep, _) = shorten(&as_in(&items), Some(ThreadState::Done), 40, &[]);
    assert_eq!(kept(&items, &keep).len(), 2 + 42);
    for key in ["f:i:x1", "c:i:x1:3"] {
        let (keep, left) = shorten(&as_in(&items), Some(ThreadState::Done), 40, &[key.to_owned()]);
        assert_eq!(kept(&items, &keep).len(), 302 + 42, "{key}");
        assert_eq!(left.len(), 1);
    }
}

#[test]
fn plans_questions_and_messages_sent_meanwhile_stay() {
    let mut items = Vec::new();
    exchange(&mut items, 1, 90);
    items[30].kind = ItemKind::Plan;
    items[50].kind = ItemKind::Question;
    items[70].kind = ItemKind::User;
    items[70].via = Via::Steer;
    let (keep, left) = shorten(&as_in(&items), None, 0, &[]);
    assert_eq!(kept(&items, &keep).iter().map(|i| i.seq).collect::<Vec<_>>(), [1, 31, 51, 71, 92]);
    assert_eq!(
        left.iter().map(|l| (l.from, l.to)).collect::<Vec<_>>(),
        [(2, 30), (32, 50), (52, 70), (72, 91)]
    );
}

#[test]
fn a_turn_with_no_answer_keeps_its_newest_steps() {
    let mut items = Vec::new();
    exchange(&mut items, 1, 200);
    for i in &mut items {
        if i.kind == ItemKind::Assistant {
            i.phase = Some(Phase::Interim);
        }
    }
    let (keep, left) = shorten(&as_in(&items), None, 40, &[]);
    assert_eq!(kept(&items, &keep).len(), 41);
    assert_eq!(left.len(), 1);
}

#[test]
fn trimming_again_joins_what_was_left_out() {
    let mut items = Vec::new();
    exchange(&mut items, 0, 400);
    let (keep, left) = shorten(&as_in(&items), None, 40, &[]);
    // Its newest steps were read, then its fold closed.
    let mut held = kept(&items, &keep);
    held.splice(1..1, items[300..401].iter().cloned());
    let (keep, again) = trim(&as_in(&held), &left, None, 40, &[]);
    assert_eq!(kept(&held, &keep).len(), 2);
    assert_eq!(again, left);
    // A running turn's: the ones that go now follow those that went before.
    let mut items = Vec::new();
    exchange(&mut items, 1, 400);
    items.pop();
    let (first, second) = items.split_at(250);
    let state = Some(ThreadState::Working);
    let (keep, left) = shorten(&as_in(first), state, 40, &[]);
    let mut held = kept(first, &keep);
    held.extend_from_slice(second);
    let (keep, joined) = trim(&as_in(&held), &left, state, 40, &[]);
    assert_eq!(kept(&held, &keep).len(), 41);
    assert_eq!(joined.len(), 1);
    assert_eq!((joined[0].from, joined[0].to, joined[0].steps), (2, 361, 360));
    let (_, whole) = shorten(&as_in(&items), state, 40, &[]);
    assert_eq!(joined, whole);
}

#[test]
fn a_page_meets_what_is_held() {
    let mut items = Vec::new();
    exchange(&mut items, 1, 400);
    let asked = |held: &[Item], left: &[LeftOut], page: &[LeftOut]| {
        let from = items[0].seq;
        let (keep, out) = meet(&as_in(held), left, page, from);
        (kept(held, &keep).len(), out)
    };
    let (_, told) = shorten(&as_in(&items), None, 0, &[]);
    // The newest steps were read from the same run: they stay.
    let read: Vec<Item> = [&items[..1], &items[300..]].concat();
    assert_eq!(asked(&read, &told, &told), (read.len(), told.clone()));
    // Seen while it ran, without a gap: they stay too.
    let (keep, before) = shorten(&as_in(&items[..200]), Some(ThreadState::Working), 40, &[]);
    let mut live = kept(&items[..200], &keep);
    live.extend_from_slice(&items[200..]);
    assert_eq!(asked(&live, &before, &told), (live.len(), told.clone()));
    // Some went by unseen: what's held of it goes, as it would hide them.
    live.remove(100);
    assert_eq!(asked(&live, &before, &told), (2, told.clone()));
    // Earlier turns' runs stay as they are.
    let old = LeftOut { from: 1, to: 9, steps: 9, ..LeftOut::default() };
    let later = LeftOut { from: 12, to: 14, steps: 3, ..LeftOut::default() };
    let (_, out) = meet(&[], std::slice::from_ref(&old), std::slice::from_ref(&later), 11);
    assert_eq!(out, [old, later]);
}

#[test]
fn what_makes_no_row_is_no_step() {
    let mut items = Vec::new();
    exchange(&mut items, 0, 2);
    items[1] = item(2, ItemKind::Reasoning, "  \n", 0);
    items[2] = item(3, ItemKind::Assistant, "", 0);
    let (keep, left) = shorten(&as_in(&items), None, 0, &[]);
    assert_eq!(kept(&items, &keep).len(), 2);
    assert!(left.is_empty());
}

#[test]
fn a_mark_of_a_step_left_out_makes_no_row() {
    let mut items = Vec::new();
    exchange(&mut items, 1, 50);
    let (keep, left) = shorten(&as_in(&items), None, 0, &[]);
    let short = kept(&items, &keep);
    let mark = |kind| [Mark { item_id: "x5".into(), kind, by: "Pixel".into() }];
    let marked = |marks: &[Mark]| {
        let ctx = Ctx { marks, ..ctx(ThreadState::Done, &[], &left) };
        Timeline::new().rows(&as_in(&short), &ctx).iter().any(|r| matches!(r.kind, RowKind::Mark { .. }))
    };
    assert!(!marked(&mark(MarkKind::Allowed)));
    assert!(marked(&mark(MarkKind::Waiting)), "one that waits for you always shows");
}

#[test]
fn turns_start_at_your_messages() {
    let mut items = vec![item(1, ItemKind::Tool, "ls", 0), item(2, ItemKind::Assistant, "Done", 0)];
    exchange(&mut items, 0, 3);
    exchange(&mut items, 0, 3);
    assert_eq!(turn_starts(&as_in(&items)), [0, 2, 7]);
    let mut items = vec![item(1, ItemKind::Tool, "ls", 4), item(2, ItemKind::Assistant, "Done", 4)];
    exchange(&mut items, 5, 3);
    items[4].kind = ItemKind::User;
    items[4].via = Via::Steer;
    assert_eq!(turn_starts(&as_in(&items)), [0, 2]);
}
