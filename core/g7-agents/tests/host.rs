// SPDX-License-Identifier: MPL-2.0
//! The host end to end: an in-process host on a socket in a temp dir, the
//! real `mcp-approve` bridge, and `g7-agents-fake-cli` replaying the
//! captured Claude and Codex sessions.
#![cfg(feature = "fake-cli")]

#[path = "host/connecting.rs"]
mod connecting;
#[path = "host/history.rs"]
mod history;
#[path = "host/items.rs"]
mod items;
#[path = "host/presence.rs"]
mod presence;
#[path = "host/replacing.rs"]
mod replacing;
#[path = "host/scripts_and_pulls.rs"]
mod scripts_and_pulls;
#[path = "host/source_control.rs"]
mod source_control;
#[path = "host/turns.rs"]
mod turns;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use g7_agents::api::*;
use g7_agents::client::{Client, ClientError, Events, When};
use g7_agents::host::{self, Config, Served};
use serde_json::json;
use source_control::real_git;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::oneshot;

const WAIT: Duration = Duration::from_secs(20);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// A shell script standing in for `claude` or `codex`.
fn wrapper(dir: &Path, agent: &str, script: &str, resume_script: Option<&str>, log: &Path) -> PathBuf {
    let mut n = 0;
    let mut path = dir.join(format!("{agent}-cli"));
    while path.exists() {
        n += 1;
        path = dir.join(format!("{agent}-cli-{n}"));
    }
    let mut body = String::from("#!/bin/sh\n");
    body.push_str(&format!("export FAKE_CLI_SCRIPT={}\n", quote(&fixture(script))));
    if let Some(resume) = resume_script {
        body.push_str(&format!("export FAKE_CLI_RESUME_SCRIPT={}\n", quote(&fixture(resume))));
    }
    body.push_str(&format!("export FAKE_CLI_LOG={}\n", quote(log)));
    body.push_str(&format!(
        "exec {} {agent} \"$@\"\n",
        quote(Path::new(env!("CARGO_BIN_EXE_g7-agents-fake-cli")))
    ));
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

struct TestHost {
    dir: tempfile::TempDir,
    socket: PathBuf,
    work: PathBuf,
    log: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<std::io::Result<Served>>>,
}

#[derive(Default)]
struct Options {
    claude: Option<&'static str>,
    claude_resume: Option<&'static str>,
    codex: Option<&'static str>,
    agent_idle: Option<Duration>,
    approval_lifetime_ms: Option<u64>,
    /// `PATH` holds only `git` (never the user's `gh`), and git reads no system configuration.
    git: bool,
}

impl TestHost {
    fn config(dir: &Path, opts: &Options, log: &Path) -> Config {
        let run = dir.join("run");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        Config {
            socket: run.join("host.sock"),
            runtime_dir: run,
            data_dir: dir.join("data/g7-agents"),
            claude_bin: Some(wrapper(
                dir,
                "claude",
                opts.claude.unwrap_or("claude-01-list.jsonl"),
                opts.claude_resume,
                log,
            )),
            codex_bin: Some(wrapper(
                dir,
                "codex",
                opts.codex.unwrap_or("codex-01-create-approve.jsonl"),
                None,
                log,
            )),
            bridge_exe: PathBuf::from(env!("CARGO_BIN_EXE_g7-agents")),
            notify: false,
            env: if opts.git {
                let bin = dir.join("bin");
                std::fs::create_dir_all(&bin).unwrap();
                if let Some(git) = real_git() {
                    std::os::unix::fs::symlink(git, bin.join("git")).unwrap();
                }
                vec![
                    ("HOME".into(), home.into_os_string()),
                    ("PATH".into(), bin.into_os_string()),
                    ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                ]
            } else {
                vec![("HOME".into(), home.into_os_string()), ("PATH".into(), "/usr/bin:/bin".into())]
            },
            idle_exit: host::IDLE_EXIT,
            agent_idle: opts.agent_idle.unwrap_or(Duration::from_secs(600)),
            approval_lifetime_ms: opts.approval_lifetime_ms.unwrap_or(APPROVAL_LIFETIME_MS),
            claude_home: dir.join("home/.claude"),
            codex_home: dir.join("home/.codex"),
            proc_root: dir.join("proc"),
            sessions: false,
            keep_awake_bus: false,
        }
    }

    async fn start(opts: Options) -> TestHost {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let log = dir.path().join("cli.log");
        let config = Self::config(dir.path(), &opts, &log);
        let socket = config.socket.clone();
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let mut task = tokio::spawn(host::serve(config, async move {
            let _ = stopped.await;
        }));
        wait_for(&socket, &mut task).await;
        TestHost { dir, socket, work, log, stop: Some(stop), task: Some(task) }
    }

    async fn client(&self, kind: ClientKind) -> (Client, Events) {
        Client::connect(&self.socket, HelloParams::new(kind, &[])).await.unwrap()
    }

    async fn subscribed(&self) -> (Client, Events) {
        let (client, events) = self.client(ClientKind::Test).await;
        client.subscribe(ThreadSelection::All, true).await.unwrap();
        (client, events)
    }

    async fn folder(&self, client: &Client) -> Folder {
        client.folders_add(self.work.to_string_lossy().into_owned(), Some("work".into())).await.unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    async fn stop(mut self) -> Served {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let served = self.task.take().unwrap().await.unwrap().unwrap();
        drop(self.dir);
        served
    }
}

/// Waits until the host listens on `socket`.
async fn wait_for(socket: &Path, task: &mut tokio::task::JoinHandle<std::io::Result<Served>>) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !socket.exists() {
        if task.is_finished() {
            panic!("the host stopped before it listened: {:?}", task.await);
        }
        assert!(tokio::time::Instant::now() < deadline, "the host didn't listen");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn next(events: &mut Events, what: &str, pred: impl Fn(&Event) -> bool) -> Event {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Some(event)) if pred(&event) => return event,
            Ok(Some(_)) => {}
            Ok(None) => panic!("connection closed while waiting for {what}"),
            Err(_) => panic!("timed out waiting for {what}"),
        }
    }
}

