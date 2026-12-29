// SPDX-License-Identifier: GPL-3.0-or-later
//! Chats read as whole exchanges: answers of thousands of steps, as agents
//! leave them.

use std::time::Instant;

use g7_agents::api::{self, Item, ItemKind, State, ToolStatus};
use g7_agents_render as render;

use super::{timeline::snap, *};

/// A chat whose answers took this many steps, as the host has it: a
/// session's items have no turn numbers.
fn chat(steps: &[u64], session: bool) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for (n, &steps) in steps.iter().enumerate() {
        let turn = (!session).then_some(n as u32 + 1);
        let mut add = |id: String, kind: ItemKind, text: Option<String>, tool: Option<api::Tool>| {
            // A session's `seq`s have gaps.
            let seq = items.len() as u64 * if session { 64 } else { 1 } + 1;
            let ts = 1_000 * items.len() as u64;
            items.push(Item { text, tool, turn, end_ms: Some(ts + 500), ..Item::new(seq, id, kind, ts) });
        };
        add(format!("u{n}"), ItemKind::User, Some(format!("Question {n}")), None);
        for step in 0..steps {
            let (id, file) = (format!("t{n}-{step}"), format!("src/f{}.rs", step % 7));
            let mut tool = match step % 3 {
                0 => a_tool("Edit", &format!("Edit {file}"), "-a\n+b\n+c", ToolStatus::Ok),
                1 => a_tool("Bash", "Run command", "cargo test", ToolStatus::Ok),
                _ => a_tool("Read", &format!("Read {file}"), "", ToolStatus::Ok),
            };
            tool.path = (step % 3 != 1).then_some(file);
            tool.class = Some(
                [api::ToolClass::Edit, api::ToolClass::Command, api::ToolClass::Read][step as usize % 3],
            );
            add(id, ItemKind::Tool, None, Some(tool));
            if step % 40 == 39 {
                add(format!("n{n}-{step}"), ItemKind::Assistant, Some("Next, the rest.".into()), None);
            }
        }
        add(format!("a{n}"), ItemKind::Assistant, Some(format!("Answer {n}")), None);
    }
    items
}

/// What the host answers: at most 200 items before `before`.
fn read(items: &[Item], before: Option<u64>) -> (Vec<Item>, bool) {
    let end = before.map_or(items.len(), |b| items.partition_point(|i| i.seq < b));
    let start = end.saturating_sub(READ_PAGE as usize);
    (items[start..end].to_vec(), start > 0)
}

/// A page, and how many reads it took.
fn page(items: &[Item], before: Option<u64>, state: render::ThreadState) -> (Page, usize) {
    let now = Instant::now();
    let mut gather = Gather::new(before, now);
    let mut from = before;
    for reads in 1.. {
        let (read, more) = read(items, from);
        from = read.first().map(|i| i.seq).or(from);
        gather.add(read, more);
        if !gather.wants_more(now) {
            return (gather.page(before.is_none().then_some(state)), reads);
        }
    }
    unreachable!()
}

fn view_of(items: &[Item], state: render::ThreadState) -> OpenView {
    let mut view = OpenView::new(1, OpenKind::Session, "s".into());
    view.take_newest(page(items, None, state).0);
    view
}

fn whole_view(items: &[Item]) -> OpenView {
    let mut view = OpenView::new(1, OpenKind::Session, "s".into());
    for item in items {
        view.apply(entry(item));
    }
    view
}

/// The rows of `view`, as the page would draw them, by key and text.
fn rows(view: &OpenView, state: render::ThreadState) -> Vec<(String, String)> {
    let mut render = Render::default();
    render.reset(1);
    render.update(&snap(view, state)).unwrap();
    let said = |r: &Arc<ModelRow>| {
        [Role::Kind, Role::Text, Role::Styled, Role::Files, Role::Label, Role::Summary]
            .map(|role| r.text(role).to_owned())
            .join("|")
    };
    let number = |r: &Arc<ModelRow>| format!("{:?}{:?}", r.get(Role::Adds), r.get(Role::WorkedMs));
    render.shown.iter().map(|r| (r.key().to_owned(), said(r) + &number(r))).collect()
}

