// SPDX-License-Identifier: MPL-2.0

use super::claude::{claude_model, exact_names, name_from_id};
use super::codex::mark_short;
use super::*;
use crate::api::{CommandKind, Limit, LimitState, ModelInfo};
use serde_json::json;
use std::ffi::OsString;
use std::path::Path;

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn model_ids_and_efforts_a_client_may_name() {
    for ok in ["opus", "claude-opus-5", "gpt-5.1-codex", "a"] {
        assert!(valid_model_id(ok), "{ok}");
    }
    for bad in ["", "-p", "--model", "a b", "a\tb", "a\u{7}", "x\u{2028}y", &"m".repeat(65)] {
        assert!(!valid_model_id(bad), "{bad:?}");
    }
    assert!(valid_model_id(&"m".repeat(64)));
    assert_eq!(effort_word("xhigh"), Some("xhigh"));
    assert_eq!(effort_word("ultra"), Some("ultra"));
    for bad in ["", "High", "high ", "--effort", "extreme"] {
        assert_eq!(effort_word(bad), None, "{bad:?}");
    }
}

#[test]
fn what_each_agent_can_do() {
    assert_eq!(can(AgentId::Claude, false).len(), 6);
    assert!(can(AgentId::Claude, false).contains(&Can::McpSwitch));
    assert!(!can(AgentId::Codex, true).contains(&Can::McpSwitch));
    assert!(can(AgentId::Codex, true).contains(&Can::Plan));
    assert!(!can(AgentId::Codex, false).contains(&Can::Plan));
    assert!(can(AgentId::Codex, false).contains(&Can::Steer));
}

#[test]
fn the_modes_each_agent_offers_in_its_own_order() {
    let auto_model = ModelInfo { auto: true, ..claude_model(&json!({"value": "default"})).unwrap() };
    let plain = claude_model(&json!({"value": "opus"})).unwrap();
    let installed = |id, can: Vec<Can>, models: Vec<ModelInfo>| AgentInfo {
        installed: true,
        can,
        models,
        ..AgentInfo::missing(id)
    };
    let claude = installed(AgentId::Claude, can(AgentId::Claude, true), vec![plain.clone(), auto_model]);
    assert_eq!(modes(&claude), [Mode::Auto, Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Full]);
    let no_auto = installed(AgentId::Claude, can(AgentId::Claude, true), vec![plain]);
    assert_eq!(modes(&no_auto), [Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Full], "no model may");
    let unprobed = installed(AgentId::Claude, can(AgentId::Claude, true), Vec::new());
    assert!(!modes(&unprobed).contains(&Mode::Auto));
    let codex = installed(AgentId::Codex, can(AgentId::Codex, true), Vec::new());
    assert_eq!(modes(&codex), [Mode::Ask, Mode::Auto, Mode::Full, Mode::Plan]);
    let old_codex = installed(AgentId::Codex, can(AgentId::Codex, false), Vec::new());
    assert_eq!(modes(&old_codex), [Mode::Ask, Mode::Auto, Mode::Full], "plan needs the experimental API");
    assert!(modes(&AgentInfo::missing(AgentId::Claude)).is_empty());
}

