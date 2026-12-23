// SPDX-License-Identifier: MPL-2.0

use super::listing::build;
use super::tail::Line;
use super::watching::{new_watch, poll_watch};
use super::*;
use crate::host::test_host;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

pub(crate) fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sessions").join(name)
}

/// A fixture's lines with their offsets.
pub(crate) fn fixture_lines(name: &str) -> Vec<Line> {
    tail::read_window(&fixture_path(name), None, 0).unwrap().lines
}

/// Feeds every line; the items in `seq` order at their last `rev`.
pub(crate) fn feed_fixture(name: &str, mut feed: impl FnMut(&Line) -> Vec<Item>) -> Vec<Item> {
    let mut items = BTreeMap::new();
    for line in fixture_lines(name) {
        for item in feed(&line) {
            items.insert(item.seq, item);
        }
    }
    items.into_values().collect()
}

#[test]
fn wrappers_and_seqs() {
    assert!(is_wrapper("  <environment_context>\n<cwd>/w</cwd>"));
    assert!(!is_wrapper("Use <b> tags"), "text that only mentions a tag later is shown");
    assert!(is_wrapper("<b> tags"));
    assert!(!is_wrapper(&format!("<{}>", "x".repeat(80))), "no > in the first 64 bytes");
    assert_eq!(block_seq(10, 0), 640);
    assert_eq!(block_seq(10, 3), 643);
    assert_eq!(block_seq(10, 200), 640 + 63);
    assert_eq!(first_line("\n  Fix it\nthen"), Some("Fix it".into()));
    assert_eq!(
        still_open_message(AgentId::Claude, SessionSource::Terminal),
        "Still open in a terminal. Close it there to continue here."
    );
    assert_eq!(place(AgentId::Codex, SessionSource::DesktopApp), "the Codex app");
}

fn ctx(agent: AgentId, open: bool, live: Option<(&str, Option<&str>)>) -> Ctx {
    Ctx {
        agent,
        uuid: "11111111-2222-4333-8444-555555555555".into(),
        path: PathBuf::from("/x"),
        open,
        held: open,
        live: live.map(|(s, w)| (Some(s.to_owned()), w.map(str::to_owned), 5)),
        title_hint: None,
        cwd: "/home/me/code/app".into(),
        source: SessionSource::Terminal,
        folder_id: None,
        folder_label: "app".into(),
        blocked: Some(ContinueBlock::Folder),
    }
}

fn tail_of(name: &str, agent: AgentId) -> Tail {
    let mut reader = Tail::new(agent, None);
    for line in fixture_lines(name) {
        reader.feed(&line, 0);
    }
    reader
}

