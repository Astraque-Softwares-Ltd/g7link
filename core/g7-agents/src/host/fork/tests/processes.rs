// SPDX-License-Identifier: MPL-2.0
//! The processes, with stand-ins for the CLIs.

use super::cut::place;
use super::*;

// ---- The processes, with stand-ins for the CLIs ----

fn stand_in(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

fn job(dir: &Path, agent: AgentId, from: &str, mark: Option<&str>) -> Job {
    let cwd = dir.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    Job {
        hint: LaunchHint::new(agent, from, mark.map(super::super::tests::mark).as_ref()).unwrap(),
        cwd,
        mode: Mode::Ask,
        env: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        cut_dir: dir.join("run").join(CUT_DIR),
        claude_home: dir.join("claude"),
    }
}

fn q(path: &Path) -> String {
    format!("'{}'", path.display())
}

#[tokio::test]
async fn claude_opens_the_cut_and_the_cut_goes() {
    let dir = tempfile::tempdir().unwrap();
    let job = job(dir.path(), AgentId::Claude, SESSION, Some(B1));
    let bytes = fixture("claude-20-transcript.jsonl");
    place(&job.claude_home, &project_folder(&job.cwd), &bytes);
    let (args, given, stdin) = (dir.path().join("args"), dir.path().join("given"), dir.path().join("stdin"));
    let bin = stand_in(
        dir.path(),
        "claude-cli",
        &format!(
            "printf '%s\\n' \"$@\" > {args}\nprev=\nfor a in \"$@\"; do [ \"$prev\" = --resume ] && cat \"$a\" > {given}; prev=$a; done\n\
             IFS= read -r line\nprintf '%s\\n' \"$line\" > {stdin}\n\
             printf '%s\\n' '{{\"type\":\"control_response\",\"response\":{{\"subtype\":\"success\",\"request_id\":\"{CHECK_REQUEST}\",\"response\":{{}}}}}}'\n\
             cat > /dev/null\n",
            args = q(&args),
            given = q(&given),
            stdin = q(&stdin)
        ),
    );
    claude_check(&bin, &job).await.unwrap();
    assert_eq!(std::fs::read(&given).unwrap(), before_mark(&bytes, B1), "Claude was given the cut");
    let args: Vec<String> = std::fs::read_to_string(&args).unwrap().lines().map(str::to_owned).collect();
    let resume = args.windows(2).find(|w| w[0] == "--resume").map(|w| w[1].clone()).unwrap();
    assert!(Path::new(&resume).starts_with(&job.cut_dir) && Path::new(&resume).is_absolute());
    assert_eq!(args.last().map(String::as_str), Some("--fork-session"));
    let sent: Value = serde_json::from_str(&std::fs::read_to_string(&stdin).unwrap()).unwrap();
    assert_eq!(sent["request"]["subtype"], "initialize");
    assert!(cut_files(&job.cut_dir).is_empty(), "the cut and the config are gone");
    assert_eq!(std::fs::read(place_path(&job)).unwrap(), bytes, "the transcript is unchanged");

    // From the latest message: no cut, the session's id.
    let latest = Job { hint: LaunchHint::new(AgentId::Claude, SESSION, None).unwrap(), ..job.clone() };
    claude_check(&bin, &latest).await.unwrap();
    let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
    assert!(args.lines().collect::<Vec<_>>().windows(2).any(|w| w == ["--resume", SESSION]));
}

fn place_path(job: &Job) -> PathBuf {
    job.claude_home.join("projects").join(project_folder(&job.cwd)).join(format!("{SESSION}.jsonl"))
}

#[tokio::test]
async fn a_copy_claude_cant_open_fails_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let job = job(dir.path(), AgentId::Claude, SESSION, Some(B1));
    place(&job.claude_home, &project_folder(&job.cwd), &fixture("claude-20-transcript.jsonl"));
    // As Claude does with a file it can't read [spike S-3.8].
    let bin = stand_in(
        dir.path(),
        "claude-cli",
        "printf '%s\\n' '{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"num_turns\":0,\"errors\":[\"No conversation found\"]}'\nexit 1\n",
    );
    let e = claude_check(&bin, &job).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Unavailable);
    assert!(cut_files(&job.cut_dir).is_empty());
    // An exit without a word.
    let bin = stand_in(dir.path(), "claude-cli2", "exit 0\n");
    assert!(claude_check(&bin, &job).await.is_err());
    assert!(cut_files(&job.cut_dir).is_empty());
}

