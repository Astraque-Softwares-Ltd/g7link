// SPDX-License-Identifier: GPL-3.0-or-later
//! The title and the tabs.

use std::time::Duration;

use super::*;

// ---- The title and the tabs (`plans/reply-tabs-idle.md` §2, §3) ----

#[test]
fn a_new_session_in_the_tab_in_front_is_proven_by_its_title() {
    // Brand new: no text to prove it with, Claude by its status file.
    let world = two_tabs(1);
    world.place_is(Place { marks: Vec::new(), ptys_under: vec![(EMULATOR, 2)], ..place() });
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(
        world.events(&["mark", "unmark", "select", "back", "paste", "enter"]),
        ["mark", "paste", "enter", "unmark"]
    );
    assert_eq!(answer.trail, Trail { proof: "title", tab: "front", steps: 0, back: "given" });
    assert!(!world.log().contains(&"read".to_owned()), "no screen is read");
    assert_eq!(world.title_of(TTY), CLAUDE_TITLE, "the title is put back");
}

#[test]
fn a_session_in_a_background_tab_is_switched_to() {
    let world = two_tabs(0);
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(
        world.events(&["mark", "tabs", "activate", "select", "back", "paste", "enter", "unmark"]),
        ["mark", "tabs", "activate 7", "select", "paste", "enter", "unmark", "activate 1"],
        "found by its title, its window forward, its tab selected, then the keys, then the focus back"
    );
    assert_eq!(answer.trail, Trail { proof: "title", tab: "switched", steps: 1, back: "given" });
    assert_eq!(world.selected(WINDOW), 1, "the terminal stays on the session's tab");
    assert_eq!(world.title_of(TTY), CLAUDE_TITLE);
}

#[test]
fn an_ended_sessions_old_tab_never_gets_the_reply() {
    // §1.4: the tab in front shows the session's text from before it ended
    // there; the session runs on in the tab behind it, on another pty.
    let world = two_tabs(0);
    world.tabbed(vec![(WINDOW, vec![tab(OTHER_TTY, CLAUDE_TITLE), tab(TTY, CLAUDE_TITLE)], 0)]);
    *world.screen.borrow_mut() = Some(MARK.into());
    assert_eq!(outcome(&world), Outcome::Sent);
    assert_eq!(world.events(&["select", "paste", "enter"]), ["select", "paste", "enter"]);
    assert_eq!(world.selected(WINDOW), 1);

    // The tab can't be selected: nothing typed anywhere.
    let world = two_tabs(0);
    world.tabbed(vec![(WINDOW, vec![tab(OTHER_TTY, CLAUDE_TITLE), tab(TTY, CLAUDE_TITLE)], 0)]);
    *world.screen.borrow_mut() = Some(MARK.into());
    world.select_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Tab));
    assert_eq!(world.keys(), NOTHING);
    assert!(!world.log().contains(&"primary".to_owned()));
}

#[test]
fn a_tab_that_cant_be_brought_forward_is_tab() {
    let world = two_tabs(0);
    world.select_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Tab));
    assert!(world.activated(), "the window stays in front");
    assert_eq!(world.keys(), NOTHING);
    assert_eq!(world.selected(WINDOW), 0);

    // More tabs than G7 steps through: nothing is selected.
    let world = two_tabs(0);
    let mut tabs: Vec<Tab> = (0..17).map(|i| tab(OTHER_TTY + 1 + i, "bash")).collect();
    tabs[16] = tab(TTY, CLAUDE_TITLE);
    world.tabbed(vec![(WINDOW, tabs, 0)]);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Tab));
    assert!(!world.log().contains(&"select".to_owned()));
    assert_eq!(world.keys(), NOTHING);

    // Selected, but the window never shows the title.
    let world = two_tabs(0);
    *world.after_select.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)));
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Tab));
    assert_eq!(world.keys(), NOTHING);
    assert_eq!(world.count("back 0"), 1);
}

#[test]
fn a_title_that_never_shows_is_unproven() {
    // A tab with a fixed title ("Set Title"): a second title, then no.
    let world = two_tabs(0);
    world.title_shows.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Unproven));
    assert_eq!(world.events(&["mark", "unmark"]), ["mark", "unmark", "mark", "unmark"]);
    assert_eq!(world.keys(), NOTHING);
    assert!(!world.activated());
    let written = world.written.borrow().clone();
    assert_ne!(written[0], written[1], "a new title the second time");

    // Tabs that can't be read are no proof either.
    let world = two_tabs(0);
    world.tabs_readable.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Unproven));
    assert_eq!(world.count("unmark"), 2);
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn a_terminal_that_cant_be_titled_is_unproven() {
    let world = two_tabs(1);
    world.title_ok.set(false);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Unproven));
    assert_eq!(world.events(&["mark", "unmark"]), ["mark"], "nothing to put back");
    assert_eq!(world.keys(), NOTHING);
    assert!(!world.activated());
}

