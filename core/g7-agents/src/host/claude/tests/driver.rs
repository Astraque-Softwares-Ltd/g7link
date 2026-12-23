// SPDX-License-Identifier: MPL-2.0
//! The driver: plans, questions, steering, images and the copy's first turn.

use super::*;

#[test]
fn plan_mode_hides_the_plan_file_and_the_plan_call() {
    let (steps, _) = drive("claude-11-plan.jsonl", Mode::Plan);
    let starts: Vec<(&str, ToolClass)> = steps
        .iter()
        .filter_map(|s| {
            if let Step::ToolStart { key, tool } = s { Some((key.as_str(), tool.class)) } else { None }
        })
        .collect();
    assert_eq!(
        starts,
        [("toolu_w", ToolClass::Plan)],
        "ExitPlanMode makes no step; the plan item comes from the bridge"
    );
    assert_eq!(tool_ends(&steps), [("toolu_w", ToolStatus::Ok)]);
    let (mcp, models): (Vec<_>, Vec<_>) = (
        steps.iter().filter(|s| matches!(s, Step::Mcp { .. })).collect(),
        steps
            .iter()
            .filter_map(|s| if let Step::AnsweredModel(m) = s { Some(m.as_str()) } else { None })
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        mcp,
        [&Step::Mcp {
            names: vec!["github".into(), "linear".into(), "docs".into()],
            connected: 1,
            need_login: 1
        }]
    );
    assert_eq!(models, ["claude-opus-5-5", "claude-sonnet-5-5"], "plan mode picked another model on the way");
    let init = steps.iter().find_map(|s| if let Step::Init(init) = s { Some(init) } else { None }).unwrap();
    assert_eq!(init["terminal_slash_commands"][0], "login");
    assert_eq!(init["permissionMode"], "plan");
    assert!(init.get("cwd").is_none() && init.get("mcp_servers").is_none() && init.get("tools").is_none());
    let context = steps
        .iter()
        .find_map(|s| if let Step::Context { used, max } = s { Some((*used, *max)) } else { None });
    assert_eq!(context, Some((2080, 1_000_000)), "the last call's tokens, the answering model's window");
    assert_eq!(ends(&steps).len(), 1);
    // In another mode the same write is an edit.
    let (steps, _) = drive("claude-11-plan.jsonl", Mode::Ask);
    assert!(steps.iter().any(|s| matches!(s, Step::ToolStart { tool, .. } if tool.class == ToolClass::Edit)));
}

#[test]
fn a_question_call_makes_no_step() {
    let (steps, _) = drive("claude-12-question.jsonl", Mode::Ask);
    assert!(!steps.iter().any(|s| matches!(s, Step::ToolStart { .. } | Step::ToolEnd { .. })));
    assert_eq!(assistant_texts(&steps), ["Blue."]);
    assert_eq!(ends(&steps)[0].outcome, Outcome::Done);
}

