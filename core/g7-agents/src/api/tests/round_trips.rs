// SPDX-License-Identifier: MPL-2.0
//! Every type reads back as it was written.

use super::*;

#[test]
fn every_type_round_trips() {
    round_trip(&AgentInfo::missing(AgentId::Claude));
    round_trip(&AgentInfo {
        version: Some("2.1.310".into()),
        auth: Some(AuthKind::ApiKey),
        plan: Some("max".into()),
        problem: Some("x".into()),
        modes: vec![Mode::Ask, Mode::Auto, Mode::Full, Mode::Plan],
        ..AgentInfo::missing(AgentId::Codex)
    });
    round_trip(&Folder {
        id: "f0123456789ab".into(),
        label: "a".into(),
        path: "/a".into(),
        exists: true,
        added_ms: 9,
        used_ms: 0,
        repo: false,
        mcp: true,
        mcp_seen: Vec::new(),
        checkpoints: false,
        follow_remote: false,
        scripts: Vec::new(),
        phone_scripts: false,
        last_modes: vec![FolderMode { agent: AgentId::Claude, mode: Mode::Full }],
    });
    round_trip(&thread());
    round_trip(&Item {
        rev: 1,
        truncated: true,
        tool: Some(Tool {
            name: "Bash".into(),
            title: "Run command".into(),
            detail: Some("ls".into()),
            status: ToolStatus::Denied,
            output: Some("x".into()),
            class: Some(ToolClass::Command),
            path: None,
            by_rule: true,
            review: Some(ToolReview {
                status: ReviewStatus::TimedOut,
                risk: Some("high".into()),
                rationale: Some("why".into()),
            }),
        }),
        turn: Some(2),
        end_ms: Some(4),
        group: Some("toolu_0".into()),
        ..Item::new(1, "toolu_1", ItemKind::Tool, 3)
    });
    round_trip(&Item {
        text: Some("Done.".into()),
        phase: Some(Phase::Final),
        turn: Some(1),
        ..Item::new(2, "m:0", ItemKind::Assistant, 3)
    });
    round_trip(&Item {
        text: Some("Use a temp dir".into()),
        origin: Some(Origin::phone("p", "Pixel")),
        deny_of: Some("toolu_1".into()),
        ..Item::new(3, "user-3", ItemKind::User, 3)
    });
    round_trip(&Item { text: Some(String::new()), ..Item::new(4, "rs_1", ItemKind::Reasoning, 3) });
    round_trip(&approval());
    round_trip(&HelloParams {
        client: ClientKind::Bridge,
        version: 1,
        bridge_token: Some("aa".into()),
        caps: vec![],
    });
    round_trip(&HelloParams::new(ClientKind::Link, &[cap::ITEMS2]));
    round_trip(&HelloResult {
        version: 1,
        host_version: "0.1.12".into(),
        pid: 7,
        caps: cap::HOST.map(str::to_owned).to_vec(),
    });
    round_trip(&ThreadStartParams::new(
        AgentId::Claude,
        "f0123456789ab".into(),
        "hi".into(),
        Mode::AcceptEdits,
        Origin::launcher(),
    ));
    round_trip(&ThreadReadParams {
        thread_id: "a".into(),
        before_seq: Some(4),
        after_seq: None,
        limit: Some(2),
    });
    round_trip(&ThreadReadResult {
        thread: thread(),
        items: vec![],
        more_before: true,
        pending: vec![approval()],
        questions: vec![],
    });
    round_trip(&ApprovalAnswerParams {
        token: "a".into(),
        decision: Decision::AllowThread,
        by: Origin::cli(),
        message: None,
    });
    round_trip(&ApprovalAnswerParams {
        token: "a".into(),
        decision: Decision::Deny,
        by: Origin::launcher(),
        message: Some("Use a temp dir".into()),
    });
    round_trip(&SubscribeParams { threads: ThreadSelection::All, deltas: true, sessions: true });
    round_trip(&SubscribeParams {
        threads: ThreadSelection::Ids(vec!["a".into()]),
        deltas: false,
        sessions: false,
    });
    round_trip(&session());
    round_trip(&SessionsListResult { sessions: vec![session()] });
    round_trip(&SessionReadParams { session_id: session().id, before_seq: Some(640), limit: Some(5) });
    round_trip(&SessionReadResult { session: session(), items: vec![], more_before: true });
    round_trip(&SessionWatchParams { session_id: None });
    round_trip(&SessionContinueParams {
        session_id: session().id,
        mode: Mode::Ask,
        origin: Origin::phone("p", "Pixel"),
    });
    round_trip(&UiViewingParams { thread_id: None, session_id: Some(session().id) });
    round_trip(&ThreadExportParams {
        thread_id: Some("a".into()),
        session_id: None,
        format: ExportFormat::Markdown,
    });
    round_trip(&ThreadExportResult {
        text: "# t".into(),
        truncated: false,
        file_name: "claude-t-2026-11-19.md".into(),
    });
    round_trip(&TerminalCommandResult { argv: vec!["codex".into(), "resume".into()], cwd: "/a".into() });
    round_trip(&BridgeAskResult::deny("The user denied this."));
    round_trip(&Response::err(3, RpcError::new(ErrorCode::AlreadyAnswered, "x")));
    round_trip(&Response::ok(3, json!({})));
    for ev in [
        Event::ThreadState(ThreadResult { thread: thread() }),
        Event::ThreadDelta(ThreadDeltaEvent {
            thread_id: "a".into(),
            seq: 2,
            item_id: "m:0".into(),
            offset: 10,
            text: "hi".into(),
        }),
        Event::ApprovalRequested(ApprovalRequestedEvent { approval: approval() }),
        Event::ApprovalResolved(ApprovalResolvedEvent {
            token: "a".into(),
            thread_id: "b".into(),
            outcome: ApprovalOutcome::Expired,
            by: None,
            message: None,
        }),
        Event::ApprovalResolved(ApprovalResolvedEvent {
            token: "a".into(),
            thread_id: "b".into(),
            outcome: ApprovalOutcome::Denied,
            by: Some(Origin::phone("p", "Pixel")),
            message: Some("Use a temp dir".into()),
        }),
        Event::ThreadDone(ThreadDoneEvent {
            thread_id: "a".into(),
            outcome: Outcome::Interrupted,
            summary: String::new(),
            error: None,
        }),
        Event::UiOpen(ThreadIdParams { thread_id: "a".into() }),
        Event::SessionState(SessionResult { session: session() }),
        Event::SessionRemoved(SessionRemovedEvent { session_id: session().id }),
        Event::SettingsChanged(HostSettings { follow_sessions: false, keep_awake: true, limit_alarm: false }),
        Event::SessionItem(SessionItemEvent {
            session_id: session().id,
            item: Item { text: Some("hi".into()), ..Item::new(65, "u-1", ItemKind::User, 1) },
        }),
    ] {
        round_trip(&ev);
        let line = ev.to_line();
        let ServerLine::Event(parsed) = ServerLine::parse(&line).unwrap() else { panic!("not an event") };
        assert_eq!(parsed.event, ev.name());
        assert_eq!(Event::from_line(&parsed), Some(ev));
    }
}

