// SPDX-License-Identifier: GPL-3.0-or-later
//! The confirmation and the rate.

use std::time::{Duration, Instant};

use super::*;

// ---- The confirmation (§3.3) ----

#[test]
fn the_first_reply_asks_and_the_nonce_sends_it() {
    let world = World::new();
    let replies = Replies::default();
    let first = send(&world, &replies, "hello").expect("an answer");
    assert_eq!(first.outcome, Outcome::Refused(Refused::Confirm));
    assert!(first.target.is_some());
    let nonce = first.nonce.expect("a nonce");
    assert_eq!(nonce.len(), 32);
    assert!(nonce.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert!(!world.activated(), "nothing is brought forward before the phone confirms");
    assert_eq!(world.keys(), NOTHING);

    // Sent again with the nonce, at once: the rate doesn't stand in the way.
    let again = Ask { confirm: Some(nonce.clone()), ..reply("hello") };
    let second = answer(&world.pc(), &replies, PHONE, &again).expect("an answer");
    assert_eq!(second.outcome, Outcome::Sent);
    assert_eq!(world.keys(), ["paste", "enter"]);
}

#[test]
fn a_wrong_nonce_asks_again() {
    let world = World::new();
    let replies = Replies::default();
    let wrong = Ask { confirm: Some("0".repeat(32)), ..reply("hello") };
    let answer = answer(&world.pc(), &replies, PHONE, &wrong).expect("an answer");
    assert_eq!(answer.outcome, Outcome::Refused(Refused::Confirm));
    assert!(answer.nonce.is_some());
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn a_restarted_terminal_asks_again() {
    let world = World::new();
    let replies = confirmed();
    // The terminal was restarted: another window and a new process.
    *world.wins.borrow_mut() = Some(vec![files_in_front(), win(8, 101, "org.gnome.Ptyxis", "claude")]);
    let mut p = place();
    p.chain[2] = ancestor(101, "ptyxis");
    p.ptys_under = vec![(200, 1), (150, 1), (101, 1)];
    world.place_is(p);
    let answer = send(&world, &replies, "hello").expect("an answer");
    assert_eq!(answer.outcome, Outcome::Refused(Refused::Confirm));
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn the_confirmation_holds_for_the_agent_not_the_window() {
    // The session's tab dragged to another window of the same Ptyxis.
    let world = World::new();
    *world.wins.borrow_mut() = Some(vec![files_in_front(), win(9, EMULATOR, "org.gnome.Ptyxis", "claude")]);
    world.tabbed(vec![(9, vec![tab(TTY, CLAUDE_TITLE)], 0)]);
    let replies = confirmed();
    assert_eq!(send(&world, &replies, "hello").map(|a| a.outcome), Ok(Outcome::Sent));
    assert!(world.log().contains(&"activate 9".to_owned()));

    // The agent restarted in the same terminal (`claude --resume`).
    let world = World::new();
    world.place_is(Place { pid: 301, start_ticks: 3010, ..place() });
    let answer = send(&world, &confirmed(), "hello").expect("an answer");
    assert_eq!(answer.outcome, Outcome::Refused(Refused::Confirm));
    assert!(!world.activated());
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn a_nonce_works_once_for_its_window_and_expires() {
    let bound = Bound {
        phone: PHONE.into(),
        session: SESSION.into(),
        agent: 300,
        agent_start: 3000,
        emulator: EMULATOR,
        emulator_start: 1000,
    };
    let t0 = Instant::now();
    let mut ledger = Ledger::default();
    let nonce = ledger.mint(bound.clone(), t0);
    assert!(ledger.holds(PHONE, SESSION, &nonce, t0));
    assert!(!ledger.holds("phone-b", SESSION, &nonce, t0), "another phone's");
    assert!(ledger.redeem(&nonce, &bound, t0));
    assert!(!ledger.redeem(&nonce, &bound, t0), "once");
    assert!(ledger.is_confirmed(&bound, t0));
    assert!(ledger.is_confirmed(&bound, t0 + Duration::from_secs(23 * 3600)));
    assert!(!ledger.is_confirmed(&bound, t0 + Duration::from_secs(24 * 3600)), "a day");

    let mut ledger = Ledger::default();
    let nonce = ledger.mint(bound.clone(), t0);
    assert!(!ledger.redeem(&nonce, &bound, t0 + Duration::from_secs(121)), "two minutes");

    for other in [
        Bound { phone: "phone-b".into(), ..bound.clone() },
        Bound { session: "sc9".into(), ..bound.clone() },
        Bound { agent: 301, ..bound.clone() },
        Bound { agent_start: 3001, ..bound.clone() },
        Bound { emulator_start: 1001, ..bound.clone() },
    ] {
        let mut ledger = Ledger::default();
        let nonce = ledger.mint(bound.clone(), t0);
        assert!(!ledger.redeem(&nonce, &other, t0), "{other:?}");
        assert!(!ledger.redeem(&nonce, &bound, t0), "spent even when it didn't match");
    }

    let mut ledger = Ledger::default();
    let nonces: Vec<String> = (0..40).map(|_| ledger.mint(bound.clone(), t0)).collect();
    assert!(!ledger.holds(PHONE, SESSION, &nonces[0], t0), "the oldest go first");
    assert!(ledger.holds(PHONE, SESSION, &nonces[39], t0));
}

// ---- Rate (§3.5) ----

#[test]
fn one_attempt_a_second_is_looked_at() {
    let t0 = Instant::now();
    let mut ledger = Ledger::default();
    assert_eq!(ledger.attempt(PHONE, SESSION, t0, false), Ok(()));
    let at = t0 + Duration::from_millis(400);
    assert_eq!(ledger.attempt(PHONE, SESSION, at, false), Err(Duration::from_millis(600)));
    assert_eq!(ledger.attempt(PHONE, SESSION, at, true), Ok(()), "a confirmed send");
    assert_eq!(ledger.attempt("phone-b", SESSION, at, false), Ok(()), "each phone its own");
    assert_eq!(ledger.attempt(PHONE, SESSION, t0 + Duration::from_millis(1500), false), Ok(()));
}

#[test]
fn entered_replies_are_paced_per_session_minute_and_hour() {
    let t0 = Instant::now();
    let ms = |n: u64| t0 + Duration::from_millis(n);
    let mut ledger = Ledger::default();
    ledger.entered(PHONE, SESSION, t0);
    assert_eq!(ledger.attempt(PHONE, SESSION, ms(1200), false), Err(Duration::from_millis(1800)));
    assert_eq!(ledger.attempt(PHONE, "sc9", ms(2400), false), Ok(()), "another session");
    assert_eq!(ledger.attempt(PHONE, SESSION, ms(3600), false), Ok(()));

    // Six a minute, whatever the session.
    let mut ledger = Ledger::default();
    for i in 0..6 {
        ledger.entered(PHONE, &format!("sc{i}"), ms(i * 4000));
    }
    let at = ms(30_000);
    assert_eq!(ledger.attempt(PHONE, "sc7", at, false), Err(Duration::from_secs(30)));
    assert_eq!(ledger.attempt(PHONE, "sc7", ms(60_000), false), Ok(()));

    // Sixty an hour.
    let mut ledger = Ledger::default();
    for i in 0..60 {
        ledger.entered(PHONE, &format!("sc{i}"), ms(i * 50_000));
    }
    let wait = ledger.attempt(PHONE, "sc99", ms(59 * 50_000 + 20_000), false).expect_err("the hour");
    assert_eq!(wait, Duration::from_secs(3600) - Duration::from_millis(59 * 50_000 + 20_000));
    assert_eq!(wait_ms(wait), 60_000, "retry_ms is at most a minute");
}

#[test]
fn refusals_dont_count_but_entered_replies_do() {
    let world = World::new();
    let replies = confirmed();
    world.free.set(Some(Duration::from_secs(3)));
    assert_eq!(send(&world, &replies, "hi").map(|a| a.outcome), Ok(Outcome::Refused(Refused::InUse)));
    assert!(replies.ledger().phones.iter().all(|(_, pace)| pace.entered.is_empty()));

    let world = World::new();
    world.locked_is(vec![Some(false), Some(false), Some(true)]);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Interrupted));
    let world = World::new();
    let replies = confirmed();
    assert_eq!(send(&world, &replies, "hi").map(|a| a.outcome), Ok(Outcome::Sent));
    let entered = replies.ledger().phones.iter().map(|(_, pace)| pace.entered.len()).sum::<usize>();
    assert_eq!(entered, 1);
}

#[test]
fn a_second_reply_at_once_is_refused_rate() {
    let world = World::new();
    let replies = confirmed();
    assert_eq!(send(&world, &replies, "one").map(|a| a.outcome), Ok(Outcome::Sent));
    let second = send(&world, &replies, "two").expect("an answer");
    assert_eq!(second.outcome, Outcome::Refused(Refused::Rate));
    assert!(second.retry_ms.is_some());
    assert_eq!(world.keys(), ["paste", "enter"], "only the first");
}

#[test]
fn one_reply_at_a_time_on_the_pc() {
    let world = World::new();
    let replies = confirmed();
    let _entering = replies.entering.lock().expect("the lock");
    assert_eq!(send(&world, &replies, "hi"), Err(Error::Busy));
    assert!(world.log().is_empty());
}