#[test]
fn a_steer_is_delivered_in_its_turn_or_starts_the_next() {
    let (steps, stdin) = drive("claude-13-steer.jsonl", Mode::Ask);
    assert_eq!(stdin.len(), 3, "each message written at once");
    assert!(stdin.iter().all(|l| l["type"] == "user"));
    let marks: Vec<String> = steps
        .iter()
        .filter_map(|s| match s {
            Step::Delivered { id } => Some(format!("delivered {id}")),
            Step::TurnStarted => Some("started".to_owned()),
            Step::TurnEnded(_) => Some("ended".to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(marks, ["delivered u2", "ended", "started", "delivered u3", "ended"]);
    assert_eq!(assistant_texts(&steps), ["Pineapple, done.", "Pineapple."]);
    assert!(ends(&steps).iter().all(|e| e.outcome == Outcome::Done));
}

#[test]
fn each_turn_is_marked_by_the_echo_that_started_it() {
    let (steps, _) = drive("claude-13-steer.jsonl", Mode::Ask);
    let marks: Vec<String> = steps
        .iter()
        .filter_map(|s| match s {
            Step::TurnMark(m) => Some(format!("mark {m}")),
            Step::Delivered { id } => Some(format!("delivered {id}")),
            Step::TurnStarted => Some("started".to_owned()),
            Step::TurnEnded(_) => Some("ended".to_owned()),
            _ => None,
        })
        .collect();
    // The first message's echo marks turn 1; a steer inside it makes no
    // mark; one taken in after the result starts and marks turn 2.
    assert_eq!(
        marks,
        [
            "mark 13000000-0000-4000-8000-000000000001",
            "delivered u2",
            "ended",
            "started",
            "mark 13000000-0000-4000-8000-000000000003",
            "delivered u3",
            "ended"
        ]
    );
    // An echo without a uuid, or with one that isn't, marks nothing.
    let mut driver = ClaudeDriver::new(PathBuf::from("/w"), new_session_id(), "Hi".into());
    let mut out = Output::default();
    driver.start(&mut out);
    driver.on_line(
        json!({"type": "user", "isReplay": true, "uuid": "../x", "message": {"content": []}}),
        &mut out,
    );
    assert!(!out.steps.iter().any(|s| matches!(s, Step::TurnMark(_))));
    // A steer while idle starts its turn and marks it.
    driver.on_line(json!({"type": "result", "subtype": "success", "is_error": false}), &mut out);
    let mut out = Output::default();
    driver.on_cmd(
        SessionCmd::Steer(UserInput { id: "u9".into(), text: "More".into(), images: Vec::new() }),
        &mut out,
    );
    let mark = new_session_id();
    driver.on_line(
        json!({"type": "user", "isReplay": true, "uuid": mark, "message": {"content": []}}),
        &mut out,
    );
    assert_eq!(out.steps, [Step::TurnStarted, Step::TurnMark(mark), Step::Delivered { id: "u9".into() }]);
}

#[test]
fn a_steer_while_idle_starts_a_turn() {
    let mut driver = ClaudeDriver::new(PathBuf::from("/w"), new_session_id(), "Hi".into());
    let mut out = Output::default();
    driver.start(&mut out);
    let echo = json!({"type": "user", "isReplay": true, "message": {"role": "user", "content": []}});
    driver.on_line(echo.clone(), &mut out);
    driver.on_line(
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "Hi."}),
        &mut out,
    );
    assert!(!out.steps.iter().any(|s| matches!(s, Step::Delivered { .. } | Step::TurnStarted)));
    let mut out = Output::default();
    let input = UserInput { id: "u9".into(), text: "More".into(), images: Vec::new() };
    driver.on_cmd(SessionCmd::Steer(input), &mut out);
    assert_eq!(out.steps, [Step::TurnStarted]);
    assert_eq!(out.stdin.len(), 1);
    let mut out = Output::default();
    driver.on_line(echo.clone(), &mut out);
    assert_eq!(out.steps, [Step::Delivered { id: "u9".into() }]);
    // An echo nobody waits for is ignored.
    let mut out = Output::default();
    driver.on_line(echo, &mut out);
    assert!(out.steps.is_empty());
}

#[test]
fn slash_commands_answered_by_the_cli_are_notices() {
    let (steps, _) = drive("claude-14-slash.jsonl", Mode::Ask);
    let notices: Vec<&str> =
        steps.iter().filter_map(|s| if let Step::Notice(t) = s { Some(t.as_str()) } else { None }).collect();
    assert_eq!(
        notices,
        [
            "Context: 12k of 1M tokens",
            "Not enough messages to compact.",
            "Error: Not enough messages to compact.",
            COMPACTED,
            "Compacted."
        ]
    );
    assert!(assistant_texts(&steps).is_empty());
    assert!(!steps.iter().any(|s| matches!(s, Step::AnsweredModel(_) | Step::Context { .. })));
    assert_eq!(ends(&steps).len(), 3);
}

#[test]
fn images_go_before_the_text() {
    let block = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}});
    let input = UserInput { id: "u".into(), text: "What colour?".into(), images: vec![block.clone()] };
    let line: Value = serde_json::from_str(&input_line(&input)).unwrap();
    assert_eq!(line["message"]["content"], json!([block, {"type": "text", "text": "What colour?"}]));
    assert_eq!(serde_json::from_str::<Value>(&user_line("x")).unwrap()["message"]["content"][0]["text"], "x");
}

