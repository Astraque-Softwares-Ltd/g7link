// SPDX-License-Identifier: MPL-2.0
//! What Claude reports, as steps.

use super::*;

#[test]
fn a_read_only_turn() {
    let steps = run("claude-01-list.jsonl");
    let starts: Vec<_> = steps
        .iter()
        .filter_map(|s| if let Step::ToolStart { tool, .. } = s { Some(tool) } else { None })
        .collect();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].title, "Run command");
    assert_eq!(starts[0].detail.as_deref(), Some("ls -A"));
    assert_eq!(tool_ends(&steps), [("toolu_013PFtgkpsUM8ox8Za7sEm99", ToolStatus::Ok)]);
    assert_eq!(assistant_texts(&steps), ["There's one file here, `README.md`, plus the `.git` folder."]);
    // The streamed text arrives as deltas on the item the stream opened.
    let opened: Vec<_> = steps
        .iter()
        .filter_map(|s| if let Step::AssistantOpen { key } = s { Some(key.as_str()) } else { None })
        .collect();
    assert_eq!(opened, ["msg_011ChB76kJBmygwFBdunKr7M:0"]);
    let streamed: String = steps
        .iter()
        .filter_map(|s| if let Step::AssistantDelta { text, .. } = s { Some(text.as_str()) } else { None })
        .collect();
    assert_eq!(streamed, assistant_texts(&steps)[0]);
    let ends = ends(&steps);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].outcome, Outcome::Done);
    assert_eq!(ends[0].summary.as_deref(), Some(assistant_texts(&steps)[0]));
}

#[test]
fn two_turns_with_an_approved_write() {
    let steps = run("claude-02-followup-approve.jsonl");
    let ends = ends(&steps);
    assert_eq!(ends.len(), 2);
    assert!(ends.iter().all(|e| e.outcome == Outcome::Done));
    let write = steps
        .iter()
        .find_map(|s| match s {
            Step::ToolStart { tool, .. } if tool.name == "Write" => Some(tool),
            _ => None,
        })
        .unwrap();
    assert_eq!(write.title, "Write hello.txt");
    assert_eq!(write.diff.as_deref(), Some("+hi"));
    assert_eq!(write.kind, ApprovalKind::Edit);
    assert!(tool_ends(&steps).contains(&("toolu_019665aUVn5LSZP1U45iVqz1", ToolStatus::Ok)));
}

#[test]
fn a_denied_command() {
    let steps = run("claude-03-resume-deny.jsonl");
    assert_eq!(tool_ends(&steps), [("toolu_01LyvrGoibjCPmTVTgii8XHP", ToolStatus::Denied)]);
    let ends = ends(&steps);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].outcome, Outcome::Done);
}

#[test]
fn an_interrupt_while_idle_ends_nothing() {
    let steps = run("claude-04-resume-interrupt.jsonl");
    let ends = ends(&steps);
    assert_eq!(ends.len(), 2);
    assert!(ends.iter().all(|e| e.outcome == Outcome::Done));
}

#[test]
fn an_interrupt_while_waiting() {
    let steps = run("claude-05-interrupt-while-waiting.jsonl");
    assert_eq!(tool_ends(&steps), [("toolu_01YKsx3mzGkW8veWFK5sKNPF", ToolStatus::Denied)]);
    let ends = ends(&steps);
    assert_eq!(ends.len(), 1, "exit 1 after an interrupted turn is not a failure");
    assert_eq!(ends[0].outcome, Outcome::Interrupted);
}

