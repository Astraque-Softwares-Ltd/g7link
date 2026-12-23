// SPDX-License-Identifier: MPL-2.0
//! How a thread starts: its permissions, its settings, the phone's tools, a copy.

use super::*;

/// The thread request of a driver with the phone tools, then what it
/// sends when Codex refuses it.
fn with_phone(resume: Option<&str>, fork: Option<ForkStart>) -> (Value, Value) {
    let (cwd, first) = (PathBuf::from("/w"), UserInput::text("Hi"));
    let settings = LaunchSettings::new(Mode::Ask);
    let config = phone_config(Path::new("/opt/g7-agents"), Path::new("/run/a.sock"), "tok");
    let mut driver = match fork {
        Some(fork) => CodexDriver::forking(cwd, settings, fork, first),
        None => CodexDriver::with_settings(cwd, settings, resume.map(str::to_owned), first),
    }
    .with_config(Some(config));
    let mut out = Output::default();
    driver.start(&mut out);
    driver.on_line(json!({"id": 1, "result": {}}), &mut out);
    driver.on_line(
        json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
        &mut out,
    );
    let asked = sent(&out).pop().unwrap();
    driver.on_line(
        json!({"id": 3, "error": {"code": -32600, "message": "failed to load configuration"}}),
        &mut out,
    );
    assert!(!out.steps.iter().any(|s| matches!(s, Step::TurnEnded(_))));
    let again = sent(&out).pop().unwrap();
    driver.on_line(json!({"id": 4, "result": {"thread": {"id": "th_1"}}}), &mut out);
    assert_eq!(sent(&out).pop().unwrap()["method"], "turn/start", "the turn runs all the same");
    (asked, again)
}

#[test]
fn the_phone_tools_go_with_every_way_a_thread_starts() {
    let copy = || Some(ForkStart { from: "th_0".into(), last_turn: None });
    for (method, resume, fork) in
        [("thread/start", None, None), ("thread/resume", Some("th_0"), None), ("thread/fork", None, copy())]
    {
        let (asked, again) = with_phone(resume, fork);
        assert_eq!(asked["method"], method);
        let ours = &asked["params"]["config"]["mcp_servers"]["g7"];
        assert_eq!(ours["args"], json!(["mcp-approve"]));
        assert_eq!(ours["env"]["G7_AGENTS_BRIDGE_TOKEN"], "tok");
        assert_eq!(ours["default_tools_approval_mode"], "approve");
        assert!(!ours["enabled_tools"].to_string().contains("\"approve\""), "not Claude's own tool");
        // A Codex that doesn't know one of these runs without them.
        assert_eq!(again["method"], method);
        assert!(again["params"].get("config").is_none());
        assert_eq!(again["params"]["sandbox"], asked["params"]["sandbox"]);
    }
}

#[test]
fn codex_needs_no_yes_for_our_tools_and_they_read_as_steps() {
    let (mut driver, _) = driver_started();
    let mut out = Output::default();
    let ask = |id: u32, server: &str| {
        json!({"method": "mcpServer/elicitation/request", "id": id,
            "params": {"serverName": server, "threadId": "th_1", "mode": "form", "message": "Allow?",
                "requestedSchema": {"type": "object", "properties": {}}}})
    };
    // Without our server in the thread, one of that name is someone else's.
    driver.on_line(ask(6, "g7"), &mut out);
    assert_eq!(sent(&out)[0]["result"], json!({"action": "decline"}));
    driver.mapper.ours = true;
    let mut out = Output::default();
    driver.on_line(ask(7, "g7"), &mut out);
    assert_eq!(sent(&out)[0]["result"], json!({"action": "accept", "content": {}}));
    assert!(out.steps.is_empty());
    let mut out = Output::default();
    driver.on_line(ask(8, "someone"), &mut out);
    assert_eq!(sent(&out)[0]["result"], json!({"action": "decline"}));

    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    let steps = mapper.notification(&json!({"method": "item/started", "params": {"item": {
        "type": "mcpToolCall", "id": "m1", "server": "g7", "tool": "phone_tap",
        "arguments": {"number": 3, "target": "Save"}}}}));
    let Some(Step::ToolStart { tool, .. }) = steps.first() else { panic!("{steps:?}") };
    assert_eq!(tool.title, "Phone: tap Save");
    // Ours isn't one of the user's servers.
    let status = |name: &str| json!({"method": "mcpServer/startupStatus/updated", "params": {"name": name, "status": "ready"}});
    assert!(mapper.notification(&status("g7")).is_empty());
    assert_eq!(mapper.notification(&status("github")).len(), 1);
}

