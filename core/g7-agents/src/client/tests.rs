// SPDX-License-Identifier: MPL-2.0

use super::*;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use tokio::io::AsyncBufReadExt;
use tokio::net::UnixListener;

fn private_tempdir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

#[test]
fn private_dir_check() {
    let dir = private_tempdir();
    assert!(check_private_dir(dir.path()).unwrap());
    assert!(!check_private_dir(&dir.path().join("missing")).unwrap());
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(check_private_dir(dir.path()), Err(ClientError::Insecure(_))));
    let nested = private_tempdir();
    let sub = nested.path().join("a/b");
    ensure_private_dir(&sub).unwrap();
    assert_eq!(std::fs::metadata(&sub).unwrap().permissions().mode() & 0o777, 0o700);
}

#[tokio::test]
async fn async_client_matches_replies_and_passes_events() {
    let dir = private_tempdir();
    let path = dir.path().join("host.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut lines = tokio::io::BufReader::new(read).lines();
        let hello: Request = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(hello.method, "hello");
        assert_eq!(hello.params["client"], "test");
        let reply = format!(
            "{{\"event\":\"ui.open\",\"params\":{{\"thread_id\":\"ab\"}}}}\n{{\"id\":{},\"result\":{{\"version\":1,\"host_version\":\"x\",\"pid\":3}}}}\n",
            hello.id
        );
        write.write_all(reply.as_bytes()).await.unwrap();
        let req: Request = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(req.method, "folders.remove");
        let reply = format!(
            "{{\"id\":999,\"result\":{{}}}}\n{{\"id\":{},\"error\":{{\"code\":\"NOT_FOUND\",\"message\":\"no\"}}}}\n",
            req.id
        );
        write.write_all(reply.as_bytes()).await.unwrap();
        let req: Request = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        let reply = format!("{{\"id\":{},\"result\":{{\"folders\":[]}}}}\n", req.id);
        write.write_all(reply.as_bytes()).await.unwrap();
    });
    let (client, mut events) = Client::connect(&path, HelloParams::new(ClientKind::Test, &[])).await.unwrap();
    assert_eq!(client.host().pid, 3);
    let err = client.folders_remove("f000000000000".into()).await.unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));
    assert!(client.folders_list().await.unwrap().is_empty());
    assert_eq!(events.recv().await, Some(Event::UiOpen(ThreadIdParams { thread_id: "ab".into() })));
    server.await.unwrap();
    // The host is gone: calls fail as closed and the events end.
    assert!(events.recv().await.is_none());
    assert!(matches!(client.folders_list().await, Err(ClientError::Closed | ClientError::Io(_))));
}

#[test]
fn blocking_client_keeps_events_seen_while_waiting() {
    let dir = private_tempdir();
    let path = dir.path().join("host.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        use std::io::BufRead;
        let (stream, _) = listener.accept().unwrap();
        let mut write = stream.try_clone().unwrap();
        let mut lines = std::io::BufReader::new(stream).lines();
        for n in 0..2 {
            let req: Request = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
            let result =
                if n == 0 { r#"{"version":1,"host_version":"x","pid":3}"# } else { r#"{"agents":[]}"# };
            let reply = format!(
                "{{\"event\":\"thread.removed\",\"params\":{{\"thread_id\":\"a{n}\"}}}}\n{{\"id\":{},\"result\":{result}}}\n",
                req.id
            );
            write.write_all(reply.as_bytes()).unwrap();
        }
    });
    let mut client = BlockingClient::connect(&path, HelloParams::new(ClientKind::Test, &[])).unwrap();
    assert!(client.agents_list(false).unwrap().is_empty());
    server.join().unwrap();
    let first = client.next_event(Some(Duration::from_secs(1))).unwrap().unwrap();
    assert_eq!(first.thread_id(), Some("a0"));
    let second = client.next_event(Some(Duration::from_secs(1))).unwrap().unwrap();
    assert_eq!(second.thread_id(), Some("a1"));
    assert!(matches!(client.next_event(Some(Duration::from_millis(50))), Err(ClientError::Closed)));
}

#[tokio::test]
async fn a_full_size_export_reaches_the_client() {
    let dir = private_tempdir();
    let path = dir.path().join("host.sock");
    let listener = UnixListener::bind(&path).unwrap();
    // The longest a reply gets: every byte of the text escaped.
    let text = "\"".repeat(MAX_EXPORT);
    let sent = text.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut lines = tokio::io::BufReader::new(read).lines();
        let hello: Request = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        let reply = format!(
            "{{\"id\":{},\"result\":{{\"version\":1,\"host_version\":\"x\",\"pid\":3}}}}\n",
            hello.id
        );
        write.write_all(reply.as_bytes()).await.unwrap();
        let req: Request = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(req.method, "thread.export");
        let result =
            ThreadExportResult { text: sent, truncated: false, file_name: "claude-x-1970-01-01.md".into() };
        let line = serde_json::json!({ "id": req.id, "result": result }).to_string();
        assert!(line.len() > MAX_LINE && line.len() <= MAX_REPLY_LINE, "{}", line.len());
        write.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        let _ = lines.next_line().await;
    });
    let (client, _events) = Client::connect(&path, HelloParams::new(ClientKind::Test, &[])).await.unwrap();
    let export = client
        .thread_export(ThreadExportParams {
            thread_id: Some("0123456789abcdef0123456789abcdef".into()),
            session_id: None,
            format: ExportFormat::Markdown,
        })
        .await
        .unwrap();
    assert_eq!(export.text, text);
    drop(client);
    server.await.unwrap();
}

