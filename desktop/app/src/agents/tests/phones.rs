// SPDX-License-Identifier: GPL-3.0-or-later
//! What phones get.

use std::collections::HashMap;

use g7_agents::{
    api::{
        self, AgentId, AgentInfo, Approval, ApprovalKind, ApprovalOutcome, ErrorCode, Folder, Item, ItemKind,
        Mode, Origin, Session, SessionState, State, ToolStatus,
    },
    client::ClientError,
};
use g7link_core::{AgentFailure, AgentPort, AgentSessionLimit, DeviceId, agent};
use serde_json::{Value, json};

use super::*;

#[test]
fn the_catalog_never_carries_a_path_or_a_plan() {
    let mut claude = AgentInfo::missing(AgentId::Claude);
    claude.installed = true;
    claude.signed_in = true;
    claude.plan = Some("max".into());
    claude.version = Some("2.1.310".into());
    let wire = catalog(
        &[claude, AgentInfo::missing(AgentId::Codex)],
        &[folder("f1", true), folder("f2", false)],
        &HashMap::new(),
    );
    assert_eq!(wire.folders.len(), 1, "a folder that's gone is left out");
    assert_eq!(wire.folders[0].label, "g7linux");
    assert!(wire.agents.iter().all(|a| a.modes.is_empty()), "no mode before a probe");
    assert_eq!(wire.agents[0].id, "claude");
    assert!(wire.agents[0].signed_in && !wire.agents[1].installed);
    assert_eq!(wire.agents[1].login_hint, "codex login");
    assert_eq!(wire.agents[1].auth, None);
    let shown = serde_json::to_string(&wire).unwrap();
    assert!(!shown.contains("/home") && !shown.contains("max") && !shown.contains("2.1.310"), "{shown}");
}

#[test]
fn phones_get_the_most_recently_used_folders_each_with_its_newest_thread() {
    let folders: Vec<Folder> = (0..70u64)
        .map(|i| {
            let mut f = folder(&format!("f{i:012x}"), i != 3);
            f.used_ms = 1_000 + (i * 7) % 70;
            f.repo = i == 69;
            f
        })
        .collect();
    let mut newest = info(Origin::launcher());
    newest.folder_id = folders[69].id.clone();
    newest.agent = AgentId::Claude;
    newest.model = Some("sonnet".into());
    newest.effort = Some("high".into());
    newest.title = "Port the relay".into();
    newest.branch = Some("main".into());
    newest.updated_ms = 50;
    let mut older = newest.clone();
    older.id = "1".repeat(32);
    older.updated_ms = 10;
    older.title = "Older".into();
    let mut in_worktree = info(Origin::launcher());
    in_worktree.id = "2".repeat(32);
    in_worktree.folder_id = folders[1].id.clone();
    in_worktree.branch = Some("g7/fix".into());
    in_worktree.worktree = Some(api::WorktreeTag {
        id: "0123456789ab".into(),
        branch: "g7/fix".into(),
        label: "fix".into(),
        missing: false,
    });
    let lasts = wire_lasts([&newest, &older, &in_worktree]);
    let wire = catalog(&[], &folders, &lasts);
    assert_eq!(wire.folders.len(), agent::MAX_FOLDERS, "the wire's limit");
    let used: Vec<u64> = wire.folders.iter().map(|f| f.used).collect();
    assert!(used.windows(2).all(|w| w[0] >= w[1]), "the most recently used first: {used:?}");
    assert!(!wire.folders.iter().any(|f| f.id == folders[3].id), "a folder that's gone isn't sent");
    let top = wire.folders.iter().find(|f| f.id == folders[69].id).unwrap();
    assert!(top.repo);
    let last = top.last.as_ref().unwrap();
    assert_eq!(
        (last.agent.as_str(), last.model.as_deref(), last.effort.as_deref(), last.title.as_str()),
        ("claude", Some("sonnet"), Some("high"), "Port the relay"),
        "the newest thread there"
    );
    assert_eq!(last.branch.as_deref(), Some("main"));
    let wt = wire.folders.iter().find(|f| f.id == folders[1].id).unwrap();
    assert_eq!(wt.last.as_ref().unwrap().branch, None, "a worktree's branch isn't the folder's");
    assert!(wire.folders.iter().filter(|f| f.last.is_none()).count() > 60, "no thread there: no last");
    let shown = serde_json::to_string(&wire).unwrap();
    assert!(!shown.contains("/home"), "still no path");
}