#[test]
fn of_several_windows_the_one_whose_tab_has_the_title() {
    let two = |first: &str, second: &str| {
        let world = World::new();
        *world.wins.borrow_mut() = Some(vec![
            files_in_front(),
            win(WINDOW, EMULATOR, "org.gnome.Ptyxis", ""),
            win(8, EMULATOR, "org.gnome.Ptyxis", ""),
        ]);
        world.tabbed(vec![
            (WINDOW, vec![tab(THIRD_TTY, first)], 0),
            (8, vec![tab(OTHER_TTY, second), tab(TTY, CLAUDE_TITLE)], 0),
        ]);
        let mut p = place();
        p.ptys_under = vec![(EMULATOR, 3)];
        world.place_is(p);
        world
    };

    // In a background tab of the second window: that window, then the tab.
    let world = two("build", "notes");
    assert_eq!(outcome(&world), Outcome::Sent);
    assert!(world.log().contains(&"activate 8".to_owned()));
    assert!(!world.log().contains(&"activate 7".to_owned()));
    assert_eq!(world.selected(8), 1);

    // Two windows with the same title: G7 can't tell which holds the tab.
    let world = two("notes", "notes");
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Ambiguous));
    assert!(!world.activated(), "G7 never cycles through windows to look");
    assert_eq!(world.keys(), NOTHING);
    assert_eq!(world.count("unmark"), 1);

    // The title on two windows at once: ambiguous.
    let world = two("build", "notes");
    world.tabbed(vec![(WINDOW, vec![tab(TTY, CLAUDE_TITLE)], 0), (8, vec![tab(TTY, CLAUDE_TITLE)], 0)]);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Ambiguous));
    assert!(!world.activated());
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn a_switch_then_a_refusal_goes_back_once() {
    let cases: [(&str, Hook, Outcome); 3] = [
        (
            "locked at the gate",
            Box::new(|w: &World| w.locked_is(vec![Some(false), Some(false), Some(true)])),
            Outcome::Refused(Refused::Locked),
        ),
        ("PRIMARY refused", Box::new(|w: &World| w.primary_ok.set(false)), Outcome::Refused(Refused::Setup)),
        (
            "focus lost before the paste",
            Box::new(|w: &World| *w.after_primary.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)))),
            Outcome::Failed(Failed::Focus),
        ),
    ];
    for (case, setup, expected) in cases {
        let world = two_tabs(0);
        setup(&world);
        assert_eq!(outcome(&world), expected, "{case}");
        assert_eq!(world.keys(), NOTHING, "{case}");
        assert_eq!(world.events(&["select", "back"]), ["select", "back 0"], "{case}");
        assert_eq!(world.selected(WINDOW), 0, "{case}: the tab that was in front");
        assert_eq!(world.events(&["back", "unmark"]), ["back 0", "unmark"], "{case}: back while titled");
    }

    // After the paste, the pasted text stays in view.
    let world = two_tabs(0);
    *world.after_paste.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)));
    assert_eq!(outcome(&world), Outcome::Failed(Failed::Interrupted));
    assert_eq!(world.keys(), ["paste"]);
    assert!(world.events(&["back"]).is_empty());
    assert_eq!(world.selected(WINDOW), 1);
}