fn reasoning(steps: &[Step]) -> (Vec<&str>, Vec<&str>, Vec<(&str, &str)>) {
    let mut opened = Vec::new();
    let mut deltas = Vec::new();
    let mut done = Vec::new();
    for step in steps {
        match step {
            Step::ReasoningOpen { key } => opened.push(key.as_str()),
            Step::ReasoningDelta { text, .. } => deltas.push(text.as_str()),
            Step::ReasoningDone { key, text } => done.push((key.as_str(), text.as_str())),
            _ => {}
        }
    }
    (opened, deltas, done)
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
fn thinking_in_the_captures_has_no_text() {
    for name in [
        "claude-02-followup-approve.jsonl",
        "claude-03-resume-deny.jsonl",
        "claude-04-resume-interrupt.jsonl",
    ] {
        let steps = run(name);
        let (opened, deltas, done) = reasoning(&steps);
        assert_eq!(opened.len(), 1, "{name}");
        assert!(deltas.is_empty(), "{name}: the CLI sent no thinking text");
        assert_eq!(done.len(), 1, "{name}");
        assert_eq!(done[0], (opened[0], ""), "{name}");
        // It opens before what follows it in its message.
        let open = steps.iter().position(|s| matches!(s, Step::ReasoningOpen { .. })).unwrap();
        let end = steps.iter().position(|s| matches!(s, Step::ReasoningDone { .. })).unwrap();
        assert!(open < end);
    }
    for name in ["claude-01-list.jsonl", "claude-05-interrupt-while-waiting.jsonl"] {
        let steps = run(name);
        let (opened, deltas, done) = reasoning(&steps);
        assert!(opened.is_empty() && deltas.is_empty() && done.is_empty(), "{name}");
    }
}

#[test]
fn no_step_carries_a_signature() {
    for name in [
        "claude-02-followup-approve.jsonl",
        "claude-03-resume-deny.jsonl",
        "claude-04-resume-interrupt.jsonl",
    ] {
        let mut signatures = Vec::new();
        for line in fixture_lines(name) {
            let event = line.get("event");
            for sig in [
                event.and_then(|e| e.pointer("/delta/signature")),
                event.and_then(|e| e.pointer("/content_block/signature")),
            ]
            .into_iter()
            .flatten()
            .chain(
                line.pointer("/message/content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|b| b.get("signature")),
            ) {
                if let Some(sig) = sig.as_str().filter(|s| !s.is_empty()) {
                    signatures.push(sig.to_owned());
                }
            }
        }
        assert!(!signatures.is_empty(), "{name} has signatures to look for");
        let steps = format!("{:?}", run(name));
        for sig in &signatures {
            assert!(!steps.contains(sig.as_str()), "{name}");
        }
    }
}

#[test]
fn each_turns_last_text_is_its_answer() {
    let steps = run("claude-02-followup-approve.jsonl");
    let texts: Vec<&str> = steps
        .iter()
        .filter_map(|s| if let Step::AssistantDone { key, .. } = s { Some(key.as_str()) } else { None })
        .collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(phases(&steps), [(texts[0], Phase::Final), (texts[1], Phase::Final)]);
    // Each phase comes after its text and before its turn ends.
    let first_phase = steps.iter().position(|s| matches!(s, Step::AssistantPhase { .. })).unwrap();
    let first_end = steps.iter().position(|s| matches!(s, Step::TurnEnded(_))).unwrap();
    let first_done = steps.iter().position(|s| matches!(s, Step::AssistantDone { .. })).unwrap();
    assert!(first_done < first_phase && first_phase < first_end);
    // An interrupted turn leaves its texts without a phase.
    assert!(phases(&run("claude-05-interrupt-while-waiting.jsonl")).is_empty());
}

fn stream(event: Value) -> Value {
    json!({"type": "stream_event", "event": event, "parent_tool_use_id": null, "session_id": "s"})
}

#[test]
fn thinking_with_text_and_texts_said_on_the_way() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    let mut steps = Vec::new();
    let lines = [
        stream(json!({"type": "message_start", "message": {"id": "msg_a"}})),
        stream(
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        ),
        stream(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "**Look first**\n"}}),
        ),
        stream(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "Then edit."}}),
        ),
        stream(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "c2lnbmF0dXJl"}}),
        ),
        json!({"type": "assistant", "message": {"id": "msg_a", "content": [
            {"type": "thinking", "thinking": "**Look first**\nThen edit.", "signature": "c2lnbmF0dXJl"}]}}),
        stream(json!({"type": "content_block_stop", "index": 0})),
        stream(
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
        ),
        stream(
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "I'll look."}}),
        ),
        json!({"type": "assistant", "message": {"id": "msg_a", "content": [{"type": "text", "text": "I'll look."}]}}),
        stream(json!({"type": "content_block_stop", "index": 1})),
        stream(
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "toolu_r", "name": "Read", "input": {}}}),
        ),
        json!({"type": "assistant", "message": {"id": "msg_a", "content": [
            {"type": "tool_use", "id": "toolu_r", "name": "Read", "input": {"file_path": "/w/src/a.rs"}}]}}),
        stream(json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}})),
        stream(json!({"type": "message_start", "message": {"id": "msg_b"}})),
        stream(
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "redacted_thinking", "data": "x"}}),
        ),
        json!({"type": "assistant", "message": {"id": "msg_b", "content": [{"type": "redacted_thinking", "data": "x"}]}}),
        stream(json!({"type": "content_block_stop", "index": 0})),
        json!({"type": "assistant", "message": {"id": "msg_b", "content": [{"type": "text", "text": "Done."}]}}),
        json!({"type": "system", "subtype": "thinking_tokens", "estimated_tokens": 5}),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "Done."}),
    ];
    for line in &lines {
        steps.extend(mapper.feed(line));
    }
    let (opened, deltas, done) = reasoning(&steps);
    assert_eq!(opened, ["msg_a:0", "msg_b:0"]);
    assert_eq!(deltas, ["**Look first**\n", "Then edit."]);
    assert_eq!(done, [("msg_a:0", "**Look first**\nThen edit."), ("msg_b:0", "")]);
    assert!(!format!("{steps:?}").contains("c2lnbmF0dXJl"));
    // The text before the tool was said on the way; the result made the
    // last one, which had no stop reason, the answer.
    assert_eq!(phases(&steps), [("msg_a:1", Phase::Interim), ("msg_b:t1", Phase::Final)]);
    let read = steps
        .iter()
        .find_map(|s| if let Step::ToolStart { tool, .. } = s { Some(tool) } else { None })
        .unwrap();
    assert_eq!((read.class, read.path.as_deref()), (ToolClass::Read, Some("src/a.rs")));
    assert!(matches!(steps.last(), Some(Step::TurnEnded(_))));
}