#[test]
fn the_catalog_goes_again_only_when_a_folders_newest_thread_changes() {
    let bridge = Bridge::new();
    {
        let mut s = bridge.lock();
        s.folders = vec![folder("f0123456789ab", true)];
        let mut t = info(Origin::launcher());
        t.folder_id = "f0123456789ab".into();
        s.threads.insert(t.id.clone(), t);
    }
    assert!(bridge.catalog_if_lasts_changed().is_some(), "never sent: it goes");
    assert!(bridge.catalog_if_lasts_changed().is_none(), "nothing changed");
    let mut turn = bridge.lock().threads.values().next().unwrap().clone();
    turn.updated_ms += 1_000;
    turn.state = State::Done;
    bridge.remember(&turn);
    assert!(bridge.catalog_if_lasts_changed().is_none(), "a turn sends nothing");
    turn.model = Some("gpt-5.5".into());
    bridge.remember(&turn);
    assert!(bridge.catalog_if_lasts_changed().is_some(), "a new model does");
    let mut started = turn.clone();
    started.id = "3".repeat(32);
    started.title = "A new one".into();
    started.updated_ms += 1;
    bridge.remember(&started);
    assert!(bridge.catalog_if_lasts_changed().is_some(), "a start does");
    bridge.lock().threads.remove(&started.id);
    assert!(bridge.catalog_if_lasts_changed().is_some(), "a delete does");
}

#[test]
fn a_folders_commands_reach_phones_only_when_its_phones_may_run_them() {
    let script = |id: &str, name: &str, command: &str| api::Script {
        id: id.into(),
        name: name.into(),
        command: command.into(),
    };
    let mut off = folder("f1", true);
    off.scripts = vec![script("s0000000a", "dev", "npm run dev"), script("s0000000b", "test", "cargo test")];
    let mut on = folder("f2", true);
    on.scripts = vec![script("s0000000c", "serve", "python3 -m http.server")];
    on.phone_scripts = true;
    let wire = catalog(&[], &[off, on], &HashMap::new());
    assert!(!wire.folders[0].phone_scripts);
    assert_eq!(wire.folders[0].script_count, 2, "the phone knows there are scripts");
    assert!(wire.folders[0].scripts.is_empty(), "but not what they run");
    let shown = serde_json::to_string(&wire.folders[0]).unwrap();
    assert!(!shown.contains("npm run dev") && !shown.contains("cargo test"), "{shown}");
    assert!(wire.folders[1].phone_scripts);
    assert_eq!(wire.folders[1].scripts.len(), 1);
    assert_eq!(wire.folders[1].scripts[0].command, "python3 -m http.server", "the confirmation shows it");
}

#[test]
fn from_phone_is_true_only_for_the_phone_that_started_it() {
    let phone = DeviceId([7; 32]);
    let other = DeviceId([8; 32]);
    let mine = info(Origin::phone(phone.to_string(), "Pixel"));
    assert!(thread(&mine, Some(&phone)).from_phone);
    assert!(!thread(&mine, Some(&other)).from_phone);
    assert!(!thread(&mine, None).from_phone);
    assert_eq!(started_by(&mine), Some(phone));
    let launcher = info(Origin::launcher());
    assert!(!thread(&launcher, Some(&phone)).from_phone);
    assert_eq!(started_by(&launcher), None);

    let wire = thread(&mine, Some(&phone));
    assert_eq!((wire.state.as_str(), wire.mode.as_str(), wire.agent.as_str()), ("waiting", "ask", "codex"));
    assert_eq!((wire.folder.as_str(), wire.asks, wire.updated), ("g7linux", 1, 2));
    assert_eq!(wire.error_code.as_deref(), Some("usage_limit"));
    assert_eq!((wire.step.as_deref(), wire.since), (Some("Run command"), Some(5)));
    let plan = wire.plan.as_ref().unwrap();
    assert_eq!((plan[0].text.as_str(), plan[0].status.as_str()), ("Reproduce it", "in_progress"));
    assert_eq!(error_code("usageLimitExceeded"), "usagelimitexceeded");
    assert_eq!(error_code("AGENT-EXITED"), "agent_exited");
    assert!(wire.is_valid());
    let mut old = info(Origin::launcher());
    old.state_since_ms = 0;
    assert_eq!(thread(&old, None).since, None, "a thread from 0.1.13 has no start time");
}

