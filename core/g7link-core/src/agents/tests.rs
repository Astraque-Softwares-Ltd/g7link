// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::{ErrorCode, ProtocolError};

use super::{pushes::joins, serve::clean_typed, *};
use crate::{Error, agent_history::TurnRange};

fn delta(offset: u32, text: &str) -> AgentEvent {
    AgentEvent::delta("abc".into(), 3, "m:0".into(), offset, text.into())
}

#[test]
fn deltas_join_only_when_they_continue_each_other() {
    assert!(joins(&delta(0, "Hello"), &delta(5, " world")));
    assert!(!joins(&delta(0, "Hello"), &delta(6, "world")), "a gap");
    let mut other_item = delta(5, "x");
    other_item.item_id = Some("m:1".into());
    assert!(!joins(&delta(0, "Hello"), &other_item));
    let big = "y".repeat(agent::MAX_DELTA_BYTES - 2);
    assert!(!joins(&delta(0, &big), &delta(big.len() as u32, "abc")), "too long joined");
}

#[test]
fn typed_text_keeps_lines_and_loses_other_controls() {
    assert_eq!(clean_typed("a\nb\tc\u{0}\u{1b}d".into()), "a\nb\tcd");
}

#[test]
fn a_busy_pc_is_a_generic_failure_not_a_refusal() {
    let busy = reply_error(ProtocolError::Remote { code: ErrorCode::Busy, msg: "working".into() });
    assert!(matches!(busy, Error::Protocol(ref m) if m.starts_with("BUSY")), "{busy:?}");
    let denied = reply_error(ProtocolError::Remote { code: ErrorCode::Denied, msg: String::new() });
    assert!(matches!(denied, Error::Denied));
}

#[test]
fn requests_never_print_prompts_or_tokens() {
    let start = AgentRequest::Start {
        agent: "claude".into(),
        folder: "f1".into(),
        prompt: "secret plan".into(),
        mode: "ask".into(),
        model: None,
        effort: None,
        images: Vec::new(),
        custom_model: false,
        key: Some("0123456789abcdef".into()),
    };
    let answer = AgentRequest::Answer {
        token: "0123abcd".into(),
        allow: false,
        message: Some("secret instead".into()),
    };
    let search = AgentRequest::Search { query: "secret".into(), limit: 1, cursor: None, archived: false };
    let rename = AgentRequest::Rename { thread: "abc".into(), title: "secret".into() };
    let patch = AgentRequest::DiffPatch {
        thread: "abc".into(),
        range: TurnRange::Turn(1),
        path: "secret/x.rs".into(),
        offset: None,
    };
    let apply = AgentRequest::RewindApply { token: "0123abcd".into(), refill: true };
    let found = AgentRequest::Found {
        query: Some("secret".into()),
        agent: None,
        show: None,
        before_ms: None,
        limit: 1,
    };
    let shown = format!("{start:?} {answer:?} {search:?} {rename:?} {patch:?} {apply:?} {found:?}");
    assert!(!shown.contains("secret") && !shown.contains("0123abcd"), "{shown}");
    assert!(!shown.contains("0123456789abcdef"), "a message's key is not printed: {shown}");
    let export = AgentExport {
        text: "# secret plan".into(),
        truncated: false,
        file_name: "claude-secret-plan.md".into(),
    };
    assert!(!format!("{export:?}").contains("secret"));
}

#[test]
fn an_export_is_kept_within_its_limits() {
    let export = AgentExport {
        text: format!("a\u{1b}b\u{202E}{}", "x".repeat(agent::MAX_EXPORT_BYTES)),
        truncated: false,
        file_name: "../my notes.md".into(),
    }
    .sanitized();
    assert!(export.truncated && export.text.len() == agent::MAX_EXPORT_BYTES);
    assert!(export.text.starts_with("abx"));
    assert_eq!(export.file_name, "-my-notes.md");
    let fine = AgentExport { text: "# Hi\n".into(), truncated: true, file_name: "a.md".into() };
    assert_eq!(fine.clone().sanitized(), fine);
}
