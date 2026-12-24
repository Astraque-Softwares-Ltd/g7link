// SPDX-License-Identifier: MPL-2.0
use g7link_core::{DeviceKind, Error, NodeEvent, PowerLevel};

use crate::harness::{TestDevice, device, device_with, drain, pair_qr, wait_for, with_timeout};

// ---- Agents (docs/protocol/agents.md) ----

pub(crate) const AGENT_THREAD: &str = "0123456789abcdef0123456789abcdef";
pub(crate) const BUSY_THREAD: &str = "fedcba9876543210fedcba9876543210";
pub(crate) const AGENT_FOLDER: &str = "f0123456789ab";
const AGENT_TOKEN: &str = "aaaabbbbccccddddeeeeffff00001111";
/// A thread whose turn has the agent thinking, with every field added for `agent.items2`.
pub(crate) const THINKING_THREAD: &str = "00001111222233334444555566667777";

pub(crate) fn agent_thread(id: &str, state: &str, from_phone: bool) -> g7link_core::AgentThread {
    g7link_core::AgentThread {
        id: id.into(),
        agent: "claude".into(),
        folder: "g7linux".into(),
        title: "List the files here.".into(),
        state: state.into(),
        mode: "ask".into(),
        from_phone,
        updated: 1_795_000_000_000,
        asks: 0,
        summary: None,
        error: None,
        error_code: None,
        step: None,
        since: None,
        plan: None,
        ..Default::default()
    }
}

pub(crate) fn agent_text(seq: u64, text: &str) -> g7link_core::AgentItem {
    g7link_core::AgentItem {
        seq,
        id: format!("msg_01:{seq}"),
        kind: "assistant".into(),
        when: 1_795_000_000_000,
        text: Some(text.into()),
        truncated: false,
        tool: None,
        ..Default::default()
    }
}

pub(crate) fn agent_catalog() -> g7link_core::AgentCatalog {
    g7link_core::AgentCatalog {
        agents: vec![g7link_core::AgentCatalogAgent {
            id: "claude".into(),
            name: "Claude".into(),
            installed: true,
            signed_in: true,
            login_hint: "claude auth login".into(),
            auth: Some("subscription".into()),
            modes: ["auto", "ask", "accept_edits", "plan", "full"].map(String::from).to_vec(),
            ..Default::default()
        }],
        folders: vec![g7link_core::AgentCatalogFolder {
            id: AGENT_FOLDER.into(),
            label: "g7linux".into(),
            checkpoints: true,
            follow_remote: false,
            modes: vec![g7link_core::AgentFolderMode { agent: "claude".into(), mode: "full".into() }],
            ..Default::default()
        }],
        push: false,
        add_folders: false,
    }
}

fn agent_ask_for(thread: &str) -> g7link_core::AgentAsk {
    g7link_core::AgentAsk {
        token: AGENT_TOKEN.into(),
        thread: thread.into(),
        thread_title: "List the files here.".into(),
        agent: "claude".into(),
        kind: "command".into(),
        title: "Run command".into(),
        command: Some("touch a.txt".into()),
        diff: None,
        path: None,
        reason: None,
        truncated: false,
        expires: 1_795_007_200_000,
        item: None,
        deny_stops: false,
    }
}

pub(crate) fn agent_start(prompt: &str, mode: &str) -> g7link_core::AgentStart {
    g7link_core::AgentStart {
        agent: "claude".into(),
        folder: AGENT_FOLDER.into(),
        prompt: prompt.into(),
        mode: mode.into(),
        ..Default::default()
    }
}

/// A PC with the agent host and its catalog, paired with `phone`.
pub(crate) async fn agents_pc_with(phone: &mut TestDevice) -> TestDevice {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::agent::HOST]).await;
    pc.node.set_agent_catalog(Some(agent_catalog())).await.unwrap();
    pair_qr(&mut pc, phone).await;
    pc
}

