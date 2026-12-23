// SPDX-License-Identifier: MPL-2.0

mod round_trips;
mod versions;
mod wire_names;

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::json;

fn round_trip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(value: &T) {
    let text = serde_json::to_string(value).unwrap();
    assert!(!text.contains('\n'));
    let back: T = serde_json::from_str(&text).unwrap();
    assert_eq!(&back, value);
}

fn thread() -> ThreadInfo {
    ThreadInfo {
        id: "0123456789abcdef0123456789abcdef".into(),
        agent: AgentId::Codex,
        folder_id: "f0123456789ab".into(),
        folder_label: "work".into(),
        title: "List the files".into(),
        state: State::Waiting,
        mode: Mode::Ask,
        origin: Origin::phone("abc", "Pixel"),
        created_ms: 1,
        updated_ms: 2,
        last_seq: 3,
        pending: 1,
        summary: Some("done".into()),
        error: Some(ThreadError { code: "usage_limit".into(), message: "Usage limit reached".into() }),
        native_id: Some("x".into()),
        step: Some("Run command".into()),
        plan: Some(vec![
            PlanStep { text: "Read the code".into(), status: PlanStatus::Completed },
            PlanStep { text: "Fix it".into(), status: PlanStatus::InProgress },
        ]),
        state_since_ms: 2,
        subdir: Some("app/src".into()),
        continued: true,
        model: None,
        effort: None,
        answered_model: None,
        queued: Vec::new(),
        queue_held: false,
        context: None,
        mcp: None,
        asking: 0,
        pinned: false,
        archived: false,
        unread: false,
        snoozed_until_ms: None,
        turns: 0,
        forked_from: None,
        found: false,
        readonly: None,
        undo: None,
        branch: None,
        worktree: None,
        changed: None,
        wrote: None,
        ports: Vec::new(),
        runs: Vec::new(),
    }
}

fn session() -> Session {
    Session {
        id: format!("sc{}", "ab".repeat(16)),
        agent: AgentId::Claude,
        title: "Fix the login test".into(),
        cwd: "/home/me/code/app".into(),
        folder_id: Some("f0123456789ab".into()),
        folder_label: "app".into(),
        state: SessionState::NeedsYou,
        state_guess: false,
        state_since_ms: 8,
        waiting_for: Some("permission prompt".into()),
        source: SessionSource::DesktopApp,
        open: true,
        updated_ms: 9,
        last_seq: 64,
        step: Some("Run command".into()),
        summary: None,
        can_continue: false,
        blocked: Some(ContinueBlock::Open),
        limit: None,
    }
}

fn approval() -> Approval {
    Approval {
        token: "ab".repeat(16),
        thread_id: "cd".repeat(16),
        kind: ApprovalKind::Edit,
        title: "Write hello.txt".into(),
        command: None,
        diff: Some("+hi".into()),
        path: Some("hello.txt".into()),
        reason: None,
        truncated: false,
        can_allow_thread: true,
        created_ms: 5,
        expires_ms: 5 + APPROVAL_LIFETIME_MS,
        item_id: Some("toolu_1".into()),
        deny_stops: true,
        phone: None,
    }
}

fn turn() -> TurnInfo {
    TurnInfo {
        turn: 3,
        prompt_seq: 40,
        last_seq: Some(52),
        started_ms: 100,
        ended_ms: Some(200),
        ended: Some(TurnEnd::Stopped),
        checkpoint: Checkpoint::Missing,
        why: Some(CheckpointWhy::Large),
        files: 0,
        adds: 0,
        dels: 0,
        more_files: false,
        skipped: 201,
        can_fork: true,
        can_rewind: true,
        can_restore: false,
    }
}

fn found() -> Found {
    Found {
        id: format!("sx{}", "cd".repeat(16)),
        agent: AgentId::Codex,
        title: "Port the parser".into(),
        folder_label: "app".into(),
        folder_id: None,
        cwd: "/home/me/elsewhere".into(),
        first_ms: Some(5),
        updated_ms: 6,
        bytes: 7,
        packed: true,
        source: SessionSource::Terminal,
        open: false,
        thread_id: Some("ab".repeat(16)),
        damaged: false,
    }
}

fn plan() -> RewindPlan {
    RewindPlan {
        token: "ef".repeat(16),
        expires_ms: 9 + REWIND_TOKEN_MS,
        thread_id: "ab".repeat(16),
        turn: 2,
        cut: Some(RewindCut { turns: 2, messages: 5 }),
        files: Some(RewindFiles {
            change: vec![
                RewindFile { path: "src/a.rs".into(), action: RewindAction::Restore, later: false },
                RewindFile { path: "new.txt".into(), action: RewindAction::Delete, later: false },
                RewindFile { path: "gone.txt".into(), action: RewindAction::BringBack, later: true },
            ],
            more: 0,
            later: 1,
            skipped: 2,
            head_moved: true,
            tree: "0123456789abcdef0123456789abcdef01234567".into(),
        }),
        blocked: None,
    }
}

