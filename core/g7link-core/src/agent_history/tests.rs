// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::{Envelope, ErrorCode, messages::types};

use super::{
    serve::{Answer, needs_sessions, request_of},
    *,
};
use crate::agents::AgentRequest;

#[test]
fn a_range_is_a_turn_or_a_span() {
    assert_eq!(TurnRange::of(Some(2), None, None), Some(TurnRange::Turn(2)));
    assert_eq!(TurnRange::of(None, Some(1), Some(3)), Some(TurnRange::Span { from: 1, to: 3 }));
    assert_eq!(TurnRange::of(Some(0), None, None), None);
    assert_eq!(TurnRange::of(None, Some(3), Some(1)), None);
    assert_eq!(TurnRange::of(Some(1), Some(1), Some(2)), None);
    assert_eq!(TurnRange::Span { from: 1, to: 3 }.wire(), (None, Some(1), Some(3)));
}

#[test]
fn every_request_and_event_is_named() {
    for t in [
        types::AGENT_TURNS,
        types::AGENT_DIFF_FILES,
        types::AGENT_DIFF_PATCH,
        types::AGENT_SEARCH,
        types::AGENT_MARK,
        types::AGENT_RENAME,
        types::AGENT_FORK,
        types::AGENT_REWIND_PREVIEW,
        types::AGENT_REWIND_APPLY,
        types::AGENT_REWIND_UNDO,
        types::AGENT_FOUND,
        types::AGENT_FOUND_PREVIEW,
        types::AGENT_IMPORT,
    ] {
        assert!(is_request(t), "{t}");
        assert!(g7link_protocol::lanes::rpc_of(t).is_some(), "{t}");
    }
    for t in [types::AGENT_TURN, types::AGENT_CUT, types::AGENT_IMPORT_PROGRESS] {
        assert!(is_event(t) && !is_request(t), "{t}");
    }
    assert!(needs_sessions(types::AGENT_IMPORT) && !needs_sessions(types::AGENT_MARK));
}

/// The error code `request_of` refuses `body` with, as `t`.
fn refused<T: serde::Serialize>(t: &str, body: &T) -> Option<ErrorCode> {
    match request_of(&Envelope::new(t, body).unwrap()) {
        Err(Answer::Plain(env)) => env.body::<g7link_protocol::messages::ErrorBody>().map(|b| b.code).ok(),
        _ => None,
    }
}

#[test]
fn a_rewind_naming_files_is_refused_before_the_platform() {
    let preview = AgentRewindPreview { thread: "abc".into(), turn: 2, files: true };
    assert_eq!(refused(types::AGENT_REWIND_PREVIEW, &preview), Some(ErrorCode::Denied));
    let apply = AgentRewindApply { token: "abc".into(), refill: false, include_later: true };
    assert_eq!(refused(types::AGENT_REWIND_APPLY, &apply), Some(ErrorCode::Denied));
    let later = now_ms() + 31 * 86_400_000;
    let mark = AgentMark { threads: vec!["abc".into()], snooze: Some(later), ..Default::default() };
    assert_eq!(refused(types::AGENT_MARK, &mark), Some(ErrorCode::BadMessage));
    let rename = AgentRename { thread: "abc".into(), title: "\u{202E} ".into() };
    assert_eq!(refused(types::AGENT_RENAME, &rename), Some(ErrorCode::BadMessage));
    let search = AgentSearchRequest { query: "x".repeat(201), ..Default::default() };
    assert_eq!(refused(types::AGENT_SEARCH, &search), Some(ErrorCode::BadMessage));
    let path = "a/".repeat(257);
    let patch = AgentPatchRequest { thread: "abc".into(), turn: Some(1), path, ..Default::default() };
    assert_eq!(refused(types::AGENT_DIFF_PATCH, &patch), Some(ErrorCode::BadMessage));
    let fine = AgentRewindPreview { thread: "abc".into(), turn: 2, files: false };
    let fine = request_of(&Envelope::new(types::AGENT_REWIND_PREVIEW, &fine).unwrap());
    assert!(matches!(fine, Ok(AgentRequest::RewindPreview { turn: 2, .. })));
    let cancel = AgentImportRequest { ids: Vec::new(), cancel: Some("0123456789abcdef".into()) };
    let cancel = request_of(&Envelope::new(types::AGENT_IMPORT, &cancel).unwrap());
    assert!(matches!(cancel, Ok(AgentRequest::ImportCancel { .. })));
}

#[test]
fn a_patch_page_never_prints_its_text() {
    let page = AgentPatchPage { patch: "+secret".into(), next: Some(4), truncated: false, binary: false };
    assert!(!format!("{page:?}").contains("secret"));
}
