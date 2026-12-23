// SPDX-License-Identifier: MPL-2.0

use super::*;

fn plan(client: u64, expires_ms: u64) -> PendingRewind {
    PendingRewind { client, thread_id: "a".repeat(32), turn: 2, conversation: true, files: None, expires_ms }
}

#[test]
fn a_plan_is_taken_once_by_its_own_connection_in_time() {
    let mut tokens = RewindTokens::default();
    let token = tokens.issue(plan(1, 1_000), 0);
    assert!(is_valid_thread_id(&token), "32 hex digits");
    assert_eq!(tokens.take(&token, 2, 10).unwrap_err().code, ErrorCode::NotFound, "another connection");
    assert_eq!(tokens.take(&token, 1, 10).unwrap(), plan(1, 1_000), "it stayed with its own");
    assert_eq!(tokens.take(&token, 1, 10).unwrap_err().code, ErrorCode::NotFound, "used once");
    let late = tokens.issue(plan(1, 1_000), 0);
    assert_eq!(tokens.take(&late, 1, 1_000).unwrap_err().code, ErrorCode::NotFound, "expired");
    let closed = tokens.issue(plan(3, 1_000), 0);
    tokens.forget_client(3);
    assert!(tokens.take(&closed, 3, 10).is_err(), "its connection closed");
    let changed = tokens.issue(plan(1, 1_000), 0);
    tokens.forget_thread(&"a".repeat(32));
    assert!(tokens.take(&changed, 1, 10).is_err(), "its thread changed");
}

#[test]
fn plans_are_bounded() {
    let mut tokens = RewindTokens::default();
    let first = tokens.issue(plan(1, 500), 0);
    for n in 0..MAX_PLANS as u64 {
        tokens.issue(plan(1, 1_000 + n), 0);
    }
    assert_eq!(tokens.plans.len(), MAX_PLANS);
    assert!(tokens.take(&first, 1, 10).is_err(), "the soonest to expire went");
}

#[test]
fn only_g7_link_on_this_pc_puts_files_back() {
    let ask = |files: bool, by: Option<Origin>| RewindPreviewParams {
        thread_id: "a".repeat(32),
        turn: 1,
        conversation: !files,
        files,
        by,
    };
    assert!(check_preview(&ask(true, None), ClientKind::Link).is_ok());
    assert!(check_preview(&ask(true, Some(Origin::launcher())), ClientKind::Link).is_ok());
    let phone = Some(Origin::phone("p", "Pixel"));
    assert_eq!(
        check_preview(&ask(true, phone.clone()), ClientKind::Link).unwrap_err().code,
        ErrorCode::Denied
    );
    assert!(check_preview(&ask(false, phone), ClientKind::Link).is_ok(), "the conversation, from a phone");
    assert_eq!(check_preview(&ask(true, None), ClientKind::Launcher).unwrap_err().code, ErrorCode::Denied);
    assert!(check_preview(&ask(false, None), ClientKind::Launcher).is_ok());
    let nothing = RewindPreviewParams { conversation: false, ..ask(false, None) };
    assert_eq!(check_preview(&nothing, ClientKind::Link).unwrap_err().code, ErrorCode::BadRequest);
    let no_turn = RewindPreviewParams { turn: 0, ..ask(false, None) };
    assert_eq!(check_preview(&no_turn, ClientKind::Link).unwrap_err().code, ErrorCode::BadRequest);
}

#[test]
fn folders_overlap_when_one_holds_the_other() {
    let at = Path::new;
    assert!(folders_overlap(at("/home/me/app"), at("/home/me/app")));
    assert!(folders_overlap(at("/home/me/app/src"), at("/home/me/app")));
    assert!(folders_overlap(at("/home/me/app"), at("/home/me/app/src")));
    assert!(!folders_overlap(at("/home/me/app"), at("/home/me/application")), "by component, not text");
    assert!(!folders_overlap(at("/home/me/app"), at("/home/me/web")));
}

#[test]
fn a_session_shares_the_folder_while_open_or_once_written_since() {
    let session = |cwd: &str, open: bool, updated_ms: u64| Session {
        id: format!("sc{}", "ab".repeat(16)),
        agent: AgentId::Claude,
        title: "t".into(),
        cwd: cwd.into(),
        folder_id: None,
        folder_label: "app".into(),
        state: SessionState::Idle,
        state_guess: false,
        state_since_ms: 0,
        waiting_for: None,
        source: SessionSource::Terminal,
        open,
        updated_ms,
        last_seq: 0,
        step: None,
        summary: None,
        can_continue: false,
        blocked: None,
        limit: None,
    };
    let folder = Path::new("/home/me/app");
    assert!(shared_by_sessions(&[session("/home/me/app/sub", true, 0)], folder, 100));
    assert!(shared_by_sessions(&[session("/home/me", false, 101)], folder, 100));
    assert!(!shared_by_sessions(&[session("/home/me/app", false, 100)], folder, 100), "before the point");
    assert!(!shared_by_sessions(&[session("/home/me/web", true, 900)], folder, 100));
}

#[tokio::test]
async fn another_thread_in_the_folder_shares_it() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    // A test thread works in /tmp.
    let (busy, _, _) = host.test_thread(AgentId::Claude);
    let reg = host.lock_reg();
    let other = "f".repeat(32);
    assert!(shared_by_threads(&reg, &other, Path::new("/tmp/app"), u64::MAX), "it runs now");
    assert!(!shared_by_threads(&reg, &busy, Path::new("/tmp"), u64::MAX), "not itself");
    assert!(!shared_by_threads(&reg, &other, Path::new("/elsewhere"), 0));
}
