// SPDX-License-Identifier: MPL-2.0

use super::agents::{agent_item, agent_thread};
use super::*;

fn agent_session(id: &str) -> super::AgentSession {
    super::AgentSession {
        id: id.into(),
        agent: "claude".into(),
        folder: "app".into(),
        title: "Fix the login test".into(),
        state: super::agent::session_state::NEEDS_YOU.into(),
        guess: false,
        source: super::agent::session_source::DESKTOP_APP.into(),
        updated: 1_795_000_100_000,
        step: Some("Run command".into()),
        summary: None,
        waiting_for: Some("permission prompt".into()),
        can_continue: false,
        blocked: Some(super::agent::session_blocked::OPEN.into()),
        since: Some(1_795_000_000_000),
        limit: None,
    }
}

#[test]
fn agent_session_bodies_round_trip() {
    use super::{
        AgentSessionContinue, AgentSessionEvent, AgentSessionItem, AgentSessionItems, AgentSessionRead,
        AgentSessionWatch, AgentSessions, types,
    };
    let session = agent_session("sc0123456789abcdef0123456789abcdef");
    assert!(session.is_valid());
    round_trip(types::AGENT_SESSIONS, &AgentSessions { sessions: vec![session.clone()] });
    let changed = AgentSessionEvent { session: Some(session.clone()), removed: None };
    let removed = AgentSessionEvent { session: None, removed: Some(session.id.clone()) };
    assert!(changed.is_valid() && removed.is_valid());
    assert_eq!(changed.id(), Some(session.id.as_str()));
    round_trip(types::AGENT_SESSION, &changed);
    round_trip(types::AGENT_SESSION, &removed);
    assert!(!AgentSessionEvent::default().is_valid(), "one of the two");
    assert!(!AgentSessionEvent { session: Some(session.clone()), removed: Some("x".into()) }.is_valid());
    let read =
        AgentSessionRead { session: session.id.clone(), before: Some(64 << 6), limit: Some(20), whole: true };
    assert!(read.is_valid());
    round_trip(types::AGENT_SESSION_READ, &read);
    // A session's first item starts at byte 0 of its file: seq 0.
    let items = AgentSessionItems {
        session: session.clone(),
        items: vec![agent_item(0, "First"), agent_item(1 << 6, "Second")],
        more_before: false,
        left_out: Vec::new(),
    };
    assert!(items.is_valid());
    round_trip(types::OK, &items);
    assert_eq!(items.clone().sanitized().unwrap().items.len(), 2, "seq 0 is kept");
    round_trip(types::AGENT_SESSION_WATCH, &AgentSessionWatch { session: Some(session.id.clone()) });
    let item = AgentSessionItem { session: session.id.clone(), item: agent_item(0, "First") };
    assert!(item.is_valid());
    round_trip(types::AGENT_SESSION_ITEM, &item);
    round_trip(types::AGENT_SESSION_CONTINUE, &AgentSessionContinue { session: session.id });
    // A thread's items are 1-based, as before.
    assert!(!agent_item(0, "x").is_valid() && agent_item(0, "x").sanitized().is_none());
}

#[test]
fn a_session_at_its_usage_limit_says_so_and_an_older_body_reads_as_not() {
    use super::{AgentSessionEvent, AgentSessionLimit, agent, types};
    let limited = super::AgentSession {
        state: agent::session_state::IDLE.into(),
        limit: Some(AgentSessionLimit { resets_ms: Some(1_795_010_000_000) }),
        ..agent_session("sc0123456789abcdef0123456789abcdef")
    };
    assert!(limited.is_valid());
    let event = AgentSessionEvent { session: Some(limited.clone()), removed: None };
    round_trip(types::AGENT_SESSION, &event);
    assert_eq!(limited.clone().sanitized().unwrap().limit, limited.limit, "kept on the way");
    let unknown = super::AgentSession { limit: Some(AgentSessionLimit::default()), ..limited.clone() };
    round_trip(types::AGENT_SESSION, &AgentSessionEvent { session: Some(unknown), removed: None });
    // Absent when there's none, and a body without it (an older PC) reads as none.
    let plain = agent_session("sc0123456789abcdef0123456789abcdef");
    let env = crate::Envelope::new(types::AGENT_SESSION, &plain).unwrap();
    let value: ciborium::Value = ciborium::from_reader(env.to_cbor().as_slice()).unwrap();
    assert!(!format!("{value:?}").contains("limit"), "{value:?}");
    let back: super::AgentSession = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.limit, None);
    assert!(format!("{limited:?}").contains("1795010000000"));
}

