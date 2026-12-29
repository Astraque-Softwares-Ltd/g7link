// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection, with a fake host.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use g7_agents::{
    api::{self, AgentId, AgentInfo, Mode, Origin, SessionState, State},
    client::{self, Client, Launch},
};
use g7link_core::{
    AgentAsk, AgentAsked, AgentCatalog, AgentCut, AgentEvent, AgentImportProgress, AgentPresence,
    AgentQuestion, AgentQuestioned, AgentSession, AgentTurn, DeviceId,
};
use tokio::sync::Notify;

use super::*;

/// A host on a socket in a test folder, speaking §2 enough for the bridge:
/// it answers, sends one event after `threads.list`, and drops the
/// connection when told to. Its log has each method it was asked.
async fn fake_host(path: std::path::PathBuf, close: Arc<Notify>, log: Arc<Mutex<Vec<String>>>) {
    fake_host_of("test", path, close, log).await;
}

/// [`fake_host`] reporting `version`; "0.1.13" also runs a thread and
/// doesn't know the methods 0.1.14 added.
async fn fake_host_of(
    version: &'static str,
    path: std::path::PathBuf,
    close: Arc<Notify>,
    log: Arc<Mutex<Vec<String>>>,
) {
    let old = version == "0.1.13";
    let mut running = info(Origin::launcher());
    running.id = "f".repeat(32);
    running.state = State::Working;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    loop {
        let Ok((stream, _)) = listener.accept().await else { return };
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();
        loop {
            tokio::select! {
                line = lines.next_line() => {
                    let Ok(Some(line)) = line else { break };
                    let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                    let method = request["method"].as_str().unwrap_or_default().to_owned();
                    let entry = if method == "subscribe" { format!("subscribe {}", request["params"]) } else { method.clone() };
                    log.lock().unwrap().push(entry);
                    let result = match method.as_str() {
                        "hello" => serde_json::json!({ "version": 1, "host_version": version, "pid": 1 }),
                        "agents.list" => serde_json::json!({ "agents": [AgentInfo::missing(AgentId::Claude)] }),
                        "folders.list" => serde_json::json!({ "folders": [folder("f0123456789ab", true)] }),
                        "threads.list" if old => serde_json::json!({ "threads": [running] }),
                        "threads.list" => serde_json::json!({ "threads": [] }),
                        "sessions.list" | "settings.get" if old => serde_json::Value::Null,
                        "sessions.list" => serde_json::json!({ "sessions": [] }),
                        "settings.get" => serde_json::json!({ "follow_sessions": true }),
                        _ => serde_json::json!({}),
                    };
                    let reply = if result.is_null() {
                        let error = serde_json::json!({ "code": "BAD_REQUEST", "message": "unknown method" });
                        serde_json::json!({ "id": request["id"], "error": error })
                    } else {
                        serde_json::json!({ "id": request["id"], "result": result })
                    };
                    write.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
                    if method == "threads.list" {
                        let event = serde_json::json!({
                            "event": "thread.removed",
                            "params": { "thread_id": "0123456789abcdef0123456789abcdef" },
                        });
                        write.write_all(format!("{event}\n").as_bytes()).await.unwrap();
                    }
                }
                () = close.notified() => break,
            }
        }
    }
}

#[derive(Debug)]
struct TestRelay {
    want: Want,
    log: Mutex<Vec<String>>,
}

impl TestRelay {
    fn new(want: Want) -> Self {
        Self { want, log: Mutex::default() }
    }

    fn count(&self, what: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|l| *l == what).count()
    }
}