#[test]
fn thinking_without_the_stream_still_shows() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    let steps = mapper.feed(&json!({"type": "assistant", "message": {"id": "msg_c", "content": [
        {"type": "thinking", "thinking": "Short.", "signature": "zz"}, {"type": "text", "text": "Hi."}]}}));
    let (opened, _, done) = reasoning(&steps);
    assert_eq!(opened, ["msg_c:r1"]);
    assert_eq!(done, [("msg_c:r1", "Short.")]);
    // A failed turn leaves its text without a phase.
    let steps = mapper.feed(&json!({"type": "result", "subtype": "error_max_turns", "is_error": true}));
    assert!(phases(&steps).is_empty());
}

#[test]
fn tool_classes() {
    for (name, class) in [
        ("Bash", ToolClass::Command),
        ("Edit", ToolClass::Edit),
        ("MultiEdit", ToolClass::Edit),
        ("Write", ToolClass::Edit),
        ("NotebookEdit", ToolClass::Edit),
        ("Read", ToolClass::Read),
        ("Grep", ToolClass::Search),
        ("Glob", ToolClass::Search),
        ("LS", ToolClass::Search),
        ("WebSearch", ToolClass::Web),
        ("WebFetch", ToolClass::Web),
        ("Task", ToolClass::Agent),
        ("Agent", ToolClass::Agent),
        ("TodoWrite", ToolClass::Tasks),
        ("mcp__github__search", ToolClass::Mcp),
        ("Skill", ToolClass::Other),
    ] {
        assert_eq!(tool_spec(name, &json!({}), Path::new("/w")).class, class, "{name}");
    }
    let write = tool_spec("Write", &json!({"file_path": "/w/a/b.txt", "content": "x"}), Path::new("/w"));
    assert_eq!(write.path.as_deref(), Some("a/b.txt"));
    let read = tool_spec("Read", &json!({"file_path": "/etc/hosts"}), Path::new("/w"));
    assert_eq!((read.path.as_deref(), read.kind), (Some("/etc/hosts"), ApprovalKind::Other));
}

#[test]
fn a_subagents_text_is_skipped_and_its_tools_are_grouped() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    let line = json!({"type":"assistant","parent_tool_use_id":"toolu_x","message":{"id":"m","content":[
        {"type":"text","text":"inner"},{"type":"thinking","thinking":"inner"}]}});
    assert!(mapper.feed(&line).is_empty());
    let todo = json!({"type":"assistant","parent_tool_use_id":"toolu_task","message":{"id":"m2","content":[
        {"type":"tool_use","id":"toolu_todo","name":"TodoWrite","input":{"todos":[{"content":"x","status":"pending"}]}},
        {"type":"tool_use","id":"toolu_in","name":"Read","input":{"file_path":"/w/a.rs"}}]}});
    let steps = mapper.feed(&todo);
    assert!(!steps.iter().any(|s| matches!(s, Step::Plan(_))), "a sub-agent's plan isn't the thread's");
    let starts: Vec<(&str, Option<&str>, ToolClass)> = steps
        .iter()
        .filter_map(|s| match s {
            Step::ToolStart { key, tool } => Some((key.as_str(), tool.group.as_deref(), tool.class)),
            _ => None,
        })
        .collect();
    assert_eq!(
        starts,
        [
            ("toolu_todo", Some("toolu_task"), ToolClass::Tasks),
            ("toolu_in", Some("toolu_task"), ToolClass::Read)
        ]
    );
    let result = json!({"type":"user","parent_tool_use_id":"toolu_task","message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":"toolu_in","content":"fn a() {}"}]}});
    assert_eq!(tool_ends(&mapper.feed(&result)), [("toolu_in", ToolStatus::Ok)]);
    assert!(
        mapper.feed(&json!({"type":"result","parent_tool_use_id":"toolu_task","is_error":false})).is_empty()
    );
    assert!(mapper.feed(&json!({"type":"assistant","parent_tool_use_id":7,"message":{}})).is_empty());
    assert!(mapper.turn_running(), "only the top-level result ends the turn");
}

