// SPDX-License-Identifier: MPL-2.0

use super::job::Run;
use super::testing::DbStore;
use super::*;
use crate::host::db::Db;
use crate::host::db::FoundFile;
use crate::host::sessions::FoundStore;
use crate::host::sessions::paths;
use crate::host::sessions::tail;
use crate::host::sessions::zst::{self, ZstReader};
use crate::host::test_host;
use serde_json::json;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(crate) const THREAD: &str = "11111111-2222-4333-8444-555555555555";
pub(crate) const PART: &str = "019a0000-1111-7222-8333-444444444444";

/// A Claude transcript of `pairs` prompts and answers, in `cwd`.
pub(crate) fn claude_transcript(home: &Path, uuid: &str, cwd: &str, pairs: usize) -> PathBuf {
    let folder = home.join("projects").join(cwd.replace('/', "-"));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{uuid}.jsonl"));
    let mut body = String::from("{\"type\":\"queue-operation\",\"operation\":\"enqueue\"}\n");
    for n in 0..pairs {
        let ts = format!("2026-11-19T09:{:02}:{:02}.000Z", (n / 60) % 60, n % 60);
        body.push_str(&format!(
            "{}\n{}\n",
            json!({"type": "user", "uuid": format!("u{n}"), "timestamp": ts, "cwd": cwd, "entrypoint": "cli",
                   "message": {"role": "user", "content": format!("prompt {n}")}}),
            json!({"type": "assistant", "uuid": format!("a{n}"), "timestamp": ts, "cwd": cwd,
                   "message": {"id": format!("msg{n}"), "role": "assistant", "stop_reason": "end_turn",
                               "content": [{"type": "text", "text": format!("answer {n}")}]}}),
        ));
    }
    std::fs::write(&path, body).unwrap();
    path
}

/// Rollout lines: `session_meta` at ordinal `from`, then one message per
/// entry (`true`: the user's).
pub(crate) fn rollout(meta: serde_json::Value, from: u64, messages: &[(bool, String)]) -> Vec<u8> {
    let mut out = format!(
        "{}\n",
        json!({"timestamp": "2026-11-19T09:00:00Z", "ordinal": from, "type": "session_meta", "payload": meta})
    );
    for (n, (user, text)) in messages.iter().enumerate() {
        let ordinal = from + n as u64 + 1;
        let item = if *user {
            json!({"type": "UserMessage", "id": format!("u{ordinal}"), "content": [{"type": "text", "text": text}]})
        } else {
            json!({"type": "AgentMessage", "id": format!("a{ordinal}"), "content": [{"type": "Text", "text": text}]})
        };
        out.push_str(&format!(
            "{}\n",
            json!({"timestamp": "2026-11-19T09:00:01Z", "ordinal": ordinal, "type": "event_msg",
                   "payload": {"type": "item_completed", "item": item}})
        ));
    }
    out.into_bytes()
}

pub(crate) fn pack(bytes: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
}

pub(crate) fn file(path: &Path, stamp: &str) -> FoundFile {
    let s = tail::stamp(path).unwrap();
    FoundFile {
        path: path.to_string_lossy().into_owned(),
        dev: s.dev,
        ino: s.ino,
        bytes: s.size,
        mtime_ms: s.mtime_ms(),
        stamp: stamp.into(),
        packed: path.to_string_lossy().ends_with(".zst"),
    }
}

pub(crate) fn row(agent: AgentId, uuid: &str, files: Vec<FoundFile>) -> FoundRow {
    FoundRow {
        id: paths::session_id(agent, uuid).unwrap(),
        agent,
        native_id: uuid.into(),
        cwd: Some("/home/me/code/app".into()),
        folder_id: None,
        title: String::new(),
        first_ms: None,
        updated_ms: 1_800_000_000_000,
        bytes: 1,
        source: None,
        base_thread: None,
        base_end: None,
        damaged: false,
        thread_id: None,
        files,
    }
}

pub(crate) fn store(dir: &Path) -> Arc<DbStore> {
    Arc::new(DbStore::new(Db::open(&dir.join("db")).unwrap()))
}