#[test]
fn claudes_answer_gives_models_and_commands_only() {
    let text = fixture("claude-10-initialize.jsonl");
    let mut found = None;
    for line in text.lines() {
        if let Some(catalog) = parse_claude_answer(line.as_bytes()) {
            found = Some(catalog);
            break;
        }
    }
    let catalog = found.expect("the answer");
    let ids: Vec<&str> = catalog.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["default", "opus", "sonnet", "haiku", "claude-opus-5", "claude-sonnet-4-6"]);
    let default = &catalog.models[0];
    assert!(default.default && default.short && default.images);
    // `supportsAutoMode`: only the default in the capture.
    let auto: Vec<bool> = catalog.models.iter().map(|m| m.auto).collect();
    assert_eq!(auto, [true, false, false, false, false, false]);
    assert_eq!(default.name, "Default (recommended)");
    assert_eq!(default.efforts, ["low", "medium", "high", "xhigh", "max"]);
    let full = catalog.models.iter().find(|m| m.id == "claude-opus-5").unwrap();
    assert!(!full.short && !full.default);
    // No effort support: no levels, even when some are listed.
    assert!(catalog.models.iter().find(|m| m.id == "haiku").unwrap().efforts.is_empty());
    // A level we don't know is dropped, not passed on.
    assert_eq!(catalog.models.iter().find(|m| m.id == "sonnet").unwrap().efforts, ["low", "high"]);
    // Exact names: an alias's from the entry its `resolvedModel` names,
    // else from that id's shape; a full id's is its own.
    let exact: Vec<Option<&str>> = catalog.models.iter().map(|m| m.exact.as_deref()).collect();
    assert_eq!(
        exact,
        [
            Some("Opus 5"),
            Some("Opus 5"),
            Some("Sonnet 5"),
            Some("Haiku 5"),
            Some("Opus 5"),
            Some("Sonnet 4.6")
        ]
    );
    let names: Vec<&str> = catalog.commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact", "context", "review", "login"]);
    assert_eq!(catalog.commands[2].hint.as_deref(), Some("[pr-number]"));
    assert!(catalog.commands.iter().all(|c| c.kind == CommandKind::Command));
    // The account in the fixture has a wrong type throughout; it is
    // never read, so nothing of it is anywhere in what we keep.
    let kept = format!("{catalog:?}");
    for secret in ["someone@example.org", "Example Org", "4242"] {
        assert!(!kept.contains(secret), "{secret}");
    }
}

#[test]
fn other_lines_and_failed_answers() {
    assert_eq!(parse_claude_answer(br#"{"type":"system","subtype":"hook_started"}"#), None);
    assert_eq!(
        parse_claude_answer(
            br#"{"type":"control_response","response":{"request_id":"other","subtype":"success"}}"#
        ),
        None
    );
    assert_eq!(parse_claude_answer(b"not json"), None);
    let failed = br#"{"type":"control_response","response":{"request_id":"g7-init-1","subtype":"error","error":"no"}}"#;
    assert_eq!(parse_claude_answer(failed), Some(ClaudeCatalog::default()));
    // An unexpected shape: an empty catalog, not a failure to answer.
    let odd = br#"{"type":"control_response","response":{"request_id":"g7-init-1","subtype":"success","response":{"models":"many","account":7}}}"#;
    assert_eq!(parse_claude_answer(odd), Some(ClaudeCatalog::default()));
    let mixed = br#"{"type":"control_response","response":{"request_id":"g7-init-1","subtype":"success","response":{"models":[3,{"value":"opus"},{"value":"-x"},{"value":"opus"}],"commands":[{"name":"/a b"},{"name":"/ok"}]}}}"#;
    let catalog = parse_claude_answer(mixed).unwrap();
    assert_eq!(catalog.models.len(), 1);
    assert_eq!(catalog.commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["ok"]);
}

#[test]
fn the_probe_runs_without_the_users_servers_or_a_session() {
    let args = claude_probe_args(Path::new("/run/g7/probe-mcp.json"));
    for flag in ["--no-session-persistence", "--strict-mcp-config", "--input-format", "--output-format"] {
        assert!(args.iter().any(|a| a == flag), "{flag}");
    }
    assert!(args.windows(2).any(|w| w == ["--mcp-config", "/run/g7/probe-mcp.json"]));
    for never in ["--bare", "--session-id", "--resume", "--model", "--permission-prompt-tool"] {
        assert!(!args.iter().any(|a| a == never), "{never}");
    }
    let line: Value = serde_json::from_str(&initialize_line()).unwrap();
    assert_eq!(line["request"]["subtype"], "initialize");
    assert_eq!(line["request_id"], PROBE_REQUEST_ID);
}

/// A stand-in for `claude` that answers the probe from a fixture.
#[tokio::test]
async fn the_probe_against_a_stand_in() {
    let dir = tempfile::tempdir().unwrap();
    let answer = fixture("claude-10-initialize.jsonl");
    let answer_path = dir.path().join("answer.jsonl");
    std::fs::write(&answer_path, answer).unwrap();
    let log = dir.path().join("stdin.log");
    let script = dir.path().join("claude");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nIFS= read -r line\nprintf '%s\\n' \"$line\" > '{}'\ncat '{}'\ncat > /dev/null\n",
            log.display(),
            answer_path.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let env = vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))];
    let catalog = probe_claude(&script, &env, dir.path()).await.unwrap();
    assert_eq!(catalog.models.len(), 6);
    let written: Value = serde_json::from_str(std::fs::read_to_string(&log).unwrap().trim()).unwrap();
    assert_eq!(written["request"]["subtype"], "initialize");
    // The empty config is gone after the run.
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("probe-mcp"))
        .collect();
    assert!(left.is_empty());
    // A CLI that never answers: no catalog, and the probe still ends.
    let silent = dir.path().join("silent");
    std::fs::write(&silent, "#!/bin/sh\ncat > /dev/null\n").unwrap();
    std::fs::set_permissions(&silent, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(probe_claude(&silent, &env, dir.path()).await, None);
}