#[test]
fn another_process_on_the_terminal_before_the_paste_is_no_process() {
    for again in [
        Place { tty: Some(OTHER_TTY), ..tabs_place() },
        Place { pid: 301, ..tabs_place() },
        Place { start_ticks: 9999, ..tabs_place() },
    ] {
        let world = two_tabs(0);
        world.places(vec![Ok(Found::Place(tabs_place())), Ok(Found::Place(again.clone()))]);
        assert_eq!(outcome(&world), Outcome::Refused(Refused::NoProcess), "{again:?}");
        assert_eq!(world.keys(), NOTHING);
        assert!(!world.log().contains(&"primary".to_owned()));
        assert_eq!(world.count("back 0"), 1);
    }
    // The structural proof looks too.
    let world = World::new();
    world.places(vec![Ok(Found::Place(place())), Ok(Found::Ended)]);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::NoProcess));
    assert_eq!(world.keys(), NOTHING);
    // The same process, now asking a question: its own reason.
    let world = two_tabs(1);
    world.places(vec![
        Ok(Found::Place(tabs_place())),
        Ok(Found::Place(Place { state: Now::NeedsYou, ..tabs_place() })),
    ]);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::NeedsYou));
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn the_title_is_put_back_on_every_way_out() {
    let cases: [(&str, Hook); 15] = [
        ("sent", Box::new(|_: &World| {})),
        ("tab not selected", Box::new(|w: &World| w.select_ok.set(false))),
        ("window doesn't come forward", Box::new(|w: &World| w.activate_focuses.set(false))),
        ("window can't be activated", Box::new(|w: &World| w.activate_ok.set(false))),
        ("locked at the gate", Box::new(|w: &World| w.locked_is(vec![Some(false), Some(false), Some(true)]))),
        ("PRIMARY refused", Box::new(|w: &World| w.primary_ok.set(false))),
        (
            "focus lost before the paste",
            Box::new(|w: &World| *w.after_primary.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)))),
        ),
        (
            "focus lost after the paste",
            Box::new(|w: &World| *w.after_paste.borrow_mut() = Some(Box::new(|w: &World| w.focus(1)))),
        ),
        ("paste failed", Box::new(|w: &World| w.paste_ok.set(false))),
        ("enter failed", Box::new(|w: &World| w.enter_ok.set(false))),
        (
            "locked after the paste",
            Box::new(|w: &World| w.locked_is(vec![Some(false), Some(false), Some(false), Some(true)])),
        ),
        (
            "process changed",
            Box::new(|w: &World| w.places(vec![Ok(Found::Place(tabs_place())), Ok(Found::Ended)])),
        ),
        (
            "codex without its text",
            Box::new(|w: &World| {
                w.place_is(Place { agent: Agent::Codex, state_exact: false, ..tabs_place() })
            }),
        ),
        ("fixed title", Box::new(|w: &World| w.title_shows.set(false))),
        (
            "too slow",
            Box::new(|w: &World| {
                *w.after_select.borrow_mut() = Some(Box::new(|w: &World| w.pass(Duration::from_secs(7))))
            }),
        ),
    ];
    for (case, setup) in cases {
        for selected in [0, 1] {
            let world = two_tabs(selected);
            setup(&world);
            let _ = sent(&world);
            let titles = world.events(&["mark", "unmark"]);
            assert!(!titles.is_empty(), "{case}");
            assert_eq!(titles.last().map(String::as_str), Some("unmark"), "{case} {selected}");
            assert_eq!(world.count("mark"), world.count("unmark"), "{case} {selected}");
            assert_eq!(world.title_of(TTY), CLAUDE_TITLE, "{case} {selected}");
        }
    }
}

#[test]
fn past_the_deadline_it_refuses_the_step_its_in() {
    // Selecting the tab took too long.
    let world = two_tabs(0);
    *world.after_select.borrow_mut() = Some(Box::new(|w: &World| w.pass(Duration::from_secs(7))));
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Tab));
    assert_eq!(world.keys(), NOTHING);
    assert_eq!(world.count("back 0"), 1);

    // The title step ran past it: no second title is tried.
    let world = two_tabs(0);
    world.title_shows.set(false);
    *world.after_mark.borrow_mut() = Some(Box::new(|w: &World| w.pass(Duration::from_secs(7))));
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Unproven));
    assert_eq!(world.events(&["mark", "unmark"]), ["mark", "unmark"]);
    assert!(!world.log().contains(&"tabs".to_owned()), "no tabs are looked at past it");
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn a_check_titles_reads_and_selects_nothing() {
    let worlds: [(&str, World); 7] = [
        ("one window", World::new()),
        ("its tab in front", two_tabs(1)),
        ("its tab behind", two_tabs(0)),
        ("a fixed title", {
            let w = two_tabs(0);
            w.title_shows.set(false);
            w
        }),
        ("codex", {
            let w = two_tabs(1);
            w.place_is(Place { agent: Agent::Codex, state_exact: false, ..tabs_place() });
            w
        }),
        ("no pty to title", {
            let w = two_tabs(0);
            w.title_ok.set(false);
            w
        }),
        ("someone at the PC", {
            let w = two_tabs(0);
            w.free.set(Some(Duration::from_secs(2)));
            w
        }),
    ];
    for (case, world) in worlds {
        let answer = answer(&world.pc(), &Replies::default(), PHONE, &check_ask()).expect("an answer");
        assert_eq!(answer.outcome, Outcome::Ready, "{case}");
        assert!(
            world
                .events(&["mark", "unmark", "tabs", "select", "back", "read", "activate", "primary"])
                .is_empty(),
            "{case}: {:?}",
            world.log()
        );
        assert_eq!(world.keys(), NOTHING);
    }
}