/// Every event up to and including the thread's `thread.done`.
async fn until_done(events: &mut Events, thread_id: &str) -> Vec<Event> {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Some(event)) => {
                let done = matches!(&event, Event::ThreadDone(d) if d.thread_id == thread_id);
                seen.push(event);
                if done {
                    return seen;
                }
            }
            Ok(None) => panic!("connection closed"),
            Err(_) => panic!("timed out waiting for thread.done; saw {seen:#?}"),
        }
    }
}

/// Removes the thread database a host made, so the next one brings in a
/// file store planted from an earlier release (it is read only then).
fn forget_database(dir: &Path) {
    for name in ["agents.db", "agents.db-wal", "agents.db-shm"] {
        let _ = std::fs::remove_file(dir.join("data/g7-agents").join(name));
    }
}

async fn approval(events: &mut Events) -> Approval {
    match next(events, "approval.requested", |e| matches!(e, Event::ApprovalRequested(_))).await {
        Event::ApprovalRequested(a) => a.approval,
        _ => unreachable!(),
    }
}

fn start(agent: AgentId, folder: &Folder, prompt: &str) -> ThreadStartParams {
    ThreadStartParams::new(agent, folder.id.clone(), prompt.into(), Mode::Ask, Origin::launcher())
}

fn done_of(events: &[Event]) -> &ThreadDoneEvent {
    events
        .iter()
        .find_map(|e| if let Event::ThreadDone(d) = e { Some(d) } else { None })
        .expect("thread.done")
}

fn tool_items(events: &[Event]) -> Vec<&Item> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ThreadItem(i) if i.item.kind == ItemKind::Tool => Some(&i.item),
            _ => None,
        })
        .collect()
}

async fn raw_line(stream: &mut BufReader<UnixStream>) -> Option<serde_json::Value> {
    let mut line = String::new();
    match tokio::time::timeout(WAIT, stream.read_line(&mut line)).await {
        Ok(Ok(0)) | Err(_) => None,
        Ok(Ok(_)) => serde_json::from_str(&line).ok(),
        Ok(Err(_)) => None,
    }
}