/// Turns `agents` on for `phone` and waits for its catalog.
pub(crate) async fn allow_agents(pc: &TestDevice, phone: &mut TestDevice) {
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_device_toggle(phone_id, "agents", true).unwrap();
    wait_for(phone, "agent catalog", |e| match e {
        NodeEvent::AgentCatalog { device, catalog: Some(_), .. } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
}

fn agent_events(dev: &mut TestDevice) -> Vec<g7link_core::AgentEvent> {
    drain(dev)
        .into_iter()
        .filter_map(|e| match e {
            NodeEvent::AgentEvent { event, .. } => Some(*event),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_are_refused_until_the_pc_allows_the_phone() {
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let mut pc = agents_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    assert!(pc.node.device_toggles(phone_id).unwrap().contains(&("agents", false)));
    assert_eq!(phone.node.agent_catalog(pc_id), None, "no catalog while it's off");

    assert!(matches!(phone.node.agent_threads(pc_id).await, Err(Error::Denied)));
    wait_for(&mut pc, "agents prompt", |e| match e {
        NodeEvent::AgentsRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(matches!(phone.node.agent_start(pc_id, agent_start("hi", "ask")).await, Err(Error::Denied)));
    assert!(
        !drain(&mut pc).iter().any(|e| matches!(e, NodeEvent::AgentsRequested { .. })),
        "the prompt shows once"
    );
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty());

    allow_agents(&pc, &mut phone).await;
    let catalog = phone.node.agent_catalog(pc_id).expect("catalog kept");
    assert_eq!(catalog.agents.len(), 1);
    assert_eq!(catalog.agents[0].auth.as_deref(), Some("subscription"));
    assert_eq!(catalog.folders[0].label, "g7linux");
    let claude = &catalog.agents[0];
    assert!(claude.modes.is_empty(), "a phone without agent.control gets no modes");
    assert!(catalog.folders[0].modes.is_empty());
    let threads = with_timeout("threads", phone.node.agent_threads(pc_id)).await.unwrap();
    assert_eq!(threads.len(), 1);

    // The host going away is an empty catalog.
    pc.node.set_agent_catalog(None).await.unwrap();
    wait_for(&mut phone, "empty catalog", |e| match e {
        NodeEvent::AgentCatalog { device, catalog: None, .. } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(phone.node.agent_catalog(pc_id), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_lists_starts_and_follows_a_thread() {
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let pc = agents_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    allow_agents(&pc, &mut phone).await;

    let thread = with_timeout(
        "start",
        // An older phone's word for ask: the PC's host gets today's.
        phone.node.agent_start(pc_id, agent_start("List the files here.", "supervised")),
    )
    .await
    .unwrap();
    assert_eq!(thread.id, AGENT_THREAD);
    let request = pc.platform.agent_requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        request,
        (
            phone_id,
            g7link_core::AgentRequest::Start {
                agent: "claude".into(),
                folder: AGENT_FOLDER.into(),
                prompt: "List the files here.".into(),
                mode: "ask".into(),
                model: None,
                effort: None,
                images: Vec::new(),
                custom_model: false,
                key: None
            }
        )
    );

    with_timeout("watch", phone.node.agent_watch(pc_id, Some(AGENT_THREAD.into()))).await.unwrap();
    let page =
        with_timeout("read", phone.node.agent_read(pc_id, AGENT_THREAD.into(), None, 50)).await.unwrap();
    assert_eq!(page.items.len(), 1);

    // Text streams in, paced and joined, and adds up to what was said.
    let words: Vec<String> = (0..30).map(|i| format!("word{i} ")).collect();
    let mut offset = 0u32;
    for word in &words {
        let event =
            g7link_core::AgentEvent::delta(AGENT_THREAD.into(), 2, "msg_01:2".into(), offset, word.clone());
        pc.node.agent_event(event, Some(phone_id)).await.unwrap();
        offset += word.len() as u32;
    }
    let full: String = words.concat();
    let mut got = String::new();
    let mut deltas = 0;
    while got.len() < full.len() {
        let (at, text) = wait_for(&mut phone, "delta", |e| match e {
            NodeEvent::AgentEvent { event, .. } if event.kind == "delta" => {
                Some((event.offset.unwrap(), event.text.clone().unwrap()))
            }
            _ => None,
        })
        .await;
        assert_eq!(at as usize, got.len(), "no gap");
        got.push_str(&text);
        deltas += 1;
    }
    assert_eq!(got, full);
    assert!(deltas < words.len(), "deltas are joined, not sent one by one ({deltas})");

    pc.node
        .agent_event(g7link_core::AgentEvent::item(AGENT_THREAD.into(), agent_text(2, &full)), None)
        .await
        .unwrap();
    let mut done = agent_thread(AGENT_THREAD, "done", false);
    done.summary = Some("word0".into());
    pc.node
        .agent_event(g7link_core::AgentEvent::done(done, "done", "word0".into()), Some(phone_id))
        .await
        .unwrap();
    let item = wait_for(&mut phone, "item", |e| match e {
        NodeEvent::AgentEvent { event, .. } if event.kind == "item" => event.item.clone(),
        _ => None,
    })
    .await;
    assert_eq!(item.text.as_deref(), Some(full.as_str()));
    let state = wait_for(&mut phone, "done", |e| match e {
        NodeEvent::AgentEvent { event, .. } if event.kind == "done" => event.state.clone(),
        _ => None,
    })
    .await;
    assert!(state.from_phone, "the phone that started it is told so");

    with_timeout("send", phone.node.agent_send(pc_id, AGENT_THREAD.into(), "Go on".into())).await.unwrap();
    with_timeout("cancel", phone.node.agent_cancel(pc_id, AGENT_THREAD.into())).await.unwrap();
    match phone.node.agent_send(pc_id, BUSY_THREAD.into(), "Go on".into()).await {
        Err(Error::Protocol(reason)) => assert!(reason.starts_with("BUSY"), "{reason}"),
        other => panic!("a busy thread is the generic failure, not {other:?}"),
    }

    // Unwatched, the phone gets no more text.
    with_timeout("unwatch", phone.node.agent_watch(pc_id, None)).await.unwrap();
    pc.node
        .agent_event(
            g7link_core::AgentEvent::delta(AGENT_THREAD.into(), 3, "msg_01:3".into(), 0, "x".into()),
            None,
        )
        .await
        .unwrap();
    pc.node
        .agent_event(g7link_core::AgentEvent::state(agent_thread(AGENT_THREAD, "working", false)), None)
        .await
        .unwrap();
    wait_for(&mut phone, "state", |e| match e {
        NodeEvent::AgentEvent { event, .. } if event.kind == "state" => Some(()),
        _ => None,
    })
    .await;
    assert!(agent_events(&mut phone).iter().all(|e| e.kind != "delta"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_watching_phone_gets_text() {
    let mut watcher = device("Pixel", DeviceKind::Phone).await;
    let mut other = device("Galaxy", DeviceKind::Phone).await;
    let mut pc = agents_pc_with(&mut watcher).await;
    pair_qr(&mut pc, &mut other).await;
    let (pc_id, watcher_id) = (pc.node.device_id(), watcher.node.device_id());
    allow_agents(&pc, &mut watcher).await;
    allow_agents(&pc, &mut other).await;

    with_timeout("watch", watcher.node.agent_watch(pc_id, Some(AGENT_THREAD.into()))).await.unwrap();
    pc.node
        .agent_event(
            g7link_core::AgentEvent::delta(AGENT_THREAD.into(), 1, "msg_01:1".into(), 0, "Hi".into()),
            None,
        )
        .await
        .unwrap();
    pc.node
        .agent_event(g7link_core::AgentEvent::item(AGENT_THREAD.into(), agent_text(1, "Hi")), None)
        .await
        .unwrap();
    pc.node
        .agent_event(
            g7link_core::AgentEvent::state(agent_thread(AGENT_THREAD, "working", false)),
            Some(watcher_id),
        )
        .await
        .unwrap();

    let seen = agent_events_until_state(&mut watcher).await;
    let kinds: Vec<&str> = seen.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["delta", "item", "state"], "the watcher gets the text, in order");
    assert!(seen[2].state.as_ref().unwrap().from_phone, "from_phone is per phone");
    let seen = agent_events_until_state(&mut other).await;
    let kinds: Vec<&str> = seen.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["state"], "the other phone gets the state only");
    assert!(!seen[0].state.as_ref().unwrap().from_phone);
}

/// The agent events `dev` gets up to and with the first `state`.
async fn agent_events_until_state(dev: &mut TestDevice) -> Vec<g7link_core::AgentEvent> {
    let mut seen = Vec::new();
    loop {
        let event = wait_for(dev, "agent event", |e| match e {
            NodeEvent::AgentEvent { event, .. } => Some((**event).clone()),
            _ => None,
        })
        .await;
        let last = event.kind == "state";
        seen.push(event);
        if last {
            return seen;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_reaches_every_phone_and_one_answer_closes_it() {
    let mut first = device("Pixel", DeviceKind::Phone).await;
    let mut second = device("Galaxy", DeviceKind::Phone).await;
    let mut pc = agents_pc_with(&mut first).await;
    pair_qr(&mut pc, &mut second).await;
    let pc_id = pc.node.device_id();
    allow_agents(&pc, &mut first).await;
    allow_agents(&pc, &mut second).await;

    pc.node.agent_ask(agent_ask_for(AGENT_THREAD)).await.unwrap();
    for dev in [&mut first, &mut second] {
        let ask = wait_for(dev, "ask", |e| match e {
            NodeEvent::AgentAsk { device, ask } if *device == pc_id => Some(ask.clone()),
            _ => None,
        })
        .await;
        assert_eq!(ask.command.as_deref(), Some("touch a.txt"));
    }
    with_timeout("answer", first.node.agent_answer(pc_id, AGENT_TOKEN.into(), true, None)).await.unwrap();
    assert!(pc.platform.agent_requests.lock().unwrap().iter().any(|(_, r)| matches!(
        r,
        g7link_core::AgentRequest::Answer { token, allow: true, message: None } if token == AGENT_TOKEN
    )));
    pc.node
        .agent_asked(g7link_core::AgentAsked {
            token: AGENT_TOKEN.into(),
            thread: AGENT_THREAD.into(),
            outcome: "allowed".into(),
            by_name: Some("Pixel".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    for dev in [&mut first, &mut second] {
        let outcome = wait_for(dev, "asked", |e| match e {
            NodeEvent::AgentAsked { token, outcome, by_name, .. } if token == AGENT_TOKEN => {
                Some((outcome.clone(), by_name.clone()))
            }
            _ => None,
        })
        .await;
        assert_eq!(outcome, ("allowed".to_owned(), Some("Pixel".to_owned())));
    }
    assert!(matches!(
        second.node.agent_answer(pc_id, AGENT_TOKEN.into(), false, None).await,
        Err(Error::NotFound)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_cant_pick_a_mode_a_scope_or_a_path() {
    use g7link_core::agents::{AgentAnswer, AgentStart};
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let pc = agents_pc_with(&mut phone).await;
    let pc_id = pc.node.device_id();
    allow_agents(&pc, &mut phone).await;

    // Without agent.control a phone starts in `ask` only.
    assert!(matches!(
        phone.node.agent_start(pc_id, agent_start("hi", "auto_edit")).await,
        Err(Error::Unsupported)
    ));
    let scoped = AgentAnswer {
        token: AGENT_TOKEN.into(),
        decision: "allow".into(),
        scope: Some("thread".into()),
        message: None,
    };
    assert!(matches!(
        phone.node.debug_agent_request(pc_id, "agent.answer", &scoped).await,
        Err(Error::Denied)
    ));
    let pathed = AgentStart {
        agent: "claude".into(),
        folder: "/home/me/project".into(),
        prompt: "hi".into(),
        mode: "ask".into(),
        ..Default::default()
    };
    match phone.node.debug_agent_request(pc_id, "agent.start", &pathed).await {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("a path is a bad message, not {other:?}"),
    }
    assert!(matches!(
        phone
            .node
            .agent_start(pc_id, AgentStart { folder: "../x".into(), ..agent_start("hi", "supervised") })
            .await,
        Err(Error::Protocol(_))
    ));
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty(), "none reach the platform");
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_agent_messages_are_refused() {
    use g7link_core::agents::AgentSend;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let pc = agents_pc_with(&mut phone).await;
    let pc_id = pc.node.device_id();
    allow_agents(&pc, &mut phone).await;

    let long = "x".repeat(8193);
    assert!(matches!(
        phone.node.agent_start(pc_id, agent_start(&long, "supervised")).await,
        Err(Error::Protocol(_))
    ));
    let refused = |result: Result<(), Error>| match result {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("not refused as a bad message: {other:?}"),
    };
    refused(phone.node.debug_agent_request(pc_id, "agent.start", &agent_start(&long, "supervised")).await);
    let send = AgentSend { thread: AGENT_THREAD.into(), text: long.clone(), ..Default::default() };
    refused(phone.node.debug_agent_request(pc_id, "agent.send", &send).await);
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty());

    // What the PC would send over the limits is refused too.
    let delta =
        g7link_core::AgentEvent::delta(AGENT_THREAD.into(), 1, "msg_01:1".into(), 0, "y".repeat(4097));
    assert!(pc.node.agent_event(delta, None).await.is_err());
    let mut bad = agent_ask_for("Not/AnId");
    bad.kind = "command".into();
    assert!(pc.node.agent_ask(bad).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_agents_off_stops_everything() {
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let pc = agents_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    allow_agents(&pc, &mut phone).await;
    with_timeout("watch", phone.node.agent_watch(pc_id, Some(AGENT_THREAD.into()))).await.unwrap();

    pc.node.set_device_toggle(phone_id, "agents", false).unwrap();
    wait_for(&mut phone, "last, empty catalog", |e| match e {
        NodeEvent::AgentCatalog { device, catalog: None, .. } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    pc.node
        .agent_event(
            g7link_core::AgentEvent::delta(AGENT_THREAD.into(), 1, "msg_01:1".into(), 0, "Hi".into()),
            None,
        )
        .await
        .unwrap();
    pc.node
        .agent_event(g7link_core::AgentEvent::state(agent_thread(AGENT_THREAD, "working", false)), None)
        .await
        .unwrap();
    pc.node.agent_ask(agent_ask_for(AGENT_THREAD)).await.unwrap();
    pc.node
        .set_agent_catalog(Some(g7link_core::AgentCatalog { folders: vec![], ..agent_catalog() }))
        .await
        .unwrap();
    // A reply comes on the same stream after anything sent before it.
    assert!(matches!(phone.node.agent_threads(pc_id).await, Err(Error::Denied)));
    let after = drain(&mut phone);
    assert!(
        !after.iter().any(|e| matches!(
            e,
            NodeEvent::AgentEvent { .. } | NodeEvent::AgentAsk { .. } | NodeEvent::AgentCatalog { .. }
        )),
        "{after:?}"
    );
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty());

    // Turned back on, the watch is gone: no text until the phone watches again.
    allow_agents(&pc, &mut phone).await;
    pc.node
        .agent_event(
            g7link_core::AgentEvent::delta(AGENT_THREAD.into(), 1, "msg_01:1".into(), 0, "Hi".into()),
            None,
        )
        .await
        .unwrap();
    assert!(with_timeout("threads", phone.node.agent_threads(pc_id)).await.is_ok());
    assert!(agent_events(&mut phone).iter().all(|e| e.kind != "delta"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_without_the_host_says_unsupported() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_device_toggle(phone_id, "agents", true).unwrap();
    assert!(matches!(phone.node.agent_threads(pc_id).await, Err(Error::Unsupported)));
    assert!(matches!(
        phone
            .node
            .debug_agent_request(pc_id, "agent.threads", &g7link_core::agents::AgentWatch::default())
            .await,
        Err(Error::Unsupported)
    ));
    // A PC sending its catalog anyway is ignored when it doesn't offer the host.
    pc.node.set_agent_catalog(Some(agent_catalog())).await.unwrap();
    assert_eq!(phone.node.agent_catalog(pc_id), None);
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty());
}

/// A turn as a PC that keeps turns sends it: the prompt, the agent thinking
/// (still), an edit with its class and path that was denied, the words the
/// user denied it with, thinking that ended, and the answer.
pub(crate) fn thinking_turn() -> Vec<g7link_core::AgentItem> {
    use g7link_core::{AgentItem, AgentTool, agent};
    let end = Some(1_795_000_000_500);
    vec![
        AgentItem { kind: agent::item::USER.into(), turn: Some(1), ..agent_text(1, "Fix the failing test.") },
        AgentItem {
            kind: agent::item::REASONING.into(),
            turn: Some(1),
            ..agent_text(2, "**Reading the tests** to see what fails.")
        },
        AgentItem {
            kind: agent::item::TOOL.into(),
            text: None,
            tool: Some(AgentTool {
                name: "Edit".into(),
                title: "Edit file".into(),
                detail: Some("-old\n+new".into()),
                status: agent::tool::DENIED.into(),
                output: None,
                class: Some(agent::tool_class::EDIT.into()),
                path: Some("src/lib.rs".into()),
                by_rule: false,
                review: None,
            }),
            turn: Some(1),
            end,
            group: Some("msg_01:0".into()),
            ..agent_text(3, "")
        },
        AgentItem {
            kind: agent::item::USER.into(),
            turn: Some(1),
            deny_of: Some("msg_01:3".into()),
            ..agent_text(4, "Use the test runner instead.")
        },
        AgentItem {
            kind: agent::item::REASONING.into(),
            text: None,
            turn: Some(1),
            end,
            ..agent_text(5, "")
        },
        AgentItem { turn: Some(1), phase: Some(agent::phase::FINAL.into()), end, ..agent_text(6, "Fixed.") },
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_reads_turns_gets_every_new_field_and_the_thinking() {
    use g7link_core::{AgentEvent, agent};
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[agent::ITEMS2]).await;
    let pc = agents_pc_with(&mut phone).await;
    let pc_id = pc.node.device_id();
    allow_agents(&pc, &mut phone).await;

    let page =
        with_timeout("read", phone.node.agent_read(pc_id, THINKING_THREAD.into(), None, 50)).await.unwrap();
    assert_eq!(page.items, thinking_turn(), "every field arrives as it was sent");

    with_timeout("watch", phone.node.agent_watch(pc_id, Some(THINKING_THREAD.into()))).await.unwrap();
    for item in thinking_turn() {
        pc.node.agent_event(AgentEvent::item(THINKING_THREAD.into(), item), None).await.unwrap();
    }
    let thinking = &thinking_turn()[1];
    let offset = thinking.text.as_ref().unwrap().len() as u32;
    let more =
        AgentEvent::delta(THINKING_THREAD.into(), 2, thinking.id.clone(), offset, " Then fix it.".into());
    pc.node.agent_event(more, None).await.unwrap();
    pc.node
        .agent_event(AgentEvent::state(agent_thread(THINKING_THREAD, "working", false)), None)
        .await
        .unwrap();
    let seen = agent_events_until_state(&mut phone).await;
    let items: Vec<_> = seen.iter().filter_map(|e| e.item.clone()).collect();
    assert_eq!(items, thinking_turn());
    let deltas: Vec<_> = seen.iter().filter(|e| e.kind == "delta").map(|e| e.item_id.clone()).collect();
    assert_eq!(deltas, [Some(thinking.id.clone())], "the thinking's text streams");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_phone_gets_thinking_as_a_tool_step_and_none_of_its_text() {
    use g7link_core::{AgentEvent, agent};
    let mut old = device("Galaxy", DeviceKind::Phone).await;
    let mut new = device_with("Pixel", DeviceKind::Phone, &[agent::ITEMS2]).await;
    let mut pc = agents_pc_with(&mut old).await;
    pair_qr(&mut pc, &mut new).await;
    let pc_id = pc.node.device_id();
    allow_agents(&pc, &mut old).await;
    allow_agents(&pc, &mut new).await;

    // A page: the thinking is a tool step and no seq is missing, so a
    // 0.1.15 phone takes the page and never reads again for a gap.
    let page =
        with_timeout("read", old.node.agent_read(pc_id, THINKING_THREAD.into(), None, 50)).await.unwrap();
    let seqs: Vec<u64> = page.items.iter().map(|i| i.seq).collect();
    assert_eq!(seqs, [1, 2, 3, 4, 5, 6]);
    assert!(page.items.iter().all(|i| agent::item::LEGACY.contains(&i.kind.as_str())));
    let thinking = &page.items[1];
    assert_eq!((thinking.kind.as_str(), thinking.text.as_deref()), ("tool", None));
    let tool = thinking.tool.as_ref().unwrap();
    assert_eq!(
        (tool.name.as_str(), tool.title.as_str(), tool.status.as_str()),
        ("reasoning", "Thinking", "running")
    );
    assert_eq!(page.items[4].tool.as_ref().unwrap().status, "ok", "thinking that ended");
    assert_eq!(page.items[5..], thinking_turn()[5..], "the rest as it was");
    let page =
        with_timeout("read", new.node.agent_read(pc_id, THINKING_THREAD.into(), None, 50)).await.unwrap();
    assert_eq!(page.items, thinking_turn(), "per phone");

    // Live: the item as a tool step, and none of its text.
    for dev in [&old, &new] {
        with_timeout("watch", dev.node.agent_watch(pc_id, Some(THINKING_THREAD.into()))).await.unwrap();
    }
    let thinking = thinking_turn()[1].clone();
    let offset = thinking.text.as_ref().unwrap().len() as u32;
    pc.node.agent_event(AgentEvent::item(THINKING_THREAD.into(), thinking.clone()), None).await.unwrap();
    let more =
        AgentEvent::delta(THINKING_THREAD.into(), 2, thinking.id.clone(), offset, " Then fix it.".into());
    pc.node.agent_event(more, None).await.unwrap();
    let answer = AgentEvent::delta(THINKING_THREAD.into(), 6, "msg_01:6".into(), 0, "Fixed".into());
    pc.node.agent_event(answer, None).await.unwrap();
    pc.node
        .agent_event(AgentEvent::state(agent_thread(THINKING_THREAD, "working", false)), None)
        .await
        .unwrap();

    let kinds = |seen: &[AgentEvent]| -> Vec<(String, Option<String>)> {
        seen.iter().map(|e| (e.kind.clone(), e.item_id.clone())).collect()
    };
    let seen = agent_events_until_state(&mut old).await;
    assert_eq!(
        kinds(&seen),
        [("item".into(), None), ("delta".into(), Some("msg_01:6".into())), ("state".into(), None)]
    );
    assert_eq!(seen[0].item.as_ref(), Some(&thinking.clone().for_legacy()));
    let seen = agent_events_until_state(&mut new).await;
    assert_eq!(
        kinds(&seen),
        [
            ("item".into(), None),
            ("delta".into(), Some(thinking.id.clone())),
            ("delta".into(), Some("msg_01:6".into())),
            ("state".into(), None)
        ]
    );
    assert_eq!(seen[0].item.as_ref(), Some(&thinking));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denial_carries_the_users_words_to_a_pc_that_takes_them() {
    use g7link_core::{AgentRequest, agent, agents::AgentAnswer};
    let mut first = device_with("Pixel", DeviceKind::Phone, &[agent::ITEMS2]).await;
    let mut second = device("Galaxy", DeviceKind::Phone).await;
    let mut pc = agents_pc_with(&mut first).await;
    pair_qr(&mut pc, &mut second).await;
    let (pc_id, first_id) = (pc.node.device_id(), first.node.device_id());
    allow_agents(&pc, &mut first).await;
    allow_agents(&pc, &mut second).await;
    assert!(!first.node.agent_can_say_why(pc_id));

    // A PC that can't pass them on: the phone doesn't send them, and the PC refuses them.
    let words = "Use the test runner instead.";
    assert!(matches!(
        first.node.agent_answer(pc_id, AGENT_TOKEN.into(), false, Some(words.into())).await,
        Err(Error::Unsupported)
    ));
    let deny = AgentAnswer {
        token: AGENT_TOKEN.into(),
        decision: agent::decision::DENY.into(),
        scope: None,
        message: Some(words.into()),
    };
    assert!(matches!(
        first.node.debug_agent_request(pc_id, "agent.answer", &deny).await,
        Err(Error::Unsupported)
    ));
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty(), "the request still waits");

    // Its host learns to: the phones hear it without a new catalog.
    let caps = [agent::HOST, agent::SAY_WHY, "media.control"].map(String::from).to_vec();
    pc.node.update_power(PowerLevel::NotApplicable, caps).await;
    for dev in [&mut first, &mut second] {
        wait_for(dev, "a catalog that takes words", |e| match e {
            NodeEvent::AgentCatalog { device, catalog: Some(_), can_say_why: true, .. }
                if *device == pc_id =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
    }
    assert!(first.node.agent_can_say_why(pc_id));

    // Words go with a denial only, within their limit, and say something.
    let refused = |result: Result<(), Error>| match result {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("not refused as a bad message: {other:?}"),
    };
    let allow = AgentAnswer { decision: agent::decision::ALLOW.into(), ..deny.clone() };
    refused(first.node.debug_agent_request(pc_id, "agent.answer", &allow).await);
    let long = AgentAnswer { message: Some("x".repeat(agent::MAX_DENY_MESSAGE_BYTES + 1)), ..deny.clone() };
    refused(first.node.debug_agent_request(pc_id, "agent.answer", &long).await);
    let blank = AgentAnswer { message: Some(" \u{202E}\n".into()), ..deny.clone() };
    refused(first.node.debug_agent_request(pc_id, "agent.answer", &blank).await);
    for (allow, message) in [(true, words.to_owned()), (false, "x".repeat(2001)), (false, " ".into())] {
        assert!(matches!(
            first.node.agent_answer(pc_id, AGENT_TOKEN.into(), allow, Some(message)).await,
            Err(Error::Protocol(_))
        ));
    }
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty());

    // A denial with words reaches the PC's host cleaned, from the API and as sent.
    let typed = format!("{words}\u{202E}");
    with_timeout("deny", first.node.agent_answer(pc_id, AGENT_TOKEN.into(), false, Some(typed.clone())))
        .await
        .unwrap();
    let other_token = "0000aaaa1111bbbb2222cccc3333dddd";
    let raw = AgentAnswer { token: other_token.into(), message: Some(typed), ..deny.clone() };
    with_timeout("raw deny", first.node.debug_agent_request(pc_id, "agent.answer", &raw)).await.unwrap();
    let requests = pc.platform.agent_requests.lock().unwrap().clone();
    let answers: Vec<_> = requests
        .into_iter()
        .filter_map(|(from, r)| match r {
            AgentRequest::Answer { token, allow, message } => Some((from, token, allow, message)),
            _ => None,
        })
        .collect();
    assert_eq!(
        answers,
        [
            (first_id, AGENT_TOKEN.to_owned(), false, Some(words.to_owned())),
            (first_id, other_token.to_owned(), false, Some(words.to_owned())),
        ]
    );

    // Every phone hears how it ended, with the words, an older one too.
    pc.node
        .agent_asked(g7link_core::AgentAsked {
            token: AGENT_TOKEN.into(),
            thread: AGENT_THREAD.into(),
            outcome: agent::asked::DENIED.into(),
            by_name: Some("Pixel".into()),
            message: Some(words.into()),
        })
        .await
        .unwrap();
    for dev in [&mut first, &mut second] {
        let heard = wait_for(dev, "asked", |e| match e {
            NodeEvent::AgentAsked { token, outcome, by_name, message, .. } if token == AGENT_TOKEN => {
                Some((outcome.clone(), by_name.clone(), message.clone()))
            }
            _ => None,
        })
        .await;
        assert_eq!(heard, ("denied".to_owned(), Some("Pixel".to_owned()), Some(words.to_owned())));
    }
}

/// The same test also carries a step the PC's rule allowed and the agent's
/// reviewer approved, flagged as such, and an ask whose Deny stops the turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_never_receives_an_absolute_path() {
    use g7link_core::{AgentEvent, agent};
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[agent::ITEMS2]).await;
    let pc = agents_pc_with(&mut phone).await;
    let pc_id = pc.node.device_id();
    allow_agents(&pc, &mut phone).await;
    with_timeout("watch", phone.node.agent_watch(pc_id, Some(AGENT_THREAD.into()))).await.unwrap();

    let outside = "/home/me/Code/app/src/lib.rs";
    let mut edit = thinking_turn()[2].clone();
    let tool = edit.tool.as_mut().unwrap();
    tool.path = Some(outside.into());
    tool.status = agent::tool::OK.into();
    tool.by_rule = true;
    let review = g7link_core::AgentToolReview {
        status: agent::review::APPROVED.into(),
        risk: Some("low".into()),
        rationale: Some("The user asked for this edit.".into()),
    };
    tool.review = Some(review.clone());
    pc.node.agent_event(AgentEvent::item(AGENT_THREAD.into(), edit.clone()), None).await.unwrap();
    let ask = g7link_core::AgentAsk {
        path: Some(outside.into()),
        item: Some(edit.id.clone()),
        deny_stops: true,
        ..agent_ask_for(AGENT_THREAD)
    };
    pc.node.agent_ask(ask).await.unwrap();
    let item = wait_for(&mut phone, "item", |e| match e {
        NodeEvent::AgentEvent { event, .. } if event.kind == "item" => event.item.clone(),
        _ => None,
    })
    .await;
    let tool = item.tool.unwrap();
    assert_eq!((tool.path.as_deref(), tool.by_rule), (Some("lib.rs"), true));
    assert_eq!(tool.review, Some(review), "the reviewer's decision arrives with its step");
    let ask = wait_for(&mut phone, "ask", |e| match e {
        NodeEvent::AgentAsk { ask, .. } => Some(ask.clone()),
        _ => None,
    })
    .await;
    assert_eq!((ask.path.as_deref(), ask.item.as_deref()), (Some("lib.rs"), Some(edit.id.as_str())));
    assert!(ask.deny_stops, "Deny says it stops the turn");
}
