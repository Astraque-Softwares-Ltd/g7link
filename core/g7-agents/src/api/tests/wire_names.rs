// SPDX-License-Identifier: MPL-2.0
//! The names on the wire are the contract's.

use super::*;

#[test]
fn wire_names_are_the_contracts() {
    let words: Vec<Value> = Mode::ALL.iter().map(|m| serde_json::to_value(m).unwrap()).collect();
    assert_eq!(words, [json!("ask"), json!("accept_edits"), json!("auto"), json!("plan"), json!("full")]);
    assert_eq!(serde_json::to_value(ErrorCode::UnsupportedVersion).unwrap(), json!("UNSUPPORTED_VERSION"));
    assert_eq!(serde_json::to_value(ErrorCode::AlreadyAnswered).unwrap(), json!("ALREADY_ANSWERED"));
    assert_eq!(serde_json::to_value(Decision::AllowThread).unwrap(), json!("allow_thread"));
    assert_eq!(serde_json::to_value(AuthKind::ApiKey).unwrap(), json!("api_key"));
    assert_eq!(serde_json::to_value(ThreadSelection::All).unwrap(), json!("all"));
    for code in [
        ErrorCode::BadRequest,
        ErrorCode::NotFound,
        ErrorCode::Denied,
        ErrorCode::Busy,
        ErrorCode::Limit,
        ErrorCode::Unavailable,
        ErrorCode::AlreadyAnswered,
        ErrorCode::UnsupportedVersion,
        ErrorCode::Internal,
    ] {
        assert_eq!(serde_json::to_value(code).unwrap(), json!(code.as_str()));
    }
    let ev = Event::UiOpen(ThreadIdParams { thread_id: "a".into() });
    assert_eq!(serde_json::to_value(&ev).unwrap(), json!({"event": "ui.open", "params": {"thread_id": "a"}}));
    assert_eq!(serde_json::to_value(SessionState::NeedsYou).unwrap(), json!("needs_you"));
    assert_eq!(serde_json::to_value(SessionState::NeedsYouGuess).unwrap(), json!("needs_you_guess"));
    assert_eq!(serde_json::to_value(PlanStatus::InProgress).unwrap(), json!("in_progress"));
    assert!(HostSettings::default().follow_sessions);
    assert_eq!(serde_json::to_value(SessionSource::DesktopApp).unwrap(), json!("desktop_app"));
    assert_eq!(serde_json::to_value(ContinueBlock::Folder).unwrap(), json!("folder"));
    let ev = Event::SessionRemoved(SessionRemovedEvent { session_id: "sx1".into() });
    assert_eq!(
        serde_json::to_value(&ev).unwrap(),
        json!({"event": "session.removed", "params": {"session_id": "sx1"}})
    );
    assert_eq!(ev.session_id(), Some("sx1"));
    assert_eq!(ev.thread_id(), None);
    // An old client's subscribe has no `sessions`; ours omits it when false.
    let sub: SubscribeParams = serde_json::from_value(json!({"threads": "all", "deltas": true})).unwrap();
    assert!(!sub.sessions);
    assert_eq!(
        serde_json::to_value(SubscribeParams {
            threads: ThreadSelection::All,
            deltas: false,
            sessions: false
        })
        .unwrap(),
        json!({"threads": "all", "deltas": false})
    );
}

