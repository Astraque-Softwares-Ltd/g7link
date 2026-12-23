// SPDX-License-Identifier: MPL-2.0
//! Turns of both agents: streamed, asked about, stopped and resumed.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_streams_a_turn_to_done() {
    let host = TestHost::start(Options::default()).await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let agents = client.agents_list(false).await.unwrap();
    assert_eq!(agents.iter().map(|a| a.id).collect::<Vec<_>>(), [AgentId::Claude, AgentId::Codex]);
    assert!(agents.iter().all(|a| a.ready()), "{agents:?}");
    assert_eq!(agents[0].plan.as_deref(), Some("max"));
    let thread = client.thread_start(start(AgentId::Claude, &folder, "List the files here.")).await.unwrap();
    assert_eq!(thread.state, State::Working);
    assert_eq!(thread.title, "List the files here.");
    let seen = until_done(&mut events, &thread.id).await;
    let done = done_of(&seen);
    assert_eq!(done.outcome, Outcome::Done);
    assert_eq!(done.summary, "There's one file here, `README.md`, plus the `.git` folder.");

    let streamed: String = seen
        .iter()
        .filter_map(|e| if let Event::ThreadDelta(d) = e { Some(d.text.as_str()) } else { None })
        .collect();
    assert_eq!(streamed, done.summary, "the deltas spell the message");
    let tools = tool_items(&seen);
    assert_eq!(tools.len(), 2, "the step starts and ends");
    assert_eq!((tools[0].rev, tools[0].tool.as_ref().unwrap().status), (0, ToolStatus::Running));
    assert_eq!((tools[1].rev, tools[1].tool.as_ref().unwrap().status), (1, ToolStatus::Ok));
    // thread.state with the new state comes before thread.done.
    let state_pos = seen
        .iter()
        .rposition(|e| matches!(e, Event::ThreadState(s) if s.thread.state == State::Done))
        .unwrap();
    assert!(state_pos < seen.len() - 1);

    let read = client
        .thread_read(ThreadReadParams { thread_id: thread.id.clone(), ..Default::default() })
        .await
        .unwrap();
    let kinds: Vec<_> = read.items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [ItemKind::User, ItemKind::Tool, ItemKind::Assistant]);
    assert_eq!(read.items[1].tool.as_ref().unwrap().output.as_deref(), Some(".git\nREADME.md"));
    assert!(!read.more_before);
    assert_eq!(read.thread.state, State::Done);
    let older = client
        .thread_read(ThreadReadParams {
            thread_id: thread.id.clone(),
            before_seq: Some(3),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(older.items.iter().map(|i| i.seq).collect::<Vec<_>>(), [2]);
    assert!(older.more_before);

    let terminal = client.thread_terminal_command(thread.id.clone()).await.unwrap();
    assert_eq!(terminal.argv[..2], ["claude", "--resume"]);
    assert_eq!(Some(terminal.argv[2].clone()), read.thread.native_id);
    assert_eq!(terminal.cwd, std::fs::canonicalize(&host.work).unwrap().to_string_lossy());
    let log = host.log();
    assert!(log.contains("--session-id"), "{log}");
    assert!(log.contains("--mcp-config") && log.contains("--permission-prompt-tool mcp__g7__approve"));
    assert!(!log.contains("--strict-mcp-config"), "the folder uses the user's MCP servers by default");
    assert!(!log.contains("--bare"));

    let listed = client.threads_list(None, None).await.unwrap();
    assert_eq!(listed[0].id, thread.id);
    client.thread_delete(thread.id.clone()).await.unwrap();
    next(&mut events, "thread.removed", |e| matches!(e, Event::ThreadRemoved(_))).await;
    assert!(client.threads_list(None, None).await.unwrap().is_empty());
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_asks_through_the_bridge_and_the_user_allows() {
    let host =
        TestHost::start(Options { claude: Some("claude-02-followup-approve.jsonl"), ..Default::default() })
            .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let thread = client.thread_start(start(AgentId::Claude, &folder, "List the files here.")).await.unwrap();
    let first = until_done(&mut events, &thread.id).await;
    assert_eq!(done_of(&first).outcome, Outcome::Done);
    client
        .thread_send(thread.id.clone(), "Create hello.txt containing exactly: hi".into(), Origin::launcher())
        .await
        .unwrap();
    // While it works a message waits its turn; while it waits on a request, BUSY.
    let again = ThreadSendParams::new(thread.id.clone(), "again".into(), Origin::launcher());
    match client.thread_send_with(again).await {
        Ok(sent) => {
            let queued = sent.queued.expect("it waits its turn");
            let remove = QueueItemParams { thread_id: thread.id.clone(), id: queued.id, by: None };
            client.queue_remove(remove).await.unwrap();
        }
        Err(e) => assert_eq!(e.code(), Some(ErrorCode::Busy)),
    }
    let mut seen = Vec::new();
    let asked = loop {
        let event = next(&mut events, "approval", |_| true).await;
        if let Event::ApprovalRequested(a) = &event {
            break a.approval.clone();
        }
        seen.push(event);
    };
    assert_eq!(asked.kind, ApprovalKind::Edit);
    assert_eq!(asked.title, "Write /work/hello.txt", "the capture ran in /work, outside the test folder");
    assert_eq!(asked.diff.as_deref(), Some("+hi"));
    assert!(asked.can_allow_thread);
    // The step was shown before its approval.
    assert!(tool_items(&seen).iter().any(|i| i.id == "toolu_019665aUVn5LSZP1U45iVqz1"));
    let waiting = client.threads_list(None, None).await.unwrap();
    assert_eq!((waiting[0].state, waiting[0].pending), (State::Waiting, 1));
    let read = client
        .thread_read(ThreadReadParams { thread_id: thread.id.clone(), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(read.pending.len(), 1);
    client.approval_answer(asked.token.clone(), Decision::Allow, Origin::launcher()).await.unwrap();
    let rest = until_done(&mut events, &thread.id).await;
    assert!(rest.iter().any(|e| matches!(e, Event::ApprovalResolved(r)
        if r.token == asked.token && r.outcome == ApprovalOutcome::Allowed && r.by.as_ref().is_some_and(|b| b.kind == OriginKind::Launcher))));
    assert_eq!(done_of(&rest).outcome, Outcome::Done);
    assert!(tool_items(&rest).iter().any(|i| i.tool.as_ref().unwrap().status == ToolStatus::Ok));
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_denied_and_the_race_for_an_answer() {
    let host =
        TestHost::start(Options { claude: Some("claude-03-resume-deny.jsonl"), ..Default::default() }).await;
    let (client, mut events) = host.subscribed().await;
    let (other, _other_events) = host.client(ClientKind::Link).await;
    let folder = host.folder(&client).await;
    let thread = client.thread_start(start(AgentId::Claude, &folder, "Run: touch denied.txt")).await.unwrap();
    let asked = approval(&mut events).await;
    assert_eq!(asked.kind, ApprovalKind::Command);
    assert_eq!(asked.command.as_deref(), Some("touch denied.txt"));
    let phone = Origin::phone("abc", "Pixel");
    let refused =
        other.approval_answer(asked.token.clone(), Decision::AllowThread, phone.clone()).await.unwrap_err();
    assert_eq!(refused.code(), Some(ErrorCode::Denied));
    let (a, b) = tokio::join!(
        client.approval_answer(asked.token.clone(), Decision::Deny, Origin::launcher()),
        other.approval_answer(asked.token.clone(), Decision::Allow, phone),
    );
    let results = [a, b];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    let loser = results.iter().find_map(|r| r.as_ref().err()).unwrap();
    assert_eq!(loser.code(), Some(ErrorCode::AlreadyAnswered));
    let rest = until_done(&mut events, &thread.id).await;
    // The fixture's Claude reports the step denied whichever answer won.
    assert!(tool_items(&rest).iter().any(|i| i.tool.as_ref().unwrap().status == ToolStatus::Denied));
    assert_eq!(done_of(&rest).outcome, Outcome::Done);
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_interrupted_while_waiting() {
    let host = TestHost::start(Options {
        claude: Some("claude-05-interrupt-while-waiting.jsonl"),
        ..Default::default()
    })
    .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let thread = client.thread_start(start(AgentId::Claude, &folder, "Run: touch held.txt")).await.unwrap();
    let asked = approval(&mut events).await;
    client.thread_interrupt(thread.id.clone()).await.unwrap();
    let rest = until_done(&mut events, &thread.id).await;
    assert!(rest.iter().any(|e| matches!(e, Event::ApprovalResolved(r)
        if r.token == asked.token && r.outcome == ApprovalOutcome::Cancelled)));
    assert_eq!(done_of(&rest).outcome, Outcome::Interrupted);
    let answer = client.approval_answer(asked.token, Decision::Allow, Origin::launcher()).await.unwrap_err();
    assert_eq!(answer.code(), Some(ErrorCode::AlreadyAnswered));
    // Interrupting a thread that isn't running is fine.
    client.thread_interrupt(thread.id.clone()).await.unwrap();
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_asks_before_a_command_and_finishes() {
    let host = TestHost::start(Options::default()).await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let thread =
        client.thread_start(start(AgentId::Codex, &folder, "Create hello.txt, then run ls")).await.unwrap();
    let asked = approval(&mut events).await;
    assert_eq!(asked.kind, ApprovalKind::Command);
    assert_eq!(asked.command.as_deref(), Some("printf 'hi.' > hello.txt\nls"));
    client.approval_answer(asked.token, Decision::Allow, Origin::launcher()).await.unwrap();
    let rest = until_done(&mut events, &thread.id).await;
    let done = done_of(&rest);
    assert_eq!(done.outcome, Outcome::Done);
    assert!(done.summary.starts_with("Created `hello.txt` containing exactly `hi.`"));
    let read = client
        .thread_read(ThreadReadParams { thread_id: thread.id.clone(), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(read.thread.native_id.as_deref(), Some("01a1f093-66a5-7131-8017-6c07427593eb"));
    let terminal = client.thread_terminal_command(thread.id).await.unwrap();
    assert_eq!(terminal.argv, ["codex", "resume", "01a1f093-66a5-7131-8017-6c07427593eb"]);
    assert!(host.log().contains("decision accept"));
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_decline_and_interrupt() {
    let host = TestHost::start(Options {
        codex: Some("codex-02-resume-filechange-decline.jsonl"),
        ..Default::default()
    })
    .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let thread = client.thread_start(start(AgentId::Codex, &folder, "Create notes.txt")).await.unwrap();
    let asked = approval(&mut events).await;
    assert_eq!(asked.kind, ApprovalKind::Edit);
    assert_eq!(asked.path.as_deref(), Some("/work/notes.txt"));
    assert_eq!(
        asked.diff.as_deref(),
        Some(
            "diff --git a//work/notes.txt b//work/notes.txt\n--- /dev/null\n+++ b//work/notes.txt\n@@ -0,0 +1,1 @@\n+a"
        )
    );
    client.approval_answer(asked.token, Decision::Deny, Origin::launcher()).await.unwrap();
    let rest = until_done(&mut events, &thread.id).await;
    assert!(tool_items(&rest).iter().any(|i| i.tool.as_ref().unwrap().status == ToolStatus::Denied));
    assert!(host.log().contains("decision decline"));
    host.stop().await;

    let host = TestHost::start(Options {
        codex: Some("codex-03-resume-interrupt-while-waiting.jsonl"),
        ..Default::default()
    })
    .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let thread = client.thread_start(start(AgentId::Codex, &folder, "Run: touch held.txt")).await.unwrap();
    let asked = approval(&mut events).await;
    client.thread_interrupt(thread.id.clone()).await.unwrap();
    let rest = until_done(&mut events, &thread.id).await;
    assert_eq!(done_of(&rest).outcome, Outcome::Interrupted);
    assert!(rest.iter().any(|e| matches!(e, Event::ApprovalResolved(r) if r.token == asked.token && r.outcome == ApprovalOutcome::Cancelled)));
    // The step that never ran shows as denied, not still running.
    assert!(
        tool_items(&rest).iter().any(|i| i.rev == 1 && i.tool.as_ref().unwrap().status == ToolStatus::Denied)
    );
    assert!(host.log().contains("method turn/interrupt"));
    host.stop().await;
}

/// The thread's tool steps as the events last showed them, by key.
fn last_tools(events: &[Event]) -> std::collections::HashMap<String, Item> {
    tool_items(events).into_iter().map(|i| (i.id.clone(), i.clone())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_works_in_full_and_auto_and_each_cli_is_told_so() {
    let host =
        TestHost::start(Options { claude: Some("claude-02-followup-approve.jsonl"), ..Default::default() })
            .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let phone = Origin::phone("abc", "Pixel");
    let in_full = |agent, prompt: &str| ThreadStartParams {
        mode: Mode::Full,
        origin: phone.clone(),
        ..start(agent, &folder, prompt)
    };
    let asked = |events: &[Event]| events.iter().any(|e| matches!(e, Event::ApprovalRequested(_)));

    // Claude, Bypass permissions: the write its capture asked about runs unasked.
    let thread = client.thread_start(in_full(AgentId::Claude, "List the files here.")).await.unwrap();
    assert_eq!(thread.mode, Mode::Full);
    let mut seen = until_done(&mut events, &thread.id).await;
    client
        .thread_send(thread.id.clone(), "Create hello.txt containing exactly: hi".into(), phone.clone())
        .await
        .unwrap();
    seen.extend(until_done(&mut events, &thread.id).await);
    assert!(!asked(&seen), "nothing reached the dock");
    let write = &last_tools(&seen)["toolu_019665aUVn5LSZP1U45iVqz1"];
    assert_eq!(write.tool.as_ref().unwrap().status, ToolStatus::Ok);
    let log = host.log();
    assert!(
        log.lines().any(|l| l.starts_with("args -p") && l.contains("--permission-mode bypassPermissions"))
    );
    assert!(!log.contains("allow-dangerously"), "{log}");
    assert!(log.lines().any(|l| l == "settled Write"), "{log}");

    // Codex, Full access: never asks, full access, the user's reviewer.
    let thread = client.thread_start(in_full(AgentId::Codex, "Create hello.txt, then run ls")).await.unwrap();
    let first = until_done(&mut events, &thread.id).await;
    assert!(!asked(&first));
    assert_eq!(done_of(&first).outcome, Outcome::Done);
    assert!(host.log().lines().any(|l| l == "permissions thread/start never danger-full-access user"));
    let remembered = |client: &Client, agent| {
        let client = client.clone();
        async move { client.folders_list().await.unwrap()[0].last_mode(agent) }
    };
    assert_eq!(remembered(&client, AgentId::Claude).await, Some(Mode::Full), "the folder remembers it");
    assert_eq!(remembered(&client, AgentId::Codex).await, Some(Mode::Full));

    // Between turns the phone moves it to "Approve for me": the resume says
    // so, reviewer and all, and the review lands on the step it names.
    let configure = ThreadConfigureParams {
        thread_id: thread.id.clone(),
        mode: Some(Mode::Auto),
        by: Some(phone.clone()),
        ..Default::default()
    };
    assert_eq!(client.thread_configure(configure).await.unwrap().mode, Mode::Auto);
    client.thread_send(thread.id.clone(), "Again.".into(), phone.clone()).await.unwrap();
    let second = until_done(&mut events, &thread.id).await;
    assert!(!asked(&second));
    let log = host.log();
    assert!(
        log.lines().any(|l| l == "permissions thread/resume on-request workspace-write auto_review"),
        "{log}"
    );
    let step = &last_tools(&second)["exec-752af8af-7490-447e-a5d0-2a11d897c800"];
    let review = step.tool.as_ref().unwrap().review.as_ref().expect("the reviewer's decision");
    assert_eq!((review.status, review.risk.as_deref()), (ReviewStatus::Approved, Some("low")));
    assert_eq!(remembered(&client, AgentId::Codex).await, Some(Mode::Auto));
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_resumes_after_its_process_idled_out() {
    let host = TestHost::start(Options {
        claude_resume: Some("claude-01-list.jsonl"),
        agent_idle: Some(Duration::from_millis(300)),
        ..Default::default()
    })
    .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    let thread = client.thread_start(start(AgentId::Claude, &folder, "List the files here.")).await.unwrap();
    until_done(&mut events, &thread.id).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    client.thread_send(thread.id.clone(), "Again.".into(), Origin::cli()).await.unwrap();
    let rest = until_done(&mut events, &thread.id).await;
    assert_eq!(done_of(&rest).outcome, Outcome::Done);
    let native = client.threads_list(None, None).await.unwrap()[0].native_id.clone().unwrap();
    let log = host.log();
    let runs: Vec<&str> = log.lines().filter(|l| l.starts_with("args -p")).collect();
    assert_eq!(runs.len(), 2, "{log}");
    assert!(runs[0].contains(&format!("--session-id {native}")));
    assert!(runs[1].contains(&format!("--resume {native}")));

    // Codex: the second process resumes the thread instead of starting one.
    let thread = client.thread_start(start(AgentId::Codex, &folder, "Create hello.txt")).await.unwrap();
    let asked = approval(&mut events).await;
    client.approval_answer(asked.token, Decision::Allow, Origin::launcher()).await.unwrap();
    until_done(&mut events, &thread.id).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    client.thread_send(thread.id.clone(), "Again.".into(), Origin::cli()).await.unwrap();
    let asked = approval(&mut events).await;
    client.approval_answer(asked.token, Decision::Allow, Origin::launcher()).await.unwrap();
    until_done(&mut events, &thread.id).await;
    let log = host.log();
    assert_eq!(log.lines().filter(|l| *l == "method thread/start").count(), 1, "{log}");
    assert_eq!(log.lines().filter(|l| *l == "method thread/resume").count(), 1, "{log}");
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limits_on_starting() {
    let host = TestHost::start(Options {
        claude: Some("claude-05-interrupt-while-waiting.jsonl"),
        codex: Some("codex-03-resume-interrupt-while-waiting.jsonl"),
        ..Default::default()
    })
    .await;
    let (client, mut events) = host.subscribed().await;
    let folder = host.folder(&client).await;
    // Codex has no "accept edits", whoever asks.
    let phone = ThreadStartParams {
        mode: Mode::AcceptEdits,
        origin: Origin::phone("abc", "Pixel"),
        ..start(AgentId::Codex, &folder, "x")
    };
    assert_eq!(client.thread_start(phone).await.unwrap_err().code(), Some(ErrorCode::Unavailable));
    let empty = start(AgentId::Claude, &folder, "");
    assert_eq!(client.thread_start(empty).await.unwrap_err().code(), Some(ErrorCode::BadRequest));
    let missing =
        ThreadStartParams { folder_id: "f000000000000".into(), ..start(AgentId::Claude, &folder, "x") };
    assert_eq!(client.thread_start(missing).await.unwrap_err().code(), Some(ErrorCode::NotFound));

    let mut ids = Vec::new();
    for _ in 0..MAX_RUNNING_PER_AGENT {
        ids.push(
            client.thread_start(start(AgentId::Claude, &folder, "Run: touch held.txt")).await.unwrap().id,
        );
    }
    let per_agent = client.thread_start(start(AgentId::Claude, &folder, "x")).await.unwrap_err();
    assert_eq!(per_agent.code(), Some(ErrorCode::Busy));
    let ClientError::Remote(e) = &per_agent else { panic!() };
    assert!(
        e.message.ends_with("is already running 3 Claude threads. Stop one to start another."),
        "{}",
        e.message
    );
    ids.push(client.thread_start(start(AgentId::Codex, &folder, "Run: touch held.txt")).await.unwrap().id);
    let total = client.thread_start(start(AgentId::Codex, &folder, "x")).await.unwrap_err();
    let ClientError::Remote(e) = &total else { panic!() };
    assert_eq!(e.code, ErrorCode::Busy);
    assert!(e.message.ends_with("is already running 4 threads. Stop one to start another."), "{}", e.message);
    for _ in 0..ids.len() {
        approval(&mut events).await;
    }
    for id in &ids {
        client.thread_interrupt(id.clone()).await.unwrap();
    }
    let mut done = std::collections::HashSet::new();
    while done.len() < ids.len() {
        if let Event::ThreadDone(d) =
            next(&mut events, "thread.done", |e| matches!(e, Event::ThreadDone(_))).await
        {
            assert_eq!(d.outcome, Outcome::Interrupted);
            done.insert(d.thread_id);
        }
    }
    host.stop().await;
}