#[test]
fn the_state_table() {
    let now = 1_000_000;
    let open_tool = tail_of("claude-open-tool.jsonl", AgentId::Claude);
    let idle = tail_of("claude-idle.jsonl", AgentId::Claude);
    let state = |c: &Ctx, t: &Tail, mtime: u64| {
        let (s, _) = build("sc1", c, t, mtime, now);
        (s.state, s.state_guess)
    };
    // Not open: ended, whatever the tail says.
    assert_eq!(state(&ctx(AgentId::Claude, false, None), &open_tool, now), (SessionState::Ended, false));
    // Claude's own status wins.
    let waiting = ctx(AgentId::Claude, true, Some(("waiting", Some("permission prompt"))));
    let (s, since) = build("sc1", &waiting, &idle, now, now);
    assert_eq!((s.state, s.state_guess), (SessionState::NeedsYou, false));
    assert_eq!(s.waiting_for.as_deref(), Some("permission prompt"));
    assert_eq!(since, 5, "since the status changed");
    assert_eq!(
        state(&ctx(AgentId::Claude, true, Some(("busy", None))), &idle, now),
        (SessionState::Working, false)
    );
    assert_eq!(
        state(&ctx(AgentId::Claude, true, Some(("idle", None))), &open_tool, now),
        (SessionState::Idle, false)
    );
    // Without a usable status: the tail's guess, flagged.
    let open = ctx(AgentId::Claude, true, None);
    assert_eq!(state(&open, &open_tool, now), (SessionState::Working, true), "not quiet yet");
    assert_eq!(state(&open, &open_tool, now - SESSION_QUIET_MS), (SessionState::NeedsYouGuess, true));
    assert_eq!(state(&open, &idle, now), (SessionState::Idle, true));
    assert_eq!(
        state(&ctx(AgentId::Claude, true, Some(("odd", None))), &idle, now),
        (SessionState::Idle, true)
    );
    // Codex is always a guess.
    let codex_open = tail_of("codex-open-call.jsonl", AgentId::Codex);
    let codex_idle = tail_of("codex-idle.jsonl", AgentId::Codex);
    let c = ctx(AgentId::Codex, true, None);
    assert_eq!(state(&c, &codex_idle, now), (SessionState::Idle, true));
    assert_eq!(state(&c, &codex_open, now), (SessionState::Working, true));
    assert_eq!(state(&c, &codex_open, now - SESSION_QUIET_MS), (SessionState::NeedsYouGuess, true));
    // Step only while active; summary only when finished.
    let (s, _) = build("sc1", &open, &open_tool, now, now);
    assert_eq!(s.step.as_deref(), Some("Write notes.txt"));
    assert_eq!(s.summary, None);
    let (s, _) = build("sc1", &ctx(AgentId::Claude, false, None), &idle, now, now);
    assert_eq!(s.step, None);
    assert!(s.summary.unwrap().starts_with("There are two"));
    assert_eq!(s.title, "Tidy the readme");
    assert!(!s.can_continue);
}

#[test]
fn a_guess_nothing_holds_stops_working_after_a_quiet_spell() {
    let now = 100 * UNHELD_QUIET_MS;
    let mid_turn = tail_of("claude-denied.jsonl", AgentId::Claude);
    let open_tool = tail_of("claude-open-tool.jsonl", AgentId::Claude);
    let state = |c: &Ctx, t: &Tail, quiet: u64| {
        let (s, since) = build("sc1", c, t, now - quiet, now);
        (s.state, s.state_guess, s.step.is_some(), since)
    };
    let moved_on = Ctx { held: false, ..ctx(AgentId::Claude, true, None) };
    let held = ctx(AgentId::Claude, true, None);
    let long = UNHELD_QUIET_MS;
    // Its process went on to another session: the turn won't end in this file.
    assert_eq!(state(&moved_on, &mid_turn, long - 1), (SessionState::Working, true, false, now - long + 1));
    assert_eq!(state(&moved_on, &mid_turn, long), (SessionState::Idle, true, false, now - long));
    assert_eq!(state(&moved_on, &open_tool, long - 1).0, SessionState::NeedsYouGuess);
    assert_eq!(state(&moved_on, &open_tool, 10 * long).0, SessionState::Idle);
    // A process that has the session keeps a long quiet call working.
    assert_eq!(state(&held, &mid_turn, 10 * long), (SessionState::Working, true, false, now - 10 * long));
    assert_eq!(state(&held, &open_tool, 10 * long).0, SessionState::NeedsYouGuess);
    // A live status file is never second-guessed.
    let busy = Ctx { held: false, ..ctx(AgentId::Claude, true, Some(("busy", None))) };
    assert_eq!(state(&busy, &mid_turn, 10 * long).0, SessionState::Working);
    // Ended stays ended.
    assert_eq!(state(&ctx(AgentId::Claude, false, None), &mid_turn, 10 * long).0, SessionState::Ended);
}