#[test]
fn history_and_undo_wire_names_are_the_contracts() {
    for (name, expected) in [
        (method::THREAD_TURNS, "thread.turns"),
        (method::TURN_FILES, "turn.files"),
        (method::TURN_PATCH, "turn.patch"),
        (method::REWIND_PREVIEW, "rewind.preview"),
        (method::REWIND_APPLY, "rewind.apply"),
        (method::REWIND_UNDO, "rewind.undo"),
        (method::THREAD_FORK, "thread.fork"),
        (method::THREAD_MARK, "thread.mark"),
        (method::THREAD_RENAME, "thread.rename"),
        (method::THREADS_SEARCH, "threads.search"),
        (method::SESSIONS_SCAN, "sessions.scan"),
        (method::SESSIONS_IMPORT, "sessions.import"),
        (method::IMPORT_CANCEL, "import.cancel"),
        (method::SESSION_PREVIEW, "session.preview"),
        (method::STORE_INFO, "store.info"),
        (method::PLACES_LIST, "places.list"),
        (event::THREAD_TURN, "thread.turn"),
        (event::THREAD_CUT, "thread.cut"),
        (event::IMPORT_PROGRESS, "import.progress"),
        (event::SESSIONS_SCANNED, "sessions.scanned"),
        (cap::HISTORY, "history"),
        (cap::UNDO, "undo"),
    ] {
        assert_eq!(name, expected);
    }
    assert_eq!(serde_json::to_value(Can::ForkAt).unwrap(), json!("fork_at"));
    assert_eq!(serde_json::to_value(Can::Fork).unwrap(), json!("fork"));
    assert_eq!(serde_json::to_value(Checkpoint::NotGit).unwrap(), json!("none"));
    assert_eq!(serde_json::to_value(RewindAction::BringBack).unwrap(), json!("bring_back"));
    assert_eq!(serde_json::to_value(RewindBlock::NoCheckpoint).unwrap(), json!("no_checkpoint"));
    assert_eq!(serde_json::to_value(Readonly::FolderMissing).unwrap(), json!("folder_missing"));
    assert_eq!(serde_json::to_value(NoticeKind::EditFromHere).unwrap(), json!("edit_from_here"));
    assert_eq!(serde_json::to_value(NoticeKind::FilesRestored).unwrap(), json!("files_restored"));
    assert!(RewindBlock::Shared.blocks_files() && !RewindBlock::Agent.blocks_files());
    // The store's words are serde's words, each way.
    fn agrees<T: Serialize + Copy + PartialEq + std::fmt::Debug>(
        all: &[T],
        as_str: fn(T) -> &'static str,
        parse: fn(&str) -> Option<T>,
    ) {
        for &value in all {
            assert_eq!(serde_json::to_value(value).unwrap(), json!(as_str(value)));
            assert_eq!(parse(as_str(value)), Some(value));
        }
        assert_eq!(parse("later"), None);
    }
    use Checkpoint as C;
    agrees(&[C::Pending, C::Ready, C::Missing, C::NotGit, C::Expired], C::as_str, C::parse);
    use CheckpointWhy as W;
    agrees(&[W::Busy, W::Slow, W::Large, W::Refused, W::Off, W::Before], W::as_str, W::parse);
    agrees(&[TurnEnd::Done, TurnEnd::Failed, TurnEnd::Stopped], TurnEnd::as_str, TurnEnd::parse);
    use FileStatus as F;
    agrees(&[F::Added, F::Modified, F::Deleted, F::Renamed, F::Type, F::Unrecorded], F::as_str, F::parse);
    // A tuple mark is a two-number array.
    let hit = serde_json::to_value(SearchHit {
        marks: vec![(1, 2)],
        ..serde_json::from_value::<SearchHit>(json!({
            "thread_id": "a", "title": "t", "agent": "claude", "folder_label": "w", "state": "done",
            "seq": 0, "ts_ms": 1, "snippet": "t"
        }))
        .unwrap()
    })
    .unwrap();
    assert_eq!(hit["marks"], json!([[1, 2]]));
}

#[test]
fn presence_wire_names_and_later_words() {
    let view = RemoteView {
        device_id: "dev1".into(),
        device_name: "Pixel".into(),
        thread_id: Some("a".repeat(32)),
        session_id: None,
        pane: Some(Pane::Changes),
        dnd: true,
    };
    let params = UiPresenceParams { at_pc: true, locked: false, dnd: false, remote: vec![view.clone()] };
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        json!({"at_pc": true, "locked": false, "dnd": false, "remote": [{
            "device_id": "dev1", "device_name": "Pixel", "thread_id": "a".repeat(32),
            "pane": "changes", "dnd": true}]})
    );
    round_trip(&params);
    let ev = Event::UiPresence(PresenceEvent {
        at_pc: true,
        locked: false,
        dnd: true,
        viewing: vec!["b".repeat(32)],
        viewing_sessions: Vec::new(),
        remote: vec![view],
    });
    let line = ev.to_line();
    let ServerLine::Event(parsed) = ServerLine::parse(&line).unwrap() else { panic!("not an event") };
    assert_eq!(parsed.event, "ui.presence");
    assert_eq!(parsed.params["viewing_sessions"], json!([]), "empty lists are sent");
    assert_eq!(Event::from_line(&parsed), Some(ev));
    assert_eq!(method::UI_PRESENCE, "ui.presence");
    assert!(cap::HOST.contains(&cap::PRESENCE));

    let later: RemoteView =
        serde_json::from_value(json!({"device_id": "d", "device_name": "P", "pane": "beside", "extra": 1}))
            .unwrap();
    assert_eq!((later.pane, later.dnd), (None, false), "an unknown pane is absent");
    assert!(serde_json::from_value::<UiPresenceParams>(json!({"at_pc": true})).is_err());

    let old: HostSettings =
        serde_json::from_value(json!({"follow_sessions": true, "keep_awake": false})).unwrap();
    assert!(old.limit_alarm, "on unless turned off");
    assert_eq!(
        serde_json::to_value(SettingsSetParams { keep_awake: Some(true), ..Default::default() }).unwrap(),
        json!({"keep_awake": true}),
        "the line an older host has always read"
    );
}

