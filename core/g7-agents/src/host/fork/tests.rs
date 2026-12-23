// SPDX-License-Identifier: MPL-2.0

mod cut;
mod processes;

use super::app_server::{FORK_ID, INIT_ID, PLAIN_INIT_ID};
use super::cut::{check_config, claude_start, has_mark, is_check_config_name};
use super::*;
use crate::api::AgentInfo;
use crate::host::claude::CutFile;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

const SESSION: &str = "5e55e55e-0000-4000-8000-000000000001";
const A1: &str = "a1111111-1111-4111-8111-111111111111";
const B1: &str = "b1111111-1111-4111-8111-111111111111";
const C1: &str = "c1111111-1111-4111-8111-111111111111";
const CODEX_COPY: &str = "019a7c10-0000-7000-8000-00000000c001";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

/// The fixture's lines, each with its newline.
fn transcript_lines() -> Vec<Vec<u8>> {
    fixture("claude-20-transcript.jsonl").split_inclusive(|&b| b == b'\n').map(<[u8]>::to_vec).collect()
}

/// The bytes before the line that has `"uuid":"<mark>"` as written.
fn before_mark(bytes: &[u8], mark: &str) -> Vec<u8> {
    let text = std::str::from_utf8(bytes).unwrap();
    let at = text.find(&format!("\"uuid\":\"{mark}\"")).unwrap();
    bytes[..text[..at].rfind('\n').map_or(0, |i| i + 1)].to_vec()
}

fn mark(text: &str) -> NativeMark {
    NativeMark::new(text).unwrap()
}

fn cut_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

#[test]
fn marks() {
    for good in [A1, "019a7c10-0000-7000-8000-00000000b001", "tu_1", &"x".repeat(MAX_MARK)] {
        assert!(is_mark(good), "{good}");
    }
    for bad in ["", "a/b", "../x", "a b", "é", "a\n", &"x".repeat(MAX_MARK + 1)] {
        assert!(!is_mark(bad), "{bad:?}");
        assert!(NativeMark::new(bad).is_none());
    }
    assert_eq!(serde_json::to_value(mark(A1)).unwrap(), json!(A1));
    assert!(serde_json::from_value::<NativeMark>(json!("../x")).is_err());
}

#[test]
fn hints_round_trip_and_refuse_what_isnt_a_session() {
    let hint = LaunchHint::new(AgentId::Claude, SESSION, Some(&mark(B1))).unwrap();
    let text = hint.encode();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({"agent": "claude", "from": SESSION, "mark": B1})
    );
    assert_eq!(LaunchHint::decode(&text), Some(hint));
    let whole = LaunchHint::new(AgentId::Codex, "019a7c10-0000-7000-8000-00000000a001", None).unwrap();
    assert_eq!(LaunchHint::decode(&whole.encode()), Some(whole));
    // Claude's sessions are lowercase UUIDs: never a path, never a name.
    for from in [
        "/run/user/1000/g7-agents/cut/0123456789abcdef.jsonl",
        "../x",
        "5E55E55E-0000-4000-8000-000000000001",
        "",
    ] {
        assert!(LaunchHint::new(AgentId::Claude, from, None).is_none(), "{from}");
    }
    for text in [
        r#"{"agent":"claude","from":"../x"}"#,
        r#"{"agent":"codex","from":"a b"}"#,
        r#"{"agent":"claude","from":"5e55e55e-0000-4000-8000-000000000001","mark":"a/b"}"#,
        r#"{"agent":"gemini","from":"x"}"#,
        "not json",
    ] {
        assert!(LaunchHint::decode(text).is_none(), "{text}");
    }
}

fn turn(n: u32, mark: Option<&str>, cut: bool) -> TurnRow {
    TurnRow { native_mark: mark.map(str::to_owned), cut, ..TurnRow::new(n, u64::from(n) * 10, 0) }
}