#[test]
fn phones_get_a_threads_dev_servers_and_where_they_answer() {
    let mut serving = info(Origin::launcher());
    serving.ports = vec![
        api::Port { port: 5173, reach: api::Reach::Lan, since_ms: 10 },
        api::Port { port: 8080, reach: api::Reach::Pc, since_ms: 20 },
    ];
    let wire = thread(&serving, None);
    assert_eq!(wire.ports, vec![AgentPort::new(5173, true), AgentPort::new(8080, false)]);
    assert!(wire.is_valid());
    assert!(thread(&info(Origin::launcher()), None).ports.is_empty(), "none listens: none on the wire");
}

#[test]
fn a_session_reaches_phones_without_its_path_and_a_guess_is_never_needs_you() {
    let exact = session(&a_session(SessionState::NeedsYou, false));
    assert_eq!((exact.state.as_str(), exact.guess), ("needs_you", false));
    assert_eq!((exact.folder.as_str(), exact.source.as_str()), ("app", "terminal"));
    assert_eq!(exact.blocked.as_deref(), Some("open"));
    assert!(exact.is_valid(), "{exact:?}");
    let shown = serde_json::to_string(&exact).unwrap();
    assert!(!shown.contains("/home") && !shown.contains("code/app"), "{shown}");

    let guessed = session(&a_session(SessionState::NeedsYou, true));
    assert_eq!((guessed.state.as_str(), guessed.guess), ("may_need_you", true));
    assert!(guessed.is_valid());
    let guessed = session(&a_session(SessionState::NeedsYouGuess, false));
    assert_eq!((guessed.state.as_str(), guessed.guess), ("may_need_you", true));
    assert!(guessed.is_valid());
    assert_eq!(exact.since, Some(7));
    assert_eq!(session(&a_session(SessionState::Ended, false)).state, "ended");
}

#[test]
fn a_session_stopped_at_its_limit_reads_paused_never_working() {
    let home = std::path::Path::new("/home/me");
    // The host may still guess it works (a live "busy"); the limit wins.
    for state in [SessionState::Idle, SessionState::Working, SessionState::NeedsYouGuess] {
        let limited =
            Session { limit: Some(api::SessionLimit { resets_ms: Some(1_000) }), ..a_session(state, true) };
        let row = session_row(&limited, Some(home));
        assert_eq!((row["state"].as_str(), row["resets_ms"].as_u64()), (Some("limited"), Some(1_000)));
        assert_eq!(needs_you([], std::slice::from_ref(&limited)), 0, "never counted as needing you");
    }
    let unknown = Session {
        limit: Some(api::SessionLimit { resets_ms: None }),
        ..a_session(SessionState::Idle, false)
    };
    let row = session_row(&unknown, Some(home));
    assert_eq!(
        (row["state"].as_str(), row["resets_ms"].as_u64()),
        (Some("limited"), Some(0)),
        "no time: \"Limit reached\""
    );
    assert_eq!(session_row(&a_session(SessionState::Idle, false), Some(home))["state"], "idle");

    // Phones get the limit beside the host's own state.
    let limited = Session {
        limit: Some(api::SessionLimit { resets_ms: Some(1_000) }),
        ..a_session(SessionState::Idle, false)
    };
    let wire = session(&limited);
    assert_eq!(
        (wire.state.as_str(), wire.limit),
        ("idle", Some(AgentSessionLimit { resets_ms: Some(1_000) }))
    );
    assert!(wire.is_valid(), "{wire:?}");
    assert_eq!(session(&a_session(SessionState::Idle, false)).limit, None);
}

#[test]
fn only_exact_needs_you_is_counted() {
    let mut threads = HashMap::new();
    let waiting = info(Origin::launcher());
    let mut done = info(Origin::launcher());
    done.id = "1".repeat(32);
    done.state = State::Done;
    threads.insert(waiting.id.clone(), waiting);
    threads.insert(done.id.clone(), done);
    let sessions = [
        a_session(SessionState::NeedsYou, false),
        a_session(SessionState::NeedsYou, true),
        a_session(SessionState::NeedsYouGuess, false),
        a_session(SessionState::Working, true),
    ];
    assert_eq!(needs_you(threads.values(), &sessions), 2);
    assert_eq!(needs_you(threads.values(), &[]), 1);
    assert_eq!(listed_threads(&threads, 0)[0].state, State::Waiting, "waiting threads come first");
}