impl Relay for TestRelay {
    fn want(&self) -> Want {
        self.want
    }
    async fn catalog(&self, catalog: Option<AgentCatalog>) {
        let line = catalog.map_or("catalog none".to_owned(), |c| format!("catalog {}", c.folders.len()));
        self.log.lock().unwrap().push(line);
    }
    async fn event(&self, event: AgentEvent, _started_by: Option<DeviceId>) {
        self.log.lock().unwrap().push(format!("event {}", event.kind));
    }
    async fn ask(&self, _ask: AgentAsk) {}
    async fn asked(&self, asked: AgentAsked) {
        self.log.lock().unwrap().push(format!("asked {}", asked.outcome));
    }
    async fn session(&self, _session: Option<AgentSession>, _removed: Option<String>) {}
    async fn question(&self, question: AgentQuestion) {
        self.log.lock().unwrap().push(format!("question {}", question.asks.len()));
    }
    async fn questioned(&self, questioned: AgentQuestioned) {
        self.log.lock().unwrap().push(format!("questioned {}", questioned.outcome));
    }
    async fn draft(&self, _key: String, rev: u64, _except: Option<DeviceId>) {
        self.log.lock().unwrap().push(format!("draft {rev}"));
    }
    async fn turn(&self, _thread: String, turn: AgentTurn) {
        self.log.lock().unwrap().push(format!("turn {}", turn.turn));
    }
    async fn cut(&self, cut: AgentCut) {
        self.log.lock().unwrap().push(format!("cut {}", cut.from_seq));
    }
    async fn import(&self, progress: AgentImportProgress) {
        self.log.lock().unwrap().push(format!("import {}", progress.done));
    }
    async fn presence(&self, told: AgentPresence) {
        self.log.lock().unwrap().push(format!("presence {}", told.at_pc));
    }
    async fn git_changed(&self, change: g7link_core::AgentGitChanged) {
        self.log.lock().unwrap().push(format!("git {}", change.changed));
    }
    async fn git_progress(&self, job: g7link_core::AgentJob, _by: Option<DeviceId>) {
        self.log.lock().unwrap().push(format!("job {}", job.phase));
    }
    async fn script_progress(&self, run: g7link_core::AgentScriptRun, _by: Option<DeviceId>) {
        self.log.lock().unwrap().push(format!("run {}", run.phase));
    }
}