#[tokio::test]
async fn a_missing_mark_starts_no_process() {
    let dir = tempfile::tempdir().unwrap();
    let job = job(dir.path(), AgentId::Claude, SESSION, Some("e1111111-1111-4111-8111-111111111111"));
    place(&job.claude_home, &project_folder(&job.cwd), &fixture("claude-20-transcript.jsonl"));
    let ran = dir.path().join("ran");
    let bin = stand_in(dir.path(), "claude-cli", &format!("touch {}\n", q(&ran)));
    let e = claude_check(&bin, &job).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert!(!ran.exists(), "no process");
    assert!(cut_files(&job.cut_dir).is_empty());
    // No transcript at all: the same.
    let other = Job { hint: LaunchHint::new(AgentId::Claude, A1, Some(&mark(B1))).unwrap(), ..job };
    assert_eq!(claude_check(&bin, &other).await.unwrap_err().code, ErrorCode::NotFound);
    assert!(!ran.exists());
}

#[tokio::test]
async fn a_start_hands_the_cut_to_the_next_process() {
    let dir = tempfile::tempdir().unwrap();
    let job = job(dir.path(), AgentId::Claude, SESSION, Some(C1));
    let bytes = fixture("claude-20-transcript.jsonl");
    place(&job.claude_home, &project_folder(&job.cwd), &bytes);
    let start = claude_start(&job).await.unwrap();
    assert_eq!(start.from, SESSION);
    let cut = start.cut.as_ref().unwrap();
    assert_eq!(start.resume, cut.path().to_str().unwrap());
    assert_eq!(std::fs::read(cut.path()).unwrap(), before_mark(&bytes, C1));
    drop(start);
    assert!(cut_files(&job.cut_dir).is_empty(), "unused, it goes");
    let whole = Job { hint: LaunchHint::new(AgentId::Claude, SESSION, None).unwrap(), ..job };
    let start = claude_start(&whole).await.unwrap();
    assert_eq!((start.resume.as_str(), start.cut.is_none()), (SESSION, true));
}

fn codex_stand_in(dir: &Path, fork_reply: &str) -> PathBuf {
    let (init, fork, refused) = (dir.join("init"), dir.join("fork"), dir.join("refused"));
    stand_in(
        dir,
        "codex",
        &format!(
            "[ \"$1\" = app-server ] || exit 2\n\
             IFS= read -r line; printf '%s\\n' \"$line\" > {init}\n\
             printf '%s\\n' '{{\"id\":1,\"result\":{{}}}}'\n\
             IFS= read -r line\n\
             IFS= read -r line; printf '%s\\n' \"$line\" > {fork}\n\
             printf '%s\\n' '{{\"method\":\"thread/started\",\"params\":{{\"thread\":{{\"id\":\"{CODEX_COPY}\"}}}}}}'\n\
             printf '%s\\n' '{{\"id\":0,\"method\":\"item/tool/requestUserInput\",\"params\":{{}}}}'\n\
             IFS= read -r line; printf '%s\\n' \"$line\" > {refused}\n\
             printf '%s\\n' '{fork_reply}'\n\
             cat > /dev/null\n",
            init = q(&init),
            fork = q(&fork),
            refused = q(&refused),
        ),
    )
}

