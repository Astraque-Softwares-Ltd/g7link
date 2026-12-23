// SPDX-License-Identifier: MPL-2.0
//! What an older or a newer version writes still reads.

use super::*;

#[test]
fn stored_mode_words_still_load_and_newer_ones_are_dropped_from_lists() {
    for (old, mode) in [("supervised", Mode::Ask), ("auto_edit", Mode::AcceptEdits), ("plan", Mode::Plan)] {
        let mut stored = serde_json::to_value(thread()).unwrap();
        stored["mode"] = json!(old);
        let loaded: ThreadInfo = serde_json::from_value(stored).unwrap();
        assert_eq!(loaded.mode, mode, "{old}");
        if mode != Mode::Plan {
            assert_ne!(serde_json::to_value(&loaded).unwrap()["mode"], json!(old), "saved with the new word");
        }
    }
    let agent: AgentInfo = serde_json::from_value(json!({
        "id": "claude", "name": "Claude", "installed": true, "signed_in": true, "login_hint": "x",
        "modes": ["auto", "later", "supervised", "full"]
    }))
    .unwrap();
    assert_eq!(agent.modes, [Mode::Auto, Mode::Ask, Mode::Full]);
    assert!(agent.offers(Mode::Full) && !agent.offers(Mode::Plan));
    let folder: Folder = serde_json::from_value(json!({
        "id": "f0123456789ab", "label": "a", "path": "/a", "added_ms": 1,
        "last_modes": [{"agent": "claude", "mode": "later"}, {"agent": "codex", "mode": "full"}, 7]
    }))
    .unwrap();
    assert_eq!(folder.last_modes, [FolderMode { agent: AgentId::Codex, mode: Mode::Full }]);
    assert_eq!(
        (folder.last_mode(AgentId::Codex), folder.last_mode(AgentId::Claude)),
        (Some(Mode::Full), None)
    );
}

#[test]
fn a_folder_remembers_one_mode_per_agent_and_never_plan() {
    let mut folder: Folder = serde_json::from_value(json!({
        "id": "f0123456789ab", "label": "a", "path": "/a", "added_ms": 1
    }))
    .unwrap();
    assert!(folder.last_modes.is_empty());
    assert!(folder.remember_mode(AgentId::Claude, Mode::Auto));
    assert!(!folder.remember_mode(AgentId::Claude, Mode::Auto), "the same again");
    assert!(!folder.remember_mode(AgentId::Claude, Mode::Plan), "never plan");
    assert!(folder.remember_mode(AgentId::Codex, Mode::Full));
    assert!(folder.remember_mode(AgentId::Claude, Mode::AcceptEdits));
    assert_eq!(folder.last_mode(AgentId::Claude), Some(Mode::AcceptEdits));
    assert_eq!(folder.last_mode(AgentId::Codex), Some(Mode::Full));
    assert_eq!(folder.last_modes.len(), 2);
    assert_eq!(Mode::ask_first(), Mode::Ask);
    assert!(Mode::ALL.iter().all(|m| m.remembered() != (*m == Mode::Plan)));
}

#[test]
fn a_thread_without_marks_reads_and_writes_as_before() {
    // Nothing new on the wire (or in meta.json) until a thread has it,
    // so a launcher one release behind and the old file store see the same line.
    let value = serde_json::to_value(thread()).unwrap();
    for key in [
        "pinned",
        "archived",
        "unread",
        "snoozed_until_ms",
        "turns",
        "forked_from",
        "found",
        "readonly",
        "undo",
    ] {
        assert!(value.get(key).is_none(), "{key} written for an unmarked thread");
    }
    let folder: Folder = serde_json::from_value(json!({
        "id": "f0123456789ab", "label": "a", "path": "/a", "added_ms": 1
    }))
    .unwrap();
    assert!(folder.checkpoints && folder.mcp, "restore points are on by default");
    let old: ThreadsListParams = serde_json::from_value(json!({"limit": 5})).unwrap();
    assert_eq!(old.show, None);
    let send: ThreadSendParams =
        serde_json::from_value(json!({"thread_id": "a", "text": "x", "origin": {"kind": "launcher"}}))
            .unwrap();
    assert_eq!(send.key, None);
    assert_eq!(serde_json::to_value(ThreadSendResult::default()).unwrap(), json!({}));
    assert_eq!(
        serde_json::to_value(ThreadStartResult { thread: thread(), duplicate: false, job: None }).unwrap(),
        serde_json::to_value(ThreadResult { thread: thread() }).unwrap()
    );
    // The launcher's old call still says `mcp`.
    let set: FoldersSetParams = serde_json::from_value(json!({"id": "f0123456789ab", "mcp": false})).unwrap();
    assert_eq!((set.mcp, set.checkpoints), (Some(false), None));
}

