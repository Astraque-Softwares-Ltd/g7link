// SPDX-License-Identifier: GPL-3.0-or-later
//! What the host's answers and the PC's state refuse, and what a PC offers.

use std::time::Duration;

use super::*;

// ---- The host's answers (§1.1, §2.6) ----

#[test]
fn the_sessions_state_decides() {
    let cases = [
        (Agent::Claude, Now::Idle, true, Outcome::Sent),
        (Agent::Claude, Now::Idle, false, Outcome::Sent),
        (Agent::Claude, Now::Working, true, Outcome::Sent),
        (Agent::Claude, Now::Working, false, Outcome::Refused(Refused::Busy)),
        (Agent::Claude, Now::NeedsYou, true, Outcome::Refused(Refused::NeedsYou)),
        (Agent::Claude, Now::MayNeedYou, false, Outcome::Refused(Refused::NeedsYou)),
        (Agent::Claude, Now::Ended, true, Outcome::Refused(Refused::Ended)),
        (Agent::Codex, Now::Idle, false, Outcome::Sent),
        (Agent::Codex, Now::Working, false, Outcome::Refused(Refused::Busy)),
        (Agent::Codex, Now::MayNeedYou, false, Outcome::Refused(Refused::NeedsYou)),
    ];
    for (agent, state, exact, expected) in cases {
        let world = World::new();
        world.place_is(Place { agent, state, state_exact: exact, ..place() });
        // Codex, and Claude without its status file, are proven by the
        // title and the screen.
        *world.screen.borrow_mut() = Some(MARK.into());
        assert_eq!(outcome(&world), expected, "{agent:?} {state:?} exact {exact}");
        if expected != Outcome::Sent {
            assert_eq!(world.keys(), NOTHING);
            assert!(!world.activated());
        }
    }
}

#[test]
fn what_the_host_couldnt_place_is_refused() {
    let cases = [
        (Found::Ended, Refused::Ended),
        (Found::Ambiguous, Refused::Ambiguous),
        (Found::Elsewhere, Refused::Place),
    ];
    for (found, reason) in cases {
        let world = World::new();
        world.places(vec![Ok(found.clone())]);
        assert_eq!(outcome(&world), Outcome::Refused(reason), "{found:?}");
        assert_eq!(world.keys(), NOTHING);
    }
    let world = World::new();
    world.places(vec![Ok(Found::Unknown)]);
    assert_eq!(send(&world, &confirmed(), "hi"), Err(Error::NotFound));
    let world = World::new();
    world.places(vec![Err(HostDown)]);
    assert_eq!(send(&world, &confirmed(), "hi"), Err(Error::Internal));
    assert_eq!(answer(&world.pc(), &Replies::default(), PHONE, &check_ask()), Err(Error::Internal));
}

#[test]
fn the_shell_never_gets_it() {
    // The CLI exited or was suspended: a shell is the foreground job.
    let world = World::new();
    world.place_is(Place { foreground: false, ..place() });
    assert_eq!(outcome(&world), Outcome::Refused(Refused::NoProcess));
    assert_eq!(world.keys(), NOTHING);
    // No terminal at all.
    let world = World::new();
    world.place_is(Place { tty: None, ..place() });
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Place));
}

#[test]
fn the_claude_app_is_refused_place() {
    let world = World::new();
    world.place_is(Place { source: Source::DesktopApp, ..place() });
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Place));
    let world = World::new();
    world.place_is(Place { source: Source::Other, ..place() });
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Place));
    assert_eq!(world.keys(), NOTHING);
}

// ---- The PC (§3.1, §3.2) ----

#[test]
fn locked_is_refused_and_unknown_is_locked() {
    for lock in [Some(true), None] {
        let world = World::new();
        world.locked_is(vec![lock]);
        assert_eq!(outcome(&world), Outcome::Refused(Refused::Locked), "{lock:?}");
        assert!(!world.activated(), "never brought forward on the lock screen");
        assert_eq!(world.keys(), NOTHING);
    }
    // Locked between the checks and bringing the window forward.
    let world = World::new();
    world.locked_is(vec![Some(false), Some(true)]);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Locked));
    assert!(!world.activated());
}

#[test]
fn locked_after_the_paste_is_interrupted() {
    let world = World::new();
    world.locked_is(vec![Some(false), Some(false), Some(true)]);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Interrupted));
    assert_eq!(world.keys(), ["paste"], "the chord and no Enter");
    assert_eq!(*world.primary.borrow(), None, "PRIMARY cleared");
}

#[test]
fn someone_at_the_pc_is_in_use() {
    let s = Duration::from_secs;
    for (free, typing) in [(Some(s(3)), false), (None, false), (Some(Duration::ZERO), true)] {
        let world = two_tabs(0);
        world.free.set(free);
        world.typing.set(typing);
        assert_eq!(outcome(&world), Outcome::Refused(Refused::InUse), "{free:?} {typing}");
        assert!(!world.activated());
        assert_eq!(world.keys(), NOTHING);
        assert!(
            world.events(&["mark", "tabs", "read"]).is_empty(),
            "nothing titled or read while someone's there"
        );
    }
}