#[test]
fn every_history_and_undo_type_round_trips() {
    let marked = ThreadInfo {
        pinned: true,
        archived: true,
        unread: true,
        snoozed_until_ms: Some(77),
        turns: 4,
        forked_from: Some(Box::new(ForkedFrom {
            thread_id: "cd".repeat(16),
            turn: Some(2),
            title: "Fix it".into(),
        })),
        found: true,
        readonly: Some(Readonly::OutsideFolders),
        undo: Some(UndoInfo { until_ms: 88, files: true }),
        ..thread()
    };
    round_trip(&marked);
    round_trip(&turn());
    round_trip(&TurnInfo { checkpoint: Checkpoint::NotGit, why: None, ended: None, ..turn() });
    round_trip(&TurnFile {
        path: "src/b.rs".into(),
        status: FileStatus::Renamed,
        from: Some("src/a.rs".into()),
        adds: 3,
        dels: 1,
        binary: false,
    });
    round_trip(&SearchHit {
        thread_id: "ab".repeat(16),
        title: "Fix the build".into(),
        agent: AgentId::Claude,
        folder_label: "app".into(),
        state: State::Done,
        archived: false,
        seq: 12,
        kind: Some(ItemKind::Assistant),
        ts_ms: 3,
        snippet: "…the build fails on…".into(),
        marks: vec![(4, 5), (20, 3)],
        more_in_thread: 2,
    });
    round_trip(&found());
    round_trip(&plan());
    round_trip(&RewindPlan { cut: None, files: None, blocked: Some(RewindBlock::Shared), ..plan() });
    round_trip(&RewindLeft { path: "a.txt".into(), why: "changed since you looked".into() });
    for notice in
        [NoticeKind::Rewound, NoticeKind::EditFromHere, NoticeKind::FilesRestored, NoticeKind::Forked]
    {
        round_trip(&Item {
            text: Some("Rewound to here".into()),
            notice: Some(notice),
            ..Item::new(9, "notice-9", ItemKind::Notice, 1)
        });
    }
    round_trip(&StoreInfo {
        threads: 3,
        archived: 1,
        items: 400,
        bytes: 4096,
        found: 330,
        checkpoint_bytes: 9,
    });
    round_trip(&ThreadsListParams { limit: Some(5), before_ms: Some(9), show: Some(ThreadShow::Snoozed) });
    round_trip(&ThreadStartResult { thread: thread(), duplicate: true, job: None });
    round_trip(&ThreadSendResult { queued: None, duplicate: true });
    round_trip(&ThreadSendParams {
        key: Some("0123456789abcdef".into()),
        ..ThreadSendParams::new("ab".repeat(16), "hi".into(), Origin::phone("p", "Pixel"))
    });
    round_trip(&ThreadTurnsParams { thread_id: "a".into(), before_turn: Some(9), limit: Some(30) });
    round_trip(&ThreadTurnsResult { turns: vec![turn()] });
    round_trip(&TurnFilesParams::new("a".into(), TurnRange::Span { from: 1, to: 4 }));
    round_trip(&TurnFilesResult { files: vec![], more: true, adds: 1, dels: 2 });
    round_trip(&TurnPatchParams::new("a".into(), TurnRange::One(2), "src/a.rs".into(), Some(196_608)));
    round_trip(&TurnPatchResult { patch: "@@".into(), next: Some(3), truncated: false, binary: false });
    round_trip(&RewindPreviewParams {
        thread_id: "a".into(),
        turn: 2,
        conversation: true,
        files: false,
        by: Some(Origin::phone("p", "Pixel")),
    });
    round_trip(&RewindPreviewResult { plan: plan() });
    round_trip(&RewindApplyParams {
        token: "a".into(),
        include_later: true,
        refill: true,
        by: Origin::launcher(),
    });
    round_trip(&RewindApplyResult {
        thread: thread(),
        left: vec![RewindLeft { path: "a".into(), why: "not a file".into() }],
    });
    round_trip(&RewindUndoParams { thread_id: "a".into(), by: Origin::launcher() });
    round_trip(&ThreadForkParams { thread_id: "a".into(), turn: Some(1), by: Origin::launcher() });
    round_trip(&ThreadMarkParams {
        pinned: Some(true),
        snooze_until_ms: Some(0),
        ..ThreadMarkParams::new(vec!["a".into()], Origin::cli())
    });
    round_trip(&ThreadMarkResult { threads: vec![thread()], busy: vec!["b".into()] });
    round_trip(&ThreadRenameParams { thread_id: "a".into(), title: "New".into(), by: None });
    round_trip(&ThreadsSearchParams {
        query: "build".into(),
        limit: Some(20),
        cursor: Some("x".into()),
        archived: true,
    });
    round_trip(&ThreadsSearchResult { hits: vec![], next: Some("x".into()), titles_only: true });
    round_trip(&SessionsScanParams {
        query: Some("parser".into()),
        agent: Some(AgentId::Codex),
        show: Some(FoundShow::New),
        before_ms: Some(4),
        limit: Some(100),
    });
    round_trip(&SessionsScanResult {
        found: vec![found()],
        next_ms: Some(5),
        total: 330,
        scanning: true,
        partial: false,
    });
    round_trip(&SessionsImportParams { ids: vec![found().id], by: Origin::phone("p", "Pixel") });
    round_trip(&SessionsImportResult { job: "0123456789abcdef".into(), total: 1 });
    round_trip(&ImportCancelParams { job: "0123456789abcdef".into() });
    round_trip(&SessionPreviewParams { id: found().id, limit: Some(10) });
    round_trip(&SessionPreviewResult { items: vec![Item::new(1, "u", ItemKind::User, 1)] });
    round_trip(&FoldersSetParams {
        id: "f0123456789ab".into(),
        checkpoints: Some(false),
        ..Default::default()
    });
    for ev in [
        Event::ThreadTurn(ThreadTurnEvent { thread_id: "a".into(), turn: turn() }),
        Event::ThreadCut(ThreadCutEvent { thread_id: "a".into(), from_seq: 4, to_seq: 9, restored: false }),
        Event::ThreadCut(ThreadCutEvent { thread_id: "a".into(), from_seq: 4, to_seq: 9, restored: true }),
        Event::ImportProgress(ImportProgressEvent {
            job: "0123456789abcdef".into(),
            done: 3,
            failed: 1,
            total: 4,
            thread_id: Some("a".into()),
        }),
        Event::SessionsScanned(SessionsScannedEvent { total: 1240, scanning: true, partial: false }),
    ] {
        round_trip(&ev);
        let ServerLine::Event(parsed) = ServerLine::parse(&ev.to_line()).unwrap() else {
            panic!("not an event")
        };
        assert_eq!(parsed.event, ev.name());
        assert_eq!(Event::from_line(&parsed), Some(ev));
    }
}