fn texts(items: &[Item]) -> Vec<String> {
    items.iter().map(|i| i.text.clone().unwrap_or_default()).collect()
}

#[test]
fn lines_are_whole_bounded_and_never_blank() {
    let mut body = b"one\n\n   \ntwo\n".to_vec();
    body.extend(std::iter::repeat_n(b'x', 100));
    body.extend_from_slice(b"\nthree\nfour-unfinished");
    let mut lines = LineReader::new(body.as_slice(), None, 50);
    let mut buf = Vec::new();
    let mut got = Vec::new();
    while let Some(offset) = lines.next_line(&mut buf).unwrap() {
        got.push((offset, String::from_utf8(buf.clone()).unwrap()));
    }
    assert_eq!(got, [(0, "one".to_owned()), (9, "two".to_owned()), (114, "three".to_owned())]);
    let mut lines = LineReader::new(body.as_slice(), Some(12), 50);
    let mut n = 0;
    while lines.next_line(&mut buf).unwrap().is_some() {
        n += 1;
    }
    assert_eq!(n, 1, "a line cut at the end isn't given");
}

#[test]
fn a_session_keeps_its_first_prompt_the_newest_200_and_says_how_many_went() {
    let dir = tempfile::tempdir().unwrap();
    let path = claude_transcript(dir.path(), THREAD, "/home/me/code/app", 250);
    let store = store(dir.path());
    let mut segments = Segments::new(store);
    let found = row(AgentId::Claude, THREAD, vec![file(&path, "")]);
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    assert_eq!(reading.items.len(), 200);
    assert_eq!(reading.first_user.as_ref().and_then(|i| i.text.as_deref()), Some("prompt 0"));
    assert_eq!(reading.left_out, LeftOut::Count(299));
    assert_eq!(reading.items[0].text.as_deref(), Some("prompt 150"));
    let folders = vec![("f1".to_owned(), "app".to_owned(), PathBuf::from("/home/me/code"))];
    let b = brought_in(&found, reading, &folders, Origin::launcher(), true);
    assert_eq!(b.items.len(), 203);
    assert_eq!(b.items[0].text.as_deref(), Some("299 earlier messages were left out."));
    assert_eq!(b.items[0].kind, ItemKind::Notice);
    assert_eq!(b.items[1].text.as_deref(), Some("prompt 0"));
    assert_eq!(b.items[2].text.as_deref(), Some("prompt 150"));
    assert_eq!(b.items.last().unwrap().text.as_deref(), Some(STILL_OPEN));
    assert!(b.items.iter().enumerate().all(|(n, i)| i.seq == n as u64 + 1 && i.rev == 0));
    assert!(b.items.iter().filter(|i| i.kind == ItemKind::Assistant).all(|i| i.end_ms.is_some()));
    assert_eq!(b.turns.len(), 101);
    assert_eq!((b.turns[0].turn, b.turns[0].prompt_seq, b.turns[0].last_seq), (1, 2, Some(2)));
    assert_eq!((b.turns[1].prompt_seq, b.turns[1].last_seq), (3, Some(4)));
    assert!(
        b.turns.iter().all(|t| t.checkpoint == Checkpoint::Missing && t.why == Some(CheckpointWhy::Before))
    );
    assert_eq!((b.next_seq(), b.next_turn(), b.last_seq()), (204, 102, 203));
    assert_eq!(b.items[3].turn, Some(2));
    assert_eq!(b.items[0].turn, None, "a notice is in no turn");
    assert_eq!(b.title, "prompt 0");
    assert_eq!(b.folder, Some(("f1".into(), Some("app".into()))), "inside the folder `code`");
    assert_eq!(b.folder_label, "app");
}