#[test]
fn a_process_that_moved_on_or_forks_does_not_hold_the_session_it_names() {
    use crate::host::sessions::place::tests::{Fake, U, U2};
    const HELD: &str = "33333333-4444-4555-8666-777777777777";
    const FORKED: &str = "44444444-5555-4666-8777-888888888888";
    let fake = Fake::new();
    let now = now_ms();
    let hours_ago = |path: &Path| {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(now - 2 * 3_600_000)).unwrap();
    };
    // The Claude app's CLI was started on U and now runs U2.
    let resume = format!("--resume={U}");
    fake.proc(300, "claude", 1, 300, &["claude", "--input-format", "stream-json", &resume]);
    fake.status(300, 300, U2, "busy", "claude-desktop");
    // A terminal's CLI on HELD, with no status file; one forking FORKED.
    fake.proc(400, "claude", 1, 400, &["claude", "--resume", HELD]);
    fake.proc(500, "claude", 1, 500, &["claude", "--resume", FORKED, "--fork-session"]);
    for uuid in [U, HELD, FORKED] {
        hours_ago(fake.transcript(uuid, &[("user", "Run the slow suite.")]).as_path());
    }
    let done = scan_blocking(ScanJob {
        roots: fake.roots.clone(),
        euid: crate::client::euid(),
        host_pid: 999_999,
        now,
        ours: HashSet::new(),
        folders: Vec::new(),
        ready: [None, None],
        cache: HashMap::new(),
        index: None,
    });
    let of = |uuid: &str| {
        let l = done.list.iter().find(|l| l.ctx.uuid == uuid).unwrap();
        (l.ctx.held, l.session.open, l.session.state, l.session.state_guess)
    };
    assert_eq!(of(U), (false, true, SessionState::Idle, true), "still listed as open there, not working");
    assert_eq!(of(FORKED), (false, true, SessionState::Idle, true));
    assert_eq!(of(HELD), (true, true, SessionState::Working, true));
}

#[test]
fn a_session_the_usage_limit_stopped_reads_idle_with_its_reset() {
    let limited = tail_of("claude-limit.jsonl", AgentId::Claude);
    let entry = 1_795_003_205_000;
    let resets = 1_795_020_000_000;
    let now = entry + 60_000;
    let with_live = |status: &str, at: u64| Ctx {
        live: Some((Some(status.to_owned()), None, at)),
        ..ctx(AgentId::Claude, true, None)
    };
    let of = |c: &Ctx, now: u64| {
        let (s, since) = build("sc1", c, &limited, entry, now);
        (s.state, s.state_guess, s.limit.map(|l| l.resets_ms), since)
    };
    let stopped = (SessionState::Idle, false, Some(Some(resets)), entry);
    assert_eq!(of(&ctx(AgentId::Claude, true, None), now), stopped);
    assert_eq!(of(&with_live("busy", entry), now), stopped, "a live busy no newer than the limit");
    assert_eq!(of(&with_live("waiting", entry - 1), now), stopped);
    assert_eq!(
        of(&with_live("busy", entry + 1), now),
        (SessionState::Working, false, None, entry + 1),
        "it went on"
    );
    assert_eq!(of(&with_live("waiting", entry + 1), now).2, None);
    assert_eq!(
        of(&with_live("idle", entry + 1), now),
        (SessionState::Idle, false, Some(Some(resets)), entry)
    );
    assert_eq!(of(&ctx(AgentId::Claude, false, None), now), (SessionState::Ended, false, None, entry));
    assert_eq!(of(&ctx(AgentId::Claude, true, None), resets).2, Some(None), "the reset time has passed");
    let far = resets - SESSION_LIMIT_AHEAD_MS - 1;
    assert_eq!(of(&ctx(AgentId::Claude, true, None), far).2, Some(None), "more than 31 days ahead");
    let (s, _) = build("sc1", &ctx(AgentId::Claude, true, None), &limited, entry, now);
    assert_eq!(s.summary.as_deref(), Some("I'll start with the lexer."));
    assert_eq!(s.step, None);
}