#[test]
fn in_use_says_how_long_to_wait() {
    let ms = Duration::from_millis;
    let retry = |world: &World| {
        let answer = sent(world);
        assert_eq!(answer.outcome, Outcome::Refused(Refused::InUse));
        assert!(answer.target.is_some());
        answer.retry_ms
    };
    // The rest of the owner's 5 s, and a little more.
    let world = World::new();
    world.free.set(Some(ms(2000)));
    assert_eq!(retry(&world), Some(2100));
    let world = World::new();
    world.free.set(Some(ms(50)));
    assert_eq!(retry(&world), Some(250), "at least 250 ms");
    let world = World::new();
    world.free.set(Some(ms(9000)));
    assert_eq!(retry(&world), Some(5000), "at most 5 s");
    // A phone's input being typed.
    let world = World::new();
    world.typing.set(true);
    assert_eq!(retry(&world), Some(1000));
    // A film in front.
    let world = World::new();
    if let Some(wins) = world.wins.borrow_mut().as_mut() {
        wins[0].fullscreen = true;
    }
    assert_eq!(retry(&world), Some(5000));
    // The desktop doesn't say: waiting won't help.
    let world = World::new();
    world.free.set(None);
    assert_eq!(retry(&world), None);
}

#[test]
fn a_check_with_someone_at_the_pc_is_ready() {
    let busy: [Hook; 4] = [
        Box::new(|w: &World| w.free.set(Some(Duration::from_secs(4)))),
        Box::new(|w: &World| w.free.set(None)),
        Box::new(|w: &World| w.typing.set(true)),
        Box::new(|w: &World| {
            if let Some(wins) = w.wins.borrow_mut().as_mut() {
                wins[0].fullscreen = true;
            }
        }),
    ];
    for (i, make_busy) in busy.iter().enumerate() {
        let world = World::new();
        make_busy(&world);
        let answer = answer(&world.pc(), &Replies::default(), PHONE, &check_ask()).expect("an answer");
        assert_eq!(answer.outcome, Outcome::Ready, "case {i}: a reply would wait");
        assert_eq!(answer.retry_ms, None);
    }
}

#[test]
fn the_confirmation_comes_before_in_use() {
    let world = World::new();
    world.free.set(Some(Duration::from_secs(4)));
    let answer = send(&world, &Replies::default(), "hello").expect("an answer");
    assert_eq!(answer.outcome, Outcome::Refused(Refused::Confirm), "not after a wait");
    assert!(answer.nonce.is_some());
}

#[test]
fn a_fullscreen_window_in_front_is_in_use() {
    let world = World::new();
    if let Some(wins) = world.wins.borrow_mut().as_mut() {
        wins[0].fullscreen = true;
    }
    assert_eq!(outcome(&world), Outcome::Refused(Refused::InUse));
    assert_eq!(world.keys(), NOTHING);
    assert!(!world.activated());

    // The session's own terminal, fullscreen in front, is fine.
    let world = World::new();
    *world.wins.borrow_mut() = Some(vec![Win {
        focused: true,
        fullscreen: true,
        ..win(WINDOW, EMULATOR, "org.gnome.Ptyxis", "claude")
    }]);
    assert_eq!(outcome(&world), Outcome::Sent);
}

#[test]
fn without_the_extension_or_the_keyboard_it_says_setup() {
    let world = World::new();
    world.windows_ready.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Setup));
    let world = World::new();
    *world.wins.borrow_mut() = None;
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Setup));
    let world = World::new();
    world.keys_ready.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Setup));
    assert!(!world.activated());
    let world = World::new();
    world.primary_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Setup));
    assert_eq!(world.keys(), NOTHING);
}

// ---- What the PC offers (`plans/move-and-focus.md` §7.1) ----

#[test]
fn what_a_pc_offers_is_found_by_capability() {
    use g7link_core::{
        agent_move::reply_needs,
        session_move,
        session_reply::{self, needs},
    };
    assert_eq!(Setup::of(false, false, false), Setup::Desktop);
    assert_eq!(Setup::of(false, true, true), Setup::Desktop, "no shell is no window backend");
    assert_eq!(Setup::of(true, false, true), Setup::Extension);
    assert_eq!(Setup::of(true, false, false), Setup::Extension);
    assert_eq!(Setup::of(true, true, false), Setup::Keyboard);
    assert_eq!(Setup::of(true, true, true), Setup::Ready);

    let four = [session_reply::CAP, needs::DESKTOP, needs::EXTENSION, needs::KEYBOARD];
    for (setup, word, need) in [
        (Setup::Ready, session_reply::CAP, None),
        (Setup::Desktop, needs::DESKTOP, Some(needs::DESKTOP)),
        (Setup::Extension, needs::EXTENSION, Some(needs::EXTENSION)),
        (Setup::Keyboard, needs::KEYBOARD, Some(needs::KEYBOARD)),
    ] {
        for host_moves in [false, true] {
            let caps = capabilities(setup, host_moves);
            assert_eq!(caps.iter().filter(|c| four.contains(c)).count(), 1, "{setup:?}: one of the four");
            assert!(caps.contains(&word), "{setup:?}");
            assert_eq!(reply_needs(|c| caps.contains(&c)), need, "{setup:?}: as a phone reads it");
            assert_eq!(
                caps.contains(&session_move::CAP),
                setup == Setup::Ready && host_moves,
                "{setup:?} {host_moves}: a move only beside a reply"
            );
        }
    }
}