#[test]
fn a_short_session_is_kept_whole_and_outside_every_folder_it_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = claude_transcript(dir.path(), THREAD, "/somewhere/else", 3);
    let mut segments = Segments::new(store(dir.path()));
    let mut found = row(AgentId::Claude, THREAD, vec![file(&path, "")]);
    found.cwd = Some("/somewhere/else".into());
    found.title = "Named".into();
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    assert_eq!(reading.left_out, LeftOut::Count(0));
    let b = brought_in(&found, reading, &[], Origin::launcher(), false);
    assert_eq!(texts(&b.items), ["prompt 0", "answer 0", "prompt 1", "answer 1", "prompt 2", "answer 2"]);
    assert_eq!(
        (b.folder.as_ref(), b.folder_label.as_str(), b.cwd.as_deref()),
        (None, "else", Some("/somewhere/else"))
    );
    assert_eq!(b.title, "Named");
}

#[test]
fn a_stopped_turn_brings_in_no_prompt_or_turn_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = crate::host::sessions::tests::fixture_path("claude-stopped.jsonl");
    let mut segments = Segments::new(store(dir.path()));
    let found = row(AgentId::Claude, THREAD, vec![file(&path, "")]);
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    let b = brought_in(&found, reading, &[], Origin::launcher(), false);
    assert_eq!(
        texts(&b.items),
        ["Run the slow suite.", "", "Just run the fast one.", "Running the fast suite.", ""]
    );
    assert_eq!(b.turns.len(), 2, "one turn per prompt");
    assert_eq!(b.items[4].turn, Some(2));
    let tool = b.items[4].tool.as_ref().unwrap();
    assert_eq!((tool.status, tool.output.as_deref()), (ToolStatus::Error, Some(UNFINISHED_OUTPUT)));
}

#[test]
fn a_running_tool_is_finished_as_stopped() {
    let found = row(AgentId::Claude, THREAD, Vec::new());
    let mut tool = Item::new(5, "t", ItemKind::Tool, 9);
    tool.tool = Some(Tool {
        name: "Bash".into(),
        title: "Run command".into(),
        detail: None,
        status: ToolStatus::Running,
        output: None,
        class: None,
        path: None,
        by_rule: false,
        review: None,
    });
    let reading = Reading {
        items: vec![Item { text: Some("go".into()), ..Item::new(1, "u", ItemKind::User, 8) }, tool],
        first_user: None,
        left_out: LeftOut::Uncounted,
        history_gone: true,
    };
    let b = brought_in(&found, reading, &[], Origin::launcher(), false);
    assert_eq!(texts(&b.items[..2]), [HISTORY_GONE, LEFT_OUT]);
    let tool = b.items[3].tool.as_ref().unwrap();
    assert_eq!((tool.status, tool.output.as_deref()), (ToolStatus::Error, Some(UNFINISHED_OUTPUT)));
    assert_eq!(b.items[3].turn, Some(1));
}

/// A thread in two parts: the second goes on from ordinal 4 of the first
/// and replaces what the first has after it.
fn two_parts(day: &Path) -> (PathBuf, PathBuf) {
    std::fs::create_dir_all(day).unwrap();
    let meta = json!({"id": THREAD, "cwd": "/home/me/code/app", "originator": "Codex Desktop",
                      "creator_account_id": "acct-secret"});
    let first = rollout(
        meta,
        0,
        &[
            (true, "first prompt".into()),
            (false, "first answer".into()),
            (true, "second prompt".into()),
            (false, "replaced answer".into()),
            (true, "replaced prompt".into()),
        ],
    );
    // Ordinal 4 is the fifth line.
    let cut = first.split(|&b| b == b'\n').take(4).map(|l| l.len() as u64 + 1).sum::<u64>();
    let meta = json!({"id": THREAD, "cwd": "/home/me/code/app", "originator": "Codex Desktop",
                      "history_base": {"thread_id": THREAD, "end_ordinal_exclusive": 4, "end_byte_offset": cut}});
    let second = rollout(meta, 4, &[(false, "kept answer".into()), (true, "third prompt".into())]);
    let a = day.join(format!("rollout-2026-11-19T09-00-00-{THREAD}.jsonl.zst"));
    let b = day.join(format!("rollout-2026-11-19T10-00-00-{THREAD}_{PART}.jsonl.zst"));
    std::fs::write(&a, pack(&first)).unwrap();
    std::fs::write(&b, pack(&second)).unwrap();
    (a, b)
}