#[test]
fn source_control_is_additive_and_named_on_the_wire() {
    assert!(cap::HOST.contains(&cap::GIT));
    assert_eq!(
        (method::GIT_COMMIT, method::PR_LIST, event::GIT_PROGRESS),
        ("git.commit", "pr.list", "git.progress")
    );
    // Older lines read as before; the new fields are absent until set.
    let plain = serde_json::to_value(thread()).unwrap();
    for key in ["branch", "worktree", "changed", "wrote"] {
        assert!(plain.get(key).is_none(), "{key}");
    }
    let with = ThreadInfo {
        branch: Some("feat/x".into()),
        worktree: Some(WorktreeTag {
            id: "0123456789ab".into(),
            branch: "g7/x".into(),
            label: "x".into(),
            missing: false,
        }),
        changed: Some(3),
        wrote: Some(Box::new(Wrote { purpose: Purpose::Pr, turn: 2, text: "Title".into(), at_ms: 9 })),
        ..thread()
    };
    round_trip(&with);
    let mut later = plain.clone();
    later["wrote"] = json!({"purpose": "later", "turn": 1, "text": "", "at_ms": 0});
    let later: ThreadInfo = serde_json::from_value(later).unwrap();
    assert_eq!(later.wrote, None, "a purpose this version doesn't know reads as absent");
    let folder: Folder =
        serde_json::from_value(json!({"id": "f0123456789ab", "label": "w", "path": "/w", "added_ms": 0}))
            .unwrap();
    assert!(!folder.follow_remote);
    assert!(serde_json::to_value(&folder).unwrap().get("follow_remote").is_none());

    // A row of `pr.list` is the row and its thread, flat.
    let row = PrListRow {
        row: PrRow {
            number: 7,
            title: "T".into(),
            repo: "o/r".into(),
            state: PrState::Open,
            draft: false,
            updated_ms: 1,
            url: "https://example.test/o/r/pull/7".into(),
            branch: Some("feat/x".into()),
            checks: Some(CheckCounts { pass: 1, fail: 0, pending: 2 }),
        },
        thread_id: Some("a".repeat(32)),
    };
    let value = serde_json::to_value(&row).unwrap();
    assert_eq!((value["number"].clone(), value["thread_id"].clone()), (json!(7), json!("a".repeat(32))));
    round_trip(&row);

    let job = Job {
        id: "0123456789abcdef".into(),
        thread_id: "a".repeat(32),
        kind: JobKind::PrCreate,
        phase: JobPhase::Failed,
        started_ms: 1,
        ended_ms: Some(2),
        by: Origin::phone("d", "Pixel"),
        lines: vec!["x".into()],
        from: 3,
        dropped: 3,
        result: None,
        error: Some(JobError {
            reason: "pick_remote".into(),
            message: "Choose a remote.".into(),
            names: vec!["a".into()],
        }),
    };
    round_trip(&GitProgressEvent { job: job.clone() });
    let line = Event::GitProgress(GitProgressEvent { job }).to_line();
    let ServerLine::Event(parsed) = ServerLine::parse(&line).unwrap() else { panic!("not an event") };
    assert_eq!(
        (parsed.event.as_str(), parsed.params["job"]["kind"].clone()),
        ("git.progress", json!("pr_create"))
    );
    assert_eq!(
        Event::from_line(&parsed).and_then(|e| e.thread_id().map(str::to_owned)),
        Some("a".repeat(32))
    );
    assert_eq!(serde_json::to_value(NoticeKind::PrMerged).unwrap(), json!("pr_merged"));
    let ask: ThreadSendParams = serde_json::from_value(
        json!({"thread_id": "a".repeat(32), "origin": {"kind": "launcher"}, "purpose": "commit"}),
    )
    .unwrap();
    assert_eq!((ask.text.as_str(), ask.purpose), ("", Some(Purpose::Commit)), "no text with a purpose");
    assert!(is_valid_worktree_id("0123456789ab") && !is_valid_worktree_id("0123456789a"));
}

