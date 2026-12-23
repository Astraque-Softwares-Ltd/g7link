// SPDX-License-Identifier: MPL-2.0
//! Turns: denied, steered, marked and compacted.

use super::*;

#[test]
fn denying_with_words_declines_then_stops_the_turn() {
    let (mut driver, _) = driver_started();
    let mut out = Output::default();
    driver.on_line(
        json!({"method": "item/fileChange/requestApproval", "id": 0, "params": {"itemId": "fc", "threadId": "th_1", "turnId": "tu_1"}}),
        &mut out,
    );
    let (id, _) = out.approvals.pop().unwrap();
    let mut out = Output::default();
    driver.on_answer(id, Answer::DenySaying("Use a temp dir".into()), &mut out);
    let lines: Vec<Value> = out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines[0], json!({"jsonrpc": "2.0", "id": 0, "result": {"decision": "decline"}}));
    assert_eq!(lines[1]["method"], "turn/interrupt");
    assert_eq!(lines[1]["params"], json!({"threadId": "th_1", "turnId": "tu_1"}));
    assert!(!format!("{lines:?}").contains("temp dir"), "the words go as the next turn, not now");
    // A plain denial doesn't stop the turn.
    let mut out = Output::default();
    driver.on_line(
        json!({"method": "item/commandExecution/requestApproval", "id": 1, "params": {"itemId": "c", "command": "ls"}}),
        &mut out,
    );
    let (id, _) = out.approvals.pop().unwrap();
    let mut out = Output::default();
    driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::User), &mut out);
    assert_eq!(out.stdin.len(), 1);
}

#[test]
fn a_deny_codex_can_only_take_as_cancel_says_the_turn_stopped() {
    let (mut driver, _) = driver_started();
    let mut out = Output::default();
    // Spike 5a: an escalation in "Ask for approval" offers no `decline`.
    driver.on_line(
        json!({"method": "item/commandExecution/requestApproval", "id": 4, "params": {"itemId": "c", "command": "curl",
            "availableDecisions": ["accept", {"acceptWithExecpolicyAmendment": {}}, "cancel"]}}),
        &mut out,
    );
    let (id, spec) = out.approvals.pop().unwrap();
    assert!(spec.deny_stops, "Deny says it stops the turn");
    let mut out = Output::default();
    driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::User), &mut out);
    assert_eq!(sent(&out)[0]["result"], json!({"decision": "cancel"}));
    assert_eq!(out.steps, [Step::Notice(DENY_STOPPED.into())]);
    // One that may be declined stops nothing and says nothing.
    let mut out = Output::default();
    driver.on_line(
        json!({"method": "item/fileChange/requestApproval", "id": 5, "params": {"itemId": "fc",
            "availableDecisions": ["accept", "decline", "cancel"]}}),
        &mut out,
    );
    let (id, spec) = out.approvals.pop().unwrap();
    assert!(!spec.deny_stops);
    let mut out = Output::default();
    driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::User), &mut out);
    assert_eq!(sent(&out)[0]["result"], json!({"decision": "decline"}));
    assert!(out.steps.is_empty());
    // A request that timed out was not the user's denial.
    let mut out = Output::default();
    driver.on_line(
        json!({"method": "item/commandExecution/requestApproval", "id": 6, "params": {"itemId": "c2", "command": "ls",
            "availableDecisions": ["accept", "cancel"]}}),
        &mut out,
    );
    let (id, _) = out.approvals.pop().unwrap();
    let mut out = Output::default();
    driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::Expired), &mut out);
    assert!(out.steps.is_empty());
}

#[test]
fn decisions() {
    assert_eq!(CodexDriver::decision(&Answer::Allow, false), "accept");
    assert_eq!(CodexDriver::decision(&Answer::Deny(crate::host::agents::DenyReason::User), true), "decline");
    assert_eq!(
        CodexDriver::decision(&Answer::Deny(crate::host::agents::DenyReason::Expired), false),
        "cancel"
    );
    assert_eq!(CodexDriver::decision(&Answer::DenySaying("x".into()), true), "decline");
    assert_eq!(CodexDriver::decision(&Answer::DenySaying("x".into()), false), "cancel");
}

#[test]
fn unknown_server_requests_are_refused() {
    let mut mapper = CodexMapper::new(PathBuf::from("/w"));
    let req = json!({"method":"item/tool/call","id":7,"params":{}});
    assert_eq!(mapper.server_request(&req), ServerRequest::Unsupported);
    let req = json!({"method":"item/tool/requestUserInput","id":8,"params":{"questions":[]}});
    assert_eq!(mapper.server_request(&req), ServerRequest::EmptyQuestion);
}

