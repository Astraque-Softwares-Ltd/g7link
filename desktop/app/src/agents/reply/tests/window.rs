// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the window, and the proofs.

use super::*;

// ---- Finding the window (§1.3, §2.2) ----

#[test]
fn whats_between_the_agent_and_a_window_is_refused_place() {
    for (name, comm) in [
        ("tmux", "tmux: server"),
        ("zellij", "zellij"),
        ("screen", "screen"),
        ("sshd", "sshd"),
        ("code", "code"),
    ] {
        let world = World::new();
        let mut p = place();
        p.chain.insert(1, Ancestor { pid: 180, start_ticks: 1, comm: comm.into(), exe_name: name.into() });
        world.place_is(p);
        assert_eq!(outcome(&world), Outcome::Refused(Refused::Place), "{name}");
        assert_eq!(world.keys(), NOTHING);
    }
}

#[test]
fn a_chain_that_reaches_no_window_is_no_window() {
    let world = World::new();
    let mut p = place();
    p.chain = vec![ancestor(200, "bash"), ancestor(1, "systemd")];
    world.place_is(p);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::NoWindow));
    assert_eq!(world.keys(), NOTHING);
}

#[test]
fn only_known_terminals_are_pasted_into() {
    let world = World::new();
    *world.wins.borrow_mut() = Some(vec![files_in_front(), win(WINDOW, EMULATOR, "kitty", "claude")]);
    let mut p = place();
    p.chain[2] = ancestor(EMULATOR, "kitty");
    world.place_is(p);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Place));

    // A known executable with another program's window class.
    let world = World::new();
    *world.wins.borrow_mut() =
        Some(vec![files_in_front(), win(WINDOW, EMULATOR, "org.example.Thing", "claude")]);
    assert_eq!(outcome(&world), Outcome::Refused(Refused::Place));
    assert_eq!(world.keys(), NOTHING);

    // GNOME Terminal.
    let world = World::new();
    *world.wins.borrow_mut() =
        Some(vec![files_in_front(), win(WINDOW, EMULATOR, "org.gnome.Terminal", "claude")]);
    let mut p = place();
    p.chain = vec![ancestor(200, "bash"), ancestor(EMULATOR, "gnome-terminal-server")];
    p.ptys_under = vec![(200, 1), (EMULATOR, 1)];
    world.place_is(p);
    assert_eq!(outcome(&world), Outcome::Sent);
}

// ---- Proofs (§1.4, §1.5) ----

#[test]
fn structural_proof_needs_one_window_and_one_terminal() {
    // One window, three tabs: the title proves which.
    let world = World::new();
    let mut p = place();
    p.ptys_under = vec![(200, 1), (150, 3), (EMULATOR, 3)];
    world.place_is(p);
    world.tabbed(vec![(
        WINDOW,
        vec![tab(TTY, CLAUDE_TITLE), tab(OTHER_TTY, "bash"), tab(THIRD_TTY, "vim")],
        0,
    )]);
    let answer = sent(&world);
    assert_eq!(answer.outcome, Outcome::Sent);
    assert_eq!(world.count("mark"), 1);
    assert_eq!(answer.trail, Trail { proof: "title", tab: "front", steps: 0, back: "given" });

    // Two windows, one terminal each.
    let world = World::new();
    *world.wins.borrow_mut() = Some(vec![
        files_in_front(),
        win(WINDOW, EMULATOR, "org.gnome.Ptyxis", "claude"),
        win(8, EMULATOR, "org.gnome.Ptyxis", "notes"),
    ]);
    world.tabbed(vec![(WINDOW, vec![tab(TTY, CLAUDE_TITLE)], 0), (8, vec![tab(OTHER_TTY, "vim")], 0)]);
    let mut p = place();
    p.ptys_under = vec![(200, 1), (150, 2), (EMULATOR, 2)];
    world.place_is(p);
    assert_eq!(outcome(&world), Outcome::Sent);
    assert!(world.log().contains(&"activate 7".to_owned()));
    assert_eq!(world.count("mark"), 1);

    // A count the host couldn't make: the title proves it too.
    let world = World::new();
    let mut p = place();
    p.ptys_under.retain(|(pid, _)| *pid != EMULATOR);
    world.place_is(p);
    assert_eq!(outcome(&world), Outcome::Sent);
    assert_eq!(world.count("mark"), 1);
}