#[test]
fn session_place_is_named_on_the_wire_and_hides_its_marks() {
    assert!(cap::HOST.contains(&cap::PLACE));
    assert_eq!((method::SESSION_PLACE, cap::PLACE), ("session.place", "place"));
    round_trip(&SessionPlaceParams { session_id: format!("sc{}", "a".repeat(32)) });
    let place = SessionPlace {
        agent: AgentId::Claude,
        source: SessionSource::Terminal,
        state: SessionState::Idle,
        state_exact: true,
        pid: 4242,
        start_ticks: 98765,
        pgrp: 4242,
        tty: Some(34816),
        foreground: true,
        chain: vec![Ancestor {
            pid: 4200,
            start_ticks: 9000,
            comm: "ptyxis-agent".into(),
            exe_name: Some("ptyxis-agent".into()),
            ptys_under: Some(1),
        }],
        marks: vec!["Thebuildfailedbecausethelinkerco".into()],
        continue_block: None,
    };
    let found = SessionPlaceResult::Place(place.clone());
    round_trip(&found);
    let value = serde_json::to_value(&found).unwrap();
    assert_eq!(value["place"]["chain"][0]["ptys_under"], json!(1));
    assert_eq!(value["place"]["tty"], json!(34816));
    let refused = SessionPlaceResult::Refused(PlaceRefused {
        reason: PlaceRefusal::Ambiguous,
        agent: AgentId::Codex,
        source: SessionSource::Terminal,
    });
    assert_eq!(
        serde_json::to_value(&refused).unwrap(),
        json!({"refused": {"reason": "ambiguous", "agent": "codex", "source": "terminal"}})
    );
    round_trip(&refused);
    let later: SessionPlaceResult = serde_json::from_value(
        json!({"refused": {"reason": "later", "agent": "claude", "source": "desktop_app"}}),
    )
    .unwrap();
    assert!(matches!(later, SessionPlaceResult::Refused(PlaceRefused { reason: PlaceRefusal::Unknown, .. })));
    // No terminal: the field is left out.
    let bare = SessionPlace { tty: None, chain: vec![], marks: vec![], ..place.clone() };
    let plain = serde_json::to_value(&bare).unwrap();
    assert!(plain.get("tty").is_none());
    let debug = format!("{:?}", SessionPlaceResult::Place(place));
    assert!(!debug.contains("Thebuild") && debug.contains("marks: 1"), "{debug}");
}