#[test]
fn agent_exports_name_one_thing_and_keep_their_limits() {
    use super::{
        AgentExportMeta, AgentExportRequest, agent, clean_agent_export, clean_export_file_name,
        is_export_file_name, types,
    };
    let thread = AgentExportRequest { thread: Some("0123456789abcdef".into()), session: None };
    let session = AgentExportRequest { thread: None, session: Some("sc0123456789abcdef".into()) };
    assert!(thread.is_valid() && !thread.is_session());
    assert!(session.is_valid() && session.is_session());
    round_trip(types::AGENT_EXPORT, &thread);
    round_trip(types::AGENT_EXPORT, &session);
    assert!(!AgentExportRequest::default().is_valid(), "one of the two");
    assert!(
        !AgentExportRequest { thread: thread.thread.clone(), session: session.session.clone() }.is_valid()
    );
    assert!(!AgentExportRequest { thread: Some("../etc".into()), session: None }.is_valid());

    let meta = |length: u64, name: &str| AgentExportMeta { length, truncated: false, file_name: name.into() };
    assert!(meta(agent::MAX_EXPORT_BYTES as u64, "claude-fix-the-login-test-2026-11-19.md").is_valid());
    assert!(!meta(agent::MAX_EXPORT_BYTES as u64 + 1, "a.md").is_valid());
    round_trip(types::AGENT_EXPORT_META, &AgentExportMeta { truncated: true, ..meta(10, "a.md") });
    for bad in ["", ".hidden.md", "a/b.md", r"a\b.md", "a b.md", "é.md"] {
        assert!(!is_export_file_name(bad), "{bad:?}");
    }
    assert!(!is_export_file_name(&"a".repeat(agent::MAX_EXPORT_NAME_BYTES + 1)));
    assert_eq!(clean_export_file_name("../../etc/passwd"), "-..-etc-passwd");
    assert_eq!(clean_export_file_name("..."), "transcript.md");
    assert_eq!(clean_export_file_name("Fix é bug.md"), "Fix---bug.md");
    assert!(is_export_file_name(&clean_export_file_name(&"x/".repeat(200))));

    let (text, cut) = clean_agent_export("# Title\n\n```\ncode\t1\n```\n".into());
    assert_eq!((text.as_str(), cut), ("# Title\n\n```\ncode\t1\n```\n", false));
    let (text, cut) = clean_agent_export("a\u{1b}[31mb\u{202E}c\r\n".into());
    assert_eq!((text.as_str(), cut), ("a[31mbc\n", false));
    let (text, cut) = clean_agent_export("é".repeat(agent::MAX_EXPORT_BYTES));
    assert!(cut && text.len() <= agent::MAX_EXPORT_BYTES && text.len() >= agent::MAX_EXPORT_BYTES - 1);
}

