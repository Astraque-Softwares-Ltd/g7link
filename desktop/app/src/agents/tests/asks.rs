// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests, questions and drafts on the page.

use g7_agents::api::{
    self, AgentId, AgentInfo, ApprovalOutcome, Command, Draft, FileHit, Item, ItemKind, Origin, ToolStatus,
};
use g7_agents_render::{self as render, GuardEvent};
use serde_json::json;

use super::*;

#[test]
fn while_a_question_waits_nothing_is_sent_and_no_draft_saved() {
    let mut view = OpenView::new(1, OpenKind::Thread, "0123456789abcdef0123456789abcdef".into());
    view.composer.text = "Leave the Kotlin side alone".into();
    view.composer.draft_edit = 3;
    assert!(may_send(&view));
    let due = draft_due(&view, Some(3)).expect("a draft is due");
    assert_eq!((due.key.as_str(), due.rev), ("0123456789abcdef0123456789abcdef", 0));
    assert!(draft_due(&view, Some(2)).is_none(), "a newer edit came");
    view.composer.draft_saved = view.composer.text.clone();
    assert!(draft_due(&view, None).is_none(), "nothing changed");
    view.composer.draft_saved.clear();

    view.questions.push(a_question("q", 10, true));
    view.guard_requests(1_000);
    assert!(!may_send(&view), "no send path while a question waits");
    assert!(
        draft_due(&view, Some(3)).is_none() && draft_due(&view, None).is_none(),
        "an answer is never a draft"
    );
    // The words already typed are the first ask's own; typing in the
    // composer then chooses "Something else".
    let q = view.questions[0].clone();
    assert_eq!(view.answering.other_text(), "Leave the Kotlin side alone");
    view.answering.type_other(&q, "Leave the Kotlin side alone for now");
    let shown = view.answering.json(&q);
    assert_eq!((shown["otherOn"].as_bool(), shown["ready"].as_bool()), (Some(true), Some(true)));
    // Answered: it leaves, and the composer can send again.
    view.questions.clear();
    view.guard_requests(2_000);
    assert!(may_send(&view) && view.answering.token().is_empty());
}

#[test]
fn the_dock_shows_requests_and_questions_in_the_order_they_came() {
    let state = BridgeState::default();
    let palette = CodePalette::default();
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    view.asks.push(command_ask("a", "ls", 30));
    view.questions.push(a_question("q", 20, false));
    view.guard_requests(1_000);
    let (ask, question, more) = dock_json(&view, &state, &palette);
    assert_eq!((ask, more), (json!({}), 1), "the question came first");
    assert_eq!(question["token"], "q");
    assert_eq!((question["position"].as_u64(), question["total"].as_u64()), (Some(1), Some(2)));
    let shown = &question["ask"];
    assert_eq!(shown["other"], false, "this one takes no words of its own");
    assert_eq!(
        shown["styled"],
        "Which <font color=\"\">cargo</font> command?"
            .replace("<font color=\"\">", "")
            .replace("</font>", "")
    );
    assert_eq!(shown["options"][1]["note"], "Faster");
    // The marks put "Waiting for you" under the question's line.
    assert!(view.marks().iter().any(|m| m.item_id == "qq" && m.kind == render::MarkKind::Waiting));
    // Answered: the request takes the dock.
    view.questions.clear();
    view.guard_requests(2_000);
    let (ask, question, more) = dock_json(&view, &state, &palette);
    assert_eq!((ask["token"].as_str(), question, more), (Some("a"), json!({}), 0));
}

#[test]
fn a_command_row_inserts_and_sends_nothing() {
    let commands =
        [Command { name: "review".into(), note: None, hint: None, kind: api::CommandKind::Command }];
    let p = Popup::new(control::trigger("/rev", 4).unwrap(), 4);
    let rows = control::command_rows(&commands, "rev", true);
    let chosen = choose(&p, "/rev", &rows, -1).unwrap();
    assert_eq!((chosen.text.as_str(), chosen.cursor, chosen.action.as_str()), ("/review ", 8, ""));
    // G7's own act at once and leave the composer.
    let p = Popup::new(control::trigger("/pl", 3).unwrap(), 3);
    let rows = control::command_rows(&commands, "pl", true);
    let chosen = choose(&p, "/pl", &rows, 0).unwrap();
    assert_eq!((chosen.text.as_str(), chosen.cursor, chosen.action.as_str()), ("", 0, "plan"));
    // A folder inserts its path and lists what's in it; a file ends with a space.
    let mut p = Popup::new(control::trigger("see @co", 7).unwrap(), 7);
    p.files =
        vec![FileHit { path: "core".into(), dir: true }, FileHit { path: "Cargo.toml".into(), dir: false }];
    let chosen = choose(&p, "see @co", &[], 0).unwrap();
    assert_eq!((chosen.text.as_str(), chosen.cursor), ("see @core/", 10));
    assert!(control::trigger(&chosen.text, chosen.cursor).is_some(), "the list opens again");
    let chosen = choose(&p, "see @co", &[], 1).unwrap();
    assert_eq!(chosen.text, "see @Cargo.toml ");
    assert!(choose(&p, "see @co", &[], 5).is_none());
}