/// `part` is the end of `all`; says where they differ.
fn assert_ends_with(all: &[(String, String)], part: &[(String, String)]) {
    let cut = |s: &str| s.chars().take(300).collect::<String>();
    for (n, (a, b)) in all.iter().rev().zip(part.iter().rev()).enumerate() {
        assert!(a == b, "{n} from the end: {} {}\n         and {} {}", a.0, cut(&a.1), b.0, cut(&b.1));
    }
    assert!(all.len() >= part.len(), "{} rows, and {}", all.len(), part.len());
}

fn asked(view: &OpenView) -> usize {
    view.entries.iter().filter(|e| e.item.kind == ItemKind::User).count()
}

/// Steps per question as measured in real chats: most take a few, one in
/// thirty about a hundred, and some take thousands.
const STEPS: [u64; 30] = [
    3, 9, 25, 0, 55, 91, 304, 9, 2, 14, 1_700, 25, 8, 9, 3_100, 1, 30, 0, 12, 91, 9, 55, 7, 25, 304, 9, 0,
    620, 9, 160,
];

#[test]
fn every_page_brings_whole_exchanges() {
    for session in [true, false] {
        let items = chat(&STEPS, session);
        let mut view = view_of(&items, render::ThreadState::Done);
        assert!(asked(&view) >= 10, "{} exchanges at first", asked(&view));
        // All but the newest answer's, which may still go on.
        let last = view.entries.iter().rposition(|e| e.item.kind == ItemKind::User).unwrap();
        assert!(
            view.entries[..last].iter().all(|e| e.item.kind != ItemKind::Tool),
            "their steps are left out"
        );
        assert!(view.entries.len() - last <= 45);
        let mut pages = 0;
        while view.more {
            let (had, before) = (asked(&view), view.oldest().unwrap());
            view.take_older(before, page(&items, Some(before), render::ThreadState::Done).0);
            assert!(asked(&view) > had, "Earlier always brings messages in");
            assert_eq!(view.entries[0].item.kind, ItemKind::User, "from where the exchange begins");
            pages += 1;
            assert!(pages < 30);
        }
        assert_eq!(asked(&view), STEPS.len());
        // It reads as if every step were here.
        let whole = whole_view(&items);
        let (here, all) = (rows(&view, render::ThreadState::Done), rows(&whole, render::ThreadState::Done));
        assert_ends_with(&all, &here);
        assert_eq!(all.len(), here.len());
        let changes = |v: &OpenView| changes_json(&v.entries, &v.left_out);
        assert_eq!(changes(&view), changes(&whole));
    }
}

#[test]
fn a_page_isnt_read_further_back_than_it_needs() {
    let items = chat(&[9; 60], true);
    let (first, reads) = page(&items, None, render::ThreadState::Done);
    assert_eq!(reads, 1);
    assert!(first.more && first.items.len() <= 100);
    let (_, reads) = page(&chat(&STEPS, true), None, render::ThreadState::Done);
    assert!(reads <= 10, "{reads} reads");
}

#[test]
fn an_opened_fold_gets_its_steps() {
    for session in [true, false] {
        let items = chat(&[4, 700, 2], session);
        let mut view = view_of(&items, render::ThreadState::Done);
        let fold = rows(&view, render::ThreadState::Done)
            .iter()
            .filter(|(key, _)| key.starts_with("f:"))
            .nth(1)
            .unwrap()
            .0
            .clone();
        view.toggle(&fold);
        let run = view.left_out[1].from;
        let mut reads = 0;
        while let Some(before) = view.unread_before(run) {
            let shown = rows(&view, render::ThreadState::Done);
            assert!(shown.iter().any(|(key, _)| *key == format!("l:{run}")), "what's left says so");
            let (steps, more) = read(&items, Some(before));
            view.take_steps(run, before, &steps, more);
            reads += 1;
        }
        assert_eq!(reads, 4, "700 steps, the texts among them, 200 at a time");
        let mut whole = whole_view(&items);
        whole.toggle(&fold);
        assert_eq!(rows(&view, render::ThreadState::Done), rows(&whole, render::ThreadState::Done));
        assert_eq!(view.left_out.len(), 1, "the first one's are as they were, the last one's are here");
        // The same page read again leaves the opened one as it is.
        let held = view.entries.len();
        view.take_newest(page(&items, None, render::ThreadState::Done).0);
        assert_eq!(view.entries.len(), held);
        assert_eq!(rows(&view, render::ThreadState::Done), rows(&whole, render::ThreadState::Done));
    }
}

