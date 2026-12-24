// SPDX-License-Identifier: MPL-2.0

use g7link_core::NodeEvent;

use super::*;

fn core_thread(state: &str) -> core::AgentThread {
    core::AgentThread {
        id: "abc".into(),
        agent: "claude".into(),
        folder: "g7linux".into(),
        title: "Fix it".into(),
        state: state.into(),
        mode: "supervised".into(),
        from_phone: true,
        updated: 1_795_000_000_000,
        asks: 2,
        summary: None,
        error: None,
        error_code: None,
        step: Some("Run command".into()),
        since: Some(1_794_999_000_000),
        plan: Some(vec![
            core::AgentPlanStep { text: "Read it".into(), status: "completed".into() },
            core::AgentPlanStep { text: "Fix it".into(), status: "in_progress".into() },
            core::AgentPlanStep { text: "Later".into(), status: "someday".into() },
        ]),
        ..Default::default()
    }
}

fn core_session(state: &str, guess: bool) -> core::AgentSession {
    core::AgentSession {
        id: "sc0123456789abcdef0123456789abcdef".into(),
        agent: "claude".into(),
        folder: "app".into(),
        title: "Fix the login test".into(),
        state: state.into(),
        guess,
        source: "desktop_app".into(),
        updated: 1_795_000_100_000,
        step: None,
        summary: None,
        waiting_for: Some("permission prompt".into()),
        can_continue: false,
        blocked: Some("open".into()),
        since: Some(1_795_000_000_000),
        limit: None,
    }
}

#[test]
fn a_session_at_its_usage_limit_reaches_kotlin_with_its_reset() {
    let pc = core::DeviceId([3; 32]);
    let limited = core::AgentSession {
        limit: Some(core::AgentSessionLimit { resets_ms: Some(1_795_010_000_000) }),
        ..core_session("idle", false)
    };
    match Event::from_node(NodeEvent::AgentSession { device: pc, session: Some(limited), removed: None }) {
        Some(Event::AgentSessionChanged { session, .. }) => {
            assert_eq!(session.state, AgentSessionState::Idle);
            assert_eq!(session.limit, Some(AgentSessionLimit { resets_ms: Some(1_795_010_000_000) }));
        }
        other => panic!("{other:?}"),
    }
    let unknown =
        core::AgentSession { limit: Some(core::AgentSessionLimit::default()), ..core_session("idle", false) };
    let unknown = AgentSession::from_core(unknown).unwrap();
    assert_eq!(unknown.limit, Some(AgentSessionLimit { resets_ms: None }), "no time: \"Limit reached\"");
    assert_eq!(AgentSession::from_core(core_session("idle", false)).unwrap().limit, None);
}

#[test]
fn a_threads_step_since_and_plan_reach_kotlin() {
    let thread = AgentThread::from_core(core_thread("working")).unwrap();
    assert_eq!(thread.step.as_deref(), Some("Run command"));
    assert_eq!(thread.since_ms, Some(1_794_999_000_000));
    let plan = thread.plan.unwrap();
    assert_eq!(
        plan.iter().map(|s| s.status).collect::<Vec<_>>(),
        [AgentPlanStatus::Completed, AgentPlanStatus::InProgress],
        "a status this build doesn't know drops that step"
    );
    let older = core::AgentThread { step: None, since: None, plan: None, ..core_thread("done") };
    let older = AgentThread::from_core(older).unwrap();
    assert_eq!((older.step, older.since_ms, older.plan), (None, None, None));
}

