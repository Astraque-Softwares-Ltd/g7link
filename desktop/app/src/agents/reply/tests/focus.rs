// SPDX-License-Identifier: GPL-3.0-or-later
//! During the entry, and giving the focus back.

use std::time::Duration;

use super::*;

// ---- During the entry (§2.4 steps 7 to 9) ----

#[test]
fn focus_lost_before_the_paste_types_nothing() {
    let world = World::new();
    *world.after_primary.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)));
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Focus));
    assert_eq!(world.keys(), NOTHING);
    assert_eq!(*world.primary.borrow(), None, "PRIMARY cleared");
}

#[test]
fn focus_lost_between_the_paste_and_enter_is_interrupted() {
    let world = World::new();
    *world.after_paste.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)));
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Interrupted));
    assert_eq!(world.keys(), ["paste"]);
    assert_eq!(*world.primary.borrow(), None);
}

#[test]
fn a_question_after_the_paste_never_gets_enter() {
    let world = World::new();
    world.places(vec![
        Ok(Found::Place(place())),
        Ok(Found::Place(place())),
        Ok(Found::Place(Place { state: Now::NeedsYou, ..place() })),
    ]);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Interrupted));
    assert_eq!(world.keys(), ["paste"]);
}

#[test]
fn the_process_gone_after_the_paste_is_interrupted() {
    for after in [
        Ok(Found::Ended),
        Ok(Found::Place(Place { start_ticks: 9999, ..place() })),
        Ok(Found::Place(Place { tty: Some(OTHER_TTY), ..place() })),
        Ok(Found::Place(Place { foreground: false, ..place() })),
        Err(HostDown),
    ] {
        let world = World::new();
        world.places(vec![Ok(Found::Place(place())), Ok(Found::Place(place())), after.clone()]);
        assert_eq!(outcome(&world), Outcome::Failed(Failed::Interrupted), "{after:?}");
        assert_eq!(world.keys(), ["paste"]);
    }
}

#[test]
fn a_key_that_cant_be_pressed_is_failed_input() {
    let world = World::new();
    world.paste_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Input));
    assert_eq!(world.keys(), ["paste"]);
    assert_eq!(*world.primary.borrow(), None);

    let world = World::new();
    world.enter_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Input));
    assert_eq!(world.keys(), ["paste", "enter"]);
}

#[test]
fn primary_is_left_alone_once_its_not_ours() {
    let world = World::new();
    // The owner selected something while it was pasted.
    *world.after_paste.borrow_mut() =
        Some(Box::new(|w: &World| *w.primary.borrow_mut() = Some("selected by hand".into())));
    assert_eq!(outcome(&world), Outcome::Sent);
    assert_eq!(world.primary.borrow().as_deref(), Some("selected by hand"));
}

// ---- Giving the focus back (`plans/move-and-focus.md` §3) ----

/// The file manager, which had the focus before the reply.
const BEFORE: u64 = 1;

/// What happened after Enter.
fn after_enter(world: &World) -> Vec<String> {
    let log = world.log();
    let at = log.iter().rposition(|e| e == "enter").expect("Enter was pressed");
    log[at + 1..].to_vec()
}

fn focused(world: &World) -> Option<u64> {
    world.list().unwrap_or_default().iter().find(|w| w.focused).map(|w| w.id)
}

#[test]
fn after_a_reply_the_focus_goes_back_to_the_window_that_had_it() {
    let world = World::new();
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(after_enter(&world), ["clear", "wait 300", "activate 1"], "300 ms after Enter");
    assert_eq!(answer.trail.back, "given");
    assert_eq!(focused(&world), Some(BEFORE));

    // With a title: put back first, then the focus.
    let world = two_tabs(0);
    let answer = sent(&world);
    assert_eq!(answer.trail.back, "given");
    assert_eq!(after_enter(&world), ["clear", "unmark", "wait 300", "activate 1"]);
    assert_eq!(world.selected(WINDOW), 1, "the terminal stays on the session's tab behind it");
}