#[test]
fn steps_that_were_asked_for_twice_go_in_once() {
    let items = chat(&[500], true);
    let mut view = view_of(&items, render::ThreadState::Done);
    let run = view.left_out[0].from;
    let before = view.unread_before(run).unwrap();
    let (steps, more) = read(&items, Some(before));
    view.take_steps(run, before, &steps, more);
    let held = view.entries.len();
    view.take_steps(run, before, &steps, more);
    assert_eq!(view.entries.len(), held);
    // An answer that says there's nothing there ends it.
    let before = view.unread_before(run).unwrap();
    view.take_steps(run, before, &[], true);
    assert!(view.left_out.is_empty());
}

#[test]
fn an_answer_longer_than_all_that_is_read_is_shown_from_its_end() {
    let items = chat(&[2, 7_000, 3], true);
    let mut view = OpenView::new(1, OpenKind::Session, "s".into());
    view.take_newest(page(&items[..items.len() - 5], None, render::ThreadState::Done).0);
    assert!(view.more);
    assert!(rows(&view, render::ThreadState::Done).iter().any(|(_, said)| said.contains("Answer 1")));
    for _ in 0..3 {
        let Some(before) = view.oldest().filter(|_| view.more) else { break };
        view.take_older(before, page(&items, Some(before), render::ThreadState::Done).0);
    }
    assert!(!view.more);
    assert_eq!(asked(&view), 2);
}

#[test]
fn a_turn_that_runs_shows_its_newest_steps() {
    let mut items = chat(&[9, 300], false);
    items.pop();
    let mut view = view_of(&items, render::ThreadState::Working);
    let shown = rows(&view, render::ThreadState::Working);
    let run = view.left_out.last().unwrap().from;
    assert!(shown.iter().any(|(key, _)| *key == format!("l:{run}")), "\"Show earlier steps\"");
    assert_eq!(view.entries.iter().filter(|e| e.item.id.starts_with("t1-")).count(), 40 - 1, "and one text");
    // One of the steps left out changes: it's read when it's asked for.
    let held = view.entries.len();
    assert!(!view.apply(entry(&items[20])));
    let seq = items[20].seq;
    assert_eq!(view.delta(seq, &items[20].id, 0, "x", Instant::now()), DeltaOutcome::Ignored);
    assert_eq!(view.entries.len(), held);
    // The next one goes in at the end.
    let next = items.last().unwrap().seq + 1;
    assert!(view.apply(entry(&tool_item(next, "Bash", "Run command", "ls"))));
}

#[test]
fn a_page_that_doesnt_reach_what_is_held_takes_its_place() {
    let items = chat(&[9; 60], false);
    let old = &items[..items.len() / 3];
    let mut view = view_of(old, render::ThreadState::Done);
    view.take_newest(page(&items, None, render::ThreadState::Done).0);
    assert!(view.entries[0].item.seq > old.last().unwrap().seq, "no gap is ever hidden");
    assert!(view.more);
    // One that reaches it joins it.
    let mut view = view_of(&items[..items.len() - 11], render::ThreadState::Done);
    let oldest = view.oldest();
    view.take_newest(page(&items, None, render::ThreadState::Done).0);
    assert_eq!(view.oldest(), oldest);
    let shown = rows(&view, render::ThreadState::Done);
    let before = page(&items, oldest, render::ThreadState::Done).0;
    view.take_older(oldest.unwrap(), before);
    let joined = rows(&view, render::ThreadState::Done);
    assert!(joined.ends_with(&shown));
    // Asked for twice (a search hit loads its way back too), it's there once.
    view.take_older(oldest.unwrap(), page(&items, oldest, render::ThreadState::Done).0);
    assert_eq!(rows(&view, render::ThreadState::Done), joined);
    // A page asked for before the view let its oldest go isn't put before a gap.
    let mut late = view_of(&items, render::ThreadState::Done);
    let before = late.oldest().unwrap();
    let older = page(&items, Some(before), render::ThreadState::Done).0;
    late.entries.drain(..2);
    late.left_out.remove(0);
    let held = late.entries.len();
    late.take_older(before, older);
    assert_eq!(late.entries.len(), held);
}

#[test]
fn the_message_an_answer_of_thousands_of_steps_belongs_to_is_one_page_away() {
    let items = chat(&[3, 15_000, 5], true);
    let mut view = view_of(&items, render::ThreadState::Done);
    assert_eq!(asked(&view), 1);
    let before = view.oldest().unwrap();
    view.take_older(before, page(&items, Some(before), render::ThreadState::Done).0);
    assert!(asked(&view) >= 2, "Earlier brought a message in");
}

