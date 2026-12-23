// SPDX-License-Identifier: GPL-3.0-or-later
//! The way through: a reply that goes in, a check that enters nothing, and
//! the text as it is cleaned.

use super::*;

// ---- The way through ----

#[test]
fn a_reply_is_pasted_from_primary_and_entered() {
    let world = World::new();
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(
        answer.target,
        Some(Target {
            app: "Terminal".into(),
            agent: "Claude".into(),
            folder: "g7linux".into(),
            kind: "terminal"
        })
    );
    assert_eq!(answer.emulator.as_deref(), Some("ptyxis"));
    // One window, one terminal: no title is written and no screen is read.
    assert_eq!(
        world.log(),
        [
            "place",
            "activate 7",
            "place",
            "primary",
            "paste",
            "wait 250",
            "place",
            "enter",
            "clear",
            "wait 300",
            "activate 1"
        ],
        "the same process before the paste; PRIMARY set before the chord and cleared after Enter; \
         then the focus back to the file manager"
    );
    assert_eq!(*world.primary.borrow(), None);
    assert_eq!(answer.trail, Trail { proof: "structural", tab: "", steps: 0, back: "given" });
}

#[test]
fn the_desktop_entry_names_the_app_or_the_table_does() {
    let world = World::new();
    *world.app.borrow_mut() = None;
    assert_eq!(sent(&world).target.map(|t| t.app), Some("Ptyxis".into()));
    let world = World::new();
    let mut p = place();
    p.folder = "/home/me/src/g7linux/".into();
    world.place_is(p);
    assert_eq!(sent(&world).target.map(|t| t.folder), Some("g7linux".into()), "never a path");
}

#[test]
fn waits_for_the_window_to_come_forward() {
    let world = World::new();
    world.activate_focuses.set(false);
    world.focus_after_waits.set(Some(3));
    assert_eq!(outcome(&world), Outcome::Sent);
    let log = world.log();
    let before_paste = log.iter().take_while(|e| *e != "paste").filter(|e| *e == "wait 50").count();
    assert_eq!(before_paste, 3);
}

#[test]
fn a_window_that_doesnt_come_forward_types_nothing() {
    let world = World::new();
    world.activate_focuses.set(false);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Focus));
    assert_eq!(world.keys(), NOTHING);
    let waits = world.log().iter().filter(|e| *e == "wait 50").count();
    assert_eq!(waits, 20, "a second, looked at every 50 ms");
    assert!(!world.log().contains(&"primary".to_owned()));

    let world = World::new();
    world.activate_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Focus));
    assert_eq!(world.keys(), NOTHING);
}

// ---- Checks ----

#[test]
fn a_check_enters_nothing_and_says_where() {
    let world = World::new();
    let answer = answer(&world.pc(), &Replies::default(), PHONE, &check_ask()).expect("an answer");
    assert_eq!(answer.outcome, Outcome::Ready);
    assert_eq!(answer.target.map(|t| t.agent), Some("Claude".into()));
    assert_eq!(answer.nonce, None, "a check asks for no confirmation");
    assert!(!world.activated());
    assert_eq!(world.keys(), NOTHING);
    assert!(!world.log().contains(&"primary".to_owned()));

    let world = World::new();
    world.locked_is(vec![Some(true)]);
    let answer =
        super::super::answer(&world.pc(), &Replies::default(), PHONE, &check_ask()).expect("an answer");
    assert_eq!(answer.outcome, Outcome::Refused(Refused::Locked));
}

#[test]
fn checks_are_held_to_two_a_second() {
    let world = World::new();
    let replies = Replies::default();
    for _ in 0..2 {
        let ok = answer(&world.pc(), &replies, PHONE, &check_ask()).expect("an answer");
        assert_eq!(ok.outcome, Outcome::Ready);
    }
    let third = answer(&world.pc(), &replies, PHONE, &check_ask()).expect("an answer");
    assert_eq!(third.outcome, Outcome::Refused(Refused::Rate));
    assert!(third.retry_ms.is_some_and(|ms| (1..=1000).contains(&ms)));
    // Another phone has its own.
    let other = answer(&world.pc(), &replies, "phone-b", &check_ask()).expect("an answer");
    assert_eq!(other.outcome, Outcome::Ready);
}

#[test]
fn text_and_check_go_one_at_a_time() {
    let world = World::new();
    let both = Ask { check: true, ..reply("hi") };
    assert_eq!(answer(&world.pc(), &Replies::default(), PHONE, &both), Err(Error::BadMessage));
    let neither = Ask { text: None, ..reply("hi") };
    assert_eq!(answer(&world.pc(), &Replies::default(), PHONE, &neither), Err(Error::BadMessage));
    assert!(world.log().is_empty());
}

// ---- The text (§2.5) ----

#[test]
fn the_text_is_cleaned_for_a_terminal() {
    assert_eq!(clean("one\r\ntwo\rthree\tfour  \n\n"), Ok(Ok("one\ntwo\nthree    four".into())));
    assert_eq!(clean("  indented"), Ok(Ok("  indented".into())));
    assert_eq!(clean("é".repeat(4096).as_str()), Ok(Ok("é".repeat(4096))));
    assert_eq!(clean(""), Err(Error::BadMessage));
    assert_eq!(clean(" \n\t "), Err(Error::BadMessage));
    assert_eq!(clean(&"a".repeat(MAX_TEXT + 1)), Err(Error::BadMessage));
    assert_eq!(
        clean(&"\t".repeat(MAX_TEXT / 4 + 1).replace('\t', "a\t")),
        Err(Error::BadMessage),
        "after tabs"
    );
}

#[test]
fn nothing_can_end_the_paste_or_reorder_the_text() {
    for bad in [
        "stop\x1b[201~rm -rf ~",
        "bell\x07",
        "nul\0",
        "del\x7f",
        "c1\u{9b}201~",
        "rtl\u{202E}txt",
        "iso\u{2067}",
    ] {
        assert_eq!(clean(bad), Err(Error::BadMessage), "{bad:?}");
    }
    let world = World::new();
    assert_eq!(send(&world, &confirmed(), "x\x1b[201~\ny"), Err(Error::BadMessage));
    assert!(world.log().is_empty());
}

#[test]
fn commands_are_refused_text() {
    for command in ["!rm -rf ~", "/clear", "  !ls", "\n/model"] {
        assert_eq!(clean(command), Ok(Err(Refused::Text)), "{command:?}");
        let world = World::new();
        assert_eq!(
            send(&world, &confirmed(), command).map(|a| a.outcome),
            Ok(Outcome::Refused(Refused::Text))
        );
        assert!(world.log().is_empty(), "nothing is asked of the PC");
    }
    assert_eq!(clean("what does /clear do?"), Ok(Ok("what does /clear do?".into())));
}

#[test]
fn the_requests_debug_shows_no_text() {
    let shown = format!("{:?}", reply("my secret plan"));
    assert!(!shown.contains("secret"), "{shown}");
    assert!(shown.contains("14"));
    let shown = format!("{:?}", place());
    assert!(!shown.contains(MARK), "{shown}");

    // The title G7 wrote is in no answer.
    let world = two_tabs(0);
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    let written = world.written.borrow().clone();
    assert_eq!(written.len(), 1);
    assert!(written[0].starts_with("G7 ") && written[0].len() == 19, "G7 and 16 hex digits");
    let shown = format!("{answer:?}");
    assert!(!shown.contains(&written[0][3..]), "{shown}");
}