#[test]
fn steering_the_running_turn() {
    let (mut driver, mut out) = started(LaunchSettings::new(Mode::Ask), json!({"thread": {"id": "th"}}));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
    driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_1"}}}), &mut out);
    let mut out = Output::default();
    let image = json!({"type": "localImage", "path": "/data/images/th/a.png"});
    let input = UserInput { id: "u2".into(), text: "Use blue".into(), images: vec![image.clone()] };
    driver.on_cmd(SessionCmd::Steer(input), &mut out);
    let steer = sent(&out).pop().unwrap();
    assert_eq!(steer["method"], "turn/steer");
    assert_eq!(
        steer["params"],
        json!({"threadId": "th", "expectedTurnId": "tu_1", "input": [image, {"type": "text", "text": "Use blue", "text_elements": []}]})
    );
    driver.on_line(json!({"id": steer["id"], "result": {"turnId": "tu_1"}}), &mut out);
    assert_eq!(out.steps, [Step::Delivered { id: "u2".into() }]);
    // A mismatch: it goes as the next turn when this one ends.
    let mut out = Output::default();
    driver.on_cmd(
        SessionCmd::Steer(UserInput { id: "u3".into(), text: "Late".into(), images: Vec::new() }),
        &mut out,
    );
    let steer = sent(&out).pop().unwrap();
    driver
        .on_line(json!({"id": steer["id"], "error": {"code": -32600, "message": "turn mismatch"}}), &mut out);
    assert!(out.steps.is_empty());
    driver.on_line(
        json!({"method": "turn/completed", "params": {"turn": {"id": "tu_1", "status": "completed"}}}),
        &mut out,
    );
    let marks: Vec<&Step> =
        out.steps.iter().filter(|s| matches!(s, Step::TurnEnded(_) | Step::TurnStarted)).collect();
    assert_eq!(marks.len(), 2);
    assert!(matches!(marks[1], Step::TurnStarted));
    let next = sent(&out).pop().unwrap();
    assert_eq!(
        (next["method"].as_str(), next["params"]["input"][0]["text"].as_str()),
        (Some("turn/start"), Some("Late"))
    );
    driver.on_line(json!({"id": next["id"], "result": {"turn": {"id": "tu_2"}}}), &mut out);
    assert_eq!(out.steps.last(), Some(&Step::Delivered { id: "u3".into() }));
}

fn turn_marks(steps: &[Step]) -> Vec<&str> {
    steps.iter().filter_map(|s| if let Step::TurnMark(m) = s { Some(m.as_str()) } else { None }).collect()
}

#[test]
fn each_turn_is_marked_by_its_id_once() {
    let (steps, _) = play("codex-11-plan-question.jsonl", plan_settings(), || QuestionReply::Dismissed);
    assert_eq!(turn_marks(&steps), ["019a0000-0000-7000-8000-0000000000f1"]);
    // The notice may come before the reply; a steer keeps the turn's mark.
    let (mut driver, mut out) = started(LaunchSettings::new(Mode::Ask), json!({"thread": {"id": "th"}}));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
    driver.on_line(
        json!({"method": "turn/started", "params": {"threadId": "th", "turn": {"id": "tu_1"}}}),
        &mut out,
    );
    driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_1"}}}), &mut out);
    driver.on_cmd(
        SessionCmd::Steer(UserInput { id: "u2".into(), text: "And".into(), images: Vec::new() }),
        &mut out,
    );
    let steer = sent(&out).pop().unwrap();
    driver.on_line(json!({"id": steer["id"], "result": {"turnId": "tu_1"}}), &mut out);
    assert_eq!(turn_marks(&out.steps), ["tu_1"]);
    let at = |step: &Step| out.steps.iter().position(|s| s == step).unwrap();
    assert!(at(&Step::TurnMark("tu_1".into())) < at(&Step::Delivered { id: "u2".into() }));
    // An id that can't be a mark is none.
    driver
        .on_line(json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}), &mut out);
    let mut out = Output::default();
    driver.on_cmd(SessionCmd::Send(UserInput::text("Next")), &mut out);
    let turn = sent(&out).pop().unwrap();
    driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "a/b"}}}), &mut out);
    assert!(turn_marks(&out.steps).is_empty());
}

#[test]
fn compact_and_skills() {
    let (mut driver, mut out) = started(LaunchSettings::new(Mode::Ask), json!({"thread": {"id": "th"}}));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
    driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_1"}}}), &mut out);
    driver
        .on_line(json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}), &mut out);
    let mut out = Output::default();
    driver.on_cmd(SessionCmd::Send(UserInput::text("/compact")), &mut out);
    let compact = sent(&out).pop().unwrap();
    assert_eq!(
        (compact["method"].as_str(), &compact["params"]),
        (Some("thread/compact/start"), &json!({"threadId": "th"}))
    );
    driver.on_line(json!({"id": compact["id"], "result": {}}), &mut out);
    driver.on_line(
        json!({"method": "thread/compacted", "params": {"threadId": "th", "turnId": "x"}}),
        &mut out,
    );
    assert_eq!(out.steps[0], Step::Notice(COMPACTED.into()));
    assert!(matches!(&out.steps[1], Step::TurnEnded(e) if e.outcome == Outcome::Done));
    // A message naming a skill: the folder's skills first, then the turn with it.
    let mut out = Output::default();
    driver.on_cmd(SessionCmd::Send(UserInput::text("/review the parser")), &mut out);
    let skills = sent(&out).pop().unwrap();
    assert_eq!(
        (skills["method"].as_str(), &skills["params"]),
        (Some("skills/list"), &json!({"cwds": ["/w"]}))
    );
    driver.on_line(
        json!({"id": skills["id"], "result": {"data": [{"cwd": "/w", "errors": [], "skills": [
            {"name": "review", "description": "d", "enabled": true, "path": "/s/review/SKILL.md", "scope": "user"},
            {"name": "off", "description": "d", "enabled": false, "path": "/s/off", "scope": "user"}]}]}}),
        &mut out,
    );
    let turn = sent(&out).pop().unwrap();
    assert_eq!(
        turn["params"]["input"],
        json!([{"type": "skill", "name": "review", "path": "/s/review/SKILL.md"},
               {"type": "text", "text": "/review the parser", "text_elements": []}])
    );
    // Asked once per process.
    driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_3"}}}), &mut out);
    driver
        .on_line(json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}), &mut out);
    let mut out = Output::default();
    driver.on_cmd(SessionCmd::Send(UserInput::text("/off now")), &mut out);
    let turn = sent(&out).pop().unwrap();
    assert_eq!(turn["method"], "turn/start");
    assert_eq!(turn["params"]["input"].as_array().unwrap().len(), 1, "a disabled skill is plain text");
}