#[test]
fn a_codex_thread_reads_back_through_its_parts() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = two_parts(&dir.path().join("2026/11/19"));
    let found =
        row(AgentId::Codex, THREAD, vec![file(&a, "2026-11-19T09-00-00"), file(&b, "2026-11-19T10-00-00")]);
    let mut segments = Segments::new(store(dir.path()));
    let (pieces, gone) = pieces(&found, &mut segments).unwrap();
    assert!(!gone);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].path, a);
    assert!(pieces[0].end.is_some());
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    assert_eq!(
        texts(&reading.items),
        ["first prompt", "first answer", "second prompt", "kept answer", "third prompt"]
    );
    assert!(reading.items.windows(2).all(|w| w[0].seq < w[1].seq));
}

#[test]
fn a_fork_reads_its_base_and_says_when_the_base_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let day = dir.path().join("2026/11/19");
    let (a, b) = two_parts(&day);
    let store = store(dir.path());
    let mut source =
        row(AgentId::Codex, THREAD, vec![file(&a, "2026-11-19T09-00-00"), file(&b, "2026-11-19T10-00-00")]);
    source.title = "source".into();
    store.upsert_found(&[source]).unwrap();
    // A fork of the second part through its first answer.
    let plain_second = {
        let mut out = Vec::new();
        ZstReader::new(std::fs::read(&b).unwrap().as_slice(), zst::MAX_DECODED)
            .unwrap()
            .read_to_end(&mut out)
            .unwrap();
        out
    };
    let cut = plain_second.split(|&c| c == b'\n').take(2).map(|l| l.len() as u64 + 1).sum::<u64>();
    let fork_id = "22222222-2222-4333-8444-555555555555";
    let meta = json!({"id": fork_id, "cwd": "/home/me/code/app", "forked_from_id": THREAD,
                      "history_base": {"thread_id": PART, "end_ordinal_exclusive": 6, "end_byte_offset": cut}});
    let fork = day.join(format!("rollout-2026-11-19T11-00-00-{fork_id}.jsonl"));
    std::fs::write(&fork, rollout(meta, 6, &[(true, "fork prompt".into())])).unwrap();
    let found = row(AgentId::Codex, fork_id, vec![file(&fork, "2026-11-19T11-00-00")]);
    let mut segments = Segments::new(store.clone());
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    assert!(!reading.history_gone);
    assert_eq!(
        texts(&reading.items),
        ["first prompt", "first answer", "second prompt", "kept answer", "fork prompt"]
    );
    // The base's files gone from the store: the fork says so.
    store
        .forget_found_files(&[(
            paths::session_id(AgentId::Codex, THREAD).unwrap(),
            b.to_string_lossy().into_owned(),
        )])
        .unwrap();
    let mut segments = Segments::new(store);
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    assert!(reading.history_gone);
    assert_eq!(texts(&reading.items), ["fork prompt"]);
}

#[test]
fn past_the_line_limit_the_oldest_lines_are_skipped_unread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let mut body = String::new();
    for n in 0..(MAX_LINES + 10) {
        body.push_str(&format!(
            "{{\"type\":\"user\",\"uuid\":\"u{n}\",\"message\":{{\"role\":\"user\",\"content\":\"p{n}\"}}}}\n"
        ));
    }
    std::fs::write(&path, body).unwrap();
    let found = row(AgentId::Claude, THREAD, vec![file(&path, "")]);
    let mut segments = Segments::new(store(dir.path()));
    let reading = read_session(&found, &mut segments, Keep::import(), &AtomicBool::new(false)).unwrap();
    assert_eq!(reading.left_out, LeftOut::Uncounted);
    assert_eq!(reading.first_user.as_ref().and_then(|i| i.text.as_deref()), Some("p0"));
    assert_eq!(reading.items.last().and_then(|i| i.text.as_deref()), Some("p100009"));
    assert_eq!(reading.items[0].text.as_deref(), Some("p99810"));
    let stop = AtomicBool::new(true);
    let e = read_session(&found, &mut segments, Keep::import(), &stop).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::Interrupted);
}

