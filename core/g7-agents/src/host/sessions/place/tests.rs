// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::host::sessions::paths;
use crate::host::sessions::procs::tests::{fake_proc, fake_terminal};
use crate::host::{Caps, Role, test_host};
use serde_json::json;
use std::time::{Duration, SystemTime};

pub(crate) const U: &str = "11111111-2222-4333-8444-555555555555";
pub(crate) const U2: &str = "22222222-3333-4444-8555-666666666666";
/// A host pid no fake process has as its parent.
const NOT_PARENT: u32 = 999_999;
pub(crate) const PTS0: u32 = 34816;
pub(crate) const LONG_ASK: &str = "Please find out why the integration tests time out on the second run only";
pub(crate) const LONG_ANSWER: &str = "The second run reuses the socket the first one left behind, so every client waits for a host that already exited";

fn euid() -> u32 {
    crate::client::euid()
}

pub(crate) struct Fake {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) roots: Roots,
}

impl Fake {
    pub(crate) fn new() -> Fake {
        let dir = tempfile::tempdir().unwrap();
        let roots = Roots {
            claude_home: dir.path().join("claude"),
            codex_home: dir.path().join("codex"),
            proc_root: dir.path().join("proc"),
            claude_app_dir: Some(dir.path().join("config/Claude")),
        };
        std::fs::create_dir_all(&roots.proc_root).unwrap();
        std::fs::write(roots.proc_root.join("stat"), "cpu 1 2 3\nbtime 1795000000\n").unwrap();
        Fake { dir, roots }
    }

    pub(crate) fn proc(&self, pid: u32, comm: &str, ppid: u32, start: u64, argv: &[&str]) {
        fake_proc(&self.roots.proc_root, pid, comm, ppid, start, argv, Path::new("/w"));
    }

    pub(crate) fn term(&self, pid: u32, pgrp: u32, tty: u32, tpgid: i32) {
        fake_terminal(&self.roots.proc_root, pid, pgrp, tty, tpgid);
    }