#[test]
fn later_history_words_read_as_absent_or_safe() {
    let info: ThreadInfo = serde_json::from_value(json!({
        "id": "0123456789abcdef0123456789abcdef", "agent": "claude", "folder_id": "f0123456789ab",
        "folder_label": "w", "title": "t", "state": "done", "mode": "supervised",
        "origin": {"kind": "launcher"}, "created_ms": 1, "updated_ms": 2, "last_seq": 3, "pending": 0,
        "readonly": "moon_base"
    }))
    .unwrap();
    assert_eq!(info.readonly, None);
    let turn: TurnInfo = serde_json::from_value(json!({
        "turn": 1, "prompt_seq": 1, "started_ms": 1, "checkpoint": "quantum", "why": "cosmic",
        "ended": "paused"
    }))
    .unwrap();
    assert_eq!((turn.checkpoint, turn.why, turn.ended), (Checkpoint::Missing, None, None));
    let file: TurnFile = serde_json::from_value(json!({"path": "a", "status": "teleported"})).unwrap();
    assert_eq!(file.status, FileStatus::Modified);
    let plan: RewindPlan = serde_json::from_value(json!({
        "token": "a", "expires_ms": 1, "thread_id": "b", "turn": 1, "blocked": "eclipse"
    }))
    .unwrap();
    assert_eq!(plan.blocked, None);
    let item: Item = serde_json::from_value(json!({
        "seq": 3, "id": "n", "kind": "notice", "ts_ms": 1, "rev": 0, "notice": "time_warp"
    }))
    .unwrap();
    assert_eq!(item.notice, None);
    let list: ThreadsListParams = serde_json::from_value(json!({"show": "trash"})).unwrap();
    assert_eq!(list.show, None);
    let info: AgentInfo = serde_json::from_value(json!({
        "id": "codex", "name": "Codex", "installed": true, "signed_in": true,
        "login_hint": "codex login", "can": ["fork", "fork_at", "time_travel"]
    }))
    .unwrap();
    assert_eq!(info.can, [Can::Fork, Can::ForkAt]);
}

#[test]
fn a_stored_thread_from_0_1_13_still_reads() {
    let info: ThreadInfo = serde_json::from_value(json!({
        "id": "0123456789abcdef0123456789abcdef", "agent": "claude", "folder_id": "f0123456789ab",
        "folder_label": "w", "title": "t", "state": "done", "mode": "supervised",
        "origin": {"kind": "launcher"}, "created_ms": 1, "updated_ms": 2, "last_seq": 3, "pending": 0
    }))
    .unwrap();
    assert_eq!((info.step, info.state_since_ms, info.subdir, info.continued), (None, 0, None, false));
    assert_eq!(info.plan, None);
}