#[test]
fn a_turn_asks_for_reasoning_summaries() {
    let (_, lines) = driver_started();
    let start = lines.iter().find(|l| l["method"] == "turn/start").unwrap();
    assert_eq!(start["params"]["summary"], REASONING_SUMMARY);
    assert_eq!(start["params"]["threadId"], "th_1");
}

#[test]
fn every_mode_tells_codex_its_permissions_on_start_resume_and_fork() {
    let expected = [
        (Mode::Ask, ("on-request", "workspace-write", "user")),
        (Mode::Auto, ("on-request", "workspace-write", "auto_review")),
        (Mode::Full, ("never", "danger-full-access", "user")),
        (Mode::Plan, ("untrusted", "workspace-write", "user")),
    ];
    for (mode, (policy, sandbox, reviewer)) in expected {
        let p = permissions(mode);
        assert_eq!((p.policy, p.sandbox, p.reviewer), (policy, sandbox, reviewer), "{mode:?}");
        for resume in [None, Some("th_old".to_owned())] {
            let mut driver = CodexDriver::with_settings(
                PathBuf::from("/w"),
                LaunchSettings::new(mode),
                resume.clone(),
                UserInput::text("Hi"),
            );
            let mut out = Output::default();
            driver.start(&mut out);
            driver.on_line(json!({"id": 1, "result": {}}), &mut out);
            driver.on_line(
                json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
                &mut out,
            );
            let thread = sent(&out).pop().unwrap();
            let method = if resume.is_some() { "thread/resume" } else { "thread/start" };
            assert_eq!(thread["method"], method);
            // A resume without `approvalsReviewer` keeps the old one (spike 4).
            let params = &thread["params"];
            assert_eq!(
                (&params["approvalPolicy"], &params["sandbox"], &params["approvalsReviewer"]),
                (&json!(policy), &json!(sandbox), &json!(reviewer)),
                "{mode:?} {method}"
            );
        }
        let fork = fork_params("th", None, "/w", mode);
        assert_eq!(fork["approvalsReviewer"], reviewer, "{mode:?} fork");
        assert_eq!(fork["approvalPolicy"], policy, "{mode:?} fork");
    }
}

#[test]
fn model_effort_and_mode_go_with_each_turn() {
    let settings = LaunchSettings {
        mode: Mode::Ask,
        model: Some("gpt-5.5".into()),
        effort: Some("xhigh".into()),
        ..plan_settings()
    };
    let (_, out) = started(settings, json!({"thread": {"id": "th"}, "model": "gpt-5.5-codex"}));
    let lines = sent(&out);
    assert_eq!(lines[0]["params"]["capabilities"], json!({"experimentalApi": true}));
    let turn = &lines.iter().find(|l| l["method"] == "turn/start").unwrap()["params"];
    assert_eq!((turn["model"].as_str(), turn["effort"].as_str()), (Some("gpt-5.5"), Some("xhigh")));
    assert_eq!(
        turn["collaborationMode"],
        json!({"mode": "default", "settings": {"model": "gpt-5.5", "reasoning_effort": "xhigh", "developer_instructions": null}})
    );
    assert!(out.steps.contains(&Step::AnsweredModel("gpt-5.5".into())), "the thread's own model");
    // A model or effort we can't pass safely is left out.
    let settings = LaunchSettings {
        mode: Mode::Ask,
        model: Some("-x".into()),
        effort: Some("max!".into()),
        ..plan_settings()
    };
    let (_, out) = started(settings, json!({"thread": {"id": "th"}, "model": "gpt-5.5-codex"}));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap()["params"].clone();
    assert!(turn.get("model").is_none() && turn.get("effort").is_none());
    assert_eq!(turn["collaborationMode"]["settings"]["model"], "gpt-5.5-codex");
    assert_eq!(turn["collaborationMode"]["settings"]["reasoning_effort"], "medium");
}

