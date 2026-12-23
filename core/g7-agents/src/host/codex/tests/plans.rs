// SPDX-License-Identifier: MPL-2.0
//! Plan mode and Codex's questions.

use super::*;

#[test]
fn a_plan_turn_with_a_question_as_captured() {
    let answers = || {
        QuestionReply::Answered(crate::host::agents::SecretAnswers::new(vec![api::Answer {
            id: "colour".into(),
            labels: vec!["Blue".into()],
            other: None,
        }]))
    };
    let (steps, lines) = play("codex-11-plan-question.jsonl", plan_settings(), answers);
    let expected: Vec<Value> = fixture("codex-11-plan-question.jsonl")
        .into_iter()
        .filter(|e| e["dir"] == "send")
        .map(|e| e["msg"].clone())
        .collect();
    // Every line the driver wrote is the capture's (the client version aside).
    assert_eq!(lines.len(), expected.len());
    for (ours, theirs) in lines.iter().zip(&expected) {
        let mut ours = ours.clone();
        if let Some(version) = ours.pointer_mut("/params/clientInfo/version") {
            *version = json!("0.1.17");
        }
        assert_eq!(&ours, theirs);
    }
    let plan: Vec<&Step> = steps
        .iter()
        .filter(|s| matches!(s, Step::PlanOpen { .. } | Step::PlanDelta { .. } | Step::PlanDone { .. }))
        .collect();
    assert_eq!(
        plan,
        [
            &Step::PlanOpen { key: "plan_1".into() },
            &Step::PlanDelta { key: "plan_1".into(), text: "1. Add notes.txt ".into() },
            &Step::PlanDelta { key: "plan_1".into(), text: "with blue.".into() },
            &Step::PlanDone { key: "plan_1".into(), text: "1. Add notes.txt with blue.\n2. Done.".into() },
        ]
    );
    assert!(steps.contains(&Step::Context { used: 19_384, max: 475_000 }));
    assert!(steps.contains(&Step::AnsweredModel("gpt-5.5-codex".into())));
    assert!(steps.contains(&Step::Notice(questions::MCP_DECLINED.into())));
    let limits = steps.iter().find_map(|s| if let Step::Limits(l) = s { Some(l) } else { None }).unwrap();
    assert_eq!((limits[0].window.as_str(), limits[0].state), ("300", api::LimitState::Warn));
    let mcp: Vec<&Step> = steps.iter().filter(|s| matches!(s, Step::Mcp { .. })).collect();
    assert_eq!(
        mcp.last().unwrap(),
        &&Step::Mcp { names: vec!["docs".into(), "tracker".into()], connected: 1, need_login: 1 }
    );
    assert!(matches!(steps.last(), Some(Step::TurnEnded(e)) if e.outcome == Outcome::Done));
    // Not one word of the question's text is in a step: it is the host's to show.
    assert!(!format!("{steps:?}").contains("Red or blue"));
}

#[test]
fn a_dismissed_question_answers_empty() {
    let (_, lines) = play("codex-11-plan-question.jsonl", plan_settings(), || QuestionReply::Dismissed);
    let reply = lines.iter().find(|l| l["id"] == 0 && l.get("result").is_some()).unwrap();
    assert_eq!(reply["result"], json!({"answers": {"colour": {"answers": []}}}));
}

#[test]
fn without_the_experimental_api_there_is_no_plan_mode() {
    let mut driver =
        CodexDriver::with_settings(PathBuf::from("/w"), plan_settings(), None, UserInput::text("Plan"));
    let mut out = Output::default();
    driver.start(&mut out);
    driver.on_line(json!({"id": 1, "error": {"code": -32600, "message": "unknown capability"}}), &mut out);
    let lines = sent(&out);
    assert_eq!(lines[1]["method"], "initialize");
    assert_eq!(lines[1]["params"]["capabilities"], Value::Null);
    let id = lines[1]["id"].clone();
    driver.on_line(json!({"id": id, "result": {}}), &mut out);
    let account = sent(&out).last().unwrap()["id"].clone();
    driver.on_line(json!({"id": account, "result": {"account": {"type": "chatgpt"}}}), &mut out);
    let thread = sent(&out).last().unwrap()["id"].clone();
    driver.on_line(json!({"id": thread, "result": {"thread": {"id": "th"}}}), &mut out);
    assert!(
        !sent(&out).iter().any(|l| l["method"] == "turn/start"),
        "a plan turn isn't sent without plan mode"
    );
    let Some(Step::TurnEnded(end)) = out.steps.last() else { panic!("{:?}", out.steps) };
    assert_eq!(end.error.as_ref().unwrap().code, PLAN_UNAVAILABLE_CODE);
    assert_eq!(end.error.as_ref().unwrap().message, PLAN_UNAVAILABLE);
}

#[test]
fn a_refused_collaboration_mode() {
    let refusal = json!({"code": -32600, "message": "turn/start.collaborationMode requires experimentalApi capability"});
    // Plan mode: the turn fails with the reason.
    let (mut driver, mut out) = started(plan_settings(), json!({"thread": {"id": "th"}}));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
    assert_eq!(turn["params"]["collaborationMode"]["mode"], "plan");
    driver.on_line(json!({"id": turn["id"], "error": refusal}), &mut out);
    assert!(
        matches!(out.steps.last(), Some(Step::TurnEnded(e)) if e.error.as_ref().unwrap().code == PLAN_UNAVAILABLE_CODE)
    );
    // Another mode: sent again without it, and never again.
    let settings = LaunchSettings { mode: Mode::Ask, ..plan_settings() };
    let (mut driver, mut out) = started(settings, json!({"thread": {"id": "th"}}));
    let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
    driver.on_line(json!({"id": turn["id"], "error": refusal}), &mut out);
    let again = sent(&out).into_iter().rev().find(|l| l["method"] == "turn/start").unwrap();
    assert_ne!(again["id"], turn["id"]);
    assert!(again["params"].get("collaborationMode").is_none());
    assert_eq!(again["params"]["input"], turn["params"]["input"]);
    assert!(!out.steps.iter().any(|s| matches!(s, Step::TurnEnded(_))));
    driver.on_line(json!({"id": again["id"], "result": {"turn": {"id": "tu"}}}), &mut out);
    driver
        .on_line(json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}), &mut out);
    driver.on_cmd(SessionCmd::Send(UserInput::text("More")), &mut out);
    let next = sent(&out).into_iter().rev().find(|l| l["method"] == "turn/start").unwrap();
    assert!(next["params"].get("collaborationMode").is_none());
}
