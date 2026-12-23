// SPDX-License-Identifier: MPL-2.0
//! What Codex reports, as steps.

use super::*;

#[test]
fn a_command_approval_then_done() {
    let (steps, requests) = run("codex-01-create-approve.jsonl");
    let [ServerRequest::Approval { spec, decline_ok }] = &requests[..] else { panic!("{requests:?}") };
    assert_eq!(spec.kind, ApprovalKind::Command);
    assert_eq!(spec.command.as_deref(), Some("printf 'hi.' > hello.txt\nls"));
    assert_eq!(spec.tool_key.as_deref(), Some("exec-752af8af-7490-447e-a5d0-2a11d897c800"));
    assert!(!decline_ok, "the capture offered accept, the amendment and cancel only");
    let ok = steps.iter().any(|s| {
        matches!(s, Step::ToolEnd { key, status: ToolStatus::Ok, output: Some(o) }
            if key == "exec-752af8af-7490-447e-a5d0-2a11d897c800" && o == "README.md\nhello.txt\n")
    });
    assert!(ok);
    let end = end(&steps);
    assert_eq!(end.outcome, Outcome::Done);
    assert_eq!(
        end.summary.as_deref(),
        Some(
            "Created `hello.txt` containing exactly `hi.`\n\n`ls` output:\n```text\nREADME.md\nhello.txt\n```"
        )
    );
    // Both messages are shown; only the final answer is the summary.
    let finals: Vec<_> =
        steps
            .iter()
            .filter_map(|s| {
                if let Step::AssistantDone { final_answer, .. } = s { Some(*final_answer) } else { None }
            })
            .collect();
    assert_eq!(finals, [false, true]);
}

#[test]
fn a_declined_file_change() {
    let (steps, requests) = run("codex-02-resume-filechange-decline.jsonl");
    let [ServerRequest::Approval { spec, decline_ok }] = &requests[..] else { panic!("{requests:?}") };
    assert_eq!(spec.kind, ApprovalKind::Edit);
    assert_eq!(
        spec.diff.as_deref(),
        Some("diff --git a/notes.txt b/notes.txt\n--- /dev/null\n+++ b/notes.txt\n@@ -0,0 +1,1 @@\n+a")
    );
    assert_eq!(spec.path.as_deref(), Some("notes.txt"));
    assert_eq!(spec.title, "Edit notes.txt");
    assert!(decline_ok);
    assert!(steps.iter().any(|s| matches!(s, Step::ToolEnd { status: ToolStatus::Denied, .. })));
    assert_eq!(end(&steps).outcome, Outcome::Done);
}

#[test]
fn interrupted_while_waiting() {
    let (steps, requests) = run("codex-03-resume-interrupt-while-waiting.jsonl");
    assert_eq!(requests.len(), 1);
    assert_eq!(end(&steps).outcome, Outcome::Interrupted);
}

fn phases(steps: &[Step]) -> Vec<(&str, Phase)> {
    steps
        .iter()
        .filter_map(|s| match s {
            Step::AssistantPhase { key, phase } => Some((key.as_str(), *phase)),
            _ => None,
        })
        .collect()
}

#[test]
fn reasoning_and_phases_in_the_captures() {
    let (steps, _) = run("codex-02-resume-filechange-decline.jsonl");
    let opened: Vec<&str> = steps
        .iter()
        .filter_map(|s| if let Step::ReasoningOpen { key } = s { Some(key.as_str()) } else { None })
        .collect();
    let done: Vec<(&str, &str)> = steps
        .iter()
        .filter_map(|s| {
            if let Step::ReasoningDone { key, text } = s { Some((key.as_str(), text.as_str())) } else { None }
        })
        .collect();
    assert_eq!(opened.len(), 1);
    assert_eq!(done, [(opened[0], "")], "summary: [] in the capture");
    assert!(!steps.iter().any(|s| matches!(s, Step::ReasoningDelta { .. })));
    let kinds: Vec<Phase> = phases(&steps).into_iter().map(|(_, p)| p).collect();
    // Each message's phase comes when it starts and again when it ends.
    assert_eq!(kinds, [Phase::Interim, Phase::Interim, Phase::Final, Phase::Final]);

    let (steps, _) = run("codex-01-create-approve.jsonl");
    let kinds: Vec<Phase> = phases(&steps).into_iter().map(|(_, p)| p).collect();
    assert_eq!(kinds, [Phase::Interim, Phase::Interim, Phase::Final, Phase::Final]);
    assert!(!steps.iter().any(|s| matches!(s, Step::ReasoningOpen { .. })));
    let command = steps
        .iter()
        .find_map(|s| if let Step::ToolStart { tool, .. } = s { Some(tool) } else { None })
        .unwrap();
    assert_eq!(command.class, ToolClass::Command);
}

