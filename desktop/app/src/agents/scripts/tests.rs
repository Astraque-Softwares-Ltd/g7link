// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of the scripts' rules and of what a phone gets.

use g7_agents::api::{RunError, Script};

use super::*;

fn a_run(id: &str, phase: RunPhase, started_ms: u64) -> ScriptRun {
    ScriptRun {
        id: id.into(),
        thread_id: "t".into(),
        folder_id: "f".into(),
        script_id: "s0000000a".into(),
        name: "dev".into(),
        command: "npm run dev".into(),
        phase,
        exit: None,
        started_ms,
        ended_ms: None,
        by: Origin::launcher(),
        lines: Vec::new(),
        from: 0,
        dropped: 0,
        error: None,
    }
}

fn lines(from: u64, n: u64) -> Vec<String> {
    (from..from + n).map(|i| format!("line {i}")).collect()
}

fn folder_with(scripts: &[(&str, &str, &str)]) -> Folder {
    Folder {
        id: "f".into(),
        label: "shop".into(),
        path: "/home/me/shop".into(),
        exists: true,
        added_ms: 1,
        used_ms: 0,
        repo: false,
        mcp: true,
        mcp_seen: Vec::new(),
        checkpoints: true,
        follow_remote: false,
        scripts: scripts
            .iter()
            .map(|(id, name, command)| Script {
                id: (*id).into(),
                name: (*name).into(),
                command: (*command).into(),
            })
            .collect(),
        phone_scripts: false,
        last_modes: Vec::new(),
    }
}

#[test]
fn the_menu_lists_the_folders_scripts_with_the_run_of_each_here() {
    let folder = folder_with(&[("s0000000a", "dev", "npm run dev"), ("s0000000b", "test", "cargo test")]);
    let runs = [
        RunBrief {
            id: "0123456789abcdef".into(),
            script_id: "s0000000a".into(),
            name: "dev".into(),
            phase: RunPhase::Running,
            exit: None,
        },
        RunBrief {
            id: "fedcba9876543210".into(),
            script_id: "s0000000b".into(),
            name: "test".into(),
            phase: RunPhase::Failed,
            exit: Some(1),
        },
    ];
    let rows = menu_rows(Some(&folder), &runs);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["command"], "npm run dev", "the command shows in the menu");
    assert_eq!(rows[0]["run"], "0123456789abcdef");
    assert_eq!(rows[0]["running"], true);
    assert_eq!(rows[1]["run"], "", "an ended run isn't one to stop");
    assert_eq!(rows[1]["running"], false);
    assert!(menu_rows(None, &runs).is_empty(), "no folder, no scripts");
    assert!(menu_rows(Some(&folder_with(&[])), &runs).is_empty());
}