/// A store whose bring-in cancels the job it runs in.
#[derive(Debug)]
struct Cancelling {
    inner: Arc<DbStore>,
    cancel: Arc<AtomicBool>,
}

impl FoundStore for Cancelling {
    fn found_files(&self) -> io::Result<Vec<(String, FoundFile)>> {
        self.inner.found_files()
    }
    fn found(&self, q: &crate::host::db::FoundQuery) -> io::Result<crate::host::db::FoundPage> {
        self.inner.found(q)
    }
    fn found_row(&self, id: &str) -> io::Result<Option<FoundRow>> {
        self.inner.found_row(id)
    }
    fn upsert_found(&self, rows: &[FoundRow]) -> io::Result<()> {
        self.inner.upsert_found(rows)
    }
    fn forget_found_files(&self, files: &[(String, String)]) -> io::Result<()> {
        self.inner.forget_found_files(files)
    }
    fn bring_in(&self, thread: BroughtIn) -> Result<String, RpcError> {
        self.cancel.store(true, Ordering::SeqCst);
        self.inner.bring_in(thread)
    }
}

fn progress(host: &Host, client: u64) -> Vec<ImportProgressEvent> {
    host.hub
        .test_lines(client)
        .iter()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["event"] == "import.progress")
        .filter_map(|v| serde_json::from_value(v["params"].clone()).ok())
        .collect()
}

async fn final_progress(host: &Host, client: u64) -> ImportProgressEvent {
    for _ in 0..500 {
        if let Some(last) = progress(host, client).into_iter().find(|e| e.done + e.failed == e.total) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the job didn't finish");
}

#[tokio::test]
async fn sessions_are_brought_in_once_and_again_after_a_delete() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let watcher = host.hub.test_subscriber(crate::host::Caps::default());
    let ids = ["a", "b", "c"].map(|n| format!("{}{}", n.repeat(8), &THREAD[8..]));
    for id in &ids {
        claude_transcript(&host.config.claude_home, id, "/home/me/code/app", 2);
    }
    let store = store(dir.path());
    let missing =
        import(&host, vec![paths::session_id(AgentId::Claude, &ids[0]).unwrap()], Origin::launcher()).await;
    assert_eq!(missing.unwrap_err().code, ErrorCode::Unavailable, "no store yet");
    host.sessions.attach_store(store.clone());
    crate::host::sessions::scan::scan(&host).finished().await;
    let found: Vec<String> = ids.iter().map(|u| paths::session_id(AgentId::Claude, u).unwrap()).collect();
    assert_eq!(import(&host, Vec::new(), Origin::launcher()).await.unwrap_err().code, ErrorCode::BadRequest);
    assert_eq!(
        import(&host, vec!["sc../x".into()], Origin::launcher()).await.unwrap_err().code,
        ErrorCode::BadRequest
    );
    let job = import(&host, found.clone(), Origin::launcher()).await.unwrap();
    assert_eq!((job.job.len(), job.total), (IMPORT_JOB_LEN, 3));
    let last = final_progress(&host, watcher).await;
    assert_eq!((last.job.as_str(), last.done, last.failed, last.total), (job.job.as_str(), 3, 0, 3));
    let first = store.found_row(&found[0]).unwrap().unwrap().thread_id.unwrap();
    let threads = store.db().load_threads().unwrap();
    assert_eq!(threads.len(), 3);
    let thread = threads.iter().find(|t| t.info.id == first).unwrap();
    assert!(thread.info.found && thread.info.native_id.as_deref() == Some(ids[0].as_str()));
    assert_eq!(thread.cols.found_id.as_deref(), Some(found[0].as_str()));
    // Again: skipped, counted done, its thread named.
    tokio::time::sleep(Duration::from_millis(20)).await;
    let again = import(&host, vec![found[0].clone()], Origin::launcher()).await.unwrap();
    let last = final_progress(&host, watcher).await;
    assert_eq!((last.job, last.done, last.thread_id.as_deref()), (again.job, 1, Some(first.as_str())));
    assert_eq!(store.db().load_threads().unwrap().len(), 3);
    // Deleted, it can be brought in again.
    store.db().delete_thread(&first).unwrap();
    assert_eq!(store.found_row(&found[0]).unwrap().unwrap().thread_id, None);
    tokio::time::sleep(Duration::from_millis(20)).await;
    import(&host, vec![found[0].clone()], Origin::launcher()).await.unwrap();
    let last = final_progress(&host, watcher).await;
    assert_ne!(last.thread_id.as_deref(), Some(first.as_str()));
    assert_eq!(store.db().load_threads().unwrap().len(), 3);
}