/// A launch that never starts a host (the fake hosts never look outdated).
fn test_launch() -> &'static Launch {
    Box::leak(Box::new(Launch::new("/nonexistent/host.sock".into(), client::VERSION, || {
        Err(std::io::Error::other("tests don't start hosts"))
    })))
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A private folder with a fake host's socket in it.
pub(super) fn host_dir() -> (tempfile::TempDir, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    // The client only trusts a socket in a folder no one else can enter.
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("host.sock");
    (dir, path)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_follows_the_host_and_reconnects() {
    let (_dir, path) = host_dir();
    let close = Arc::new(Notify::new());
    let log = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(fake_host(path.clone(), close.clone(), log.clone()));
    let bridge: &'static Bridge = Box::leak(Box::new(Bridge::new()));
    let relay: &'static TestRelay = Box::leak(Box::new(TestRelay::new(Want::Run)));
    let socket = path.clone();
    let follower = tokio::spawn(follow(bridge, relay, test_launch(), move |_| {
        let socket = socket.clone();
        async move { Client::connect(&socket, hello()).await }
    }));

    until("connected", || relay.count("catalog 1") == 1 && relay.count("event removed") == 1).await;
    assert_eq!(bridge.lock().status, Status::Connected);
    assert_eq!(bridge.lock().folders[0].path, "/home/me/Code/g7linux", "the page keeps the path");
    let subscribed = log.lock().unwrap().iter().find(|l| l.starts_with("subscribe")).cloned().unwrap();
    assert!(subscribed.contains("\"sessions\":true"), "{subscribed}");
    assert!(log.lock().unwrap().iter().any(|l| l == "sessions.list"));
    assert_eq!(bridge.lock().following, Some(true));

    // The host goes away: phones hear there's nothing, and the bridge comes back.
    close.notify_one();
    until("told phones", || relay.count("catalog none") == 1).await;
    until("reconnected", || relay.count("catalog 1") == 2).await;
    assert_eq!(bridge.lock().status, Status::Connected);
    follower.abort();
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_host_is_followed_without_starting_one() {
    let (_dir, path) = host_dir();
    let log = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(fake_host(path.clone(), Arc::new(Notify::new()), log));
    // Looking doesn't retry, so the host must be listening before the bridge looks.
    until("listening", || path.exists()).await;
    let bridge: &'static Bridge = Box::leak(Box::new(Bridge::new()));
    let relay: &'static TestRelay = Box::leak(Box::new(TestRelay::new(Want::Look)));
    let spawned = Arc::new(Mutex::new(0));
    let (socket, count) = (path.clone(), spawned.clone());
    let follower = tokio::spawn(follow(bridge, relay, test_launch(), move |want| {
        let socket = socket.clone();
        if want == Want::Run {
            *count.lock().unwrap() += 1;
        }
        async move { Client::connect(&socket, hello()).await }
    }));
    until("connected", || relay.count("catalog 1") == 1).await;
    assert_eq!(bridge.lock().status, Status::Connected);
    assert_eq!(*spawned.lock().unwrap(), 0, "nothing asked to start the host");
    follower.abort();
    server.abort();

    // No host: it's looked for, not started, and phones hear there's nothing once.
    let (_dir, missing) = host_dir();
    let bridge: &'static Bridge = Box::leak(Box::new(Bridge::new()));
    let relay: &'static TestRelay = Box::leak(Box::new(TestRelay::new(Want::Look)));
    let follower = tokio::spawn(follow(bridge, relay, test_launch(), move |_| {
        let socket = missing.clone();
        async move { Client::connect(&socket, hello()).await }
    }));
    until("looked", || relay.count("catalog none") == 1).await;
    assert_eq!(bridge.lock().status, Status::NotRunning);
    follower.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_host_running_threads_is_kept_and_the_page_says_to_restart() {
    let (_dir, path) = host_dir();
    let log = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(fake_host_of("0.1.13", path.clone(), Arc::new(Notify::new()), log));
    let bridge: &'static Bridge = Box::leak(Box::new(Bridge::new()));
    let relay: &'static TestRelay = Box::leak(Box::new(TestRelay::new(Want::Run)));
    let socket = path.clone();
    let follower = tokio::spawn(follow(bridge, relay, test_launch(), move |_| {
        let socket = socket.clone();
        async move { Client::connect(&socket, hello()).await }
    }));
    until("connected", || relay.count("event removed") == 1).await;
    {
        let s = bridge.lock();
        assert_eq!(s.status, Status::Connected);
        assert!(s.outdated, "0.1.13 is older than this build");
        assert!(s.sessions_unsupported, "its unknown method isn't taken for no sessions");
        assert_eq!(s.threads.len(), 1);
    }
    assert!(bridge.any_running(), "so it's kept until its thread finishes");
    follower.abort();
    server.abort();
}

#[test]
fn implement_and_continue_here_use_the_mode_the_folder_remembers_for_the_agent() {
    let ready = |id: AgentId, modes: Vec<Mode>| {
        let mut a = AgentInfo::missing(id);
        a.installed = true;
        a.signed_in = true;
        a.modes = modes;
        a
    };
    let mut here = folder("f0123456789ab", true);
    here.last_modes = vec![
        api::FolderMode { agent: AgentId::Claude, mode: Mode::Full },
        api::FolderMode { agent: AgentId::Codex, mode: Mode::Auto },
    ];
    let mut s = BridgeState {
        agents: vec![
            ready(AgentId::Claude, vec![Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Full]),
            ready(AgentId::Codex, vec![Mode::Ask, Mode::Auto, Mode::Full, Mode::Plan]),
        ],
        folders: vec![here],
        ..BridgeState::default()
    };
    let thread = info(Origin::launcher());
    s.threads.insert(thread.id.clone(), thread.clone());
    assert_eq!(implement_mode(&s, &thread.id), Mode::Auto, "Codex's mode there");
    assert_eq!(implement_mode(&s, "f".repeat(32).as_str()), Mode::Ask, "a thread not known");
    let session = a_session(SessionState::Idle, false);
    s.sessions = vec![session.clone()];
    assert_eq!(continue_mode(&s, &session.id), Mode::Full, "Claude's mode there");
    let mut outside = session.clone();
    outside.id = format!("sc{}", "cd".repeat(16));
    outside.folder_id = None;
    s.sessions.push(outside.clone());
    assert_eq!(continue_mode(&s, &outside.id), Mode::Ask, "outside every folder: ask first");
    s.folders[0].last_modes = vec![api::FolderMode { agent: AgentId::Claude, mode: Mode::Plan }];
    assert_eq!(continue_mode(&s, &session.id), Mode::Ask, "never Plan");
}