#[test]
fn what_auto_let_through_is_marked_on_its_step() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    let tools = json!({"type":"assistant","message":{"id":"m","content":[
        {"type":"tool_use","id":"toolu_curl","name":"Bash","input":{"command":"curl -sI https://example.com"}},
        {"type":"tool_use","id":"toolu_w","name":"Write","input":{"file_path":"/w/a.txt","content":"a"}},
        {"type":"tool_use","id":"toolu_q","name":"Bash","input":{"command":"ls"}}]}});
    mapper.feed(&tools);
    // Spike 1's shapes: the classifier, the mode itself, the user through the bridge.
    let decision = |id: &str, source: &str, reason: Option<&str>| {
        let mut d = json!({"decision": "accept", "source": source});
        if let Some(reason) = reason {
            d["reason_type"] = json!(reason);
        }
        json!({"id": id, "permission_decision": d})
    };
    let results = json!({"type":"user","message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":"toolu_curl","content":"HTTP/2 200"},
        {"type":"tool_result","tool_use_id":"toolu_w","content":"ok"},
        {"type":"tool_result","tool_use_id":"toolu_q","content":"a.txt"}]},
        "tool_result_meta":[decision("toolu_curl", "config", Some("classifier")),
            decision("toolu_w", "config", Some("mode")), decision("toolu_q", "user_temporary", None)]});
    let steps = mapper.feed(&results);
    let reviewed: Vec<&str> = steps
        .iter()
        .filter_map(|s| match s {
            Step::ToolReview { key: Some(key), review } if review.status == api::ReviewStatus::Approved => {
                Some(key.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(reviewed, ["toolu_curl"], "only the classifier's");
    let review = steps.iter().position(|s| matches!(s, Step::ToolReview { .. })).unwrap();
    let end =
        steps.iter().position(|s| matches!(s, Step::ToolEnd { key, .. } if key == "toolu_curl")).unwrap();
    assert!(review < end, "marked while the step still runs");
}

#[test]
fn a_missing_bridge_fails_the_turn() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    let steps = mapper.feed(&json!({"type":"system","subtype":"init","session_id":"s","mcp_servers":[{"name":"g7","status":"failed"}]}));
    assert!(
        matches!(&steps[..], [Step::TurnEnded(e)] if e.error.as_ref().unwrap().code == code::BRIDGE_FAILED)
    );
}

#[test]
fn failures_usage_limits_and_login() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    mapper.feed(
        &json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1795050000}}),
    );
    let steps = mapper
        .feed(&json!({"type":"result","subtype":"success","is_error":true,"result":"You've hit your limit"}));
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, code::USAGE_LIMIT);
    assert_eq!(end.error.as_ref().unwrap().message, "Usage limit reached|resets_ms=1795050000000");

    mapper.turn_started();
    let steps = mapper.feed(&json!({"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login"}));
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, code::LOGIN);
    assert_eq!(end.error.as_ref().unwrap().message, "Invalid API key · Please run /login");

    mapper.turn_started();
    let steps = mapper.feed(
        &json!({"type":"result","subtype":"error_max_turns","is_error":true,"errors":["Reached max turns"]}),
    );
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, "error_max_turns");
    assert_eq!(end.error.as_ref().unwrap().message, "Reached max turns");

    mapper.turn_started();
    let steps = mapper.on_exit(Some(3));
    let Step::TurnEnded(end) = &steps[0] else { panic!() };
    assert_eq!(end.error.as_ref().unwrap().code, code::AGENT_EXITED);
    assert_eq!(end.error.as_ref().unwrap().message, "exit 3");
}