#[tokio::test]
async fn one_job_at_a_time_and_cancel_stops_after_the_session_it_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let store = store(dir.path());
    host.sessions.attach_store(store.clone());
    *host.sessions.job.lock().unwrap() =
        Some(JobSlot { id: "0123456789abcdef".into(), cancel: Arc::new(AtomicBool::new(false)) });
    let busy = import(&host, vec![format!("sc{}", "a".repeat(32))], Origin::launcher()).await;
    assert_eq!(busy.unwrap_err().code, ErrorCode::Busy);
    assert_eq!(cancel(&host, "fedcba9876543210").unwrap_err().code, ErrorCode::NotFound);
    cancel(&host, "0123456789abcdef").unwrap();
    assert!(host.sessions.job.lock().unwrap().as_ref().unwrap().cancel.load(Ordering::SeqCst));
    *host.sessions.job.lock().unwrap() = None;

    let ids = ["a", "b", "c"].map(|n| format!("{}{}", n.repeat(8), &THREAD[8..]));
    for id in &ids {
        claude_transcript(&host.config.claude_home, id, "/home/me/code/app", 1);
    }
    crate::host::sessions::scan::scan(&host).finished().await;
    let watcher = host.hub.test_subscriber(crate::host::Caps::default());
    let flag = Arc::new(AtomicBool::new(false));
    let run = Run {
        host: Arc::downgrade(&host),
        store: Arc::new(Cancelling { inner: store.clone(), cancel: flag.clone() }),
        job: "00000000000000aa".into(),
        roots: host.sessions.roots.clone(),
        folders: Vec::new(),
        by: Origin::launcher(),
        cancel: flag,
    };
    run.go(ids.iter().map(|u| paths::session_id(AgentId::Claude, u).unwrap()).collect());
    let events = progress(&host, watcher);
    let last = events.last().unwrap();
    assert_eq!((last.done, last.failed, last.total), (1, 0, 1), "{events:?}");
    assert_eq!(store.db().load_threads().unwrap().len(), 1, "what was brought in stays");
}

#[tokio::test]
async fn a_preview_reads_compressed_and_plain_sessions_and_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let store = store(dir.path());
    assert_eq!(
        preview(&host, &format!("sx{}", "a".repeat(32)), 5).await.unwrap_err().code,
        ErrorCode::Unavailable
    );
    host.sessions.attach_store(store.clone());
    two_parts(&host.config.codex_home.join("sessions/2026/11/19"));
    claude_transcript(&host.config.claude_home, PART, "/home/me/code/app", 30);
    crate::host::sessions::scan::scan(&host).finished().await;
    let codex = paths::session_id(AgentId::Codex, THREAD).unwrap();
    let items = preview(&host, &codex, 2).await.unwrap();
    assert_eq!(texts(&items), ["kept answer", "third prompt"]);
    let claude = paths::session_id(AgentId::Claude, PART).unwrap();
    let items = preview(&host, &claude, 3).await.unwrap();
    assert_eq!(texts(&items), ["answer 28", "prompt 29", "answer 29"]);
    assert_eq!(
        preview(&host, &format!("sc{}", "a".repeat(32)), 3).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert!(store.db().load_threads().unwrap().is_empty());
}