#[test]
fn sessions_keep_the_hosts_order() {
    let mut list = vec![a_session(SessionState::Idle, true)];
    let mut ended = a_session(SessionState::Ended, false);
    ended.id = format!("sx{}", "cd".repeat(16));
    upsert_session(&mut list, ended);
    let mut exact = a_session(SessionState::NeedsYou, false);
    exact.id = format!("sx{}", "ef".repeat(16));
    upsert_session(&mut list, exact);
    let states: Vec<_> = list.iter().map(|s| s.state).collect();
    assert_eq!(states, [SessionState::NeedsYou, SessionState::Idle, SessionState::Ended]);
    // A changed session replaces itself.
    upsert_session(&mut list, a_session(SessionState::Working, false));
    assert_eq!(list.len(), 3);
    assert_eq!(list[1].state, SessionState::Working);
}

#[test]
fn items_and_asks_map_to_wire_words() {
    let mut bash = a_tool("Bash", "Run command", "ls", ToolStatus::Denied);
    bash.class = Some(api::ToolClass::Command);
    let tool = Item {
        rev: 1,
        tool: Some(bash),
        turn: Some(2),
        end_ms: Some(12),
        group: Some("toolu_00".into()),
        ..Item::new(4, "toolu_01", ItemKind::Tool, 9)
    };
    let wire = item(&tool);
    assert_eq!((wire.kind.as_str(), wire.tool.as_ref().unwrap().status.as_str()), ("tool", "denied"));
    assert_eq!(wire.tool.as_ref().unwrap().class.as_deref(), Some("command"));
    assert_eq!((wire.turn, wire.end, wire.group.as_deref()), (Some(2), Some(12), Some("toolu_00")));
    assert!(wire.is_valid());
    let answer = Item {
        text: Some("Done.".into()),
        phase: Some(api::Phase::Final),
        ..Item::new(5, "msg_1:0", ItemKind::Assistant, 10)
    };
    assert_eq!(item(&answer).phase.as_deref(), Some("final"));
    let denial = Item {
        text: Some("Run only the unit tests".into()),
        deny_of: Some("toolu_01".into()),
        ..Item::new(6, "u6", ItemKind::User, 11)
    };
    assert_eq!(item(&denial).deny_of.as_deref(), Some("toolu_01"));
    let thinking = Item { end_ms: Some(3), ..Item::new(7, "rs_1", ItemKind::Reasoning, 2) };
    let wire = item(&thinking);
    assert_eq!(wire.kind, "reasoning", "the core makes it a step for a phone without agent.items2");
    assert_eq!(wire.clone().for_legacy().kind, "tool");

    let approval = Approval {
        token: "aaaabbbbccccddddeeeeffff00001111".into(),
        thread_id: "0123456789abcdef0123456789abcdef".into(),
        kind: ApprovalKind::Edit,
        title: "Edit src/main.rs".into(),
        command: None,
        diff: Some("-a\n+b".into()),
        path: Some("src/main.rs".into()),
        reason: None,
        truncated: false,
        can_allow_thread: true,
        created_ms: 1,
        expires_ms: 7_200_001,
        item_id: Some("toolu_02".into()),
        deny_stops: false,
        phone: None,
    };
    let thread_info = info(Origin::launcher());
    let wire = ask(&approval, Some(&thread_info));
    assert_eq!(
        (wire.kind.as_str(), wire.agent.as_str(), wire.thread_title.as_str()),
        ("edit", "codex", "Fix the build")
    );
    assert_eq!(wire.expires, 7_200_001);
    assert_eq!(wire.item.as_deref(), Some("toolu_02"));
    assert!(wire.is_valid());
    assert_eq!(asked_outcome(ApprovalOutcome::Cancelled), "cancelled");
    let pc = || "guchu".to_owned();
    assert_eq!(answered_by(&Origin::phone("abc", "Pixel"), pc).as_deref(), Some("Pixel"));
    assert_eq!(answered_by(&Origin::launcher(), pc).as_deref(), Some("guchu"));
    let (shown, more) = ask_json(&[approval], |_| false);
    assert_eq!(shown["can_allow_thread"], true);
    assert_eq!(shown["path"], "src/main.rs");
    assert_eq!(
        (shown["itemId"].as_str(), shown["position"].as_u64(), shown["total"].as_u64()),
        (Some("toolu_02"), Some(1), Some(1))
    );
    let doc: Value = serde_json::from_str(shown["diffDoc"].as_str().unwrap()).unwrap();
    assert_eq!((doc["adds"].as_u64(), doc["dels"].as_u64()), (Some(1), Some(1)));
    assert_eq!(more, 0);
}