#[test]
fn nothing_is_given_back_when_nothing_else_had_the_focus() {
    // Nothing focused before (the desktop, the overview, the launcher).
    let world = World::new();
    world.focus(0);
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(world.events(&["activate", "wait"]), ["activate 7", "wait 250"]);
    assert_eq!(answer.trail.back, "");
    // The terminal itself had it.
    let world = World::new();
    world.focus(WINDOW);
    let answer = sent(&world);
    assert_eq!(world.events(&["activate", "wait"]), ["activate 7", "wait 250"]);
    assert_eq!(answer.trail.back, "");
}

#[test]
fn a_window_that_went_meanwhile_is_never_activated() {
    let replaced: [(&str, Hook); 3] = [
        (
            "closed",
            Box::new(|w: &World| w.wins.borrow_mut().as_mut().expect("windows").retain(|w| w.id != BEFORE)),
        ),
        (
            "its id another app's window",
            Box::new(|w: &World| {
                for win in
                    w.wins.borrow_mut().as_mut().expect("windows").iter_mut().filter(|w| w.id == BEFORE)
                {
                    win.pid = 51;
                }
            }),
        ),
        (
            "another class",
            Box::new(|w: &World| {
                for win in
                    w.wins.borrow_mut().as_mut().expect("windows").iter_mut().filter(|w| w.id == BEFORE)
                {
                    win.class = "org.example.Other".into();
                }
            }),
        ),
    ];
    for (case, change) in replaced {
        let world = World::new();
        *world.after_paste.borrow_mut() = Some(change);
        let answer = sent(&world);
        assert_eq!(answer.outcome, Outcome::Sent, "{case}");
        assert_eq!(answer.trail.back, "gone", "{case}");
        assert_eq!(world.events(&["activate"]), ["activate 7"], "{case}");
    }
}

#[test]
fn locked_or_logind_silent_after_enter_gives_nothing_back() {
    for lock in [Some(true), None] {
        let world = World::new();
        world.locked_is(vec![Some(false), Some(false), Some(false), lock]);
        let answer = sent(&world);
        assert_eq!(answer.outcome, Outcome::Sent, "{lock:?}");
        assert_eq!(answer.trail.back, "kept", "{lock:?}");
        assert_eq!(world.events(&["activate"]), ["activate 7"], "{lock:?}");
    }
}

#[test]
fn someone_at_the_pc_since_the_reply_began_keeps_the_terminal() {
    // Each case's hooks: before the keys, and after the paste.
    type Hooks = (Option<Hook>, Option<Hook>);
    type Case = (&'static str, fn() -> Hooks);
    let cases: [Case; 4] = [
        ("touched after the paste", || {
            (None, Some(Box::new(|w: &World| w.free.set(Some(Duration::from_secs(4))))))
        }),
        ("a phone typing", || (None, Some(Box::new(|w: &World| w.typing.set(true))))),
        ("the desktop stopped saying", || (None, Some(Box::new(|w: &World| w.free.set(None))))),
        ("touched before the keys, then only G7's own", || {
            (
                Some(Box::new(|w: &World| w.free.set(Some(Duration::from_secs(4))))),
                Some(Box::new(|w: &World| w.free.set(Some(Duration::ZERO)))),
            )
        }),
    ];
    for (case, hooks) in cases {
        let world = World::new();
        let (before_keys, after_paste) = hooks();
        *world.after_primary.borrow_mut() = before_keys;
        *world.after_paste.borrow_mut() = after_paste;
        let answer = sent(&world);
        assert_eq!(answer.outcome, Outcome::Sent, "{case}");
        assert_eq!(answer.trail.back, "kept", "{case}");
        assert_eq!(world.events(&["activate"]), ["activate 7"], "{case}");
        assert_eq!(focused(&world), Some(WINDOW), "{case}");
    }
}

#[test]
fn a_focus_moved_meanwhile_stays_where_it_went() {
    let world = World::new();
    if let Some(wins) = world.wins.borrow_mut().as_mut() {
        wins.push(win(3, 60, "org.gnome.TextEditor", "notes"));
    }
    *world.after_enter.borrow_mut() = Some(Box::new(|w: &World| w.focus(3)));
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(answer.trail.back, "kept");
    assert_eq!(world.events(&["activate"]), ["activate 7"]);
    assert_eq!(focused(&world), Some(3));
}

#[test]
fn text_that_may_sit_in_the_box_keeps_the_terminal_in_front() {
    // A question came between the paste and Enter.
    let world = World::new();
    world.places(vec![
        Ok(Found::Place(place())),
        Ok(Found::Place(place())),
        Ok(Found::Place(Place { state: Now::NeedsYou, ..place() })),
    ]);
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Failed(Failed::Interrupted));
    assert_eq!(answer.trail.back, "kept");
    assert_eq!(world.events(&["activate", "wait"]), ["activate 7", "wait 250"], "no wait, no activate");
    // Enter couldn't be pressed.
    let world = World::new();
    world.enter_ok.set(false);
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Failed(Failed::Input));
    assert_eq!(answer.trail.back, "kept");
    assert_eq!(world.events(&["activate"]), ["activate 7"]);
}