#[test]
fn collect_pages_back_with_stable_seqs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let filler = "x".repeat(2000);
    let mut body = String::new();
    for n in 0..300 {
        body.push_str(&format!(
            "{{\"type\":\"user\",\"uuid\":\"u{n}\",\"cwd\":\"/w\",\"message\":{{\"role\":\"user\",\"content\":\"prompt {n} {filler}\"}}}}\n"
        ));
    }
    std::fs::write(&path, &body).unwrap();
    let (items, more) = collect(AgentId::Claude, &path, None, None, 50).unwrap();
    assert_eq!(items.len(), 50);
    assert!(more);
    assert!(items.last().unwrap().text.as_deref().unwrap().starts_with("prompt 299 "));
    let (older, more) = collect(AgentId::Claude, &path, None, Some(items[0].seq), 50).unwrap();
    assert_eq!(older.len(), 50);
    assert!(more);
    assert!(older.last().unwrap().seq < items[0].seq);
    assert!(older.last().unwrap().text.as_deref().unwrap().starts_with("prompt 249 "));
    // Reading again gives the same seqs.
    let (again, _) = collect(AgentId::Claude, &path, None, None, 50).unwrap();
    assert_eq!(
        again.iter().map(|i| i.seq).collect::<Vec<_>>(),
        items.iter().map(|i| i.seq).collect::<Vec<_>>()
    );
    // The very start: nothing more before it.
    let (all, more) = collect(AgentId::Claude, &path, None, None, 400).unwrap();
    assert_eq!(all.len(), 300);
    assert!(!more);
}

#[test]
fn a_paged_tool_step_gets_its_later_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let lines = fixture_lines("claude-idle.jsonl");
    std::fs::copy(fixture_path("claude-idle.jsonl"), &path).unwrap();
    // Page before the tool's result: the step comes back finished,
    // because the result line (past the page's end) was read too.
    let result = lines.iter().find(|l| String::from_utf8_lossy(&l.bytes).contains("tool_result")).unwrap();
    let (items, _) = collect(AgentId::Claude, &path, None, Some(block_seq(result.offset, 0)), 50).unwrap();
    assert_eq!(items.len(), 2, "the prompt and the step");
    let tool = items[1].tool.as_ref().unwrap();
    assert_eq!(tool.status, ToolStatus::Ok);
}

#[tokio::test]
async fn a_watch_sends_appended_items_and_a_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    std::fs::copy(fixture_path("claude-open-tool.jsonl"), &path).unwrap();
    let c = Ctx { path: path.clone(), ..ctx(AgentId::Claude, true, None) };
    let mut watch = new_watch(&c).unwrap();
    assert_eq!(watch.items.len(), 3);
    assert!(poll_watch(&c, &mut watch).is_empty());
    let open_id = watch.items.values().last().unwrap().id.clone();
    let result = format!(
        "{{\"type\":\"user\",\"uuid\":\"r1\",\"cwd\":\"/home/me/code/app\",\"message\":{{\"role\":\"user\",\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"{open_id}\",\"content\":\"done\"}}]}}}}\n"
    );
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(result.as_bytes()).unwrap();
    let changed = poll_watch(&c, &mut watch);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].rev, 1);
    assert_eq!(changed[0].tool.as_ref().unwrap().status, ToolStatus::Ok);
    // Rewritten in place with one line changed: only that item is sent again.
    let mut body = std::fs::read_to_string(&path).unwrap();
    body = body.replacen("Write a short note.", "Write a brief note.", 1);
    let tmp = dir.path().join("new.jsonl");
    std::fs::write(&tmp, body).unwrap();
    std::fs::rename(&tmp, &path).unwrap();
    let changed = poll_watch(&c, &mut watch);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed[0].text.as_deref(), Some("Write a brief note."));
    assert_eq!(changed[0].rev, 1);
}

#[tokio::test]
async fn nothing_is_read_without_a_subscriber() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    host.sessions_wake();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!host.sessions.lock().running, "the loop stopped at once: nobody wants sessions");
    assert!(host.sessions.lock().listed_at.is_none(), "and read nothing");
}

#[tokio::test]
async fn following_off_lists_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let s = host.sessions_set_following(false).await.unwrap();
    assert!(!s.follow_sessions);
    assert!(host.sessions_list(50).await.is_empty());
    assert!(host.sessions.lock().listed_at.is_none());
    assert_eq!(
        host.session_read(SessionReadParams {
            session_id: format!("sc{}", "a".repeat(32)),
            ..Default::default()
        })
        .await
        .unwrap_err()
        .code,
        ErrorCode::NotFound
    );
    assert!(host.sessions_set_following(true).await.unwrap().follow_sessions);
}