#[test]
fn move_is_named_on_the_wire_and_its_place_field_is_additive() {
    assert!(cap::HOST.contains(&cap::MOVE));
    assert_eq!((cap::MOVE, method::SESSION_CLOSE), ("move", "session.close"));
    let place = SessionPlace {
        agent: AgentId::Codex,
        source: SessionSource::Terminal,
        state: SessionState::Idle,
        state_exact: false,
        pid: 4242,
        start_ticks: 98765,
        pgrp: 4242,
        tty: Some(34816),
        foreground: true,
        chain: vec![],
        marks: vec![],
        continue_block: Some(ContinueBlock::Folder),
    };
    let found = SessionPlaceResult::Place(place.clone());
    round_trip(&found);
    let value = serde_json::to_value(&found).unwrap();
    assert_eq!(value["place"]["continue_block"], json!("folder"));
    let agent = SessionPlace { continue_block: Some(ContinueBlock::Agent), ..place.clone() };
    assert_eq!(serde_json::to_value(&agent).unwrap()["continue_block"], json!("agent"));
    // Nothing would stop it: left out, as an older host sends it.
    let free = SessionPlace { continue_block: None, ..place.clone() };
    let plain = serde_json::to_value(&free).unwrap();
    assert!(plain.get("continue_block").is_none());
    let older: SessionPlace = serde_json::from_value(plain).unwrap();
    assert_eq!(older.continue_block, None);
    assert!(format!("{place:?}").contains("continue_block: Some(Folder)"));

    let params = SessionCloseParams { session_id: format!("sx{}", "b".repeat(32)), pid: 7, start_ticks: 9 };
    round_trip(&params);
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        json!({"session_id": format!("sx{}", "b".repeat(32)), "pid": 7, "start_ticks": 9})
    );
    let closed = SessionCloseResult { result: CloseOutcome::Closed, reason: None };
    assert_eq!(serde_json::to_value(closed).unwrap(), json!({"result": "closed"}));
    round_trip(&closed);
    let open = SessionCloseResult { result: CloseOutcome::Open, reason: None };
    assert_eq!(serde_json::to_value(open).unwrap(), json!({"result": "open"}));
    for (reason, word) in [
        (CloseRefusal::Ended, "ended"),
        (CloseRefusal::Ambiguous, "ambiguous"),
        (CloseRefusal::Place, "place"),
        (CloseRefusal::NoProcess, "no_process"),
        (CloseRefusal::Busy, "busy"),
        (CloseRefusal::NeedsYou, "needs_you"),
        (CloseRefusal::Folder, "folder"),
        (CloseRefusal::Agent, "agent"),
    ] {
        let refused = SessionCloseResult { result: CloseOutcome::Refused, reason: Some(reason) };
        assert_eq!(serde_json::to_value(refused).unwrap(), json!({"result": "refused", "reason": word}));
        round_trip(&refused);
    }
    let later: SessionCloseResult =
        serde_json::from_value(json!({"result": "later", "reason": "later"})).unwrap();
    assert_eq!((later.result, later.reason), (CloseOutcome::Unknown, Some(CloseRefusal::Unknown)));
}

#[test]
fn hand_off_and_photo_are_named_on_the_wire() {
    assert!(cap::HOST.contains(&cap::HANDOFF) && cap::HOST.contains(&cap::PHOTO));
    assert_eq!((cap::HANDOFF, cap::PHOTO), ("handoff", "photo"));
    assert_eq!(
        (method::UI_HANDOFF, method::UI_PHOTO, method::UI_PHOTO_DONE, method::UI_PHOTO_STOP),
        ("ui.handoff", "ui.photo", "ui.photo.done", "ui.photo.stop")
    );
    let thread_id = "a".repeat(32);
    let params = UiHandoffParams {
        thread_id: thread_id.clone(),
        device_id: Some("dev1".into()),
        seq: Some(41),
        by: Origin::launcher(),
    };
    round_trip(&params);
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        json!({"thread_id": thread_id, "device_id": "dev1", "seq": 41, "by": {"kind": "launcher"}})
    );
    let bare: UiHandoffParams =
        serde_json::from_value(json!({"thread_id": thread_id, "by": {"kind": "launcher"}})).unwrap();
    assert_eq!((bare.device_id, bare.seq), (None, None));
    assert!(serde_json::from_value::<UiHandoffParams>(json!({"thread_id": thread_id})).is_err(), "by");
    round_trip(&UiHandoffResult { sent: 1 });

    let request = "0123456789abcdef".to_owned();
    assert!(is_valid_photo_request(&request) && !is_valid_photo_request("0123456789ABCDEF"));
    for ev in [
        Event::UiHandoff(HandoffEvent { thread_id: thread_id.clone(), device_id: None, seq: Some(3) }),
        Event::UiPhoto(PhotoEvent { request: request.clone() }),
        Event::UiPhotoCancel(PhotoEvent { request: request.clone() }),
    ] {
        let line = ev.to_line();
        let ServerLine::Event(parsed) = ServerLine::parse(&line).unwrap() else { panic!("not an event") };
        assert_eq!(parsed.event, ev.name());
        assert_eq!(Event::from_line(&parsed), Some(ev));
    }
    assert_eq!(
        (event::UI_HANDOFF, event::UI_PHOTO, event::UI_PHOTO_CANCEL),
        ("ui.handoff", "ui.photo", "ui.photo.cancel")
    );
    let handed = Event::UiHandoff(HandoffEvent { thread_id: thread_id.clone(), device_id: None, seq: None });
    assert_eq!(handed.thread_id(), Some(thread_id.as_str()));
    assert_eq!(
        serde_json::to_value(&handed).unwrap(),
        json!({"event": "ui.handoff", "params": {"thread_id": thread_id}})
    );

    round_trip(&UiPhotoParams { by: Origin::launcher() });
    let image = ImageRef { id: "b".repeat(32), name: "photo.jpg".into(), bytes: 9, w: 4, h: 3 };
    let got = UiPhotoResult { image: Some(image), error: None };
    round_trip(&got);
    assert!(serde_json::to_value(&got).unwrap().get("error").is_none());
    let none = UiPhotoResult { image: None, error: Some(PhotoError::NoPhone) };
    assert_eq!(serde_json::to_value(&none).unwrap(), json!({"error": "no_phone"}));
    let done = UiPhotoDoneParams { request, image: None, error: Some(PhotoError::Cancelled) };
    round_trip(&done);
    assert_eq!(serde_json::to_value(&done).unwrap()["error"], json!("cancelled"));
    let later: PhotoError = serde_json::from_value(json!("later")).unwrap();
    assert_eq!(later, PhotoError::Unknown, "a newer word");
    assert_eq!(serde_json::to_value(PhotoError::Timeout).unwrap(), json!("timeout"));
}