#[test]
fn phones_get_models_limits_and_counts_but_never_server_names() {
    let mut claude = AgentInfo::missing(AgentId::Claude);
    claude.can = vec![api::Can::Plan, api::Can::McpSwitch];
    claude.models = vec![api::ModelInfo {
        id: "opus".into(),
        name: "Opus".into(),
        note: Some("n".repeat(200)),
        default: false,
        efforts: vec!["high".into()],
        default_effort: None,
        images: true,
        short: true,
        exact: None,
        auto: false,
    }];
    claude.limits = vec![api::Limit {
        window: "five_hour".into(),
        used_pct: Some(91),
        resets_ms: Some(9),
        state: api::LimitState::Warn,
    }];
    let wire = catalog(&[claude], &[folder("f1", true)], &HashMap::new());
    let agent = &wire.agents[0];
    assert_eq!(agent.can, ["plan", "mcp_switch"]);
    assert_eq!(
        (agent.models[0].id.as_str(), agent.models[0].note.as_ref().map(String::len)),
        ("opus", Some(120))
    );
    assert_eq!((agent.limits[0].state.as_str(), agent.limits[0].used_pct), ("warn", Some(91)));
    let shown = serde_json::to_string(&wire).unwrap();
    assert!(!shown.contains("github"), "{shown}");

    let mut t = info(Origin::launcher());
    t.mode = Mode::Plan;
    t.model = Some("opus".into());
    t.asking = 1;
    t.mcp = Some(api::ThreadMcp {
        on: true,
        connected: 2,
        need_login: 1,
        names: vec!["github".into(), "linear".into(), "sentry".into()],
    });
    t.context = Some(api::ContextUse { used: 120_000, max: 1_000_000 });
    let wire = thread(&t, None);
    assert_eq!((wire.mode.as_str(), wire.model.as_deref(), wire.asking), ("plan", Some("opus"), 1));
    let mcp = wire.mcp.unwrap();
    assert_eq!((mcp.servers, mcp.connected, mcp.need_login), (3, 2, 1));
    assert!(!serde_json::to_string(&thread(&t, None)).unwrap().contains("github"), "names stay on the PC");
    // The page has them.
    let row = thread_row(&t);
    assert_eq!(row["mcp"]["names"][0], "github");
    assert_eq!(row["context"]["pct"], 12);
    t.state = State::Done;
    assert_eq!(thread_row(&t)["plan_ready"], true, "a finished turn in plan mode");
    let setup = serde_json::from_str::<Value>(&setup_json(&BridgeState::default(), None)).unwrap();
    assert_eq!(setup["control"], false);
}

#[test]
fn phones_get_a_secret_question_without_its_asks() {
    let mut q = a_question("0123456789abcdef0123456789abcdef", 5, true);
    let wire = wire_question(&q, Some(&info(Origin::launcher())));
    assert_eq!(
        (wire.asks.len(), wire.agent.as_str(), wire.thread_title.as_str()),
        (1, "codex", "Fix the build")
    );
    q.secret = true;
    q.asks[0].secret = true;
    let wire = wire_question(&q, None);
    assert!(wire.secret && wire.asks.is_empty());
    let shown = format!("{wire:?}");
    assert!(!shown.contains("cargo"), "{shown}");
}

#[test]
fn host_errors_become_protocol_errors() {
    use g7_agents::api::RpcError;
    let remote = |code| failure(&ClientError::Remote(RpcError::new(code, "x")));
    assert_eq!(remote(ErrorCode::BadRequest), AgentFailure::BadMessage);
    assert_eq!(remote(ErrorCode::NotFound), AgentFailure::NotFound);
    assert_eq!(remote(ErrorCode::AlreadyAnswered), AgentFailure::NotFound);
    assert_eq!(remote(ErrorCode::Denied), AgentFailure::Denied);
    assert_eq!(remote(ErrorCode::Busy), AgentFailure::Busy);
    assert_eq!(remote(ErrorCode::Limit), AgentFailure::Busy);
    assert_eq!(remote(ErrorCode::Unavailable), AgentFailure::Unsupported);
    assert_eq!(remote(ErrorCode::Internal), AgentFailure::Internal);
    assert_eq!(failure(&ClientError::Closed), AgentFailure::Unsupported);
    assert_eq!(failure(&ClientError::NotInstalled), AgentFailure::Unsupported);
    assert_eq!(failure(&ClientError::Protocol("x".into())), AgentFailure::Internal);
}