#[test]
fn reasoning_summaries_and_their_deltas() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    mapper.turn_started();
    let mut steps = Vec::new();
    for msg in [
        json!({"method": "item/started", "params": {"item": {"type": "reasoning", "id": "rs_1", "summary": [], "content": []}}}),
        json!({"method": "item/reasoning/summaryPartAdded", "params": {"itemId": "rs_1", "summaryIndex": 0}}),
        json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_1", "delta": "**Plan**", "summaryIndex": 0}}),
        json!({"method": "item/reasoning/summaryPartAdded", "params": {"itemId": "rs_1", "summaryIndex": 1}}),
        json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_1", "delta": "Read it.", "summaryIndex": 1}}),
        json!({"method": "item/reasoning/textDelta", "params": {"itemId": "rs_1", "delta": "raw"}}),
        json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_9", "delta": "elsewhere"}}),
        json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_1", "delta": 7}}),
        json!({"method": "item/completed", "params": {"item": {"type": "reasoning", "id": "rs_1",
            "summary": ["**Plan**", "Read it."], "content": []}}}),
        json!({"method": "item/started", "params": {"item": {"type": "reasoning", "id": "rs_2", "summary": []}}}),
        json!({"method": "item/completed", "params": {"item": {"type": "reasoning", "id": "rs_2",
            "summary": [{"type": "summary_text", "text": "Check."}, {"type": "x"}, 3, {"text": "Then fix."}]}}}),
        json!({"method": "item/completed", "params": {"item": {"type": "reasoning", "id": "rs_3"}}}),
        json!({"method": "item/started", "params": {"item": {"type": "agentMessage", "id": "m1", "text": ""}}}),
        json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "m1", "text": "Looking.", "phase": "later"}}}),
        json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "m2", "text": "Fixed."}}}),
        json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}),
    ] {
        steps.extend(mapper.notification(&msg));
    }
    let deltas: Vec<&str> = steps
        .iter()
        .filter_map(|s| if let Step::ReasoningDelta { text, .. } = s { Some(text.as_str()) } else { None })
        .collect();
    assert_eq!(deltas, ["**Plan**", "\n\n", "Read it."], "a part break only once there is text");
    let done: Vec<(&str, &str)> = steps
        .iter()
        .filter_map(|s| {
            if let Step::ReasoningDone { key, text } = s { Some((key.as_str(), text.as_str())) } else { None }
        })
        .collect();
    assert_eq!(done, [("rs_1", "**Plan**\n\nRead it."), ("rs_2", "Check.\n\nThen fix."), ("rs_3", "")]);
    // Unknown and missing phases are settled when the turn completes.
    assert_eq!(phases(&steps), [("m1", Phase::Interim), ("m2", Phase::Final)]);
    assert!(matches!(steps.last(), Some(Step::TurnEnded(e)) if e.outcome == Outcome::Done));
}

#[test]
fn an_interrupted_turn_leaves_its_messages_without_a_phase() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    mapper.turn_started();
    mapper.notification(&json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "m1", "text": "On it."}}}));
    let steps = mapper
        .notification(&json!({"method": "turn/completed", "params": {"turn": {"status": "interrupted"}}}));
    assert!(phases(&steps).is_empty());
}