#[test]
fn a_todo_list_is_the_plan() {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), None);
    mapper.turn_started();
    let line = json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"toolu_t","name":"TodoWrite",
        "input":{"todos":[{"content":"Read the code","status":"completed","activeForm":"Reading"},
                          {"content":"Fix the test","status":"in_progress","activeForm":"Fixing"}]}}]}});
    let steps = mapper.feed(&line);
    let Step::Plan(plan) = &steps[0] else { panic!("{steps:?}") };
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[1].status, api::PlanStatus::InProgress);
    assert!(matches!(&steps[1], Step::ToolStart { .. }));
    let bash = tool_spec("Bash", &json!({"command":"ls","description":"List files"}), Path::new("/w"));
    assert_eq!(bash.step(), "List files");
}

#[test]
fn tool_specs() {
    let cwd = Path::new("/w");
    let edit = tool_spec("Edit", &json!({"file_path":"/w/a.rs","old_string":"x\ny","new_string":"z"}), cwd);
    assert_eq!(edit.title, "Edit a.rs");
    assert_eq!(edit.diff.as_deref(), Some("-x\n-y\n+z"));
    let multi = tool_spec(
        "MultiEdit",
        &json!({"file_path":"/w/a.rs","edits":[{"old_string":"a","new_string":"b"},{"old_string":"c","new_string":"d"}]}),
        cwd,
    );
    assert_eq!(multi.diff.as_deref(), Some("-a\n+b\n-c\n+d"));
    let nb = tool_spec("NotebookEdit", &json!({"notebook_path":"/x/n.ipynb","new_source":"print(1)"}), cwd);
    assert_eq!(nb.title, "Edit /x/n.ipynb");
    let other = tool_spec("WebFetch", &json!({"url":"https://example.org"}), cwd);
    assert_eq!(other.kind, ApprovalKind::Other);
    assert_eq!(other.title, "WebFetch");
    assert_eq!(other.detail.as_deref(), Some(r#"{"url":"https://example.org"}"#));
}

#[test]
fn context_limits_and_mcp_from_the_captures() {
    let steps = run("claude-01-list.jsonl");
    assert!(steps.contains(&Step::Context { used: 40_932, max: 1_000_000 }));
    assert!(steps.contains(&Step::AnsweredModel("claude-opus-5-5".into())));
    // Our own bridge is never one of the user's servers.
    assert!(steps.contains(&Step::Mcp { names: Vec::new(), connected: 0, need_login: 0 }));
    let steps = run("claude-02-followup-approve.jsonl");
    let limits: Vec<&Vec<api::Limit>> =
        steps.iter().filter_map(|s| if let Step::Limits(l) = s { Some(l) } else { None }).collect();
    assert!(!limits.is_empty());
    assert_eq!(limits[0][0].window, "seven_day");
    assert_eq!(limits[0][0].state, api::LimitState::Warn);
    assert_eq!(
        steps.iter().filter(|s| matches!(s, Step::AnsweredModel(_))).count(),
        1,
        "the same model twice is reported once"
    );
    assert_eq!(context_of(&json!({"usage": {"iterations": []}, "modelUsage": {}}), None), None);
    let two = json!({"usage": {"iterations": [{"input_tokens": 5}]},
        "modelUsage": {"a": {"contextWindow": 200000}, "b": {"contextWindow": 1000000}}});
    assert_eq!(context_of(&two, Some("a")), Some((5, 200_000)));
    assert_eq!(context_of(&two, Some("zzz")), Some((5, 1_000_000)));
}

#[test]
fn mcp_tools_are_named_by_server() {
    let spec = tool_spec("mcp__github__search_issues", &json!({"q": "x".repeat(5000)}), Path::new("/w"));
    assert_eq!(
        (spec.title.as_str(), spec.class, spec.kind),
        ("github: search_issues", ToolClass::Mcp, ApprovalKind::Other)
    );
    assert_eq!(spec.detail.unwrap().len(), api::MAX_TOOL_DETAIL);
    assert_eq!(mcp_parts("mcp__a__b__c"), Some(("a", "b__c")));
    assert_eq!(mcp_parts("mcp__x"), None);
    let tap = tool_spec("mcp__g7__phone_tap", &json!({"x": 1, "y": 2, "target": "Save"}), Path::new("/w"));
    assert_eq!((tap.title.as_str(), tap.class), ("Phone: tap Save", ToolClass::Mcp));
    assert_eq!(tool_spec("ToolSearch", &json!({}), Path::new("/w")).class, ToolClass::Other);
}