#[test]
fn the_page_says_youll_be_told_only_when_the_host_will_tell_you() {
    const HOUR: u64 = 3_600_000;
    let now = 1_000 * HOUR;
    let with = |state, resets_ms| {
        let mut claude = AgentInfo::missing(AgentId::Claude);
        claude.limits = vec![
            api::Limit {
                window: "seven_day".into(),
                used_pct: Some(40),
                resets_ms: None,
                state: api::LimitState::Ok,
            },
            api::Limit { window: "five_hour".into(), used_pct: Some(100), resets_ms, state },
        ];
        claude
    };
    let reached = with(api::LimitState::Reached, Some(now + HOUR));
    assert!(limit_told(Some(true), Some(&reached), now));
    // The alarm off, or a host without it.
    assert!(!limit_told(Some(false), Some(&reached), now));
    assert!(!limit_told(None, Some(&reached), now));
    // Nothing the host arms: no reset time, one past, one over 8 days ahead.
    assert!(!limit_told(Some(true), Some(&with(api::LimitState::Reached, None)), now));
    assert!(!limit_told(Some(true), Some(&with(api::LimitState::Reached, Some(now - 1))), now));
    let far = now + api::LIMIT_ALARM_AHEAD_MS + 1;
    assert!(!limit_told(Some(true), Some(&with(api::LimitState::Reached, Some(far))), now));
    // Almost used is no stop: nothing to be told.
    assert!(!limit_told(Some(true), Some(&with(api::LimitState::Warn, Some(now + HOUR))), now));
    assert!(!limit_told(Some(true), None, now));
}

#[test]
fn the_page_shows_one_request_at_a_time_the_oldest_first() {
    let (none, more) = ask_json(&[], |_| false);
    assert_eq!((none, more), (json!({}), 0));
    let asks = [
        command_ask("b", "rg --files", 20),
        command_ask("a", "pnpm exec tsc --noEmit", 10),
        command_ask("c", "cargo test", 30),
    ];
    let (shown, more) = ask_json(&asks, |_| false);
    assert_eq!(shown["token"], "a");
    assert_eq!(shown["command"], "pnpm exec tsc --noEmit", "the command reaches the page as it is");
    assert_eq!(shown["commandStyled"], "pnpm&nbsp;exec&nbsp;tsc&nbsp;--noEmit");
    assert_eq!((shown["position"].as_u64(), shown["total"].as_u64()), (Some(1), Some(3)), "\"1 of 3\"");
    assert_eq!(more, 2);
    // Answering the first shows the next.
    let (next, more) = ask_json(&asks[..1], |_| false);
    assert_eq!((next["token"].as_str(), more), (Some("b"), 0));
    // One the guard holds gives way to the next, which is "2 of 3".
    let (shown, _) = ask_json(&asks, |t| t == "a");
    assert_eq!((shown["token"].as_str(), shown["position"].as_u64()), (Some("b"), Some(2)));
    assert_eq!(shown["held"], false);
    // All held: the first, held.
    let (shown, _) = ask_json(&asks, |_| true);
    assert_eq!((shown["token"].as_str(), shown["held"].as_bool()), (Some("a"), Some(true)));
}

