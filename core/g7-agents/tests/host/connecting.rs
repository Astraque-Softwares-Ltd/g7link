// SPDX-License-Identifier: MPL-2.0
//! The hello, folders, and one host at a time.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hello_comes_first() {
    let host = TestHost::start(Options::default()).await;
    let mut raw = BufReader::new(UnixStream::connect(&host.socket).await.unwrap());
    raw.get_mut().write_all(b"{\"id\":7,\"method\":\"folders.list\",\"params\":{}}\n").await.unwrap();
    let reply = raw_line(&mut raw).await.unwrap();
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["error"]["code"], "BAD_REQUEST");
    assert!(raw_line(&mut raw).await.is_none(), "closed after a request before hello");

    let err =
        Client::connect(&host.socket, HelloParams { version: 2, ..HelloParams::new(ClientKind::Test, &[]) })
            .await
            .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::UnsupportedVersion));
    let err = Client::connect(
        &host.socket,
        HelloParams { bridge_token: Some("ab".repeat(16)), ..HelloParams::new(ClientKind::Bridge, &[]) },
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Denied));

    // A line over the limit closes the connection.
    let (client, _events) = host.client(ClientKind::Test).await;
    assert_eq!(client.host().version, 1);
    let mut raw = BufReader::new(UnixStream::connect(&host.socket).await.unwrap());
    raw.get_mut()
        .write_all(b"{\"id\":1,\"method\":\"hello\",\"params\":{\"client\":\"test\",\"version\":1}}\n")
        .await
        .unwrap();
    assert_eq!(raw_line(&mut raw).await.unwrap()["result"]["version"], 1);
    let long = format!(
        "{{\"id\":2,\"method\":\"folders.list\",\"params\":{{\"x\":\"{}\"}}}}\n",
        "a".repeat(MAX_LINE)
    );
    let _ = raw.get_mut().write_all(long.as_bytes()).await;
    assert!(raw_line(&mut raw).await.is_none());
    // An unknown method is refused but keeps the connection.
    let err = client.call_value("nope", json!({}), Some(WAIT)).await.unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::BadRequest));
    assert!(client.folders_list().await.unwrap().is_empty());
    assert_eq!(host.stop().await, Served::Stopped);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn folders_add_list_remove() {
    let host = TestHost::start(Options::default()).await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    assert!(is_valid_folder_id(&folder.id));
    assert_eq!(folder.label, "work");
    assert!(matches!(next(&mut events, "folders.changed", |e| matches!(e, Event::FoldersChanged(_))).await,
        Event::FoldersChanged(f) if f.folders.len() == 1));
    // The same folder by another spelling is the same folder.
    let again = client.folders_add(format!("{}/../work", host.work.display()), None).await.unwrap();
    assert_eq!(again.id, folder.id);
    let file = host.work.join("file.txt");
    std::fs::write(&file, "x").unwrap();
    for bad in [
        "relative/path".to_owned(),
        "/".to_owned(),
        host.work.join("missing").display().to_string(),
        file.display().to_string(),
    ] {
        let err = client.folders_add(bad.clone(), None).await.unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadRequest), "{bad}");
    }
    let listed = client.folders_list().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].exists);
    client.folders_remove(folder.id.clone()).await.unwrap();
    assert_eq!(client.folders_remove(folder.id).await.unwrap_err().code(), Some(ErrorCode::NotFound));
    assert!(client.folders_list().await.unwrap().is_empty());
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_browses_home_and_adds_a_folder_below_it() {
    let host = TestHost::start(Options::default()).await;
    let (client, _events) = host.client(ClientKind::Link).await;
    let home = host.dir.path().join("home");
    std::fs::create_dir_all(home.join("code/orbit/.git")).unwrap();
    std::fs::create_dir_all(home.join("code/plain")).unwrap();
    std::fs::create_dir_all(home.join(".hidden")).unwrap();
    let names = |r: &PlacesListResult| r.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    // No USER in the test host's environment: Home is the only root.
    let roots = client.places_list(String::new(), None).await.unwrap();
    assert_eq!(names(&roots), ["Home"]);
    let code = client.places_list("Home/code".into(), None).await.unwrap();
    assert_eq!(names(&code), ["orbit", "plain"]);
    assert!(code.entries[0].repo && !code.entries[1].repo);
    assert!(!names(&client.places_list("Home".into(), None).await.unwrap()).contains(&".hidden".to_owned()));

    let phone = Some(Origin::phone("d1", "Pixel"));
    let added = client.folders_add_place("Home/code/orbit".into(), phone.clone()).await.unwrap();
    assert_eq!(added.label, "orbit");
    assert!(added.repo && added.exists && added.used_ms >= added.added_ms);
    let code = client.places_list("Home/code".into(), None).await.unwrap();
    assert_eq!(code.entries[0].folder_id.as_deref(), Some(added.id.as_str()));
    // The same place again, or by its path from the PC, is the same folder.
    assert_eq!(client.folders_add_place("Home/code/orbit".into(), phone.clone()).await.unwrap().id, added.id);
    let by_path = home.join("code/orbit").to_string_lossy().into_owned();
    assert_eq!(client.folders_add(by_path, None).await.unwrap().id, added.id);
    for (place, code) in [
        ("Home", ErrorCode::Denied),
        ("Home/../work", ErrorCode::BadRequest),
        ("Home/.hidden", ErrorCode::BadRequest),
        ("Home/missing", ErrorCode::NotFound),
        ("Elsewhere/code", ErrorCode::NotFound),
    ] {
        let err = client.folders_add_place(place.into(), phone.clone()).await.unwrap_err();
        assert_eq!(err.code(), Some(code), "{place}");
    }
    let listed = client.folders_list().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].repo);
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_host_exits_and_a_restart_interrupts_running_threads() {
    let host = TestHost::start(Options::default()).await;
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_g7-agents"))
        .arg("serve")
        .env("G7_AGENTS_SOCKET", &host.socket)
        .env("XDG_DATA_HOME", host.dir.path().join("data"))
        .env("XDG_STATE_HOME", host.dir.path().join("state"))
        .env("G7_AGENTS_NO_NOTIFY", "1")
        .status()
        .unwrap();
    assert!(status.success());
    let (client, _events) = host.client(ClientKind::Test).await;
    assert!(client.folders_list().await.is_ok(), "the first host still serves");
    drop(client);
    let dir_path = host.dir.path().to_owned();
    let opts = Options { claude: Some("claude-01-list.jsonl"), ..Default::default() };
    // Stop without deleting the directory, then plant a thread that was running.
    let mut host = host;
    let _ = host.stop.take().unwrap().send(());
    host.task.take().unwrap().await.unwrap().unwrap();
    forget_database(&dir_path);
    let id = "c".repeat(32);
    let thread_dir = dir_path.join("data/g7-agents/threads").join(&id);
    std::fs::create_dir_all(&thread_dir).unwrap();
    let meta = json!({"version": 1, "next_seq": 2, "thread": {
        "id": id, "agent": "claude", "folder_id": "f000000000001", "folder_label": "w", "title": "t",
        "state": "waiting", "mode": "supervised", "origin": {"kind": "launcher"},
        "created_ms": 1, "updated_ms": 1, "last_seq": 1, "pending": 1}});
    std::fs::write(thread_dir.join("meta.json"), meta.to_string()).unwrap();
    std::fs::write(dir_path.join("data/g7-agents/threads/not-hex"), "x").unwrap();
    let log = dir_path.join("cli.log");
    let config = TestHost::config(&dir_path, &opts, &log);
    let socket = config.socket.clone();
    let (stop, stopped) = oneshot::channel::<()>();
    let mut task = tokio::spawn(host::serve(config, async move {
        let _ = stopped.await;
    }));
    wait_for(&socket, &mut task).await;
    let (client, _events) = Client::connect(&socket, HelloParams::new(ClientKind::Test, &[])).await.unwrap();
    let threads = client.threads_list(None, None).await.unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!((threads[0].state, threads[0].pending), (State::Interrupted, 0));
    let read =
        client.thread_read(ThreadReadParams { thread_id: id.clone(), ..Default::default() }).await.unwrap();
    assert_eq!(read.items.last().unwrap().text.as_deref(), Some("Stopped: the agent host restarted."));
    let _ = stop.send(());
    task.await.unwrap().unwrap();
    drop(host.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hello_says_what_the_host_offers() {
    let host = TestHost::start(Options::default()).await;
    let (client, _events) = host.client(ClientKind::Test).await;
    assert_eq!(
        client.host().caps,
        [
            cap::ITEMS2,
            cap::DENY_MESSAGE,
            cap::CONTROL,
            cap::HISTORY,
            cap::UNDO,
            cap::PRESENCE,
            cap::GIT,
            cap::PLACE,
            cap::HANDOFF,
            cap::PHOTO,
            cap::BESIDE,
            cap::SCRIPTS,
            cap::PR_DETAIL,
            cap::MOVE,
            cap::PHONE_USE,
        ]
    );
    let too_many = HelloParams::new(ClientKind::Test, &["x"; MAX_CAPS + 1]);
    let err = Client::connect(&host.socket, too_many).await.unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::BadRequest));
    let (later, _events) = host.subscribed_with(&[cap::ITEMS2, "something-later"]).await;
    assert!(later.folders_list().await.is_ok(), "a cap this host doesn't know is fine");
    host.stop().await;
}