#[test]
fn codex_and_a_claude_without_its_status_file_need_the_title_and_the_screen() {
    // `codex resume <uuid>` keeps the id on its command line after `/resume`
    // inside it: the title says which terminal, the screen which session.
    for (agent, exact) in [(Agent::Codex, false), (Agent::Claude, false)] {
        let world = two_tabs(1);
        world.place_is(Place { agent, state_exact: exact, ..tabs_place() });
        assert_eq!(outcome(&world), Outcome::Refused(Refused::Ambiguous), "{agent:?} unread");
        assert_eq!(world.keys(), NOTHING);
        assert_eq!(world.events(&["mark", "unmark"]), ["mark", "unmark"]);

        let world = two_tabs(1);
        world.place_is(Place { agent, state_exact: exact, ..tabs_place() });
        *world.screen.borrow_mut() = Some("› /resume\n  another session".into());
        assert_eq!(outcome(&world), Outcome::Refused(Refused::Unproven), "{agent:?} switched");
        assert_eq!(world.keys(), NOTHING);

        // No marks yet: nothing to prove the session with.
        let world = two_tabs(1);
        world.place_is(Place { agent, state_exact: exact, marks: Vec::new(), ..tabs_place() });
        *world.screen.borrow_mut() = Some(MARK.into());
        assert_eq!(outcome(&world), Outcome::Refused(Refused::Unproven), "{agent:?} no marks");

        let world = two_tabs(1);
        world.place_is(Place { agent, state_exact: exact, ..tabs_place() });
        *world.screen.borrow_mut() = Some(MARK.into());
        let answer = sent(&world);
        assert_eq!(answer.outcome, Outcome::Sent, "{agent:?} shown");
        assert_eq!(answer.trail.proof, "title_text");
        assert_eq!(
            world.events(&["mark", "read", "paste", "enter", "unmark"]),
            ["mark", "read", "paste", "enter", "unmark"]
        );
    }
}

#[test]
fn a_place_refusal_names_where_it_runs() {
    let place_target = |world: &World| {
        let answer = sent(world);
        assert_eq!(answer.outcome, Outcome::Refused(Refused::Place));
        assert_eq!(world.keys(), NOTHING);
        answer.target.map(|t| (t.app, t.kind))
    };

    // VS Code's terminal panel: its window's app.
    let world = World::new();
    *world.wins.borrow_mut() = Some(vec![files_in_front(), win(9, 170, "code", "g7linux")]);
    let mut p = place();
    p.chain = vec![ancestor(200, "bash"), ancestor(180, "code"), ancestor(170, "code")];
    world.place_is(p);
    assert_eq!(place_target(&world), Some(("Visual Studio Code".into(), "app")));

    // tmux: its server has no window.
    let world = World::new();
    let mut p = place();
    p.chain = vec![
        ancestor(200, "bash"),
        Ancestor { pid: 180, start_ticks: 1, comm: "tmux: server".into(), exe_name: "tmux".into() },
    ];
    world.place_is(p);
    assert_eq!(place_target(&world), Some(("tmux".into(), "terminal")));

    // SSH.
    let world = World::new();
    let mut p = place();
    p.chain = vec![ancestor(200, "bash"), ancestor(190, "sshd-session")];
    world.place_is(p);
    assert_eq!(place_target(&world), Some(("SSH".into(), "terminal")));

    // A terminal G7 doesn't type into.
    let world = World::new();
    *world.wins.borrow_mut() = Some(vec![files_in_front(), win(WINDOW, EMULATOR, "kitty", "claude")]);
    let mut p = place();
    p.chain[2] = ancestor(EMULATOR, "kitty");
    world.place_is(p);
    assert_eq!(place_target(&world), Some(("kitty".into(), "terminal")));

    // No terminal, but the window it's under still names it.
    let world = World::new();
    world.place_is(Place { tty: None, ..place() });
    assert_eq!(place_target(&world), Some(("Terminal".into(), "terminal")));

    // The host found no process: nothing to name.
    let world = World::new();
    world.places(vec![Ok(Found::Elsewhere)]);
    assert_eq!(place_target(&world), None);
    // Nor when nothing above it is known.
    let world = World::new();
    world.place_is(Place { tty: None, chain: vec![ancestor(200, "bash")], ..place() });
    assert_eq!(place_target(&world), None);
}

#[test]
fn marks_match_across_wrapped_lines() {
    assert!(shows_a_mark("⏺ The quick brown\n  fox jumps over the\n  lazy dog.", &[MARK.into()]));
    assert!(!shows_a_mark("The quick brown cat", &[MARK.into()]));
    assert!(!shows_a_mark("anything at all", &["any".into()]), "a short mark proves nothing");
    assert!(!shows_a_mark("anything at all", &[]));
}