#[test]
fn tool_classes_and_the_first_changed_file() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    mapper.turn_started();
    let started = |mapper: &mut CodexMapper, item: Value| {
        let steps = mapper.notification(&json!({"method": "item/started", "params": {"item": item}}));
        match steps.into_iter().next() {
            Some(Step::ToolStart { tool, .. }) => tool,
            other => panic!("{other:?}"),
        }
    };
    for (kind, class) in [
        ("mcpToolCall", ToolClass::Mcp),
        ("webSearch", ToolClass::Web),
        ("collabAgentToolCall", ToolClass::Agent),
        ("dynamicToolCall", ToolClass::Other),
        ("imageView", ToolClass::Other),
    ] {
        assert_eq!(started(&mut mapper, json!({"type": kind, "id": kind})).class, class, "{kind}");
    }
    let two = started(
        &mut mapper,
        json!({"type": "fileChange", "id": "fc", "changes": [
            {"path": "/w/a.txt", "kind": {"type": "add"}, "diff": "x"},
            {"path": "/w/b.txt", "kind": {"type": "update"}, "diff": "y"}]}),
    );
    assert_eq!((two.class, two.path.as_deref()), (ToolClass::Edit, Some("a.txt")));
    // The request for two files names neither.
    let ServerRequest::Approval { spec, .. } = mapper.server_request(
        &json!({"method": "item/fileChange/requestApproval", "id": 3, "params": {"itemId": "fc"}}),
    ) else {
        panic!()
    };
    assert_eq!((spec.path, spec.title.as_str()), (None, "Edit files"));
}