#[test]
fn versions_compare_by_their_numbers() {
    assert!(is_older("0.1.13", "0.1.14"));
    assert!(is_older("0.1.9", "0.1.10"), "numbers, not text");
    assert!(is_older("0.1", "0.1.1"));
    assert!(is_older("0.1.14-rc1", "0.1.15"));
    assert!(!is_older("0.1.14", "0.1.14"));
    assert!(!is_older("0.1.14", "0.1.14+build5"));
    assert!(!is_older("0.2.0", "0.1.99"));
    assert!(!is_older("test", "0.1.14"), "a version that can't be read is never older");
    assert!(!is_older("", "0.1.14"));
    assert!(!is_older("0.1.13", "x"));
}

/// A fake `/proc/<pid>` with its `stat` (`state`, `start`) and `exe`.
fn fake_proc(root: &Path, pid: u32, state: &str, start: u64, exe: &str) {
    let dir = root.join(pid.to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let stat =
        format!("{pid} (g7 (agents)) {state} 1 {pid} {pid} 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {start} 1000 1 0");
    std::fs::write(dir.join("stat"), stat).unwrap();
    std::os::unix::fs::symlink(exe, dir.join("exe")).unwrap();
}

#[test]
fn a_host_process_is_a_live_g7_agents_and_an_upgrade_shows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fake_proc(root, 10, "S", 4242, "/usr/lib/g7link/g7-agents");
    fake_proc(root, 11, "S", 4343, "/usr/lib/g7link/g7-agents (deleted)");
    fake_proc(root, 12, "S", 1, "/usr/bin/sleep");
    fake_proc(root, 13, "Z", 1, "/usr/lib/g7link/g7-agents");
    let current = HostProcess::read(root, 10).unwrap();
    assert_eq!((current.pid(), current.start_ticks), (10, 4242), "a ')' in the name doesn't shift fields");
    assert!(!current.exe_replaced());
    assert!(HostProcess::read(root, 11).unwrap().exe_replaced());
    assert_eq!(HostProcess::read(root, 12), None, "another program is never taken for the host");
    assert_eq!(HostProcess::read(root, 13), None, "nor a process that has exited");
    assert_eq!(HostProcess::read(root, 14), None);
    assert_eq!(HostProcess::read(root, 0), None);
}

/// A process whose program is called `g7-agents` (a copy of `sh`
/// waiting on stdin), to signal for real.
fn standin(dir: &Path) -> (std::process::Child, std::process::ChildStdin) {
    let sh = std::fs::canonicalize("/bin/sh").unwrap();
    let exe = dir.join("g7-agents");
    std::fs::copy(&sh, &exe).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Another test forking while the copy was open for writing leaves
    // that child holding it until it execs: "text file busy" for a moment.
    let mut tries = 0;
    let mut child = loop {
        match Command::new(&exe).args(["-c", "read line"]).stdin(Stdio::piped()).spawn() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            other => break other.unwrap(),
        }
    };
    let stdin = child.stdin.take().unwrap();
    (child, stdin)
}

async fn read_live(pid: u32) -> HostProcess {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(process) = HostProcess::read(Path::new(PROC), pid) {
            return process;
        }
        assert!(Instant::now() < deadline, "the stand-in host didn't start");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn only_the_process_read_at_connect_is_stopped() {
    use std::os::unix::process::ExitStatusExt;
    let dir = private_tempdir();
    let (mut child, _stdin) = standin(dir.path());
    let process = read_live(child.id()).await;
    assert!(!process.exe_replaced());
    // Another process with the same pid would have started at another time.
    let reused = HostProcess { start_ticks: process.start_ticks + 1, ..process.clone() };
    assert!(matches!(reused.terminate(Path::new(PROC)), Err(ClientError::NotStopped)));
    assert!(child.try_wait().unwrap().is_none(), "nothing was signalled");
    process.terminate(Path::new(PROC)).unwrap();
    assert!(process.exited(Path::new(PROC), Duration::from_secs(5)).await, "a zombie counts as gone");
    assert_eq!(child.wait().unwrap().signal(), Some(15));
}

#[tokio::test]
async fn a_replaced_program_shows_on_its_process() {
    let dir = private_tempdir();
    let (mut child, _stdin) = standin(dir.path());
    read_live(child.id()).await;
    std::fs::remove_file(dir.path().join("g7-agents")).unwrap();
    let process = read_live(child.id()).await;
    assert!(process.exe_replaced());
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn unknown_methods_are_told_apart() {
    let old = ClientError::Remote(RpcError::new(ErrorCode::BadRequest, UNKNOWN_METHOD));
    assert!(old.is_unknown_method());
    let shape = ClientError::Remote(RpcError::new(ErrorCode::BadRequest, "bad thread list"));
    assert!(!shape.is_unknown_method());
    assert!(!ClientError::Closed.is_unknown_method());
}

#[test]
fn a_world_readable_socket_dir_is_refused() {
    let dir = private_tempdir();
    let open = dir.path().join("open");
    std::fs::create_dir(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    let err = BlockingClient::connect(&open.join("host.sock"), hello_params(ClientKind::Test)).unwrap_err();
    assert!(matches!(err, ClientError::Insecure(_)));
}