#[test]
fn running_runs_come_first_then_the_newest() {
    let mut runs = vec![
        a_run("a", RunPhase::Done, 30),
        a_run("b", RunPhase::Running, 10),
        a_run("c", RunPhase::Stopped, 20),
    ];
    sort_runs(&mut runs);
    assert_eq!(runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
}

#[test]
fn new_lines_follow_on_and_an_overlap_is_skipped() {
    let mut shown = ScriptRun { lines: lines(0, 3), ..a_run("r", RunPhase::Running, 1) };
    let got = ScriptRun { lines: lines(2, 3), from: 2, ..a_run("r", RunPhase::Running, 1) };
    assert_eq!(gap(&shown, &got), None);
    merge(&mut shown, got);
    assert_eq!(shown.lines, lines(0, 5));
    assert_eq!(shown.from, 0);
    let other = ScriptRun { lines: lines(5, 1), from: 5, ..a_run("x", RunPhase::Running, 1) };
    merge(&mut shown, other);
    assert_eq!(shown.lines.len(), 5, "another run's lines never mix in");
}

#[test]
fn a_gap_is_read_from_the_first_line_missing() {
    let shown = ScriptRun { lines: lines(0, 10), ..a_run("r", RunPhase::Running, 1) };
    let got = ScriptRun { lines: lines(250, 200), from: 250, ..a_run("r", RunPhase::Running, 1) };
    assert_eq!(gap(&shown, &got), Some(10), "script.output from line 10");
    let follows = ScriptRun { lines: lines(10, 1), from: 10, ..a_run("r", RunPhase::Running, 1) };
    assert_eq!(gap(&shown, &follows), None);
}

#[test]
fn lines_the_host_no_longer_keeps_are_counted_not_kept() {
    let mut shown = ScriptRun { lines: lines(0, 10), ..a_run("r", RunPhase::Running, 1) };
    let got = ScriptRun { lines: lines(40, 5), from: 40, ..a_run("r", RunPhase::Done, 1) };
    merge(&mut shown, got);
    assert_eq!(shown.from, 40);
    assert_eq!(shown.lines, lines(40, 5));
    assert_eq!(shown.dropped, 30);
    assert_eq!(shown.phase, RunPhase::Done, "the last word has the final phase");
}

#[test]
fn the_panel_keeps_the_newest_lines_within_its_bounds() {
    let mut shown = a_run("r", RunPhase::Running, 1);
    let total = api::MAX_RUN_LINES as u64 + 500;
    merge(&mut shown, ScriptRun { lines: lines(0, total), ..a_run("r", RunPhase::Running, 1) });
    assert_eq!(shown.lines.len(), api::MAX_RUN_LINES);
    assert_eq!(shown.from, 500);
    assert_eq!(shown.dropped, 500);
    assert_eq!(shown.lines.last().map(String::as_str), Some(format!("line {}", total - 1).as_str()));
    let mut wide = a_run("w", RunPhase::Running, 1);
    let long: Vec<String> = (0..200).map(|_| "x".repeat(4096)).collect();
    merge(&mut wide, ScriptRun { lines: long, ..a_run("w", RunPhase::Running, 1) });
    assert!(wide.lines.iter().map(String::len).sum::<usize>() <= api::MAX_RUN_BYTES);
    assert_eq!(wide.from + wide.lines.len() as u64, 200);
}

#[test]
fn a_failed_run_keeps_why() {
    let mut shown = a_run("r", RunPhase::Running, 1);
    let error = RunError { reason: "spawn".into(), message: "The shell couldn't be started.".into() };
    merge(&mut shown, ScriptRun { error: Some(error), exit: None, ..a_run("r", RunPhase::Failed, 1) });
    assert_eq!(shown.error.as_ref().map(|e| e.reason.as_str()), Some("spawn"));
    assert_eq!(run_json(&shown)["reason"], "spawn");
    assert_eq!(run_json(&shown)["exit"], Value::Null);
}

#[test]
fn a_phones_run_says_which_phone() {
    let run = ScriptRun { by: Origin::phone("d", "Pixel"), ..a_run("r", RunPhase::Running, 1) };
    assert_eq!(run_json(&run)["by"], "Pixel");
    assert_eq!(run_json(&a_run("r", RunPhase::Running, 1))["by"], "", "this PC's says nothing");
}

#[test]
fn add_to_message_takes_the_newest_lines_in_a_fence() {
    let all = lines(0, 100);
    let quote = quote_text("Output of dev:", &all).expect("a quote");
    let mut parts = quote.lines();
    assert_eq!(parts.next(), Some("Output of dev:"));
    assert_eq!(parts.next(), Some("```"));
    let body: Vec<&str> = quote.lines().skip(2).take_while(|l| *l != "```").collect();
    assert_eq!(body.len(), QUOTE_LINES);
    assert_eq!(body.first(), Some(&"line 60"));
    assert_eq!(body.last(), Some(&"line 99"));
    assert!(quote_text("Output of dev:", &[]).is_none(), "nothing to add");
    assert!(quote_text("Output of dev:", &["  ".into()]).is_none());
}

#[test]
fn add_to_message_stays_within_two_thousand_characters() {
    let long: Vec<String> = (0..40).map(|i| format!("{i:02}{}", "é".repeat(98))).collect();
    let quote = quote_text("Output of dev:", &long).expect("a quote");
    let body: String = quote.lines().skip(2).take_while(|l| *l != "```").collect::<Vec<_>>().join("\n");
    assert!(body.chars().count() <= QUOTE_CHARS);
    assert!(body.ends_with(&long[39]), "the newest line is whole");
    let one = vec!["y".repeat(5_000)];
    let cut = quote_text("Output of dev:", &one).expect("a quote");
    let body: String = cut.lines().skip(2).take_while(|l| *l != "```").collect();
    assert_eq!(body.chars().count(), QUOTE_CHARS, "a single long line keeps its end");
}

#[test]
fn a_fence_is_longer_than_any_backticks_in_the_output() {
    let quote = quote_text("Output of docs:", &["```rust".into(), "fn x() {}".into(), "```".into()]).unwrap();
    assert!(quote.contains("\n````\n```rust"));
    assert!(quote.ends_with("```\n````"));
    assert_eq!(with_quote("", "Q"), "Q");
    assert_eq!(with_quote("Why does this fail?  \n", "Q"), "Why does this fail?\n\nQ");
}

#[test]
fn a_phones_requests_always_go_as_that_phone() {
    let phone = DeviceId([7; 32]);
    let run = phone_run_params(&phone, "Pixel", "t".into(), "s0000000a".into());
    let by = run.by.expect("a phone's by");
    assert_eq!(by.kind, OriginKind::Phone);
    assert_eq!(by.device_id.as_deref(), Some(phone.to_string().as_str()));
    assert_eq!(by.device_name.as_deref(), Some("Pixel"));
    let stop = phone_stop_params(&phone, "Pixel", "0123456789abcdef".into());
    assert_eq!(stop.by.map(|b| b.kind), Some(OriginKind::Phone));
}

#[test]
fn a_run_reaches_a_phone_without_its_command() {
    let phone = DeviceId([7; 32]);
    let run = ScriptRun {
        by: Origin::phone(phone.to_string(), "Pixel"),
        lines: vec!["ready".into()],
        error: Some(RunError { reason: "signal".into(), message: "killed".into() }),
        ..a_run("0123456789abcdef", RunPhase::Failed, 1)
    };
    let wire = wire_run(&run);
    let json = serde_json::to_string(&wire).unwrap();
    assert!(!json.contains("npm run dev"), "the command never leaves: {json}");
    assert_eq!(wire.phase, "failed");
    assert_eq!(wire.by.as_deref(), Some("Pixel"));
    assert_eq!(wire.reason.as_deref(), Some("signal"));
    assert_eq!(run_by(&run), Some(phone));
    assert_eq!(run_by(&a_run("r", RunPhase::Running, 1)), None, "this PC's");
    assert_eq!(wire_run(&a_run("r", RunPhase::Running, 1)).by, None);
}

#[test]
fn setups_form_is_read_as_the_list_the_host_checks() {
    let list = wanted(r#"[{"id":"s0000000a","name":" dev ","command":" npm run dev "},{"name":"test","command":"cargo test"},{"id":"../x","name":"x","command":"y"}]"#)
        .expect("the shape");
    assert_eq!(list[0].id.as_deref(), Some("s0000000a"));
    assert_eq!(list[0].name, "dev");
    assert_eq!(list[0].command, "npm run dev");
    assert_eq!(list[1].id, None, "a new one gets its id from the host");
    assert_eq!(list[2].id, None, "an id that isn't one is dropped");
    assert!(wanted("{}").is_none());
    let thirteen: Vec<Value> =
        (0..13).map(|i| json!({ "name": format!("s{i}"), "command": "true" })).collect();
    assert!(wanted(&Value::Array(thirteen).to_string()).is_none(), "up to 12");
}