#[test]
fn agent_sessions_keep_their_limits_and_never_carry_a_path() {
    use super::{AgentSessionItems, AgentSessionRead, AgentSessions, agent};
    let mut session = agent_session("sx0123456789abcdef0123456789abcdef");
    session.folder = "/home/me/code/app/".into();
    assert!(!session.is_valid(), "a path is not a name");
    let clean = session.clone().sanitized().unwrap();
    assert_eq!(clean.folder, "app");
    assert!(clean.is_valid());
    session.folder = r"C:\Users\me\app".into();
    assert_eq!(session.clone().sanitized().unwrap().folder, "app");

    let mut long = agent_session("sx0123456789abcdef0123456789abcdef");
    long.step = Some("s".repeat(agent::MAX_STEP_BYTES + 1));
    long.waiting_for = Some("w\u{202E}".repeat(agent::MAX_WAITING_FOR_BYTES));
    assert!(!long.is_valid());
    let long = long.sanitized().unwrap();
    assert!(long.is_valid());
    assert_eq!(long.step.as_ref().unwrap().len(), agent::MAX_STEP_BYTES);
    assert_eq!(long.waiting_for.as_ref().unwrap().len(), agent::MAX_WAITING_FOR_BYTES);
    assert!(!long.waiting_for.as_ref().unwrap().contains('\u{202E}'));

    // A guess is never sent as the agent's own "needs you".
    let mut guessed = agent_session("sx0123456789abcdef0123456789abcdef");
    guessed.guess = true;
    assert!(!guessed.is_valid());
    let guessed = guessed.sanitized().unwrap();
    assert_eq!(guessed.state, agent::session_state::MAY_NEED_YOU);
    assert!(guessed.is_valid());
    let mut may = agent_session("sx0123456789abcdef0123456789abcdef");
    may.state = agent::session_state::MAY_NEED_YOU.into();
    assert!(may.sanitized().unwrap().guess, "may_need_you is always a guess");

    let mut odd = agent_session("sx0123456789abcdef0123456789abcdef");
    odd.source = "ide".into();
    odd.blocked = Some("moon".into());
    assert!(odd.is_valid(), "newer words still parse");
    let odd = odd.sanitized().unwrap();
    assert_eq!((odd.source.as_str(), odd.blocked), (agent::session_source::OTHER, None));

    let mut bad = agent_session("sx0123456789abcdef0123456789abcdef");
    bad.state = "sleeping".into();
    assert!(!bad.is_valid() && bad.sanitized().is_none());
    assert!(agent_session("S-1").sanitized().is_none());

    let many = AgentSessions { sessions: (0..60).map(|i| agent_session(&format!("s{i}"))).collect() };
    assert!(!many.is_valid());
    let many = many.sanitized();
    assert!(many.is_valid() && many.sessions.len() == agent::MAX_SESSIONS);

    let big = "z".repeat(10_000);
    let page = AgentSessionItems {
        session: agent_session("s1"),
        items: (0..210).map(|i| agent_item(i << 6, &big)).collect(),
        more_before: false,
        left_out: Vec::new(),
    }
    .sanitized()
    .unwrap();
    assert!(page.is_valid() && page.more_before);
    assert_eq!(page.items.last().unwrap().seq, 209 << 6);
    assert_eq!(page.items.len(), agent::MAX_PAGE_ITEMS);
    assert!(
        !AgentSessionRead { session: "s1".into(), before: None, limit: Some(0), whole: false }.is_valid()
    );
    assert_eq!(
        AgentSessionRead { session: "s1".into(), before: None, limit: Some(500), whole: false }.limit(),
        200
    );
}

#[test]
fn a_threads_plan_is_cleaned_and_bounded() {
    use super::{AgentPlanStep, agent};
    let step = |text: &str, status: &str| AgentPlanStep { text: text.into(), status: status.into() };
    let mut thread = agent_thread("abc");
    thread.plan = Some(
        (0..25)
            .map(|i| step(&format!("Step {i}\u{1b}"), if i == 3 { "skipped" } else { "pending" }))
            .collect(),
    );
    assert!(!thread.is_valid());
    let thread = thread.sanitized().unwrap();
    assert!(thread.is_valid());
    let plan = thread.plan.as_ref().unwrap();
    assert_eq!(plan.len(), agent::MAX_PLAN_STEPS);
    assert!(plan.iter().all(|s| s.status == "pending" && !s.text.contains('\u{1b}')));
    assert!(!plan.iter().any(|s| s.text == "Step 3"), "an unknown status is left out");
    let mut long = agent_thread("abc");
    long.plan = Some(vec![step(&"p".repeat(agent::MAX_PLAN_TEXT_BYTES + 9), "in_progress")]);
    assert_eq!(long.sanitized().unwrap().plan.unwrap()[0].text.len(), agent::MAX_PLAN_TEXT_BYTES);
    assert!(!format!("{:?}", step("secret plan", "pending")).contains("secret"));
}

#[test]
fn a_threads_step_is_cut_and_its_start_kept() {
    use super::agent;
    let mut thread = agent_thread("abc");
    thread.step = Some(format!("Run\ncommand{}", "x".repeat(agent::MAX_STEP_BYTES)));
    assert!(!thread.is_valid());
    let thread = thread.sanitized().unwrap();
    assert!(thread.is_valid());
    assert!(thread.step.as_ref().unwrap().starts_with("Runcommand"));
    assert_eq!(thread.since, Some(1_794_999_990_000));
    // Older PCs send neither.
    let mut old = agent_thread("abc");
    (old.step, old.since, old.plan) = (None, None, None);
    let env = crate::Envelope::new(super::types::AGENT_THREAD, &old).unwrap();
    let map = env.b.as_ref().unwrap().as_map().unwrap();
    assert!(!map.iter().any(|(k, _)| matches!(k.as_text(), Some("step" | "since" | "plan"))));
}

#[test]
fn agent_session_debug_never_shows_text() {
    let mut session = agent_session("s1");
    session.title = "secret title".into();
    session.folder = "secretfolder".into();
    session.summary = Some("secret summary".into());
    let shown = format!("{session:?}");
    assert!(!shown.contains("secret"), "{shown}");
}