#[test]
fn a_search_hit_among_steps_left_out_shows_their_answer() {
    let items = chat(&[9, 50, 9], false);
    let mut view = view_of(&items, render::ThreadState::Done);
    let run = view.left_out[1].clone();
    let shown = |view: &OpenView| super::view::focused(view).map(|e| e.item.id.clone());
    for seq in [run.from, run.from + 7, run.to] {
        view.focus = Some(seq);
        assert_eq!(shown(&view).as_deref(), Some("a1"), "step {seq} of {}..={}", run.from, run.to);
    }
    view.focus = Some(items[0].seq);
    assert_eq!(shown(&view).as_deref(), Some("u0"));
    view.focus = Some(items.len() as u64 + 40);
    assert_eq!(shown(&view), None, "not here yet");
}

#[test]
fn a_view_that_got_long_lets_the_folded_steps_go_first() {
    let mut items = chat(&[600, 9, 500], false);
    let mut view = whole_view(&items);
    view.toggle("f:3");
    let shown = rows(&view, render::ThreadState::Done);
    view.fit(render::ThreadState::Done);
    assert_eq!(rows(&view, render::ThreadState::Done), shown, "nothing on screen changes");
    assert_eq!(asked(&view), 3);
    assert!(!view.more);
    assert!(view.entries.len() < 600, "{} are held", view.entries.len());
    assert_eq!(view.entries.iter().filter(|e| e.item.turn == Some(3)).count(), 514, "the opened one stays");
    // A rewind takes the runs of its turns too.
    let cut = items.split_off(items.iter().position(|i| i.turn == Some(2)).unwrap());
    history_page::apply_cut(&mut view, cut[0].seq, cut.last().unwrap().seq, false);
    assert_eq!((view.left_out.len(), asked(&view)), (1, 1));
}

/// A host that only knows [`read`], over its socket.
#[tokio::test]
async fn phones_and_the_page_read_the_same_exchanges_from_the_host() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (_dir, path) = host::host_dir();
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let mut head = info(Origin::launcher());
    head.state = State::Done;
    let items = chat(&STEPS, false);
    let known = items.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (from, mut to) = stream.into_split();
        let mut lines = BufReader::new(from).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let request: Value = serde_json::from_str(&line).unwrap();
            let params = &request["params"];
            if params["thread_id"] == "gone" && params["before_seq"].is_u64() {
                let error =
                    json!({ "id": request["id"], "error": { "code": "NOT_FOUND", "message": "Gone." } });
                to.write_all(format!("{error}\n").as_bytes()).await.unwrap();
                continue;
            }
            let result = if request["method"] == "thread.read" {
                assert_eq!(request["params"]["limit"], 200);
                let (items, more_before) = read(&known, request["params"]["before_seq"].as_u64());
                json!({ "thread": head, "items": items, "more_before": more_before, "pending": [] })
            } else {
                json!({ "version": 1, "host_version": "test", "pid": 1 })
            };
            to.write_all(format!("{}\n", json!({ "id": request["id"], "result": result })).as_bytes())
                .await
                .unwrap();
        }
    });
    let (client, _events) = Client::connect(&path, hello()).await.unwrap();
    let (_, newest) = exchanges::thread(&client, "t", None).await.unwrap();
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    view.take_newest(newest);
    assert!(asked(&view) >= 10 && view.more);
    let before = view.oldest().unwrap();
    let (_, older) = exchanges::thread(&client, "t", Some(before)).await.unwrap();
    let wire: Vec<_> = older.left_out.iter().map(exchanges::wire_left_out).collect();
    assert_eq!(wire.len(), older.left_out.len());
    assert!(wire.iter().all(g7link_core::AgentLeftOut::is_valid));
    assert_eq!((wire[0].from, wire[0].turn), (older.left_out[0].from, Some(older.left_out[0].turn)));
    view.take_older(before, older);
    let shown = rows(&view, render::ThreadState::Done);
    assert_ends_with(&rows(&whole_view(&items), render::ThreadState::Done), &shown);
    // Deleted after the first read: what came is shown, and it isn't asked for again and again.
    let asked_at = Instant::now();
    let (_, part) = exchanges::thread(&client, "gone", None).await.unwrap();
    assert!(!part.items.is_empty() && part.more);
    assert!(asked_at.elapsed() < Duration::from_secs(2), "{:?}", asked_at.elapsed());
}
