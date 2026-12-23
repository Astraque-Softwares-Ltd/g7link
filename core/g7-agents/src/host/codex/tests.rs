// SPDX-License-Identifier: MPL-2.0

mod mapper;
mod plans;
mod schema;
mod starting;
mod turns;

use super::items::command_text;
use super::*;
use crate::api::Outcome;
use crate::api::{ApprovalKind, Phase, ReviewStatus, ToolClass, ToolReview, ToolStatus};
use std::path::Path;

fn fixture(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

/// Feeds the `recv` lines of a fixture to a mapper.
fn run(name: &str) -> (Vec<Step>, Vec<ServerRequest>) {
    let mut mapper = CodexMapper::new(PathBuf::from("/work"));
    let mut steps = Vec::new();
    let mut requests = Vec::new();
    for entry in fixture(name) {
        let msg = &entry["msg"];
        match entry["dir"].as_str() {
            Some("send") if msg["method"] == "turn/start" => mapper.turn_started(),
            Some("recv") if msg.get("method").is_some() && msg.get("id").is_some() => {
                requests.push(mapper.server_request(msg));
            }
            Some("recv") if msg.get("method").is_some() => steps.extend(mapper.notification(msg)),
            _ => {}
        }
    }
    (steps, requests)
}

fn end(steps: &[Step]) -> &TurnEnd {
    let ends: Vec<_> =
        steps.iter().filter_map(|s| if let Step::TurnEnded(e) = s { Some(e) } else { None }).collect();
    assert_eq!(ends.len(), 1);
    ends[0]
}

/// The driver up to its first `turn/start`; the lines it wrote.
fn driver_started() -> (CodexDriver, Vec<Value>) {
    let mut driver = CodexDriver::new(PathBuf::from("/w"), Mode::Ask, None, "Hi".into());
    let mut out = Output::default();
    driver.start(&mut out);
    for reply in [
        json!({"id": 1, "result": {}}),
        json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
        json!({"id": 3, "result": {"thread": {"id": "th_1"}}}),
        json!({"id": 4, "result": {"turn": {"id": "tu_1"}}}),
    ] {
        driver.on_line(reply, &mut out);
    }
    let lines = out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    (driver, lines)
}

fn plan_settings() -> LaunchSettings {
    LaunchSettings {
        mode: Mode::Plan,
        model: None,
        effort: None,
        mcp: true,
        default_model: Some("gpt-5.5-codex".into()),
        default_effort: Some("medium".into()),
    }
}

fn sent(out: &Output) -> Vec<Value> {
    out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// Plays a capture against the driver: its `recv` lines go in, a question
/// is answered with `reply`; the lines the driver writes and its steps.
fn play(name: &str, settings: LaunchSettings, reply: impl Fn() -> QuestionReply) -> (Vec<Step>, Vec<Value>) {
    let first = fixture(name)
        .iter()
        .find(|e| e["msg"]["method"] == "turn/start")
        .and_then(|e| e["msg"]["params"]["input"][0]["text"].as_str().map(str::to_owned))
        .unwrap();
    let mut driver =
        CodexDriver::with_settings(PathBuf::from("/work"), settings, None, UserInput::text(first));
    let mut out = Output::default();
    driver.start(&mut out);
    for entry in fixture(name) {
        if entry["dir"] != "recv" {
            continue;
        }
        driver.on_line(entry["msg"].clone(), &mut out);
        for (id, _) in std::mem::take(&mut out.questions) {
            driver.on_question_reply(id, reply(), &mut out);
        }
    }
    let lines = sent(&out);
    (out.steps, lines)
}

fn started(settings: LaunchSettings, thread_result: Value) -> (CodexDriver, Output) {
    let mut driver = CodexDriver::with_settings(PathBuf::from("/w"), settings, None, UserInput::text("Hi"));
    let mut out = Output::default();
    driver.start(&mut out);
    for reply in [
        json!({"id": 1, "result": {}}),
        json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
        json!({"id": 3, "result": thread_result}),
    ] {
        driver.on_line(reply, &mut out);
    }
    (driver, out)
}
