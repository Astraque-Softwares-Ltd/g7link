// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::host::sessions::import::tests::{PART, THREAD, claude_transcript, pack, rollout, store};
use crate::host::test_host;
use serde_json::json;

fn job(roots: &Roots) -> ScanJob {
    ScanJob {
        roots: roots.clone(),
        folders: vec![("f1".into(), "app".into(), PathBuf::from("/home/me/code/app"))],
        titles: None,
        refused: HashMap::new(),
        stop: Arc::new(AtomicBool::new(false)),
    }
}

fn roots(dir: &Path) -> Roots {
    Roots {
        claude_home: dir.join("claude"),
        codex_home: dir.join("codex"),
        proc_root: dir.join("proc"),
        claude_app_dir: None,
    }
}

fn all(store: &dyn FoundStore) -> Vec<FoundRow> {
    store.found(&FoundQuery { limit: MAX_SCAN_LIMIT, ..FoundQuery::default() }).unwrap().rows
}

#[test]
fn a_scan_lists_both_agents_and_reads_again_only_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path());
    let store = store(dir.path());
    let transcript = claude_transcript(&roots.claude_home, THREAD, "/home/me/code/app", 2);
    let day = roots.codex_sessions().join("2026/11/19");
    std::fs::create_dir_all(&day).unwrap();
    let meta =
        json!({"id": PART, "cwd": "/elsewhere", "originator": "codex-tui", "creator_user_id": "user-secret"});
    let packed = day.join(format!("rollout-2026-11-19T09-00-00-{PART}.jsonl.zst"));
    std::fs::write(&packed, pack(&rollout(meta, 0, &[(true, "Explain the build".into())]))).unwrap();
    // Not this thread's, by its first line: never listed.
    let other = "33333333-2222-4333-8444-555555555555";
    let wrong = rollout(json!({"id": THREAD, "cwd": "/w"}), 0, &[(true, "x".into())]);
    std::fs::write(day.join(format!("rollout-2026-11-19T09-00-00-{other}.jsonl")), wrong).unwrap();
    // A link is never followed.
    let linked = "44444444-2222-4333-8444-555555555555";
    std::os::unix::fs::symlink(&transcript, transcript.with_file_name(format!("{linked}.jsonl"))).unwrap();

    let mut seen = Vec::new();
    let report = run(job(&roots), &*store, &mut |n| seen.push(n)).unwrap();
    assert_eq!((report.seen, report.written, report.partial), (2, 2, false));
    assert_eq!(report.refused.len(), 1);
    let rows = all(&*store);
    assert_eq!(rows.len(), 2);
    let codex = rows.iter().find(|r| r.agent == AgentId::Codex).unwrap();
    assert_eq!(codex.title, "Explain the build");
    assert_eq!((codex.cwd.as_deref(), codex.folder_id.as_deref()), (Some("/elsewhere"), None));
    assert_eq!(codex.source, Some(SessionSource::Terminal));
    assert!(codex.packed() && !codex.damaged);
    let claude = rows.iter().find(|r| r.agent == AgentId::Claude).unwrap();
    assert_eq!((claude.title.as_str(), claude.folder_id.as_deref()), ("prompt 0", Some("f1")));
    assert_eq!(claude.source, Some(SessionSource::Terminal));
    assert_eq!(claude.first_ms, paths::parse_rfc3339_ms("2026-11-19T09:00:00.000Z"));
    // Nothing changed: nothing read or written.
    let again =
        run(ScanJob { refused: report.refused.clone(), ..job(&roots) }, &*store, &mut |_| {}).unwrap();
    assert_eq!((again.seen, again.written), (2, 0));
    // One file changed: that one only.
    std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .and_then(|mut f| {
            io::Write::write_all(&mut f, b"{\"type\":\"custom-title\",\"customTitle\":\"Renamed\"}\n")
        })
        .unwrap();
    let third = run(ScanJob { refused: again.refused.clone(), ..job(&roots) }, &*store, &mut |_| {}).unwrap();
    assert_eq!(third.written, 1);
    assert!(all(&*store).iter().any(|r| r.title == "Renamed"));
    // A compressed file that is cut is listed as damaged.
    let bytes = std::fs::read(&packed).unwrap();
    std::fs::write(&packed, &bytes[..bytes.len() / 2]).unwrap();
    run(job(&roots), &*store, &mut |_| {}).unwrap();
    assert!(all(&*store).iter().any(|r| r.agent == AgentId::Codex && r.damaged));
    // Gone: its file is forgotten, the session stays.
    std::fs::remove_file(&packed).unwrap();
    let gone = run(job(&roots), &*store, &mut |_| {}).unwrap();
    assert_eq!(gone.forgotten, 1);
    assert_eq!(all(&*store).len(), 2);
    assert!(store.found_files().unwrap().iter().all(|(_, f)| !f.path.ends_with(".zst")));
}