#[test]
fn the_clis_own_requests_are_declined() {
    let mut driver = ClaudeDriver::new(PathBuf::from("/w"), new_session_id(), "Hi".into());
    let mut out = Output::default();
    driver.start(&mut out);
    let mut out = Output::default();
    driver.on_line(
        json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "elicitation", "mcp_server_name": "x", "message": "Your token?"}}),
        &mut out,
    );
    let reply: Value = serde_json::from_str(&out.stdin[0]).unwrap();
    assert_eq!(
        reply["response"],
        json!({"subtype": "success", "request_id": "r1", "response": {"action": "decline"}})
    );
    assert_eq!(out.steps, [Step::Notice(crate::host::questions::MCP_DECLINED.into())]);
    assert!(!format!("{:?}", out.steps).contains("token"));
    let mut out = Output::default();
    driver.on_line(
        json!({"type": "control_request", "request_id": "r2", "request": {"subtype": "hook_callback"}}),
        &mut out,
    );
    let reply: Value = serde_json::from_str(&out.stdin[0]).unwrap();
    assert_eq!(reply["response"]["subtype"], "error");
    assert!(out.steps.is_empty());
}

fn init(session: &str) -> Value {
    json!({"type": "system", "subtype": "init", "session_id": session,
        "mcp_servers": [{"name": MCP_SERVER, "status": "connected"}]})
}

#[test]
fn a_copy_is_named_by_its_first_init() {
    let from = new_session_id();
    let copy = new_session_id();
    let mut mapper = ClaudeMapper::new(PathBuf::from("/w"), Some(from.clone()));
    mapper.set_forking(&from);
    mapper.turn_started();
    // Claude kept the source's id: not a copy, nothing reported.
    assert!(!mapper.feed(&init(&from)).iter().any(|s| matches!(s, Step::NativeId(_))));
    let steps = mapper.feed(&init(&copy));
    assert_eq!(
        steps.iter().filter(|s| matches!(s, Step::NativeId(_))).collect::<Vec<_>>(),
        [&Step::NativeId(copy.clone())]
    );
    assert!(matches!(steps[0], Step::NativeId(_)), "before anything that can end the turn");
    // Once.
    assert!(!mapper.feed(&init(&copy)).iter().any(|s| matches!(s, Step::NativeId(_))));
    // A thread that isn't forking never reports an id.
    let mut plain = ClaudeMapper::new(PathBuf::from("/w"), Some(from.clone()));
    assert!(!plain.feed(&init(&copy)).iter().any(|s| matches!(s, Step::NativeId(_))));
    // Not a session id: not taken.
    let mut odd = ClaudeMapper::new(PathBuf::from("/w"), None);
    odd.set_forking(&from);
    assert!(!odd.feed(&init("../x")).iter().any(|s| matches!(s, Step::NativeId(_))));
}

#[test]
fn the_cut_goes_once_claude_names_the_copy_or_the_process_ends() {
    let dir = tempfile::tempdir().unwrap();
    let (mut driver, path) = forking_driver(dir.path());
    let mut out = Output::default();
    driver.start(&mut out);
    assert_eq!(out.stdin.len(), 1, "the first message goes at once");
    driver.on_line(json!({"type": "system", "subtype": "hook_started"}), &mut out);
    assert!(path.exists(), "kept until Claude names the copy");
    let copy = new_session_id();
    driver.on_line(init(&copy), &mut out);
    assert!(!path.exists());
    assert!(out.steps.contains(&Step::NativeId(copy)));

    // Claude couldn't open it: it ends with an error and exits.
    let (mut driver, path) = forking_driver(dir.path());
    let mut out = Output::default();
    driver.start(&mut out);
    driver.on_line(json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "errors": ["No conversation found"]}), &mut out);
    assert!(path.exists());
    let steps = driver.on_exit(Some(1));
    assert!(!path.exists());
    assert!(steps.is_empty(), "the result already ended the turn");
    assert!(matches!(out.steps.last(), Some(Step::TurnEnded(end)) if end.outcome == Outcome::Failed));

    // The session ends without either: dropping the driver removes it.
    let (driver, path) = forking_driver(dir.path());
    drop(driver);
    assert!(!path.exists());
}