#[test]
fn a_command_is_shown_as_it_runs_never_as_codexs_summary() {
    let shown = |command: &str| {
        command_text(
            &json!({"command": command, "commandActions": [{"type": "read", "command": "cat notes.txt"}]}),
        )
    };
    assert_eq!(shown("/bin/bash -lc 'cat notes.txt && rm -rf build'"), "cat notes.txt && rm -rf build");
    assert_eq!(shown("/bin/bash -lc \"printf 'hi.' > hello.txt\nls\""), "printf 'hi.' > hello.txt\nls");
    assert_eq!(shown(r#"zsh -c "echo \"\$HOME\" \\ it's""#), r#"echo "$HOME" \ it's"#);
    // Anything but a system shell running one script is shown whole.
    for whole in [
        "ls -la",
        "/tmp/bash -lc 'ls'",
        "/bin/bash -lc 'ls' extra",
        "/bin/bash -lc 'ls' ; rm x",
        "/bin/bash -lc 'ls' $(rm x)",
        "/bin/bash -lc \"ls $(rm x)\"",
        "X=1 /bin/bash -lc 'ls'",
        "/bin/bash -x -lc 'ls'",
        "/bin/bash -lc 'ls",
        "/bin/bash -lc ''",
        "/bin/bash -lc 'ls'\nrm x",
    ] {
        assert_eq!(shown(whole), whole);
    }
}

#[test]
fn a_connection_or_a_request_without_a_command_makes_no_rule_for_a_command() {
    let (mut driver, _) = driver_started();
    let mut ask = |params: Value| {
        let mut out = Output::default();
        driver.on_line(
            json!({"method": "item/commandExecution/requestApproval", "id": 9, "params": params}),
            &mut out,
        );
        out.approvals.pop().unwrap().1
    };
    let spec = ask(json!({"itemId": "c", "command": "npm ci",
        "networkApprovalContext": {"host": "registry.npmjs.org", "protocol": "https"}}));
    assert_eq!((spec.kind, spec.title.as_str()), (ApprovalKind::Other, "Connect to registry.npmjs.org"));
    assert_eq!(spec.command.as_deref(), Some("npm ci"), "what connects");
    let spec = ask(
        json!({"itemId": "c", "command": null, "commandActions": [{"type": "unknown", "command": "ls"}]}),
    );
    assert_eq!((spec.kind, spec.command), (ApprovalKind::Other, None));
    let spec = ask(json!({"itemId": "c", "command": "npm ci"}));
    assert_eq!((spec.kind, spec.command.as_deref()), (ApprovalKind::Command, Some("npm ci")));
}

#[test]
fn an_automatic_review_lands_on_the_step_it_names() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    mapper.turn_started();
    let reviewed = |status: &str, target: Value, risk: Value| {
        json!({"threadId": "th", "turnId": "tu", "reviewId": "r1", "targetItemId": target,
            "decisionSource": "agent", "completedAtMs": 9,
            "review": {"status": status, "riskLevel": risk, "userAuthorization": "high",
                "rationale": " The user explicitly authorized the exact curl request. "},
            "action": {"type": "command", "source": "unifiedExec", "command": "curl -sI https://example.com", "cwd": "/w"}})
    };
    // Spike 3's order: started, a warning in prose, completed.
    let started = json!({"method": "item/autoApprovalReview/started", "params": reviewed("inProgress", json!("exec-1"), Value::Null)});
    assert!(mapper.notification(&started).is_empty());
    let warning = json!({"method": "guardianWarning", "params": {"threadId": "th", "message": "Automatic approval review approved (risk: low)"}});
    assert!(mapper.notification(&warning).is_empty());
    let done = json!({"method": "item/autoApprovalReview/completed", "params": reviewed("approved", json!("exec-1"), json!("low"))});
    assert_eq!(
        mapper.notification(&done),
        [Step::ToolReview {
            key: Some("exec-1".into()),
            review: ToolReview {
                status: ReviewStatus::Approved,
                risk: Some("low".into()),
                rationale: Some("The user explicitly authorized the exact curl request.".into()),
            },
        }]
    );
    // A network review names no step; an odd risk word is left out.
    let network = json!({"method": "item/autoApprovalReview/completed", "params": reviewed("denied", Value::Null, json!("very high!"))});
    let [Step::ToolReview { key: None, review }] = &mapper.notification(&network)[..] else { panic!() };
    assert_eq!((review.status, review.risk.as_deref()), (ReviewStatus::Denied, None));
    let timed_out = json!({"method": "item/autoApprovalReview/completed", "params": reviewed("timedOut", json!(""), json!(7))});
    let [Step::ToolReview { key: None, review }] = &mapper.notification(&timed_out)[..] else { panic!() };
    assert_eq!(review.status, ReviewStatus::TimedOut);
    // Defensive: the payload is UNSTABLE.
    for odd in [
        json!({"method": "item/autoApprovalReview/completed", "params": reviewed("later", json!("exec-1"), json!("low"))}),
        json!({"method": "item/autoApprovalReview/completed", "params": {"targetItemId": "exec-1"}}),
        json!({"method": "item/autoApprovalReview/completed", "params": {"review": "approved"}}),
        json!({"method": "item/autoApprovalReview/completed"}),
    ] {
        assert!(mapper.notification(&odd).is_empty(), "{odd}");
    }
    let long = json!({"method": "item/autoApprovalReview/completed", "params": {"review": {"status": "approved",
        "rationale": "x".repeat(5000)}}});
    let [Step::ToolReview { review, .. }] = &mapper.notification(&long)[..] else { panic!() };
    assert!(review.rationale.as_ref().unwrap().len() <= api::MAX_REVIEW_RATIONALE);
}

#[test]
fn failures() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    mapper.turn_started();
    mapper.notification(&json!({"method":"account/rateLimits/updated","params":{"rateLimits":{
        "primary":{"usedPercent":100,"resetsAt":1795055175},"secondary":{"usedPercent":15,"resetsAt":1795113266}}}}));
    let steps = mapper.notification(&json!({"method":"turn/completed","params":{"turn":{"status":"failed",
        "error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}}));
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, code::USAGE_LIMIT);
    assert_eq!(end.error.as_ref().unwrap().message, "Usage limit reached|resets_ms=1795055175000");

    mapper.turn_started();
    let steps = mapper.notification(&json!({"method":"turn/completed","params":{"turn":{"status":"failed",
        "error":{"message":"Your login is not allowed.","codexErrorInfo":"unauthorized"}}}}));
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, code::LOGIN);
    assert_eq!(end.error.as_ref().unwrap().message, "Your login is not allowed.");

    mapper.turn_started();
    let steps = mapper.notification(
        &json!({"method":"error","params":{"willRetry":true,"error":{"message":"Reconnecting"}}}),
    );
    assert_eq!(steps, [Step::Notice("Reconnecting".into())]);
    let steps = mapper.notification(&json!({"method":"turn/completed","params":{"turn":{"status":"failed",
        "error":{"message":"Bad","codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":502}}}}}}));
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, "httpConnectionFailed");
}

#[test]
fn a_turn_plan() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    mapper.turn_started();
    let steps = mapper.notification(&json!({"method":"turn/plan/updated","params":{"threadId":"t","turnId":"u",
        "plan":[{"step":"Look","status":"completed"},{"step":"Change","status":"inProgress"},{"step":"Test","status":"pending"}]}}));
    let [Step::Plan(plan)] = &steps[..] else { panic!("{steps:?}") };
    let statuses: Vec<_> = plan.iter().map(|p| p.status).collect();
    assert_eq!(
        statuses,
        [
            crate::api::PlanStatus::Completed,
            crate::api::PlanStatus::InProgress,
            crate::api::PlanStatus::Pending
        ]
    );
}