#[test]
fn archived_rollouts_count_flat_or_by_day_and_nothing_else_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path());
    let store = store(dir.path());
    let archived = roots.codex_archived();
    std::fs::create_dir_all(archived.join("2026/10/01")).unwrap();
    let flat = "55555555-2222-4333-8444-555555555555";
    let dated = "66666666-2222-4333-8444-555555555555";
    for (path, id) in [
        (archived.join(format!("rollout-2026-10-01T09-00-00-{flat}.jsonl")), flat),
        (archived.join(format!("2026/10/01/rollout-2026-10-01T09-00-00-{dated}.jsonl")), dated),
    ] {
        std::fs::write(path, rollout(json!({"id": id, "cwd": "/w"}), 0, &[(true, "old".into())])).unwrap();
    }
    std::fs::write(archived.join("notes.txt"), "x").unwrap();
    std::fs::create_dir_all(archived.join("misc/deeper")).unwrap();
    std::fs::write(archived.join("2026/10/01/state_5.sqlite"), "x").unwrap();
    let report = run(job(&roots), &*store, &mut |_| {}).unwrap();
    assert_eq!((report.seen, report.ignored), (2, 3));
    assert_eq!(all(&*store).len(), 2);
}

#[test]
fn a_later_part_joins_its_thread_and_titles_come_from_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path());
    let store = store(dir.path());
    let day = roots.codex_sessions().join("2026/11/19");
    std::fs::create_dir_all(&day).unwrap();
    let first = rollout(
        json!({"id": THREAD, "cwd": "/w", "originator": "Codex Desktop"}),
        0,
        &[(true, "Start here".into()), (false, "ok".into())],
    );
    let end = first.len() as u64;
    std::fs::write(day.join(format!("rollout-2026-11-19T09-00-00-{THREAD}.jsonl.zst")), pack(&first))
        .unwrap();
    let meta = json!({"id": THREAD, "cwd": "/w", "originator": "Codex Desktop",
                      "history_base": {"thread_id": THREAD, "end_ordinal_exclusive": 3, "end_byte_offset": end}});
    std::fs::write(
        day.join(format!("rollout-2026-11-19T10-00-00-{THREAD}_{PART}.jsonl")),
        rollout(meta, 3, &[(true, "Then this".into())]),
    )
    .unwrap();
    run(job(&roots), &*store, &mut |_| {}).unwrap();
    let rows = all(&*store);
    assert_eq!(rows.len(), 1, "one thread, one row");
    assert_eq!(rows[0].files.len(), 2);
    assert_eq!(rows[0].title, "Start here");
    assert_eq!(rows[0].source, Some(SessionSource::DesktopApp));
    assert_eq!((rows[0].base_thread.as_deref(), rows[0].base_end), (None, None));
}

#[tokio::test]
async fn sessions_scan_answers_at_once_and_tells_who_asked() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let none = answer(&host, SessionsScanParams::default()).await.unwrap_err();
    assert_eq!(none.code, ErrorCode::Unavailable);
    let scanner = host.hub.test_subscriber(crate::host::Caps::default());
    host.hub.set(scanner, |slot| slot.scans = true);
    let other = host.hub.test_subscriber(crate::host::Caps::default());
    claude_transcript(&host.config.claude_home, THREAD, "/home/me/code/app", 1);
    host.sessions.attach_store(store(dir.path()));
    let long =
        SessionsScanParams { query: Some("x".repeat(MAX_SCAN_QUERY + 1)), ..SessionsScanParams::default() };
    assert_eq!(answer(&host, long).await.unwrap_err().code, ErrorCode::BadRequest);
    let first = answer(&host, SessionsScanParams::default()).await.unwrap();
    assert!(first.scanning);
    let status = scan(&host).finished().await;
    assert!(!status.scanning && !status.partial);
    assert_eq!(status.seen, 1);
    let page = answer(&host, SessionsScanParams::default()).await.unwrap();
    assert!(!page.scanning, "a scan that just ran isn't run again");
    assert_eq!(page.found.len(), 1);
    let found = &page.found[0];
    assert_eq!((found.title.as_str(), found.folder_label.as_str(), found.open), ("prompt 0", "app", false));
    assert_eq!(found.cwd, "/home/me/code/app");
    let scanned = host.hub.test_lines(scanner);
    assert!(scanned.iter().any(|l| l.contains("\"sessions.scanned\"") && l.contains("\"scanning\":false")));
    assert!(host.hub.test_lines(other).iter().all(|l| !l.contains("sessions.scanned")));
}