#[test]
fn a_refusal_after_the_terminal_came_forward_gives_the_focus_back_at_once() {
    let cases: [(&str, World, Outcome); 3] = [
        (
            "locked at the gate, unlocked again",
            {
                let w = two_tabs(0);
                w.locked_is(vec![Some(false), Some(false), Some(true), Some(false)]);
                w
            },
            Outcome::Refused(Refused::Locked),
        ),
        (
            "PRIMARY refused",
            {
                let w = World::new();
                w.primary_ok.set(false);
                w
            },
            Outcome::Refused(Refused::Setup),
        ),
        (
            "another process before the paste",
            {
                let w = World::new();
                w.places(vec![Ok(Found::Place(place())), Ok(Found::Ended)]);
                w
            },
            Outcome::Refused(Refused::NoProcess),
        ),
    ];
    for (case, world, expected) in cases {
        let answer = sent(&world);
        assert_eq!(answer.outcome, expected, "{case}");
        assert_eq!(answer.trail.back, "given", "{case}");
        assert_eq!(world.keys(), NOTHING, "{case}");
        assert!(!world.log().contains(&"wait 300".to_owned()), "{case}: nothing was typed to wait for");
        assert_eq!(world.log().last().map(String::as_str), Some("activate 1"), "{case}");
    }
}

#[test]
fn a_terminal_that_was_minimized_is_minimized_again_once_the_focus_is_back() {
    let minimized = || {
        let world = World::new();
        if let Some(wins) = world.wins.borrow_mut().as_mut() {
            wins[1].minimized = true;
        }
        world
    };
    let world = minimized();
    assert_eq!(sent(&world).trail.back, "given");
    assert_eq!(after_enter(&world), ["clear", "wait 300", "activate 1", "minimize 7"]);

    // The focus didn't arrive: the terminal stays as it is, nothing is tried again.
    let world = minimized();
    world.stuck.borrow_mut().push(BEFORE);
    assert_eq!(sent(&world).trail.back, "failed");
    let after = after_enter(&world);
    assert_eq!(after.iter().filter(|e| e.starts_with("activate")).count(), 1);
    assert_eq!(after.iter().filter(|e| *e == "wait 50").count(), 10, "half a second");
    assert!(!after.iter().any(|e| e.starts_with("minimize")));

    // A terminal that wasn't minimized isn't minimized.
    let world = World::new();
    sent(&world);
    assert!(!world.log().iter().any(|e| e.starts_with("minimize")));
}

#[test]
fn a_window_on_another_workspace_is_left_alone() {
    for workspace in [Some(1), Some(-1), None] {
        let world = World::new();
        if let Some(wins) = world.wins.borrow_mut().as_mut() {
            wins[0].workspace = workspace;
        }
        let answer = sent(&world);
        assert_eq!(answer.outcome, Outcome::Sent, "{workspace:?}");
        assert_eq!(answer.trail.back, "kept", "{workspace:?}");
        assert_eq!(world.events(&["activate"]), ["activate 7"], "{workspace:?}");
    }
}