    fn exe(&self, pid: u32, target: &str) {
        let link = self.roots.proc_root.join(pid.to_string()).join("exe");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// systemd --user (50) above `emulator` (100), above a shell (101) on
    /// pts/0, running `agent` (102) as the terminal's foreground job.
    pub(crate) fn terminal(&self, emulator: &str, agent: &str, argv: &[&str]) {
        self.proc(50, "systemd", 1, 10, &["/usr/lib/systemd/systemd", "--user"]);
        self.proc(100, emulator, 50, 100, &[emulator]);
        self.proc(101, "bash", 100, 101, &["bash"]);
        self.proc(102, agent, 101, 102, argv);
        self.term(101, 101, PTS0, 102);
        self.term(102, 102, PTS0, 102);
    }

    pub(crate) fn status(&self, pid: u32, start: u64, uuid: &str, status: &str, entrypoint: &str) {
        let dir = self.roots.claude_status_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let file = json!({"pid": pid, "sessionId": uuid, "cwd": "/w", "procStart": start.to_string(),
                          "entrypoint": entrypoint, "status": status, "updatedAt": 5});
        std::fs::write(dir.join(format!("{pid}.json")), file.to_string()).unwrap();
    }

    /// A Claude transcript of `(role, text)` turns; an assistant text ends its turn.
    pub(crate) fn transcript(&self, uuid: &str, turns: &[(&str, &str)]) -> PathBuf {
        let dir = self.roots.claude_projects().join("-w");
        std::fs::create_dir_all(&dir).unwrap();
        let lines: Vec<String> = turns
            .iter()
            .enumerate()
            .map(|(n, (role, text))| {
                let common = |kind: &str| {
                    json!({"type": kind, "uuid": format!("{kind}-{n}"), "sessionId": uuid, "cwd": "/w",
                           "timestamp": "2026-11-21T09:00:00.000Z", "isSidechain": false})
                };
                let mut line = common(role);
                line["message"] = if *role == "user" {
                    json!({"role": "user", "content": text})
                } else {
                    json!({"id": format!("m{n}"), "role": "assistant", "content": [{"type": "text", "text": text}],
                           "stop_reason": "end_turn"})
                };
                line.to_string()
            })
            .collect();
        let path = dir.join(format!("{uuid}.jsonl"));
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    /// A Codex rollout with one exchange, its turn done or not.
    pub(crate) fn rollout(&self, uuid: &str, originator: &str, done: bool) -> PathBuf {
        let mut lines = vec![
            json!({"timestamp": "2026-11-21T09:00:00Z", "type": "session_meta", "payload": {"id": uuid, "cwd": "/w", "originator": originator}}),
            json!({"timestamp": "2026-11-21T09:00:01Z", "type": "event_msg", "payload": {"type": "task_started", "turn_id": "t"}}),
            json!({"timestamp": "2026-11-21T09:00:01Z", "type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "UserMessage", "id": "u1", "content": [{"type": "text", "text": LONG_ASK}]}}}),
        ];
        if done {
            lines.push(json!({"timestamp": "2026-11-21T09:00:02Z", "type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "AgentMessage", "id": "a1", "phase": "final_answer", "content": [{"type": "Text", "text": LONG_ANSWER}]}}}));
            lines.push(json!({"timestamp": "2026-11-21T09:00:03Z", "type": "event_msg", "payload": {"type": "task_complete", "turn_id": "t", "last_agent_message": LONG_ANSWER}}));
        }
        let path = self.dir.path().join(format!("rollout-2026-11-21T09-00-00-{uuid}.jsonl"));
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, body).unwrap();
        path
    }

    /// A host following sessions, and a fake whose homes and `/proc` are the host's.
    pub(crate) fn hosted() -> (tempfile::TempDir, Arc<Host>, Fake) {
        let dir = tempfile::tempdir().unwrap();
        let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
        let fake = Fake { roots: host.sessions.roots.clone(), dir: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(&fake.roots.proc_root).unwrap();
        std::fs::write(fake.roots.proc_root.join("stat"), "cpu 1\nbtime 1795000000\n").unwrap();
        (dir, host, fake)
    }

    /// [`Fake::rollout`], in today's folder, where the session list looks.
    pub(crate) fn listed_rollout(&self, uuid: &str, originator: &str, done: bool) -> PathBuf {
        let written = self.rollout(uuid, originator, done);
        let day = self.roots.codex_day(paths::codex_days(now_ms())[1]);
        std::fs::create_dir_all(&day).unwrap();
        let path = day.join(written.file_name().unwrap());
        std::fs::copy(&written, &path).unwrap();
        path
    }

    fn find(&self, ctx: &Ctx) -> SessionPlaceResult {
        find(&self.roots, euid(), NOT_PARENT, ctx, now_ms()).unwrap()
    }

    fn place(&self, ctx: &Ctx) -> SessionPlace {
        match self.find(ctx) {
            SessionPlaceResult::Place(place) => place,
            refused => panic!("refused: {refused:?}"),
        }
    }

    fn refused(&self, ctx: &Ctx) -> PlaceRefused {
        match self.find(ctx) {
            SessionPlaceResult::Refused(refused) => refused,
            place => panic!("placed: {place:?}"),
        }
    }
}

fn ctx(agent: AgentId, uuid: &str, path: PathBuf, source: SessionSource) -> Ctx {
    Ctx {
        agent,
        uuid: uuid.into(),
        path,
        open: true,
        held: true,
        live: None,
        title_hint: None,
        cwd: "/w".into(),
        source,
        folder_id: None,
        folder_label: "w".into(),
        blocked: None,
    }
}

/// A Claude session in a terminal, its status file saying `status`.
pub(in crate::host::sessions) fn claude_in(fake: &Fake, emulator: &str, status: &str) -> Ctx {
    fake.terminal(emulator, "claude", &["claude"]);
    fake.status(102, 102, U, status, "cli");
    let path = fake.transcript(U, &[("user", LONG_ASK), ("assistant", LONG_ANSWER)]);
    ctx(AgentId::Claude, U, path, SessionSource::Terminal)
}

/// Claude (signed in or not) and Codex installed and signed in, for the next minute.
pub(crate) async fn agents_ready(host: &Host, claude_signed_in: bool) {
    let info = |id, signed_in| AgentInfo { installed: true, signed_in, ..AgentInfo::missing(id) };
    host.test_agents(info(AgentId::Claude, claude_signed_in), info(AgentId::Codex, true)).await;
}

/// What `session.place` says would stop continuing the session `id`.
pub(crate) async fn continue_block(host: &Arc<Host>, id: &str) -> Option<ContinueBlock> {
    match host.session_place(id).await.unwrap() {
        SessionPlaceResult::Place(place) => place.continue_block,
        refused => panic!("refused: {refused:?}"),
    }
}

fn comms(place: &SessionPlace) -> Vec<&str> {
    place.chain.iter().map(|a| a.comm.as_str()).collect()
}

fn ptys(place: &SessionPlace) -> Vec<Option<u32>> {
    place.chain.iter().map(|a| a.ptys_under).collect()
}

#[test]
fn alacritty_one_window_one_terminal() {
    let fake = Fake::new();
    let c = claude_in(&fake, "alacritty", "idle");
    let place = fake.place(&c);
    assert_eq!((place.agent, place.source), (AgentId::Claude, SessionSource::Terminal));
    assert_eq!((place.pid, place.start_ticks, place.pgrp), (102, 102, 102));
    assert_eq!((place.state, place.state_exact), (SessionState::Idle, true));
    assert_eq!(place.tty, Some(PTS0));
    assert!(place.foreground);
    assert_eq!(comms(&place), ["bash", "alacritty", "systemd"], "parent first; pid 1 is not listed");
    assert_eq!(place.chain[1].exe_name.as_deref(), Some("alacritty"));
    assert_eq!(place.chain[1].pid, 100);
    assert_eq!(place.chain[1].start_ticks, 100);
    assert_eq!(ptys(&place), [Some(1), Some(1), Some(1)]);
    assert!(!place.marks.is_empty());
}

#[test]
fn gnome_terminal_with_one_tab_and_with_three() {
    let fake = Fake::new();
    let c = claude_in(&fake, "gnome-terminal-", "idle");
    fake.exe(100, "/usr/libexec/gnome-terminal-server");
    let one = fake.place(&c);
    assert_eq!(one.chain[1].exe_name.as_deref(), Some("gnome-terminal-server"));
    assert_eq!(one.chain[1].ptys_under, Some(1));
    for (pid, tty) in [(103, PTS0 + 1), (104, PTS0 + 2)] {
        fake.proc(pid, "bash", 100, u64::from(pid), &["bash"]);
        fake.term(pid, pid, tty, i32::try_from(pid).unwrap());
    }
    let three = fake.place(&c);
    assert_eq!(three.chain[1].ptys_under, Some(3), "three tabs: no structural proof");
    assert_eq!(three.chain[0].ptys_under, Some(1), "the agent's shell has one");
}

#[test]
fn ptyxis_through_its_agent_and_kitty_with_two_shells() {
    let fake = Fake::new();
    fake.proc(50, "systemd", 1, 10, &["systemd", "--user"]);
    fake.proc(100, "ptyxis", 50, 100, &["ptyxis"]);
    fake.proc(110, "ptyxis-agent", 100, 110, &["ptyxis-agent"]);
    fake.proc(111, "bash", 110, 111, &["bash"]);
    fake.proc(112, "codex", 111, 112, &["codex", "resume", U]);
    fake.term(111, 111, PTS0, 112);
    fake.term(112, 112, PTS0, 112);
    let path = fake.rollout(U, "codex-tui", true);
    let c = ctx(AgentId::Codex, U, path, SessionSource::Terminal);
    let place = fake.place(&c);
    assert_eq!(comms(&place), ["bash", "ptyxis-agent", "ptyxis", "systemd"]);
    assert_eq!(ptys(&place), [Some(1), Some(1), Some(1), Some(1)]);

    let fake = Fake::new();
    let c = claude_in(&fake, "kitty", "idle");
    fake.proc(103, "zsh", 100, 103, &["zsh"]);
    fake.term(103, 103, PTS0 + 1, 103);
    let place = fake.place(&c);
    assert_eq!(place.chain[1].comm, "kitty");
    assert_eq!(place.chain[1].ptys_under, Some(2));
}

#[test]
fn multiplexers_ssh_and_vs_code_show_in_the_chain() {
    for (name, exe) in [
        ("tmux: server", "/usr/bin/tmux"),
        ("zellij", "/usr/bin/zellij"),
        ("screen", "/usr/bin/screen"),
        ("code", "/usr/share/code/code"),
        ("sshd", "/usr/sbin/sshd"),
    ] {
        let fake = Fake::new();
        let c = claude_in(&fake, name, "idle");
        fake.exe(100, exe);
        let place = fake.place(&c);
        assert_eq!(place.chain[1].comm, name, "the host refuses none of them; G7 Link does");
        assert_eq!(
            place.chain[1].exe_name.as_deref(),
            Some(Path::new(exe).file_name().unwrap().to_str().unwrap())
        );
    }
}

#[test]
fn the_chain_stops_at_pid_1_another_user_and_a_reused_pid() {
    let fake = Fake::new();
    let c = claude_in(&fake, "alacritty", "idle");
    // The emulator's parent is pid 1.
    fake.proc(100, "alacritty", 1, 100, &["alacritty"]);
    assert_eq!(comms(&fake.place(&c)), ["bash", "alacritty"]);

    // Another user's process: neither it nor anything above is listed.
    let other = fake.roots.proc_root.join("100");
    let owner = |dir: &Path| if dir == other { Some(euid().wrapping_add(1)) } else { procs::owner(dir) };
    let SessionPlaceResult::Place(place) =
        find_with(&fake.roots, euid(), NOT_PARENT, &c, now_ms(), &owner).unwrap()
    else {
        panic!("refused")
    };
    assert_eq!(comms(&place), ["bash"]);

    // The emulator's pid now names a process that started after the shell.
    fake.proc(100, "alacritty", 50, 500, &["alacritty"]);
    assert_eq!(comms(&fake.place(&c)), ["bash"], "a parent can't start after its child");

    // A loop in the parents ends.
    fake.proc(100, "alacritty", 101, 100, &["alacritty"]);
    assert_eq!(comms(&fake.place(&c)), ["bash", "alacritty"]);
}

#[test]
fn the_chain_is_capped_at_32() {
    let fake = Fake::new();
    fake.proc(200, "kitty", 1, 200, &["kitty"]);
    for pid in 201..=240u32 {
        fake.proc(pid, "bash", pid - 1, u64::from(pid), &["bash"]);
    }
    fake.proc(300, "claude", 240, 300, &["claude"]);
    fake.term(300, 300, PTS0, 300);
    fake.status(300, 300, U, "idle", "cli");
    let path = fake.transcript(U, &[("user", LONG_ASK)]);
    let place = fake.place(&ctx(AgentId::Claude, U, path, SessionSource::Terminal));
    assert_eq!(place.chain.len(), MAX_PLACE_CHAIN);
    assert_eq!(place.chain[0].pid, 240);
    assert_eq!(place.chain[31].pid, 209, "never reaches the window's process");
}

#[test]
fn a_count_from_part_of_the_processes_is_left_out() {
    let fake = Fake::new();
    fake.terminal("alacritty", "claude", &["claude"]);
    let scan = procs::scan(&fake.roots.proc_root, euid(), NOT_PARENT);
    let agent = &scan.procs[&102];
    let full = procs::tree(&fake.roots.proc_root);
    let partial = procs::Tree::new([(101, 100, PTS0), (102, 101, PTS0)], false);
    let counts = |tree: &procs::Tree| -> Vec<Option<u32>> {
        chain(&fake.roots.proc_root, euid(), agent, tree, &procs::owner)
            .iter()
            .map(|a| a.ptys_under)
            .collect()
    };
    assert_eq!(counts(&full), [Some(1), Some(1), Some(1)]);
    assert_eq!(counts(&partial), [None, None, None]);
}

#[test]
fn a_replaced_program_keeps_its_name() {
    assert_eq!(exe_name(Path::new("/usr/bin/ptyxis (deleted)")).as_deref(), Some("ptyxis"));
    assert_eq!(exe_name(Path::new("/opt/x/kitty")).as_deref(), Some("kitty"));
    assert_eq!(exe_name(Path::new("/")), None);
    let long = format!("/bin/{}", "k".repeat(100));
    assert_eq!(exe_name(Path::new(&long)).unwrap().len(), MAX_PLACE_NAME);
}

#[test]
fn not_in_the_foreground_when_suspended_or_without_a_terminal() {
    let fake = Fake::new();
    let c = claude_in(&fake, "alacritty", "idle");
    // Suspended: the shell's group has the terminal.
    fake.term(101, 101, PTS0, 101);
    fake.term(102, 102, PTS0, 101);
    let place = fake.place(&c);
    assert_eq!(place.tty, Some(PTS0));
    assert!(!place.foreground, "what is typed would reach the shell");
    // No terminal at all.
    fake.term(102, 102, 0, -1);
    let place = fake.place(&c);
    assert_eq!(place.tty, None);
    assert!(!place.foreground);
}

#[test]
fn claude_states_come_from_its_status_file_only() {
    for (status, state) in
        [("busy", SessionState::Working), ("waiting", SessionState::NeedsYou), ("idle", SessionState::Idle)]
    {
        let fake = Fake::new();
        let place = fake.place(&claude_in(&fake, "alacritty", status));
        assert_eq!((place.state, place.state_exact), (state, true), "{status}");
    }
    // A word this version doesn't know: the transcript's guess, not exact.
    let fake = Fake::new();
    let place = fake.place(&claude_in(&fake, "alacritty", "compacting"));
    assert_eq!((place.state, place.state_exact), (SessionState::Idle, false));

    // No status file: found by its command line, the state guessed.
    let fake = Fake::new();
    fake.terminal("alacritty", "claude", &["claude", "--resume", U]);
    let path = fake.transcript(U, &[("assistant", LONG_ANSWER), ("user", LONG_ASK)]);
    let place = fake.place(&ctx(AgentId::Claude, U, path, SessionSource::Terminal));
    assert_eq!(place.pid, 102);
    assert_eq!((place.state, place.state_exact), (SessionState::Working, false), "mid-turn by its file");
}

#[test]
fn claude_no_process_two_processes_and_the_app() {
    // The status file's process start doesn't match: the pid was reused.
    let fake = Fake::new();
    fake.terminal("alacritty", "claude", &["claude"]);
    fake.status(102, 999, U, "idle", "cli");
    let path = fake.transcript(U, &[("user", LONG_ASK)]);
    let c = ctx(AgentId::Claude, U, path, SessionSource::Terminal);
    let refused = fake.refused(&c);
    assert_eq!((refused.reason, refused.agent), (PlaceRefusal::Ended, AgentId::Claude));

    // Resumed twice.
    fake.status(102, 102, U, "idle", "cli");
    fake.proc(202, "claude", 101, 202, &["claude", "-r", U]);
    assert_eq!(fake.refused(&c).reason, PlaceRefusal::Ambiguous);

    // In the Claude app (S2): refused, wherever its window is.
    let fake = Fake::new();
    fake.terminal("claude-desktop", "claude", &["claude"]);
    fake.status(102, 102, U, "idle", "claude-desktop");
    let path = fake.transcript(U, &[("user", LONG_ASK)]);
    let refused = fake.refused(&ctx(AgentId::Claude, U, path, SessionSource::DesktopApp));
    assert_eq!((refused.reason, refused.source), (PlaceRefusal::Place, SessionSource::DesktopApp));
}

#[test]
fn a_claude_command_line_that_no_longer_runs_the_session() {
    let fake = Fake::new();
    // Forked: a new session, not the one it resumed.
    fake.terminal("alacritty", "claude", &["claude", "--resume", U, "--fork-session"]);
    let path = fake.transcript(U, &[("user", LONG_ASK)]);
    let c = ctx(AgentId::Claude, U, path, SessionSource::Terminal);
    assert_eq!(fake.refused(&c).reason, PlaceRefusal::Ended);
    // Moved on with `/resume`: its live status file names another session.
    fake.proc(102, "claude", 101, 102, &["claude", "--resume", U]);
    fake.term(102, 102, PTS0, 102);
    fake.status(102, 102, U2, "idle", "cli");
    assert_eq!(fake.refused(&c).reason, PlaceRefusal::Ended);
    let other = fake.transcript(U2, &[("user", LONG_ASK)]);
    assert_eq!(fake.place(&ctx(AgentId::Claude, U2, other, SessionSource::Terminal)).pid, 102);
}

#[test]
fn codex_only_by_resume_on_its_command_line() {
    // `codex resume <uuid>`: placed, idle once its turn is done, a guess.
    let fake = Fake::new();
    fake.terminal("ptyxis", "codex", &["codex", "resume", U]);
    let path = fake.rollout(U, "codex-tui", true);
    let c = ctx(AgentId::Codex, U, path, SessionSource::Terminal);
    let place = fake.place(&c);
    assert_eq!((place.agent, place.source, place.pid), (AgentId::Codex, SessionSource::Terminal, 102));
    assert_eq!((place.state, place.state_exact), (SessionState::Idle, false));
    assert!(
        place.marks.iter().any(|m| LONG_ANSWER.split_whitespace().collect::<String>().contains(m.as_str()))
    );
    // Mid-turn.
    fake.rollout(U, "codex-tui", false);
    assert_eq!(fake.place(&c).state, SessionState::Working);

    // A Codex in the session's folder that doesn't name it (S4): open,
    // but no proof which process has it.
    let fake = Fake::new();
    fake.terminal("ptyxis", "codex", &["codex"]);
    let path = fake.rollout(U, "codex-tui", true);
    let c = ctx(AgentId::Codex, U, path.clone(), SessionSource::Terminal);
    let refused = fake.refused(&c);
    assert_eq!((refused.reason, refused.agent), (PlaceRefusal::Place, AgentId::Codex));
    // Nothing has it and nothing wrote it lately: ended.
    std::fs::remove_dir_all(fake.roots.proc_root.join("102")).unwrap();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_795_000_000);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    assert_eq!(fake.refused(&c).reason, PlaceRefusal::Ended);

    // The headless `codex exec resume` and a fork are not it.
    for argv in [["codex", "exec", "resume", U], ["codex", "fork", U, "--yolo"]] {
        let fake = Fake::new();
        fake.terminal("ptyxis", "codex", &argv);
        let path = fake.rollout(U, "codex-tui", true);
        assert_eq!(
            fake.refused(&ctx(AgentId::Codex, U, path, SessionSource::Terminal)).reason,
            PlaceRefusal::Place
        );
    }
}

#[test]
fn a_codex_turn_longer_than_the_window_is_not_idle() {
    let fake = Fake::new();
    fake.terminal("ptyxis", "codex", &["codex", "resume", U]);
    let path = fake.rollout(U, "codex-tui", false);
    let output = json!({"timestamp": "2026-11-21T09:00:02Z", "type": "response_item",
                        "payload": {"type": "function_call_output", "call_id": "c", "output": "x".repeat(4000)}});
    let mut body = std::fs::read_to_string(&path).unwrap();
    while body.len() < 2 * SESSION_TAIL as usize {
        body.push_str(&format!("{output}\n"));
    }
    std::fs::write(&path, &body).unwrap();
    let c = ctx(AgentId::Codex, U, path.clone(), SessionSource::Terminal);
    assert_eq!(fake.place(&c).state, SessionState::Working, "its start is out of the window");
    let done = json!({"timestamp": "2026-11-21T09:00:03Z", "type": "event_msg", "payload": {"type": "task_complete", "turn_id": "t"}});
    body.push_str(&format!("{done}\n"));
    std::fs::write(&path, &body).unwrap();
    assert_eq!(fake.place(&c).state, SessionState::Idle);
}

#[test]
fn codex_app_sessions_resumed_twice_and_launcher_scripts() {
    // A Codex-app session no TUI has: refused (S2's rule for the apps).
    let fake = Fake::new();
    let path = fake.rollout(U, "Codex Desktop", true);
    let c = ctx(AgentId::Codex, U, path, SessionSource::DesktopApp);
    let refused = fake.refused(&c);
    assert_eq!((refused.reason, refused.source), (PlaceRefusal::Place, SessionSource::DesktopApp));
    // Resumed in a terminal: that TUI is where a reply goes.
    fake.terminal("ptyxis", "codex", &["codex", "resume", U]);
    assert_eq!(fake.place(&c).source, SessionSource::Terminal);
    // A launcher that runs the real program as its child, both naming it.
    fake.proc(103, "codex", 102, 103, &["/opt/codex/bin/codex", "resume", U]);
    fake.term(103, 102, PTS0, 102);
    let place = fake.place(&c);
    assert_eq!(place.pid, 103, "the inner one");
    assert_eq!(comms(&place)[..2], ["codex", "bash"]);
    // Resumed in a second terminal as well.
    fake.proc(203, "codex", 101, 203, &["codex", "resume", U]);
    assert_eq!(fake.refused(&c).reason, PlaceRefusal::Ambiguous);
}

#[test]
fn no_marks_for_a_session_without_text_and_a_file_gone_is_not_found() {
    let fake = Fake::new();
    fake.terminal("alacritty", "claude", &["claude"]);
    fake.status(102, 102, U, "busy", "cli");
    let path = fake.transcript(U, &[]);
    let c = ctx(AgentId::Claude, U, path.clone(), SessionSource::Terminal);
    assert!(fake.place(&c).marks.is_empty());
    std::fs::remove_file(&path).unwrap();
    let err = find(&fake.roots, euid(), NOT_PARENT, &c, now_ms()).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

/// Roughly what a terminal shows of `text`, as G7 Link compares it: the
/// marks drawn away, list markers as bullets, rewrapped at `width` with
/// an indent, a glyph in front, whitespace removed.
fn screen(text: &str, width: usize) -> String {
    let drawn: Vec<String> = text
        .lines()
        .map(|l| {
            let l = l.trim_start();
            let l = l.strip_prefix("- ").map_or_else(|| l.to_owned(), |rest| format!("• {rest}"));
            l.replace(['*', '`', '#', '_'], "")
        })
        .collect();
    let chars: Vec<char> = drawn.join("\n").chars().collect();
    let wrapped: Vec<String> = chars.chunks(width).map(|c| c.iter().collect()).collect();
    format!("⏺ {}", wrapped.join("\n  ")).chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn marks_survive_wrapping_and_markdown() {
    let wrapped = "The build failed because the linker\ncouldn't find libfoo in the place it usually looks,\nso try the newer package first.";
    let found = marks([wrapped]);
    assert_eq!(found.len(), 3);
    assert!(found.iter().all(|m| m.chars().count() == PLACE_MARK_CHARS && !m.contains(char::is_whitespace)));
    for width in [17, 40, 80] {
        let shown = screen(wrapped, width);
        assert!(found.iter().all(|m| shown.contains(m.as_str())), "{width}: {found:?}");
    }
    assert!(found[0].ends_with("first."), "newest first: from the end");

    let markdown = "## Why it fails\n\nRun `cargo test --locked` and then **check** the output of every single build step carefully.\n- the first item of a list that is long enough to hold a run\n- the second item of a list that is long enough to hold a run\n\n---\n| a | b |\n```rust\nfn the_function_that_holds_the_build_together() {}\n```";
    let found = marks([markdown]);
    assert!(!found.is_empty());
    let shown = screen(markdown, 30);
    for m in &found {
        assert!(shown.contains(m.as_str()), "{m}");
        assert!(!m.contains(['`', '*', '#', '|', '•']), "{m}");
        assert!(!m.contains("runthe"), "never across two list items: {m}");
        assert!(!m.starts_with("rustfn"), "never from a fence line into the code: {m}");
    }
}

#[test]
fn marks_from_short_text_look_further_back_and_skip_punctuation() {
    assert!(marks(["Done."]).is_empty(), "short text has none");
    let found = marks(["Done.", LONG_ASK]);
    assert!(!found.is_empty(), "the text before it is on the screen too");
    let ask: String = LONG_ASK.split_whitespace().collect();
    assert!(found.iter().all(|m| ask.contains(m.as_str())));
    assert!(marks(["--------------------------------------------------------------------"]).is_empty());
    assert!(marks(["....,,,,....,,,,....,,,,....,,,,....,,,,....,,,,"]).is_empty());
    assert!(
        marks(["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]).is_empty(),
        "too few different characters"
    );
    assert!(marks(std::iter::empty::<&str>()).is_empty());
    // At most three, and no repeats.
    let many = [LONG_ANSWER; 4].join(" ");
    let m = marks([many.as_str(), LONG_ASK]);
    assert_eq!(m.len(), MAX_PLACE_MARKS);
    assert_eq!(m.iter().collect::<HashSet<_>>().len(), m.len());
    // A wide character counts as one.
    let wide = "Das Ergebnis enthält Größenangaben für jede einzelne Änderung";
    assert!(marks([wide]).iter().all(|m| m.chars().count() == PLACE_MARK_CHARS));
}

#[tokio::test]
async fn the_host_answers_session_place() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let fake = Fake { roots: host.sessions.roots.clone(), dir: tempfile::tempdir().unwrap() };
    std::fs::create_dir_all(&fake.roots.proc_root).unwrap();
    std::fs::write(fake.roots.proc_root.join("stat"), "cpu 1\nbtime 1795000000\n").unwrap();
    claude_in(&fake, "alacritty", "busy");
    let role = Role::Client(ClientKind::Link, Caps::default());
    let id = paths::session_id(AgentId::Claude, U).unwrap();
    let answer = host.dispatch(&role, 1, method::SESSION_PLACE, json!({"session_id": id})).await.unwrap();
    let SessionPlaceResult::Place(place) = serde_json::from_value(answer).unwrap() else { panic!("refused") };
    assert_eq!((place.pid, place.state, place.state_exact), (102, SessionState::Working, true));
    let unknown = paths::session_id(AgentId::Claude, U2).unwrap();
    for id in [unknown.as_str(), "not-an-id"] {
        let err =
            host.dispatch(&role, 1, method::SESSION_PLACE, json!({"session_id": id})).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound, "{id}");
    }
    let err = host.dispatch(&role, 1, method::SESSION_PLACE, json!({})).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}

#[tokio::test]
async fn a_place_says_what_would_still_stop_continuing_it() {
    let (_dir, host, fake) = Fake::hosted();
    claude_in(&fake, "ptyxis", "idle");
    let id = paths::session_id(AgentId::Claude, U).unwrap();
    // Neither in an agent folder nor runnable: the folder is said first,
    // as `session.continue` checks it first.
    agents_ready(&host, false).await;
    assert_eq!(continue_block(&host, &id).await, Some(ContinueBlock::Folder));
    host.test_folder(Path::new("/w"));
    assert_eq!(continue_block(&host, &id).await, Some(ContinueBlock::Agent), "not signed in");
    agents_ready(&host, true).await;
    assert_eq!(continue_block(&host, &id).await, None, "nothing would stop it");
    host.lock_reg().login_blocked.insert(AgentId::Claude, "Sign in to Claude again.".into());
    assert_eq!(continue_block(&host, &id).await, Some(ContinueBlock::Agent), "its login is blocked");
    host.lock_reg().login_blocked.clear();
    assert_eq!(continue_block(&host, &id).await, None);
    // It travels in the answer; a refusal has none.
    let role = Role::Client(ClientKind::Link, Caps::default());
    host.test_agents(AgentInfo::missing(AgentId::Claude), AgentInfo::missing(AgentId::Codex)).await;
    let answer = host.dispatch(&role, 1, method::SESSION_PLACE, json!({"session_id": id})).await.unwrap();
    assert_eq!(answer["place"]["continue_block"], json!("agent"));
    std::fs::remove_dir_all(fake.roots.proc_root.join("102")).unwrap();
    let answer = host.dispatch(&role, 1, method::SESSION_PLACE, json!({"session_id": id})).await.unwrap();
    assert_eq!(answer["refused"]["reason"], json!("ended"));
    assert!(answer["refused"].get("continue_block").is_none());
}

#[tokio::test]
async fn a_codex_app_session_resumed_in_a_terminal_would_still_be_open() {
    let (_dir, host, fake) = Fake::hosted();
    host.test_folder(Path::new("/w"));
    agents_ready(&host, true).await;
    fake.terminal("ptyxis", "codex", &["codex", "resume", U]);
    fake.listed_rollout(U, "codex-tui", true);
    let tui = paths::session_id(AgentId::Codex, U).unwrap();
    assert_eq!(continue_block(&host, &tui).await, None);

    // The Codex app's server may keep it with no trace (`session.continue`
    // refuses it): never offered as continuable.
    let (_dir, host, fake) = Fake::hosted();
    host.test_folder(Path::new("/w"));
    agents_ready(&host, true).await;
    fake.terminal("ptyxis", "codex", &["codex", "resume", U2]);
    fake.listed_rollout(U2, "Codex Desktop", true);
    let app = paths::session_id(AgentId::Codex, U2).unwrap();
    let SessionPlaceResult::Place(place) = host.session_place(&app).await.unwrap() else { panic!("refused") };
    assert_eq!((place.source, place.continue_block), (SessionSource::Terminal, Some(ContinueBlock::Open)));
}