#[tokio::test]
async fn codex_forks_through_a_turn_from_a_fresh_process() {
    let dir = tempfile::tempdir().unwrap();
    let source = "019a7c10-0000-7000-8000-00000000a001";
    let job = job(dir.path(), AgentId::Codex, source, Some("019a7c10-0000-7000-8000-00000000b001"));
    let bin = codex_stand_in(
        dir.path(),
        &format!("{{\"id\":3,\"result\":{{\"thread\":{{\"id\":\"{CODEX_COPY}\"}}}}}}"),
    );
    assert_eq!(codex_fork(&bin, &job).await.unwrap(), CODEX_COPY);
    let read = |name: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(name)).unwrap()).unwrap()
    };
    assert_eq!(read("init")["method"], "initialize");
    let fork = read("fork");
    assert_eq!(fork["method"], "thread/fork");
    assert_eq!(
        fork["params"],
        codex::fork_params(
            source,
            Some("019a7c10-0000-7000-8000-00000000b001"),
            &job.cwd.to_string_lossy(),
            Mode::Ask
        )
    );
    assert_eq!(read("refused")["error"]["code"], -32601);

    let bin = codex_stand_in(
        dir.path(),
        "{\"id\":3,\"error\":{\"code\":-32600,\"message\":\"turn not found: 019a7c10-0000-7000-8000-00000000b001\"}}",
    );
    assert_eq!(codex_fork(&bin, &job).await.unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn a_pending_copy_starts_the_next_process() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("claude");
    let cwd = Path::new("/work/g7");
    let bytes = fixture("claude-20-transcript.jsonl");
    place(&home, &project_folder(cwd), &bytes);
    let from = |hint: &LaunchHint| claude::ForkFrom {
        hint: hint.encode(),
        claude_home: home.clone(),
        cut_dir: dir.path().join("run").join(CUT_DIR),
    };
    let at_b = LaunchHint::new(AgentId::Claude, SESSION, Some(&mark(B1))).unwrap();
    let start = claude_fork_start(&from(&at_b), cwd).unwrap();
    assert_eq!(std::fs::read(&start.resume).unwrap(), before_mark(&bytes, B1));
    assert_eq!(start.from, SESSION);
    drop(start);
    let whole = LaunchHint::new(AgentId::Claude, SESSION, None).unwrap();
    let start = claude_fork_start(&from(&whole), cwd).unwrap();
    assert_eq!((start.resume.as_str(), start.cut.is_none()), (SESSION, true));
    // A mark Claude's session doesn't have: nothing starts, the user is told.
    let gone = LaunchHint::new(AgentId::Claude, SESSION, Some(&mark("e1111111-1111-4111-8111-111111111111")))
        .unwrap();
    let e = claude_fork_start(&from(&gone), cwd).unwrap_err();
    assert_eq!(
        (e.kind(), e.to_string()),
        (io::ErrorKind::NotFound, "Claude no longer has that message.".to_owned())
    );
    let codex = LaunchHint::new(AgentId::Codex, "th_1", Some(&mark("tu_1"))).unwrap();
    assert_eq!(claude_fork_start(&from(&codex), cwd).unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert!(cut_files(&dir.path().join("run").join(CUT_DIR)).is_empty());
    // Codex: the copy is made by the driver's `thread/fork`.
    assert_eq!(
        codex_fork_start(&codex.encode()),
        Some(codex::ForkStart { from: "th_1".into(), last_turn: Some("tu_1".into()) })
    );
    assert_eq!(codex_fork_start(&at_b.encode()), None, "not Codex's");
    assert_eq!(codex_fork_start("garbage"), None);
}

#[test]
fn a_hint_starts_codex_with_its_mark() {
    let hint = LaunchHint::new(AgentId::Codex, "th_1", Some(&mark("tu_1"))).unwrap();
    assert_eq!(hint.mark.as_ref().map(NativeMark::as_str), Some("tu_1"));
    // The fake CLI scripts for the host's own tests answer what the driver sends.
    for (name, last) in [
        ("codex-20-fork.jsonl", "019a7c10-0000-7000-8000-00000000b001"),
        ("codex-21-fork-unknown-turn.jsonl", "019a7c10-0000-7000-8000-00000000dead"),
    ] {
        let entries: Vec<Value> = String::from_utf8(fixture(name))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let fork = entries.iter().find(|e| e["msg"]["method"] == "thread/fork").unwrap();
        assert_eq!(
            fork["msg"]["params"],
            codex::fork_params("019a7c10-0000-7000-8000-00000000a001", Some(last), "/work", Mode::Ask),
            "{name}"
        );
    }
}