#[test]
fn unknown_fields_are_ignored() {
    let info: AgentInfo = serde_json::from_value(json!({
        "id": "claude", "name": "Claude", "installed": true, "signed_in": true,
        "login_hint": "claude auth login", "future": [1, 2]
    }))
    .unwrap();
    assert!(info.ready());
    let req: Request = serde_json::from_str(r#"{"id":1,"method":"hello","params":{},"extra":true}"#).unwrap();
    assert_eq!(req.method, "hello");
    let line = ServerLine::parse(r#"{"id":4,"result":{"x":1},"later":0}"#).unwrap();
    assert!(matches!(line, ServerLine::Response(Response { id: 4, .. })));
    let unknown = EventLine { event: "thread.future".into(), params: json!({}) };
    assert_eq!(Event::from_line(&unknown), None);
}

#[test]
fn thinking_reaches_an_older_client_as_a_tool_step() {
    let open =
        Item { text: Some(String::new()), turn: Some(3), ..Item::new(7, "msg_1:0", ItemKind::Reasoning, 11) };
    let legacy = open.legacy();
    assert_eq!(
        serde_json::to_value(&legacy).unwrap(),
        json!({"seq": 7, "id": "msg_1:0", "kind": "tool", "ts_ms": 11, "rev": 0,
               "tool": {"name": "reasoning", "title": "Thinking", "status": "running"}})
    );
    let done =
        Item { rev: 1, end_ms: Some(20), text: Some("Look first.".into()), truncated: true, ..open.clone() };
    assert_eq!(
        serde_json::to_value(done.legacy()).unwrap(),
        json!({"seq": 7, "id": "msg_1:0", "kind": "tool", "ts_ms": 11, "rev": 1,
               "tool": {"name": "reasoning", "title": "Thinking", "status": "ok"}})
    );
    assert_eq!(done.for_client(true), Some(done.clone()));
    assert_eq!(done.for_client(false), Some(done.legacy()));
    let user = Item { text: Some("hi".into()), ..Item::new(1, "user-1", ItemKind::User, 1) };
    assert_eq!(user.legacy(), user);
    assert_eq!(user.for_client(false), Some(user.clone()));
    assert_eq!(Item::new(2, "x", ItemKind::Unknown, 1).for_client(true), None);
}

#[test]
fn later_words_read_as_absent_not_as_errors() {
    let item: Item = serde_json::from_value(json!({
        "seq": 1, "id": "a", "kind": "assistant", "ts_ms": 1, "rev": 0, "phase": "draft",
    }))
    .unwrap();
    assert_eq!(item.phase, None);
    let item: Item = serde_json::from_value(json!({
        "seq": 1, "id": "a", "kind": "assistant", "ts_ms": 1, "rev": 0, "phase": "interim",
    }))
    .unwrap();
    assert_eq!(item.phase, Some(Phase::Interim));
    let tool: Tool = serde_json::from_value(json!({
        "name": "x", "title": "x", "status": "ok", "class": "teleport", "path": "a.rs"
    }))
    .unwrap();
    assert_eq!((tool.class, tool.path.as_deref()), (None, Some("a.rs")));
    let item: Item = serde_json::from_value(json!({
        "seq": 4, "id": "a", "kind": "hologram", "ts_ms": 1, "rev": 0, "text": "x"
    }))
    .unwrap();
    assert_eq!(item.kind, ItemKind::Unknown);
    // An item from before this release has none of the new fields.
    let old: Item = serde_json::from_value(json!({
        "seq": 1, "id": "user-1", "kind": "user", "ts_ms": 1, "rev": 0, "text": "hi"
    }))
    .unwrap();
    assert_eq!((old.turn, old.phase, old.end_ms, old.group, old.deny_of), (None, None, None, None, None));
    assert_eq!(serde_json::to_value(ToolClass::Mcp).unwrap(), json!("mcp"));
    assert_eq!(serde_json::to_value(ItemKind::Reasoning).unwrap(), json!("reasoning"));
}

#[test]
fn hello_caps_are_optional_and_bounded() {
    let old: HelloParams = serde_json::from_value(json!({"client": "launcher", "version": 1})).unwrap();
    assert!(old.caps.is_empty() && old.caps_valid() && !old.has(cap::ITEMS2));
    assert_eq!(
        serde_json::to_value(HelloParams::new(ClientKind::Test, &[])).unwrap(),
        json!({"client": "test", "version": 1}),
        "no caps: the line an older host has always read"
    );
    let new = HelloParams::new(ClientKind::Link, &[cap::ITEMS2, "later"]);
    assert!(new.has(cap::ITEMS2) && new.caps_valid());
    let too_many = HelloParams { caps: vec!["x".into(); MAX_CAPS + 1], ..new.clone() };
    assert!(!too_many.caps_valid());
    let too_long = HelloParams { caps: vec!["x".repeat(MAX_CAP + 1)], ..new };
    assert!(!too_long.caps_valid());
    let old_host: HelloResult =
        serde_json::from_value(json!({"version": 1, "host_version": "0.1.15", "pid": 3})).unwrap();
    assert!(!old_host.has(cap::DENY_MESSAGE));
    let answer: ApprovalAnswerParams =
        serde_json::from_value(json!({"token": "a", "decision": "deny", "by": {"kind": "launcher"}}))
            .unwrap();
    assert_eq!(answer.message, None);
}

#[test]
fn a_session_limit_is_additive() {
    let mut limited = session();
    limited.state = SessionState::Idle;
    limited.limit = Some(SessionLimit { resets_ms: Some(1_795_020_000_000) });
    round_trip(&limited);
    let value = serde_json::to_value(&limited).unwrap();
    assert_eq!(value["limit"], json!({"resets_ms": 1_795_020_000_000u64}));
    let unknown = Session { limit: Some(SessionLimit::default()), ..session() };
    assert_eq!(serde_json::to_value(&unknown).unwrap()["limit"], json!({}), "no time: an empty record");
    let plain = serde_json::to_value(session()).unwrap();
    assert!(plain.get("limit").is_none(), "absent unless set: the line older clients read");
    let older: Session = serde_json::from_value(plain).unwrap();
    assert_eq!(older.limit, None);
}
