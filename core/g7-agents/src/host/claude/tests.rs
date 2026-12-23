// SPDX-License-Identifier: MPL-2.0

mod driver;
mod launch;
mod mapper;

use super::*;
use crate::api::Outcome;
use crate::api::{ApprovalKind, Phase, ToolClass, ToolStatus};
use crate::host::catalog;
use std::io::Write;
use std::path::Path;

/// The stdout lines of a fixture, without our markers.
pub(crate) fn fixture_lines(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

/// Feeds a fixture as the session would: a turn starts at each user
/// line we wrote (or at the start when there's none), an interrupt
/// marker marks the interrupt sent.
fn run(name: &str) -> Vec<Step> {
    let mut mapper = ClaudeMapper::new(PathBuf::from("/work"), None);
    let lines = fixture_lines(name);
    if !lines.iter().any(|l| l.get("_stdin").is_some()) {
        mapper.turn_started();
    }
    let mut steps = Vec::new();
    for line in lines {
        if let Some(stdin) = line.get("_stdin") {
            match stdin.get("type").and_then(Value::as_str) {
                Some("user") => mapper.turn_started(),
                Some("control_request") if mapper.turn_running() => mapper.interrupt_sent(),
                _ => {}
            }
            continue;
        }
        if let Some(code) = line.get("_exit") {
            steps.extend(mapper.on_exit(code.as_i64().map(|c| c as i32)));
            continue;
        }
        steps.extend(mapper.feed(&line));
    }
    steps
}

fn ends(steps: &[Step]) -> Vec<&TurnEnd> {
    steps.iter().filter_map(|s| if let Step::TurnEnded(e) = s { Some(e) } else { None }).collect()
}

fn tool_ends(steps: &[Step]) -> Vec<(&str, ToolStatus)> {
    steps
        .iter()
        .filter_map(|s| {
            if let Step::ToolEnd { key, status, .. } = s { Some((key.as_str(), *status)) } else { None }
        })
        .collect()
}

fn assistant_texts(steps: &[Step]) -> Vec<&str> {
    steps
        .iter()
        .filter_map(|s| if let Step::AssistantDone { text, .. } = s { Some(text.as_str()) } else { None })
        .collect()
}

fn settings(mode: Mode, model: Option<&str>, effort: Option<&str>, mcp: bool) -> LaunchSettings {
    LaunchSettings {
        mode,
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        mcp,
        default_model: None,
        default_effort: None,
    }
}

/// Drives a fixture through the driver: `_stdin` lines are the host's
/// messages (`_steer`: sent while it worked), the first one starts it.
fn drive(name: &str, mode: Mode) -> (Vec<Step>, Vec<Value>) {
    let mut driver: Option<ClaudeDriver> = None;
    let mut out = Output::default();
    for line in fixture_lines(name) {
        if let Some(stdin) = line.get("_stdin") {
            let input = UserInput {
                id: line["_id"].as_str().unwrap_or_default().to_owned(),
                text: stdin.pointer("/message/content/0/text").and_then(Value::as_str).unwrap().to_owned(),
                images: Vec::new(),
            };
            match driver.as_mut() {
                None => {
                    let mut d = ClaudeDriver::with_settings(
                        PathBuf::from("/work"),
                        "11111111-2222-4333-8444-555555555555".into(),
                        &settings(mode, None, None, true),
                        input,
                    );
                    d.start(&mut out);
                    driver = Some(d);
                }
                Some(d) if line["_steer"] == true => d.on_cmd(SessionCmd::Steer(input), &mut out),
                Some(d) => d.on_cmd(SessionCmd::Send(input), &mut out),
            }
            continue;
        }
        driver.as_mut().unwrap().on_line(line, &mut out);
    }
    let stdin = out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    (out.steps, stdin)
}

fn forking_driver(dir: &Path) -> (ClaudeDriver, PathBuf) {
    let (cut, _) = CutFile::create(dir).unwrap();
    let path = cut.path().to_owned();
    let from = new_session_id();
    let start = ForkStart { resume: path.to_string_lossy().into_owned(), from, cut: Some(cut) };
    let driver = ClaudeDriver::forking(
        PathBuf::from("/w"),
        &LaunchSettings::new(Mode::Ask),
        UserInput::text("Hi"),
        start,
    );
    (driver, path)
}
