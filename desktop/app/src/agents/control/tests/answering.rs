// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock, and answering a question.

use g7_agents::api::{self, Approval, Ask, AskOption, Question};

use super::*;

fn question(token: &str, created_ms: u64, asks: Vec<Ask>) -> Question {
    Question {
        token: token.into(),
        thread_id: "t".into(),
        item_id: format!("q{token}"),
        secret: asks.iter().any(|a| a.secret),
        asks,
        created_ms,
        expires_ms: created_ms + api::QUESTION_LIFETIME_MS,
    }
}

fn ask(id: &str, options: &[&str], multi: bool, other: bool) -> Ask {
    Ask {
        id: id.into(),
        header: "Test runner".into(),
        text: "Which test setup?".into(),
        multi,
        other,
        secret: false,
        options: options.iter().map(|l| AskOption { label: (*l).into(), note: None }).collect(),
    }
}

fn approval(token: &str, created_ms: u64) -> Approval {
    Approval {
        token: token.into(),
        thread_id: "t".into(),
        kind: api::ApprovalKind::Command,
        title: "Run".into(),
        command: Some("ls".into()),
        diff: None,
        path: None,
        reason: None,
        truncated: false,
        can_allow_thread: true,
        created_ms,
        expires_ms: created_ms + 1,
        item_id: None,
        deny_stops: false,
        phone: None,
    }
}

#[test]
fn the_dock_takes_requests_and_questions_in_the_order_they_came() {
    let asks = [approval("a", 30), approval("b", 10)];
    let questions = [question("q", 20, vec![ask("0", &["x"], false, true)])];
    let all = waiting(&asks, &questions);
    let order: Vec<&str> = all.iter().map(Waiting::token).collect();
    assert_eq!(order, ["b", "q", "a"]);
    assert_eq!(shown(&all, |_| false), Some(0));
    assert_eq!(shown(&all, |t| t == "b"), Some(1), "a held one gives way");
    assert_eq!(shown(&all, |_| true), Some(0));
    assert_eq!(shown(&[], |_| false), None);
}

#[test]
fn one_answer_picks_several_toggle_and_typing_chooses_something_else() {
    let q = question(
        "q",
        1,
        vec![
            ask("0", &["cargo test", "nextest", "Both"], false, true),
            ask("1", &["A", "B", "C"], true, true),
        ],
    );
    let mut answering = Answering::default();
    assert!(answering.follow(Some(&q), "draft before"));
    assert_eq!(answering.other_text(), "draft before", "the composer's words stay as the first ask's");
    let shown = answering.json(&q);
    assert_eq!((shown["otherOn"].as_bool(), shown["ready"].as_bool()), (Some(false), Some(false)));
    assert!(!answering.next(&q), "no answer yet");

    answering.pick(&q, 1);
    answering.pick(&q, 2);
    assert_eq!(answering.json(&q)["options"][2]["checked"], true);
    assert_eq!(answering.json(&q)["options"][1]["checked"], false, "one answer: the pick replaces");

    // Typing chooses "Something else"; another option leaves the words, unused.
    answering.type_other(&q, "With a fake radio");
    let shown = answering.json(&q);
    assert_eq!(
        (shown["otherOn"].as_bool(), shown["options"][2]["checked"].as_bool()),
        (Some(true), Some(false))
    );
    answering.pick(&q, 0);
    assert_eq!(answering.other_text(), "With a fake radio");
    assert_eq!(answering.json(&q)["otherOn"], false);
    // "Something else" chosen with nothing typed isn't an answer.
    answering.type_other(&q, "");
    answering.pick(&q, 3);
    assert_eq!(answering.json(&q)["ready"], false);
    answering.type_other(&q, "With a fake radio");
    assert!(answering.next(&q));
    assert_eq!(answering.other_text(), "", "the next ask has words of its own");

    answering.pick(&q, 0);
    answering.pick(&q, 2);
    answering.pick(&q, 0);
    let shown = answering.json(&q);
    assert_eq!((shown["last"].as_bool(), shown["ready"].as_bool()), (Some(true), Some(true)));
    let answers = answering.answers(&q).unwrap();
    assert_eq!(answers[0].labels, Vec::<String>::new());
    assert_eq!(answers[0].other.as_deref(), Some("With a fake radio"));
    assert_eq!(answers[1].labels, ["C"]);
    assert_eq!(answers[1].other, None);
    assert!(answering.back());
    assert_eq!(answering.other_text(), "With a fake radio");
}

#[test]
fn an_ask_without_its_own_answer_takes_no_words() {
    let q = question("q", 1, vec![ask("0", &["Release", "Debug"], false, false)]);
    let mut answering = Answering::default();
    answering.follow(Some(&q), "");
    answering.type_other(&q, "something");
    answering.pick(&q, 2);
    assert_eq!(answering.json(&q)["otherOn"], false);
    assert!(answering.answers(&q).is_none());
    answering.pick(&q, 0);
    assert_eq!(answering.answers(&q).unwrap()[0].labels, ["Release"]);
}

#[test]
fn a_secret_answer_is_gone_after_the_reply_an_ask_change_and_closing() {
    let mut secret_ask = ask("key", &[], false, true);
    secret_ask.secret = true;
    let q = question("s", 1, vec![secret_ask, ask("1", &["Yes"], false, false)]);
    let mut answering = Answering::default();
    answering.follow(Some(&q), "");
    assert_eq!(answering.json(&q)["other"], false, "the composer is never the secret's field");
    answering.type_other(&q, "sk-not-here");
    assert_eq!(answering.json(&q)["secretFilled"], false);
    answering.type_secret(&q, "sk-test-123");
    assert_eq!(answering.json(&q)["secretFilled"], true);
    assert!(!format!("{answering:?}").contains("sk-test"), "never printed");

    // Changing ask asks the page to empty its field.
    let clears = answering.clears();
    assert!(answering.next(&q));
    assert!(answering.clears() > clears);
    answering.pick(&q, 0);
    let answers = answering.answers(&q).unwrap();
    assert_eq!(answers[0].other.as_deref(), Some("sk-test-123"));
    drop(answers);
    // Replied: the question goes, and its secret with it.
    let clears = answering.clears();
    answering.follow(None, "");
    assert!(answering.answers.is_empty() && answering.clears() > clears, "gone after the reply");

    // A question that goes away (answered elsewhere, the thread closed) takes its secret with it.
    answering.follow(Some(&q), "");
    answering.follow(None, "");
    answering.follow(Some(&q), "");
    answering.type_secret(&q, "sk-test-456");
    let clears = answering.clears();
    answering.reset();
    assert!(answering.answers.is_empty() && answering.clears() > clears);
}