#[test]
fn claude_limits_from_the_capture_and_the_spike_shape() {
    let text = fixture("claude-02-followup-approve.jsonl");
    let event: Value = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|l| l["type"] == "rate_limit_event")
        .unwrap();
    let limits = claude_limits(&event["rate_limit_info"]);
    assert_eq!(
        limits,
        [Limit {
            window: "seven_day".into(),
            used_pct: Some(91),
            resets_ms: Some(1_795_057_200_000),
            state: LimitState::Warn
        }]
    );
    let spike = json!({"status": "allowed", "resetsAt": 1795050000u64, "rateLimitType": "five_hour",
        "unifiedWindows": {"five_hour": {"utilization": 0.41, "resetsAt": 1795050000u64, "status": "allowed"},
                           "seven_day": {"resetsAt": 1795500000u64, "status": "allowed"}}});
    let limits = claude_limits(&spike);
    assert_eq!(limits.len(), 2);
    assert_eq!(
        (limits[0].window.as_str(), limits[0].used_pct, limits[0].state),
        ("five_hour", Some(41), LimitState::Ok)
    );
    assert_eq!((limits[1].used_pct, limits[1].resets_ms), (None, Some(1_795_500_000_000)));
    // Only the top level: one window from `rateLimitType`.
    let rejected = json!({"status": "rejected", "resetsAt": 1795050000u64, "rateLimitType": "five_hour", "utilization": 1.0});
    assert_eq!(
        claude_limits(&rejected),
        [Limit {
            window: "five_hour".into(),
            used_pct: Some(100),
            resets_ms: Some(1_795_050_000_000),
            state: LimitState::Reached
        }]
    );
    // A status word we haven't seen is ok; nothing without a window name.
    assert_eq!(
        claude_limits(&json!({"status": "allowed_soon", "rateLimitType": "x"}))[0].state,
        LimitState::Ok
    );
    assert!(claude_limits(&json!({"status": "rejected"})).is_empty());
}

#[test]
fn exact_names_come_from_resolved_ids_never_descriptions() {
    assert_eq!(name_from_id("claude-opus-5").as_deref(), Some("Opus 5"));
    assert_eq!(name_from_id("claude-sonnet-4-6").as_deref(), Some("Sonnet 4.6"));
    assert_eq!(name_from_id("claude-sonnet-4-6-20260101").as_deref(), Some("Sonnet 4.6"));
    assert_eq!(name_from_id("claude-fable-5-2").as_deref(), Some("Fable 5.2"));
    for odd in
        ["claude-opus", "claude-Opus-5", "claude-opus-5-6-7", "claude-opus-123", "gpt-5", "claude--5", ""]
    {
        assert_eq!(name_from_id(odd), None, "{odd}");
    }
    let model = |id: &str| ModelInfo {
        id: id.into(),
        name: id.into(),
        note: Some("Opus 4.9 for most work".into()),
        default: id == "default",
        efforts: Vec::new(),
        default_effort: None,
        images: true,
        short: !id.chars().any(|c| c.is_ascii_digit()),
        exact: None,
        auto: false,
    };
    let mut models = vec![model("default"), model("opus"), model("odd"), model("claude-x-1")];
    exact_names(&mut models, &[None, Some("claude-opus-9".into()), Some("weird-id".into()), None]);
    let exact: Vec<Option<&str>> = models.iter().map(|m| m.exact.as_deref()).collect();
    // No resolvedModel: nothing guessed, the description is never read.
    assert_eq!(exact, [None, Some("Opus 9"), Some("weird-id"), Some("claude-x-1")]);
}