#[test]
fn turn_ranges_take_one_turn_or_an_ordered_span() {
    assert_eq!(TurnRange::of(Some(3), None, None), Some(TurnRange::One(3)));
    assert_eq!(TurnRange::of(None, Some(1), Some(4)), Some(TurnRange::Span { from: 1, to: 4 }));
    assert_eq!(TurnRange::of(None, Some(2), Some(2)), Some(TurnRange::Span { from: 2, to: 2 }));
    for (turn, from, to) in [
        (None, None, None),
        (Some(0), None, None),
        (Some(1), Some(1), Some(2)),
        (None, Some(3), Some(2)),
        (None, Some(0), Some(2)),
        (None, Some(1), None),
        (None, None, Some(1)),
    ] {
        assert_eq!(TurnRange::of(turn, from, to), None, "{turn:?} {from:?} {to:?}");
    }
    let span = TurnRange::Span { from: 2, to: 5 };
    assert_eq!((span.first(), span.last()), (2, 5));
    assert_eq!(TurnFilesParams::new("a".into(), span).range(), Some(span));
    let one = TurnPatchParams::new("a".into(), TurnRange::One(7), "p".into(), None);
    assert_eq!(
        (one.turn, one.from_turn, one.to_turn, one.range()),
        (Some(7), None, None, Some(TurnRange::One(7)))
    );
}

#[test]
fn send_keys_and_job_ids_are_checked() {
    assert!(is_valid_send_key("0123456789abcdef"));
    assert!(!is_valid_send_key("0123456789abcde"));
    assert!(!is_valid_send_key("0123456789ABCDEF"));
    assert!(!is_valid_send_key("../456789abcdef0"));
    assert!(is_valid_job_id("fedcba9876543210"));
    assert!(!is_valid_job_id(&"a".repeat(32)));
}

#[test]
fn sessions_sort_exact_needs_you_first() {
    let with = |state, state_guess| Session { state, state_guess, ..session() };
    let mut ranks: Vec<u8> = [
        with(SessionState::Ended, false),
        with(SessionState::Idle, true),
        with(SessionState::NeedsYouGuess, true),
        with(SessionState::Working, true),
        with(SessionState::NeedsYou, false),
    ]
    .iter()
    .map(Session::rank)
    .collect();
    assert_eq!(ranks, [4, 3, 2, 1, 0]);
    ranks.sort();
    assert_eq!(ranks, [0, 1, 2, 3, 4]);
}

#[test]
fn selection_rejects_other_strings() {
    assert!(serde_json::from_value::<ThreadSelection>(json!("some")).is_err());
    assert!(serde_json::from_value::<ThreadSelection>(json!(3)).is_err());
    assert!(ThreadSelection::Ids(vec!["a".into()]).contains("a"));
    assert!(!ThreadSelection::Ids(vec![]).contains("a"));
}

#[test]
fn ids_are_checked() {
    assert!(is_valid_id("0af"));
    assert!(!is_valid_id(""));
    assert!(!is_valid_id("../x"));
    assert!(!is_valid_id("ABC"));
    assert!(!is_valid_id(&"a".repeat(41)));
    assert!(is_valid_folder_id("f0123456789ab"));
    assert!(!is_valid_folder_id("f0123456789aB"));
    assert!(!is_valid_folder_id("g0123456789ab"));
    assert!(!is_valid_folder_id("f0123456789a/"));
    assert!(is_valid_thread_id(&"a".repeat(32)));
    assert!(!is_valid_thread_id(&"a".repeat(31)));
    assert!(is_valid_session_id(&format!("sc{}", "0a".repeat(16))));
    assert!(is_valid_session_id(&format!("sx{}", "0a".repeat(16))));
    assert!(!is_valid_session_id(&format!("sy{}", "0a".repeat(16))));
    assert!(!is_valid_session_id(&format!("sc{}", "0A".repeat(16))));
    assert!(!is_valid_session_id(&format!("sc{}", "0a".repeat(15))));
    assert!(!is_valid_session_id("sc../../etc/passwd/000000000000000"));
}

#[test]
fn long_paths_keep_their_end() {
    assert_eq!(cut_left("src/a.rs", 512), "src/a.rs");
    let long = format!("/{}/file.rs", "d".repeat(600));
    let cut = cut_left(&long, MAX_TOOL_PATH);
    assert!(cut.len() <= MAX_TOOL_PATH && cut.starts_with('…') && cut.ends_with("/file.rs"));
    let wide = "é".repeat(400);
    assert!(cut_left(&wide, 11).len() <= 11);
    assert_eq!(cut_left("abcdef", 2), "");
}

#[test]
fn text_is_cut_at_char_boundaries_and_cleaned() {
    assert_eq!(cut("héllo", 2), "h");
    assert_eq!(cut("abc", 5), "abc");
    assert_eq!(tail("abcé", 2), "é");
    assert_eq!(tail("abcé", 1), "");
    let dirty = "a\u{1b}[31mb\u{202e}c\n\td\u{85}\u{2067}";
    assert_eq!(clean(dirty), "a[31mbc\n\td");
    assert_eq!(clean_cut("abcdef", 3), ("abc".into(), true));
    assert_eq!(clean_tail("abcdef", 3), ("def".into(), true));
    assert_eq!(collapse_whitespace("  a \n b\t c "), "a b c");
    assert_eq!(RpcError::new(ErrorCode::Internal, "x".repeat(300)).message.len(), MAX_RPC_ERROR_MESSAGE);
}