#[test]
fn where_a_copy_ends() {
    let turns = [turn(1, Some("m1"), false), turn(2, Some("m2"), false), turn(3, Some("m3"), false)];
    let at = |m: &str| Some(Through::Mark(mark(m)));
    // Claude cuts before the next turn's line; Codex keeps through the turn.
    assert_eq!(through(AgentId::Claude, &turns, 1), at("m2"));
    assert_eq!(through(AgentId::Codex, &turns, 1), at("m1"));
    assert_eq!(through(AgentId::Claude, &turns, 3), Some(Through::Latest));
    assert_eq!(through(AgentId::Codex, &turns, 3), at("m3"));
    assert_eq!(through(AgentId::Claude, &turns, 9), None, "no such turn");
    assert_eq!(through(AgentId::Claude, &turns, 0), None, "before turn 1 is no copy");
    // Turns G7 didn't run (brought in) have no marks.
    let brought =
        [turn(1, None, false), turn(2, None, false), turn(3, Some("m3"), false), turn(4, Some("m4"), false)];
    assert_eq!(through(AgentId::Claude, &brought, 1), None);
    assert_eq!(through(AgentId::Codex, &brought, 1), None);
    assert_eq!(through(AgentId::Claude, &brought, 2), at("m3"), "Claude only needs the next turn's mark");
    assert_eq!(through(AgentId::Codex, &brought, 2), None);
    assert_eq!(through(AgentId::Codex, &brought, 3), at("m3"));
    // From the latest message, without marks: the whole session.
    assert_eq!(through(AgentId::Codex, &brought[..2], 2), Some(Through::Latest));
    assert_eq!(through(AgentId::Claude, &brought[..2], 2), Some(Through::Latest));
    // Cut turns are not in the session any more.
    let rewound = [
        turn(1, Some("m1"), false),
        turn(2, Some("m2"), true),
        turn(3, Some("m3"), true),
        turn(4, Some("m4"), false),
    ];
    assert_eq!(through(AgentId::Claude, &rewound, 1), at("m4"));
    assert_eq!(through(AgentId::Claude, &rewound, 2), None);
    assert_eq!(through(AgentId::Codex, &rewound, 4), at("m4"));
    // A mark that isn't one is no mark.
    let odd = [turn(1, Some("m1"), false), turn(2, Some("../x"), false)];
    assert_eq!(through(AgentId::Claude, &odd, 1), None);
    assert_eq!(Through::Latest.mark(), None);
    assert_eq!(at("m1").unwrap().mark(), Some(&mark("m1")));
}

fn reply(id: u64, result: Value) -> Value {
    json!({"id": id, "result": result})
}