#[test]
fn a_request_that_arrives_while_typing_is_held_until_a_pause() {
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    view.asks.push(command_ask("a", "ls", 10));
    view.guard_requests(1_000);
    assert!(view.held().is_empty(), "nobody was typing");
    assert_eq!(view.marks()[0].kind, render::MarkKind::Waiting);
    view.guard.on(GuardEvent::Focus);
    view.guard.on(GuardEvent::Typed { now_ms: 2_000 });
    view.asks.push(command_ask("b", "rm -rf build", 20));
    view.guard_requests(2_400);
    assert_eq!(view.held(), ["b"]);
    assert_eq!(guard_followup(&view).idle_at, Some(3_500), "it goes 1.5 s after the last keystroke");
    let marks = view.marks();
    let held = marks.iter().find(|m| m.item_id == "toolu_b").unwrap();
    assert_eq!(held.kind, render::MarkKind::Held);
    // The dock shows the one not held.
    let (shown, _) = ask_json(&view.asks, |t| view.guard.held(t));
    assert_eq!(shown["token"], "a");
    // Typing goes on: the pause moves.
    view.guard.on(GuardEvent::Typed { now_ms: 3_000 });
    assert_eq!(guard_followup(&view).idle_at, Some(4_500));
    view.guard.on(GuardEvent::Idle);
    assert!(view.held().is_empty() && guard_followup(&view).idle_at.is_none());
    // Sending lets go too, and the words were for the shown request.
    view.guard.on(GuardEvent::Typed { now_ms: 5_000 });
    view.asks.push(command_ask("c", "cargo test", 30));
    view.guard_requests(5_100);
    assert_eq!(view.held(), ["c"]);
    view.guard.on(GuardEvent::Sent);
    assert!(view.held().is_empty());
    // Leaving the composer lets go as well.
    view.guard.on(GuardEvent::Focus);
    view.guard.on(GuardEvent::Typed { now_ms: 6_000 });
    view.asks.push(command_ask("d", "make", 40));
    view.guard_requests(6_100);
    assert_eq!(view.held(), ["d"]);
    view.guard.on(GuardEvent::Blur);
    assert!(view.held().is_empty());
}

#[test]
fn a_request_answered_elsewhere_leaves_a_line_only_when_it_says_something() {
    let mut view = OpenView::new(1, OpenKind::Thread, "t".into());
    for (token, at) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
        view.asks.push(command_ask(token, "ls", at));
    }
    let phone = Origin::phone("abc", "Pixel 8 Pro");
    assert!(view.resolve("a", ApprovalOutcome::Allowed, Some(&phone)));
    assert!(view.resolve("b", ApprovalOutcome::Denied, Some(&Origin::launcher())));
    assert!(view.resolve("c", ApprovalOutcome::Expired, None));
    assert!(!view.resolve("zz", ApprovalOutcome::Allowed, None), "not one of this view's");
    let marks = view.marks();
    let find = |id: &str| marks.iter().find(|m| m.item_id == id).map(|m| (m.kind, m.by.clone()));
    assert_eq!(find("toolu_a"), Some((render::MarkKind::Allowed, "Pixel 8 Pro".into())));
    assert_eq!(find("toolu_b"), None, "answered here by hand: the tool's line says it");
    assert_eq!(find("toolu_c"), Some((render::MarkKind::Expired, String::new())));
    assert_eq!(find("toolu_d"), Some((render::MarkKind::Waiting, String::new())));
    // A step a rule allowed: the timeline gives it the rule's line, in
    // place of who answered.
    let mut ruled = a_tool("Bash", "Run command", "ls", ToolStatus::Ok);
    ruled.by_rule = true;
    view.apply(entry(&Item { tool: Some(ruled), ..Item::new(9, "toolu_a", ItemKind::Tool, 5) }));
    assert!(view.marks().iter().all(|m| m.item_id != "toolu_a"));
    assert!(view.entries[0].item_in().unwrap().tool.unwrap().by_rule);
}

#[test]
fn a_draft_sent_elsewhere_takes_back_what_it_offered() {
    let mut open = OpenView::new(1, OpenKind::Thread, "t1".into());
    open.composer.focused = true;
    let typed = Draft {
        key: "t1".into(),
        text: "what would you advise we improve".into(),
        images: Vec::new(),
        rev: 3,
        by: Some(Origin::phone("d", "Pixel 8 Pro")),
    };
    assert!(apply_remote_draft(&mut open, typed.clone(), "guchu"));
    assert_eq!(open.composer.offer.as_ref().map(|(_, by)| by.as_str()), Some("Pixel 8 Pro"));
    // The phone sent it: the host empties the draft, and the offer goes.
    let sent = Draft { text: String::new(), rev: 4, ..typed.clone() };
    assert!(apply_remote_draft(&mut open, sent, "guchu"));
    assert!(open.composer.offer.is_none());
    assert_eq!(open.composer.draft_rev, 4);
    assert!(!apply_remote_draft(&mut open, typed.clone(), "guchu"), "an older one changes nothing");
    assert!(open.composer.offer.is_none());
    // Words typed here meanwhile stay, and an emptied draft offers nothing.
    open.composer.put("mine".into());
    assert!(apply_remote_draft(&mut open, Draft { text: String::new(), rev: 5, ..typed }, "guchu"));
    assert_eq!((open.composer.text.as_str(), open.composer.offer.is_none()), ("mine", true));
}