#[test]
fn codex_models_pages_and_limits() {
    let text = fixture("codex-10-model-list.jsonl");
    let pages: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["dir"] == "recv" && e["msg"]["result"]["data"].is_array())
        .map(|e| e["msg"]["result"].clone())
        .collect();
    assert_eq!(pages.len(), 2);
    let mut models = Vec::new();
    assert_eq!(add_codex_models(&mut models, &pages[0]).as_deref(), Some("page-2"));
    assert_eq!(add_codex_models(&mut models, &pages[1]), None);
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["gpt-5.5-codex", "gpt-5.5", "gpt-5.4-mini"], "the hidden one is left out");
    let first = &models[0];
    assert!(first.default && first.images && !first.short);
    assert_eq!(first.efforts, ["low", "medium", "high", "xhigh", "max", "ultra"]);
    assert_eq!(first.default_effort.as_deref(), Some("medium"));
    assert!(!models[2].images, "text only");
    assert!(models.iter().all(|m| m.exact.as_deref() == Some(m.name.as_str())), "Codex names are exact");
    let short: Vec<bool> = models.iter().map(|m| m.short).collect();
    assert_eq!(short, [false, true, true], "the ones after the default are offered inline");
    let mut many: Vec<ModelInfo> =
        (0..6).map(|n| ModelInfo { id: format!("m{n}"), default: n == 1, ..models[1].clone() }).collect();
    mark_short(&mut many);
    let short: Vec<bool> = many.iter().map(|m| m.short).collect();
    assert_eq!(short, [true, false, true, true, false, false], "three at most");

    let snapshot = json!({"primary": {"usedPercent": 41, "windowDurationMins": 300, "resetsAt": 1795055175},
        "secondary": {"usedPercent": 85, "windowDurationMins": 10080, "resetsAt": 1795113266},
        "planType": "plus", "credits": {"hasCredits": true}, "rateLimitReachedType": null});
    let limits = codex_limits(&snapshot);
    assert_eq!(
        limits,
        [
            Limit {
                window: "300".into(),
                used_pct: Some(41),
                resets_ms: Some(1_795_055_175_000),
                state: LimitState::Ok
            },
            Limit {
                window: "10080".into(),
                used_pct: Some(85),
                resets_ms: Some(1_795_113_266_000),
                state: LimitState::Warn
            },
        ]
    );
    let reached = json!({"primary": {"usedPercent": 100, "windowDurationMins": 300}, "secondary": {"usedPercent": 20},
        "rateLimitReachedType": "rate_limit_reached"});
    let states: Vec<LimitState> = codex_limits(&reached).into_iter().map(|l| l.state).collect();
    assert_eq!(states, [LimitState::Reached, LimitState::Ok]);
    assert_eq!(codex_limits(&reached)[1].window, "secondary");

    let mut known = limits;
    merge_limits(
        &mut known,
        codex_limits(&json!({"primary": {"usedPercent": 50, "windowDurationMins": 300}})),
    );
    assert_eq!(known.len(), 2);
    assert_eq!(known[0].used_pct, Some(50));
}

#[test]
fn codex_skills_enabled_only() {
    let result = json!({"data": [{"cwd": "/w", "errors": [], "skills": [
        {"name": "review", "description": "Long text", "shortDescription": "Review a change", "enabled": true, "path": "/s/r", "scope": "user"},
        {"name": "off", "description": "x", "enabled": false, "path": "/s/o", "scope": "user"},
        {"name": "two words", "description": "x", "enabled": true, "path": "/s/t", "scope": "repo"},
        {"name": "plain", "description": "Plain one", "enabled": true, "path": "/s/p", "scope": "repo"}]}]});
    let entries = codex_skill_entries_of(&result);
    let paths: Vec<&str> = entries.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(paths, ["/s/r", "/s/p"]);
    let no_path =
        json!({"data": [{"skills": [{"name": "x", "description": "d", "enabled": true, "path": "rel/x"}]}]});
    assert!(codex_skill_entries_of(&no_path).is_empty(), "a relative path is no path");
    let skills = codex_skills_of(&result);
    let got: Vec<(&str, Option<&str>)> =
        skills.iter().map(|s| (s.name.as_str(), s.note.as_deref())).collect();
    assert_eq!(got, [("review", Some("Review a change")), ("plain", Some("Plain one"))]);
    assert!(skills.iter().all(|s| s.kind == CommandKind::Skill));
}