#[test]
fn phones_share_at_most_two_watch_connections() {
    let (a, b, c) = (DeviceId([1; 32]), DeviceId([2; 32]), DeviceId([3; 32]));
    let conn = |session: &str, generation| WatchConn { session: session.into(), generation, task: None };
    let mut w = PhoneWatches::default();
    assert_eq!(w.plan(&a, "s1"), WatchPlan::Open);
    assert!(w.watch(a, "s1".into(), Some(conn("s1", 1))).is_empty());
    assert_eq!(w.plan(&a, "s1"), WatchPlan::Have);
    assert_eq!(w.plan(&b, "s1"), WatchPlan::Share);
    w.watch(b, "s1".into(), None);
    assert_eq!(w.plan(&c, "s2"), WatchPlan::Open);
    w.watch(c, "s2".into(), Some(conn("s2", 2)));
    assert_eq!(w.plan(&a, "s3"), WatchPlan::Busy, "two connections, both in use");
    // c alone holds s2: moving c to s3 frees it.
    assert_eq!(w.plan(&c, "s3"), WatchPlan::Open);
    let unused = w.watch(c, "s3".into(), Some(conn("s3", 3)));
    assert_eq!(unused.iter().map(|u| u.session.as_str()).collect::<Vec<_>>(), ["s2"]);
    // a leaves s1 but b still follows it.
    assert!(w.unwatch(&a).is_empty());
    assert_eq!(w.unwatch(&b).len(), 1);
    // The host went away under s3.
    w.ended(3);
    assert!(w.conns.is_empty() && w.by_phone.is_empty());
}

#[test]
fn a_reviewed_step_and_a_deny_that_stops_reach_phones_and_the_page() {
    let mut tool = a_tool("Bash", "Run command", "curl -sI https://example.com", ToolStatus::Ok);
    tool.review = Some(api::ToolReview {
        status: api::ReviewStatus::Approved,
        risk: Some("low".into()),
        rationale: Some("Asked for.".into()),
    });
    let step = Item { tool: Some(tool), ..Item::new(4, "exec-1", ItemKind::Tool, 1) };
    let wire = item(&step).tool.unwrap().review.unwrap();
    assert_eq!(
        (wire.status.as_str(), wire.risk.as_deref(), wire.rationale.as_deref()),
        ("approved", Some("low"), Some("Asked for."))
    );
    let entry = Entry::from_item(&step);
    assert!(entry.item_in().unwrap().tool.unwrap().reviewed, "the timeline marks it");
    let mut denied = step.clone();
    denied.tool.as_mut().unwrap().review.as_mut().unwrap().status = api::ReviewStatus::Denied;
    assert!(!Entry::from_item(&denied).item_in().unwrap().tool.unwrap().reviewed);

    let mut approval = command_ask("t1", "curl -sI https://example.com", 1);
    approval.deny_stops = true;
    assert!(ask(&approval, None).deny_stops);
    assert_eq!(approval_json(&approval, 1, 1, false, &CodePalette::default())["deny_stops"], true);
}

#[test]
fn a_long_request_is_whole_on_the_pc_and_says_it_was_cut_for_a_phone() {
    let command = format!("echo {}; rm x", "é".repeat(PHONE_ASK_COMMAND));
    let mut approval = command_ask("t1", &command, 1);
    approval.truncated = false;
    let shown = approval_json(&approval, 1, 1, false, &CodePalette::default());
    assert_eq!((shown["command"].as_str(), &shown["truncated"]), (Some(command.as_str()), &json!(false)));
    let wire = ask(&approval, None);
    assert!(wire.truncated && wire.command.unwrap().len() <= PHONE_ASK_COMMAND);
    approval.command = Some("ls".into());
    approval.diff = Some(format!("--- a\n+++ a\n@@ -0,0 +1,3000 @@\n{}", "+x\n".repeat(3000)));
    assert!(ask(&approval, None).truncated, "past a phone's limit");
    let shown = approval_json(&approval, 1, 1, false, &CodePalette::default());
    assert_eq!(shown["truncated"], true, "more lines than the dock shows");
    approval.diff = None;
    let wire = ask(&approval, None);
    assert_eq!((wire.truncated, wire.command.as_deref()), (false, Some("ls")));
}