#[test]
fn sessions_become_their_own_events_and_a_guess_stays_a_guess() {
    let pc = core::DeviceId([3; 32]);
    let changed = |session: core::AgentSession| {
        Event::from_node(NodeEvent::AgentSession { device: pc, session: Some(session), removed: None })
    };
    match changed(core_session("needs_you", false)) {
        Some(Event::AgentSessionChanged { session, .. }) => {
            assert_eq!(session.state, AgentSessionState::NeedsYou);
            assert_eq!(session.source, AgentSessionSource::DesktopApp);
            assert_eq!(session.blocked, Some(AgentContinueBlock::Open));
            assert_eq!((session.updated_ms, session.since_ms), (1_795_000_100_000, Some(1_795_000_000_000)));
        }
        other => panic!("{other:?}"),
    }
    for (state, guess) in [("needs_you", true), ("may_need_you", false), ("may_need_you", true)] {
        match changed(core_session(state, guess)) {
            Some(Event::AgentSessionChanged { session, .. }) => {
                assert_eq!(session.state, AgentSessionState::MayNeedYou, "{state} {guess}");
                assert!(session.guess);
            }
            other => panic!("{other:?}"),
        }
    }
    match changed(core::AgentSession {
        source: "ide".into(),
        blocked: Some("moon".into()),
        ..core_session("idle", false)
    }) {
        Some(Event::AgentSessionChanged { session, .. }) => {
            assert_eq!((session.source, session.blocked), (AgentSessionSource::Other, None));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(changed(core_session("sleeping", false)), None, "unknown words drop the event");
    assert!(matches!(
        Event::from_node(NodeEvent::AgentSession { device: pc, session: None, removed: Some("s1".into()) }),
        Some(Event::AgentSessionRemoved { session, .. }) if session == "s1"
    ));
    let item = core::AgentItem {
        seq: 0,
        id: "u-0".into(),
        kind: "user".into(),
        when: 1_795_000_000_000,
        text: Some("Hi".into()),
        truncated: false,
        tool: None,
        ..Default::default()
    };
    assert!(matches!(
        Event::from_node(NodeEvent::AgentSessionItem { device: pc, session: "s1".into(), item }),
        Some(Event::AgentSessionItem { item, .. }) if item.seq == 0
    ));
    assert_eq!(Event::from_node(NodeEvent::AgentSessionsRequested { device: pc }), None);
    assert_eq!(Event::from_node(NodeEvent::AgentReplyRequested { device: pc }), None);
    let handoff = core::AgentPcHandoff {
        thread: "0123456789abcdef0123456789abcdef".into(),
        seq: Some(42),
        offer: true,
        expires_ms: 1_795_000_600_000,
    };
    assert_eq!(
        Event::from_node(NodeEvent::AgentHandoff { device: pc, handoff }),
        Some(Event::AgentHandoff {
            id: pc.to_string(),
            thread: "0123456789abcdef0123456789abcdef".into(),
            seq: Some(42),
            offer: true,
            expires_ms: 1_795_000_600_000,
        })
    );
    let thread = String::from("0123456789abcdef0123456789abcdef");
    assert_eq!(
        Event::from_node(NodeEvent::AgentBeside { device: pc, thread: thread.clone(), pane: "plan".into() }),
        Some(Event::AgentBeside { id: pc.to_string(), thread: thread.clone(), pane: AgentPane::Plan })
    );
    assert_eq!(
        Event::from_node(NodeEvent::AgentBeside { device: pc, thread, pane: "diff_beside".into() }),
        None,
        "a pane this build doesn't know"
    );
}

#[test]
fn agent_events_become_their_own_variants() {
    let pc = core::DeviceId([3; 32]);
    let to_event = |event: core::AgentEvent| {
        Event::from_node(NodeEvent::AgentEvent { device: pc, event: Box::new(event) })
    };
    match to_event(core::AgentEvent::delta("abc".into(), 4, "m:0".into(), 10, "more".into())) {
        Some(Event::AgentDelta { thread, item_id, seq, offset, text, .. }) => {
            assert_eq!(
                (thread.as_str(), item_id.as_str(), seq, offset, text.as_str()),
                ("abc", "m:0", 4, 10, "more")
            );
        }
        other => panic!("{other:?}"),
    }
    match to_event(core::AgentEvent::state(core_thread("waiting"))) {
        Some(Event::AgentThreadChanged { thread, .. }) => {
            assert_eq!(thread.state, AgentThreadState::Waiting);
            assert_eq!((thread.asks, thread.updated_ms, thread.from_phone), (2, 1_795_000_000_000, true));
        }
        other => panic!("{other:?}"),
    }
    match to_event(core::AgentEvent::done(core_thread("failed"), "failed", "out".into())) {
        Some(Event::AgentDone { outcome, summary, .. }) => {
            assert_eq!((outcome, summary.as_str()), (AgentOutcome::Failed, "out"));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        to_event(core::AgentEvent::removed("abc".into())),
        Some(Event::AgentThreadRemoved { thread, .. }) if thread == "abc"
    ));
    assert_eq!(
        to_event(core::AgentEvent::state(core_thread("paused"))),
        None,
        "unknown words drop the event"
    );
    assert_eq!(Event::from_node(NodeEvent::AgentsRequested { device: pc }), None);
    let asked = NodeEvent::AgentAsked {
        device: pc,
        token: "t1".into(),
        thread: "abc".into(),
        outcome: "expired".into(),
        by_name: None,
        message: None,
    };
    assert!(matches!(
        Event::from_node(asked),
        Some(Event::AgentAsked { outcome: AgentAskOutcome::Expired, .. })
    ));
    let denied = NodeEvent::AgentAsked {
        device: pc,
        token: "t1".into(),
        thread: "abc".into(),
        outcome: "denied".into(),
        by_name: Some("Pixel".into()),
        message: Some("Use the runner.".into()),
    };
    assert!(matches!(
        Event::from_node(denied),
        Some(Event::AgentAsked { outcome: AgentAskOutcome::Denied, message: Some(m), .. })
            if m == "Use the runner."
    ));
}

#[test]
fn agent_items_carry_turns_phases_and_thinking() {
    use g7link_core::agent;
    let pc = core::DeviceId([3; 32]);
    let core_item = core::AgentItem {
        seq: 3,
        id: "toolu_01:3".into(),
        kind: agent::item::TOOL.into(),
        when: 1_795_000_000_000,
        tool: Some(core::AgentTool {
            name: "Edit".into(),
            title: "Edit file".into(),
            status: agent::tool::DENIED.into(),
            class: Some(agent::tool_class::EDIT.into()),
            path: Some("src/lib.rs".into()),
            by_rule: true,
            ..Default::default()
        }),
        turn: Some(2),
        end: Some(1_795_000_000_900),
        group: Some("toolu_01:1".into()),
        ..Default::default()
    };
    let item = AgentItem::from_core(core_item).unwrap();
    assert_eq!(
        (item.turn, item.end_ms, item.group.as_deref()),
        (2, Some(1_795_000_000_900), Some("toolu_01:1"))
    );
    let tool = item.tool.unwrap();
    assert_eq!((tool.tool_class, tool.path.as_deref()), (Some(AgentToolClass::Edit), Some("src/lib.rs")));
    assert!(tool.by_rule);

    let answer = core::AgentItem {
        seq: 4,
        id: "msg_01:4".into(),
        kind: agent::item::ASSISTANT.into(),
        text: Some("Done.".into()),
        phase: Some(agent::phase::FINAL.into()),
        ..Default::default()
    };
    let answer = AgentItem::from_core(answer).unwrap();
    assert_eq!((answer.phase, answer.turn, answer.end_ms), (Some(AgentItemPhase::Final), 0, None));
    let later = core::AgentItem { phase: Some("summing_up".into()), ..Default::default() };
    let later = core::AgentItem { kind: agent::item::ASSISTANT.into(), id: "m".into(), seq: 5, ..later };
    assert_eq!(AgentItem::from_core(later).unwrap().phase, None, "a later word reads as unknown");

    let thinking = core::AgentItem {
        seq: 5,
        id: "rs_01".into(),
        kind: agent::item::REASONING.into(),
        text: Some(String::new()),
        ..Default::default()
    };
    let event = core::AgentEvent::item("abc".into(), thinking);
    match Event::from_node(NodeEvent::AgentEvent { device: pc, event: Box::new(event) }) {
        Some(Event::AgentItemChanged { item, .. }) => assert_eq!(item.kind, AgentItemKind::Reasoning),
        other => panic!("{other:?}"),
    }
    let denial = core::AgentItem {
        seq: 6,
        id: "u-6".into(),
        kind: agent::item::USER.into(),
        deny_of: Some("toolu_01:3".into()),
        ..Default::default()
    };
    assert_eq!(AgentItem::from_core(denial).unwrap().deny_of.as_deref(), Some("toolu_01:3"));
    let ask = core::AgentAsk {
        token: "t".into(),
        thread: "abc".into(),
        agent: "claude".into(),
        kind: agent::ask::COMMAND.into(),
        item: Some("toolu_01:3".into()),
        ..Default::default()
    };
    assert_eq!(AgentAsk::from_core(ask).unwrap().item.as_deref(), Some("toolu_01:3"));
}

#[test]
fn a_reviewed_step_and_a_deny_that_stops_reach_the_phone() {
    use g7link_core::agent;
    let reviewed = |status: &str| core::AgentItem {
        seq: 3,
        id: "exec-1".into(),
        kind: agent::item::TOOL.into(),
        tool: Some(core::AgentTool {
            name: "Bash".into(),
            title: "Bash".into(),
            status: agent::tool::OK.into(),
            review: Some(core::AgentToolReview {
                status: status.into(),
                risk: Some("low".into()),
                rationale: Some("Asked for.".into()),
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let tool = AgentItem::from_core(reviewed(agent::review::APPROVED)).unwrap().tool.unwrap();
    let review = tool.review.unwrap();
    assert_eq!(
        (review.status, review.risk.as_deref(), review.rationale.as_deref()),
        (AgentReviewStatus::Approved, Some("low"), Some("Asked for."))
    );
    assert!(review.approved());
    let timed_out = AgentItem::from_core(reviewed(agent::review::TIMED_OUT)).unwrap();
    assert_eq!(timed_out.tool.unwrap().review.unwrap().status, AgentReviewStatus::TimedOut);
    let later = AgentItem::from_core(reviewed("escalated")).unwrap();
    assert_eq!(later.tool.unwrap().review, None, "a later word: the step without its review");
    assert!(!format!("{review:?}").contains("Asked for"));

    let ask = core::AgentAsk {
        token: "t".into(),
        thread: "abc".into(),
        agent: "codex".into(),
        kind: agent::ask::COMMAND.into(),
        deny_stops: true,
        ..Default::default()
    };
    assert!(AgentAsk::from_core(ask.clone()).unwrap().deny_stops);
    let older = core::AgentAsk { deny_stops: false, ..ask };
    assert!(!AgentAsk::from_core(older).unwrap().deny_stops);
}

#[test]
fn a_catalog_says_whether_the_pc_takes_words_with_a_denial() {
    let pc = core::DeviceId([3; 32]);
    let catalog = core::AgentCatalog { agents: vec![], folders: vec![], push: false, add_folders: false };
    for (can_say_why, can_control) in [(false, false), (true, false), (false, true)] {
        let event =
            NodeEvent::AgentCatalog { device: pc, catalog: Some(catalog.clone()), can_say_why, can_control };
        match Event::from_node(event) {
            Some(Event::AgentCatalog { catalog: Some(c), .. }) => {
                assert_eq!((c.can_say_why, c.can_control), (can_say_why, can_control));
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(!AgentCatalog::from(catalog.clone()).can_say_why);
    assert!(!AgentCatalog::from(catalog).can_control);
    let mut caps = vec!["agent.remote".to_owned(), core::MIRROR_VIEW.to_owned()];
    with_built_in_capabilities(&mut caps);
    with_built_in_capabilities(&mut caps);
    assert_eq!(
        caps,
        ["agent.remote", core::MIRROR_VIEW, core::agent::ITEMS2, core::agent::CONTROL],
        "once each"
    );
}

#[test]
fn an_agent_catalog_keeps_the_modes_this_build_knows() {
    let catalog = AgentCatalog::from(core::AgentCatalog {
        agents: vec![core::AgentCatalogAgent {
            id: "codex".into(),
            name: "Codex".into(),
            installed: true,
            signed_in: true,
            login_hint: "codex login".into(),
            auth: Some("api_key".into()),
            modes: ["ask", "auto", "full", "later_mode", "plan"].map(str::to_owned).to_vec(),
            ..Default::default()
        }],
        folders: vec![core::AgentCatalogFolder {
            id: "f1".into(),
            label: "g7linux".into(),
            checkpoints: true,
            follow_remote: true,
            phone_scripts: true,
            script_count: 1,
            scripts: vec![core::AgentScript {
                id: "s0a1b2c3d".into(),
                name: "dev".into(),
                command: "npm run dev".into(),
            }],
            used: 1_795_000_000_000,
            repo: true,
            last: Some(core::AgentFolderLast {
                agent: "claude".into(),
                model: Some("opus".into()),
                effort: Some("high".into()),
                title: "Fix the build".into(),
                branch: Some("main".into()),
            }),
            modes: vec![
                core::AgentFolderMode { agent: "claude".into(), mode: "full".into() },
                core::AgentFolderMode { agent: "codex".into(), mode: "later_mode".into() },
                core::AgentFolderMode { agent: "gemini".into(), mode: "auto_edit".into() },
            ],
        }],
        push: true,
        add_folders: true,
    });
    assert!(catalog.push && catalog.add_folders && catalog.folders[0].follow_remote);
    assert!(catalog.folders[0].repo && catalog.folders[0].used == 1_795_000_000_000);
    let last = catalog.folders[0].last.clone().expect("the newest thread");
    assert_eq!(
        (last.agent.as_str(), last.model.as_deref(), last.branch.as_deref()),
        ("claude", Some("opus"), Some("main"))
    );
    assert!(catalog.folders[0].phone_scripts && catalog.folders[0].script_count == 1);
    assert_eq!(catalog.folders[0].scripts[0].command, "npm run dev");
    // Each agent's modes in its order; a word this build doesn't know is
    // left out, an old one read as today's.
    assert_eq!(catalog.agents[0].modes, [AgentMode::Ask, AgentMode::Auto, AgentMode::Full, AgentMode::Plan]);
    assert_eq!(
        catalog.folders[0].modes,
        [
            AgentFolderMode { agent: "claude".into(), mode: AgentMode::Full },
            AgentFolderMode { agent: "gemini".into(), mode: AgentMode::AcceptEdits },
        ]
    );
    assert_eq!(catalog.agents[0].auth.as_deref(), Some("api_key"));
    assert_eq!(catalog.folders[0].label, "g7linux");
}

#[test]
fn every_mode_has_its_wire_word_and_old_words_read_as_new() {
    let all = [AgentMode::Ask, AgentMode::AcceptEdits, AgentMode::Auto, AgentMode::Plan, AgentMode::Full];
    let words: Vec<&str> = all.iter().map(|m| m.wire()).collect();
    assert_eq!(words, core::agent::mode::ALL);
    for mode in all {
        assert_eq!(AgentMode::from_wire(mode.wire()), Some(mode));
    }
    assert_eq!(AgentMode::from_wire("supervised"), Some(AgentMode::Ask));
    assert_eq!(AgentMode::from_wire("auto_edit"), Some(AgentMode::AcceptEdits));
    assert_eq!(AgentMode::from_wire("later_mode"), None);
    let thread = core::AgentThread { mode: "full".into(), ..core_thread("done") };
    assert_eq!(AgentThread::from_core(thread).unwrap().mode, AgentMode::Full);
}

#[test]
fn what_control_adds_reaches_kotlin() {
    use g7link_core::agent;
    let image = core::AgentImage { id: "a".repeat(32), name: "shot.png".into(), bytes: 9, w: 4, h: 3 };
    let thread = core::AgentThread {
        mode: agent::mode::PLAN.into(),
        model: Some("opus".into()),
        effort: Some("high".into()),
        answered_model: Some("claude-sonnet-4-5".into()),
        queued: vec![core::AgentQueued {
            id: "0123456789abcdef".into(),
            text: "Then the tests.".into(),
            truncated: true,
            by_name: Some("Pixel".into()),
            images: vec![image.clone()],
            created: 1_795_000_000_000,
        }],
        queue_held: true,
        context: Some(core::AgentContext { used: 1, max: 2 }),
        mcp: Some(core::AgentMcp { on: true, servers: 3, connected: 2, need_login: 1 }),
        asking: 2,
        ..core_thread("waiting")
    };
    let thread = AgentThread::from_core(thread).unwrap();
    assert_eq!(thread.mode, AgentMode::Plan);
    assert_eq!((thread.model.as_deref(), thread.effort.as_deref()), (Some("opus"), Some("high")));
    assert_eq!(thread.queued[0].images[0].width, 4);
    assert!(thread.queued[0].truncated && thread.queue_held);
    assert_eq!(thread.queued[0].created_ms, 1_795_000_000_000);
    assert_eq!(thread.mcp, Some(AgentMcp { on: true, servers: 3, connected: 2, need_login: 1 }));
    assert_eq!((thread.asking, thread.context.map(|c| c.max)), (2, Some(2)));
    let older = AgentThread::from_core(core_thread("done")).unwrap();
    assert!(older.queued.is_empty() && older.model.is_none() && older.asking == 0);

    let item =
        |kind: &str| core::AgentItem { seq: 1, id: "i".into(), kind: kind.into(), ..Default::default() };
    let user = core::AgentItem {
        via: Some(agent::via::STEER.into()),
        images: vec![image],
        ..item(agent::item::USER)
    };
    let user = AgentItem::from_core(user).unwrap();
    assert_eq!((user.via, user.images.len()), (Some(AgentVia::Steer), 1));
    let plan = core::AgentItem { plan_state: Some("replaced".into()), ..item(agent::item::PLAN) };
    let plan = AgentItem::from_core(plan).unwrap();
    assert_eq!((plan.kind, plan.plan_state), (AgentItemKind::Plan, Some(AgentPlanState::Replaced)));
    assert_eq!(AgentItem::from_core(item(agent::item::QUESTION)).unwrap().kind, AgentItemKind::Question);
    let asked = core::AgentItem {
        question: Some(core::AgentItemQuestion {
            count: 2,
            secret: true,
            outcome: Some("dismissed".into()),
            by_name: Some("Pixel".into()),
        }),
        ..item(agent::item::QUESTION)
    };
    let question = AgentItem::from_core(asked).unwrap().question.unwrap();
    assert_eq!((question.count, question.secret), (2, true));
    assert_eq!(
        (question.outcome, question.by_name.as_deref()),
        (Some(AgentQuestionOutcome::Dismissed), Some("Pixel"))
    );
    let later = core::AgentItem { via: Some("teleport".into()), ..item(agent::item::USER) };
    assert_eq!(AgentItem::from_core(later).unwrap().via, None, "a later word reads as absent");

    let catalog = AgentCatalog::from(core::AgentCatalog {
        agents: vec![core::AgentCatalogAgent {
            id: "claude".into(),
            models: vec![core::AgentModel {
                id: "opus".into(),
                name: "Opus".into(),
                is_default: true,
                efforts: vec!["high".into()],
                short: true,
                ..Default::default()
            }],
            can: vec!["plan".into(), "teleport".into(), "mcp_switch".into()],
            limits: vec![core::AgentLimit {
                window: "300".into(),
                used_pct: Some(85),
                resets: Some(1_795_010_000_000),
                state: "rejected_soon".into(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    });
    let claude = &catalog.agents[0];
    assert!(claude.models[0].is_default && claude.models[0].short);
    assert_eq!(claude.can, [AgentCan::Plan, AgentCan::McpSwitch]);
    assert_eq!(claude.limits[0].state, AgentLimitState::Ok, "a state this build doesn't know");
    assert_eq!(claude.limits[0].resets_ms, Some(1_795_010_000_000));
}

#[test]
fn questions_and_drafts_become_their_own_events() {
    let pc = core::DeviceId([4; 32]);
    let question = core::AgentQuestion {
        token: "t".repeat(32),
        thread: "abc".into(),
        agent: "codex".into(),
        item: "q:1".into(),
        asks: vec![core::AgentQuestionAsk {
            id: "0".into(),
            text: "Which?".into(),
            options: vec![core::AgentQuestionOption { label: "A".into(), note: None }],
            ..Default::default()
        }],
        created: 1,
        expires: 2,
        ..Default::default()
    };
    match Event::from_node(NodeEvent::AgentQuestion { device: pc, question: question.clone() }) {
        Some(Event::AgentQuestion { question, .. }) => {
            assert_eq!(question.asks[0].options[0].label, "A");
            assert_eq!(question.expires_ms, 2);
        }
        other => panic!("{other:?}"),
    }
    let secret = core::AgentQuestion { secret: true, ..question };
    match Event::from_node(NodeEvent::AgentQuestion { device: pc, question: secret }) {
        Some(Event::AgentQuestion { question, .. }) => {
            assert!(question.secret && question.asks.is_empty())
        }
        other => panic!("{other:?}"),
    }
    let questioned = NodeEvent::AgentQuestioned {
        device: pc,
        token: "t".repeat(32),
        thread: "abc".into(),
        outcome: "answered".into(),
        by_name: Some("Pixel".into()),
    };
    assert!(matches!(
        Event::from_node(questioned),
        Some(Event::AgentQuestioned { outcome: AgentQuestionOutcome::Answered, .. })
    ));
    let later = NodeEvent::AgentQuestioned {
        device: pc,
        token: "t".repeat(32),
        thread: "abc".into(),
        outcome: "forgotten".into(),
        by_name: None,
    };
    assert!(Event::from_node(later).is_none(), "an outcome this build doesn't know is dropped");
    assert!(matches!(
        Event::from_node(NodeEvent::AgentDraft { device: pc, key: "abc".into(), rev: 3 }),
        Some(Event::AgentDraftChanged { rev: 3, .. })
    ));
    let shown = format!(
        "{:?} {:?}",
        AgentAnswer { id: "0".into(), labels: vec!["secret label".into()], other: Some("secret".into()) },
        AgentDraft { key: "abc".into(), text: "secret".into(), images: vec![], rev: 1, by_name: None },
    );
    assert!(!shown.contains("secret"), "{shown}");
}