#[test]
fn a_fork_through_a_turn_or_of_the_whole_thread() {
    let params = fork_params("th", Some("tu_2"), "/w", Mode::Auto);
    assert_eq!(
        params,
        json!({"threadId": "th", "lastTurnId": "tu_2", "cwd": "/w", "approvalPolicy": "on-request",
            "sandbox": "workspace-write", "approvalsReviewer": "auto_review", "excludeTurns": true})
    );
    let whole = fork_params("th", None, "/w", Mode::Plan);
    assert!(whole.get("lastTurnId").is_none());
    assert_eq!(whole["approvalPolicy"], "untrusted");
    assert_eq!(whole["approvalsReviewer"], "user", "a copy is told its reviewer too");
    // The fields are `thread/resume`'s, as the spike sent them, and the schema's.
    let v2: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-schema/v2-subset.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let have = v2["definitions"]["ThreadForkParams"]["properties"].as_object().unwrap();
    for key in params.as_object().unwrap().keys() {
        assert!(have.contains_key(key), "{key}");
    }
    assert_eq!(fork_request(7, whole.clone())["method"], "thread/fork");
    assert!(is_turn_not_found(&json!({"code": -32600, "message": "turn not found: tu_9"})));
    assert!(!is_turn_not_found(
        &json!({"code": -32600, "message": "collaborationMode needs experimentalApi"})
    ));
    assert!(!is_turn_not_found(&json!({"code": -32601, "message": "turn not found: x"})));
}

fn forking(fork: ForkStart) -> (CodexDriver, Output) {
    let mut driver = CodexDriver::forking(
        PathBuf::from("/w"),
        LaunchSettings::new(Mode::Ask),
        fork,
        UserInput::text("Go on"),
    );
    let mut out = Output::default();
    driver.start(&mut out);
    driver.on_line(json!({"id": 1, "result": {}}), &mut out);
    driver.on_line(
        json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
        &mut out,
    );
    (driver, out)
}

#[test]
fn a_forking_process_copies_the_thread_then_runs_on_the_copy() {
    let (mut driver, mut out) = forking(ForkStart { from: "th_src".into(), last_turn: Some("tu_1".into()) });
    let lines = sent(&out);
    let fork = lines.last().unwrap();
    assert_eq!(fork["method"], "thread/fork");
    assert_eq!(fork["params"], fork_params("th_src", Some("tu_1"), "/w", Mode::Ask));
    assert!(!lines.iter().any(|l| l["method"] == "thread/resume" || l["method"] == "thread/start"));
    // The copy's own `thread/started` is not a thread of ours [spike S-5.1].
    driver.on_line(json!({"method": "thread/started", "params": {"thread": {"id": "th_copy"}}}), &mut out);
    assert!(!out.steps.iter().any(|s| matches!(s, Step::NativeId(_))));
    driver.on_line(
        json!({"id": 3, "result": {"thread": {"id": "th_copy"}, "model": "gpt-5.5-codex"}}),
        &mut out,
    );
    assert!(out.steps.contains(&Step::NativeId("th_copy".into())));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
    assert_eq!(turn["params"]["threadId"], "th_copy", "the turn runs on the copy");
    // The whole thread: no `lastTurnId`.
    let (_, out) = forking(ForkStart { from: "th_src".into(), last_turn: None });
    assert!(sent(&out).last().unwrap()["params"].get("lastTurnId").is_none());
}

#[test]
fn a_fork_through_a_turn_codex_lacks_fails_the_turn() {
    let (mut driver, mut out) =
        forking(ForkStart { from: "th_src".into(), last_turn: Some("tu_gone".into()) });
    driver
        .on_line(json!({"id": 3, "error": {"code": -32600, "message": "turn not found: tu_gone"}}), &mut out);
    let end = out.steps.iter().find_map(|s| if let Step::TurnEnded(e) = s { Some(e) } else { None }).unwrap();
    assert_eq!(end.outcome, Outcome::Failed);
    assert_eq!(end.error.as_ref().unwrap().message, FORK_TURN_GONE);
    assert!(out.close);
    assert!(!out.steps.iter().any(|s| matches!(s, Step::NativeId(_))));
}