#[test]
fn scripts_and_pull_request_detail_are_additive_and_named_on_the_wire() {
    assert_eq!(cap::HOST.len(), 15);
    assert!(cap::HOST.contains(&cap::SCRIPTS) && cap::HOST.contains(&cap::PR_DETAIL));
    assert_eq!((cap::SCRIPTS, cap::PR_DETAIL), ("scripts", "pr_detail"));
    assert_eq!(
        (method::SCRIPT_RUN, method::SCRIPT_STOP, method::SCRIPT_RUNS, method::SCRIPT_OUTPUT),
        ("script.run", "script.stop", "script.runs", "script.output")
    );
    assert_eq!(
        (method::PR_DETAIL, method::PR_DIFF, event::SCRIPT_PROGRESS),
        ("pr.detail", "pr.diff", "script.progress")
    );

    // An older folder and thread read as before; the new fields are absent until set.
    let old: Folder = serde_json::from_value(json!({
        "id": "f0123456789ab", "label": "a", "path": "/a", "added_ms": 1
    }))
    .unwrap();
    assert!(old.scripts.is_empty() && !old.phone_scripts);
    let plain = serde_json::to_value(&old).unwrap();
    assert!(plain.get("scripts").is_none() && plain.get("phone_scripts").is_none());
    assert!(serde_json::to_value(thread()).unwrap().get("runs").is_none());
    let script = Script { id: "s0123abcd".into(), name: "dev".into(), command: "npm run dev".into() };
    round_trip(&Folder { scripts: vec![script.clone()], phone_scripts: true, ..old });
    assert!(is_valid_script_id(&script.id));
    for bad in ["s0123abc", "S0123abcd", "s0123ABCD", "x0123abcd", "s0123abcde", ""] {
        assert!(!is_valid_script_id(bad), "{bad}");
    }
    assert!(is_valid_run_id(&"a".repeat(RUN_ID_LEN)) && !is_valid_run_id(&"a".repeat(RUN_ID_LEN - 1)));

    let run = ScriptRun {
        id: "0123456789abcdef".into(),
        thread_id: "a".repeat(32),
        folder_id: "f0123456789ab".into(),
        script_id: script.id.clone(),
        name: "dev".into(),
        command: "npm run dev".into(),
        phase: RunPhase::Failed,
        exit: Some(3),
        started_ms: 1,
        ended_ms: Some(2),
        by: Origin::phone("dev1", "Pixel"),
        lines: vec!["x".into()],
        from: 4,
        dropped: 4,
        error: None,
    };
    round_trip(&run);
    assert_eq!(serde_json::to_value(run.phase).unwrap(), json!("failed"));
    let spawn = ScriptRun {
        error: Some(RunError { reason: "spawn".into(), message: "x".into() }),
        exit: None,
        ..run.clone()
    };
    round_trip(&spawn);
    let with = ThreadInfo { runs: vec![run.brief()], ..thread() };
    round_trip(&with);
    let mut line = serde_json::to_value(thread()).unwrap();
    line["runs"] = json!([{"id": "a", "script_id": "s", "name": "n", "phase": "paused"}, run.brief()]);
    let later: ThreadInfo = serde_json::from_value(line).unwrap();
    assert_eq!(later.runs, vec![run.brief()], "a phase this version doesn't know is left out");
    let ev = Event::ScriptProgress(ScriptProgressEvent { run: run.clone() });
    let ServerLine::Event(parsed) = ServerLine::parse(&ev.to_line()).unwrap() else { panic!("not an event") };
    assert_eq!(parsed.event, "script.progress");
    assert_eq!(Event::from_line(&parsed), Some(ev.clone()));
    assert_eq!(ev.thread_id(), Some(run.thread_id.as_str()));
    round_trip(&ScriptRunParams {
        thread_id: "a".repeat(32),
        script_id: script.id.clone(),
        by: Some(Origin::phone("d", "P")),
    });
    round_trip(&ScriptStopParams { run: run.id.clone(), by: None });
    round_trip(&ScriptOutputParams { run: run.id.clone(), from: Some(3) });
    round_trip(&ScriptRunsResult { runs: vec![run] });
    let wanted = FoldersSetParams {
        id: "f0123456789ab".into(),
        scripts: Some(vec![ScriptWanted { id: None, name: "t".into(), command: "make test".into() }]),
        phone_scripts: Some(false),
        ..Default::default()
    };
    round_trip(&wanted);
    assert_eq!(
        serde_json::to_value(FoldersSetParams { id: "f0123456789ab".into(), ..Default::default() }).unwrap(),
        json!({"id": "f0123456789ab"}),
        "the line an older host has always read"
    );

    // Pull request detail.
    assert_eq!(serde_json::to_value(PrWhy::TooLarge).unwrap(), json!("too_large"));
    assert_eq!(serde_json::to_value(PrWhy::NoPr).unwrap(), json!("no_pr"));
    assert_eq!(serde_json::to_value(Purpose::Review).unwrap(), json!("review"));
    let later: PrViewResult =
        serde_json::from_value(json!({"gh": GhState::default(), "why": "later"})).unwrap();
    assert_eq!(later.why, None, "a reason this version doesn't know is absent");
    let ask = ThreadSendParams::ask_review("a".repeat(32), 12, Origin::launcher());
    assert_eq!((ask.purpose, ask.pr, ask.text.as_str()), (Some(Purpose::Review), Some(12), ""));
    round_trip(&ask);
    let start = ThreadStartParams::new(
        AgentId::Claude,
        "f0123456789ab".into(),
        String::new(),
        Mode::Ask,
        Origin::launcher(),
    );
    let plain = serde_json::to_value(&start).unwrap();
    for key in ["purpose", "pr", "repo"] {
        assert!(plain.get(key).is_none(), "{key}");
    }
    round_trip(&ThreadStartParams {
        purpose: Some(Purpose::Review),
        pr: Some(7),
        repo: Some("o/n".into()),
        ..start
    });
    assert!(ASK_REVIEW_TEXT.starts_with("Review pull request #%1 (%2)."));
    round_trip(&PrDetailParams { thread_id: None, repo: Some("o/n".into()), number: Some(7), refresh: true });
    round_trip(&PrDiffParams {
        repo: "o/n".into(),
        number: 7,
        path: "src/a.rs".into(),
        offset: Some(9),
        thread_id: None,
    });
    let detail = PrDetail {
        pr: PrInfo {
            number: 7,
            title: "t".into(),
            state: PrState::Open,
            draft: false,
            url: "https://github.com/o/n/pull/7".into(),
            base: "main".into(),
            head: "feat".into(),
            head_oid: "a".repeat(40),
            review: None,
            mergeable: None,
            blocked: false,
            updated_ms: 1,
            checks: Vec::new(),
            pass: 0,
            fail: 0,
            pending: 0,
            read_ms: 2,
        },
        repo: "o/n".into(),
        author: "someone".into(),
        body: "b".into(),
        body_cut: true,
        adds: 1,
        dels: 2,
        changed: 1,
        files: vec![PrFile { path: "src/a.rs".into(), change: "modified".into(), adds: 1, dels: 2 }],
        files_more: false,
        comments: vec![PrComment {
            author: "r".into(),
            at_ms: 3,
            body: "ok".into(),
            cut: false,
            review: Some("approved".into()),
            url: None,
        }],
        comments_older: 0,
        thread_id: None,
        folder_id: Some("f0123456789ab".into()),
        read_ms: 4,
    };
    round_trip(&PrDetailResult { detail: Some(detail), gh: GhState::default(), why: None });
    round_trip(&PrDetailResult { detail: None, gh: GhState::default(), why: Some(PrWhy::NoPr) });
}