#[test]
fn the_codex_exchange() {
    let params = codex::fork_params("th", Some("tu_1"), "/w", Mode::Ask);
    let mut fork = CodexFork::new(params.clone());
    assert_eq!(fork.start()["method"], "initialize");
    assert_eq!(fork.start()["params"]["capabilities"], json!({"experimentalApi": true}));
    let CodexStep::Write(lines) = fork.on_line(&reply(INIT_ID, json!({}))) else { panic!() };
    assert_eq!(lines, [codex::initialized(), codex::fork_request(FORK_ID, params.clone())]);
    // Notifications (the copy's own `thread/started`) are not answers.
    assert_eq!(
        fork.on_line(&json!({"method": "thread/started", "params": {"thread": {"id": "th_copy"}}})),
        CodexStep::Write(Vec::new())
    );
    // A request of Codex's is refused, never left waiting.
    let CodexStep::Write(refusal) =
        fork.on_line(&json!({"id": 9, "method": "item/tool/requestUserInput", "params": {}}))
    else {
        panic!()
    };
    assert_eq!(refusal[0]["id"], 9);
    assert_eq!(refusal[0]["error"]["code"], -32601);
    assert_eq!(fork.on_line(&reply(INIT_ID, json!({}))), CodexStep::Write(Vec::new()), "asked once");
    assert_eq!(
        fork.on_line(&reply(FORK_ID, json!({"thread": {"id": CODEX_COPY}}))),
        CodexStep::Done(CODEX_COPY.into())
    );

    // Without the experimental API.
    let mut fork = CodexFork::new(params.clone());
    let refused = json!({"id": INIT_ID, "error": {"code": -32600, "message": "experimentalApi"}});
    let CodexStep::Write(lines) = fork.on_line(&refused) else { panic!() };
    assert_eq!(lines[0]["id"], PLAIN_INIT_ID);
    assert_eq!(lines[0]["params"]["capabilities"], Value::Null);
    assert!(matches!(fork.on_line(&reply(PLAIN_INIT_ID, json!({}))), CodexStep::Write(l) if l.len() == 2));
    let mut fork = CodexFork::new(params.clone());
    fork.on_line(&refused);
    let failed = fork.on_line(&json!({"id": PLAIN_INIT_ID, "error": {"code": -1, "message": "no"}}));
    assert!(matches!(failed, CodexStep::Failed(e) if e.code == ErrorCode::Unavailable));

    // A turn Codex doesn't have, another refusal, a bad id.
    let failed = |line: Value| {
        let mut fork = CodexFork::new(params.clone());
        fork.on_line(&reply(INIT_ID, json!({})));
        match fork.on_line(&line) {
            CodexStep::Failed(e) => e.code,
            other => panic!("{other:?}"),
        }
    };
    let gone = json!({"id": FORK_ID, "error": {"code": -32600, "message": "turn not found: tu_1"}});
    assert_eq!(failed(gone), ErrorCode::NotFound);
    assert_eq!(
        failed(json!({"id": FORK_ID, "error": {"code": -32603, "message": "boom"}})),
        ErrorCode::Unavailable
    );
    assert_eq!(failed(reply(FORK_ID, json!({"thread": {"id": "../x"}}))), ErrorCode::Unavailable);
    assert_eq!(failed(reply(FORK_ID, json!({}))), ErrorCode::Unavailable);
}

#[test]
fn both_agents_copy_when_their_cli_runs() {
    let probe = |id: AgentId, installed: bool, bin: bool, problem: Option<&str>| Probe {
        info: AgentInfo { installed, problem: problem.map(str::to_owned), ..AgentInfo::missing(id) },
        bin: bin.then(|| PathBuf::from("/usr/bin/x")),
        commands: Vec::new(),
    };
    for agent in AgentId::ALL {
        assert_eq!(can(agent, &probe(agent, true, true, None)), [Can::Fork, Can::ForkAt]);
        assert!(can(agent, &probe(agent, false, false, None)).is_empty());
        assert!(can(agent, &probe(agent, true, true, Some("Update Claude Code"))).is_empty());
    }
    assert!(can(AgentId::Claude, &probe(AgentId::Codex, true, true, None)).is_empty());
}

#[test]
fn the_environment_keeps_transcript_rewriting_and_auto_resume_out() {
    // Either would break a cut: one rewrites the transcript in place, the
    // other starts a turn on resume [spike S-0e].
    const KEPT_OUT: [&str; 2] = ["CLAUDE_CODE_TRANSCRIPT_LOCAL_GC", "CLAUDE_CODE_RESUME_INTERRUPTED_TURN"];
    let vars: Vec<(OsString, OsString)> = KEPT_OUT
        .iter()
        .map(|k| (OsString::from(k), OsString::from("1")))
        .chain([(OsString::from("HOME"), OsString::from("/h"))])
        .collect();
    for agent in AgentId::ALL {
        let child = env::child_env(agent, vars.clone());
        assert!(child.iter().any(|(k, _)| k == "HOME"));
        for key in KEPT_OUT {
            assert!(!child.iter().any(|(k, _)| k == key), "{key}");
        }
    }
    let source = include_str!("../env.rs");
    let code = &source[..source.find("#[cfg(test)]").unwrap_or(source.len())];
    for key in KEPT_OUT {
        assert!(!code.contains(key), "{key} named in env.rs");
    }
}
