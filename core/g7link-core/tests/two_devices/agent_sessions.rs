// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;

use g7link_core::{DeviceKind, Error, NodeEvent};

use crate::agents::{AGENT_THREAD, agent_catalog, agent_text, allow_agents};
use crate::harness::{TestDevice, WAIT, device_with, drain, pair_qr, wait_for, with_timeout};

// ---- Agents: sessions started on the PC (docs/protocol/agents.md §3) ----

pub(crate) const FOLLOWED_SESSION: &str = "sc0123456789abcdef0123456789abcdef";
pub(crate) const OPEN_SESSION: &str = "sxfedcba9876543210fedcba9876543210";
pub(crate) const OTHER_SESSION: &str = "sc00000000000000000000000000000001";

/// A session's item: its `seq` comes from the file and may be 0.
pub(crate) fn agent_text_at(seq: u64, text: &str) -> g7link_core::AgentItem {
    g7link_core::AgentItem { seq, id: format!("u-{seq}"), ..agent_text(1, text) }
}

pub(crate) fn agent_session(id: &str, title: &str) -> g7link_core::AgentSession {
    g7link_core::AgentSession {
        id: id.into(),
        agent: "claude".into(),
        folder: "app".into(),
        title: title.into(),
        state: "working".into(),
        guess: false,
        source: "terminal".into(),
        updated: 1_795_000_100_000,
        step: Some("Run command".into()),
        summary: None,
        waiting_for: None,
        can_continue: false,
        blocked: Some("open".into()),
        since: Some(1_795_000_000_000),
        limit: None,
    }
}

/// An export bigger than a control message can carry (1 MiB).
pub(crate) fn big_export(title: &str) -> String {
    let mut text = format!("# {title}\n\n- Agent: Claude\n- Folder: app\n\n---\n\n");
    while text.len() < 3 * 1024 * 1024 / 2 {
        text.push_str("> **You on Pixel**\n>\n> Wie geht's? ✓\n\n```diff\n+fn main() {}\n```\n\n");
    }
    text
}

/// A phone that shows a PC's sessions.
pub(crate) async fn follow_phone(name: &'static str) -> TestDevice {
    device_with(name, DeviceKind::Phone, &[g7link_core::agent::FOLLOW]).await
}

/// A PC with the agent host that lists its sessions, paired with `phone`.
pub(crate) async fn sessions_pc_with(phone: &mut TestDevice) -> TestDevice {
    let mut pc = device_with(
        "Desktop",
        DeviceKind::Desktop,
        &[g7link_core::agent::HOST, g7link_core::agent::SESSIONS],
    )
    .await;
    pc.node.set_agent_catalog(Some(agent_catalog())).await.unwrap();
    *pc.platform.agent_sessions.lock().unwrap() = vec![
        agent_session(FOLLOWED_SESSION, "Fix the login test"),
        agent_session(OPEN_SESSION, "Still open"),
    ];
    pair_qr(&mut pc, phone).await;
    pc
}

/// Turns both `agents` and `agent_sessions` on for `phone`.
pub(crate) async fn allow_sessions(pc: &TestDevice, phone: &mut TestDevice) {
    allow_agents(pc, phone).await;
    pc.node.set_device_toggle(phone.node.device_id(), "agent_sessions", true).unwrap();
}

/// What `dev` got of §3, as (session changed or removed, item) events.
fn session_events(dev: &mut TestDevice) -> Vec<NodeEvent> {
    drain(dev)
        .into_iter()
        .filter(|e| matches!(e, NodeEvent::AgentSession { .. } | NodeEvent::AgentSessionItem { .. }))
        .collect()
}

fn session_requests(pc: &TestDevice) -> usize {
    pc.platform
        .agent_requests
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, r)| {
            matches!(
                r,
                g7link_core::AgentRequest::Sessions
                    | g7link_core::AgentRequest::SessionRead { .. }
                    | g7link_core::AgentRequest::SessionContinue { .. }
            )
        })
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_need_both_switches() {
    let mut phone = follow_phone("Pixel").await;
    let mut pc = sessions_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    assert!(pc.node.device_toggles(phone_id).unwrap().contains(&("agent_sessions", false)), "off by default");

    // `agents` off wins: its own prompt, not the sessions one.
    assert!(matches!(phone.node.agent_sessions(pc_id).await, Err(Error::Denied)));
    wait_for(&mut pc, "agents prompt", |e| match e {
        NodeEvent::AgentsRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(!drain(&mut pc).iter().any(|e| matches!(e, NodeEvent::AgentSessionsRequested { .. })));

    // `agents` on, `agent_sessions` off: the second prompt, once.
    allow_agents(&pc, &mut phone).await;
    assert!(matches!(phone.node.agent_sessions(pc_id).await, Err(Error::Denied)));
    wait_for(&mut pc, "sessions prompt", |e| match e {
        NodeEvent::AgentSessionsRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(matches!(
        phone.node.agent_session_read(pc_id, FOLLOWED_SESSION.into(), None, 50).await,
        Err(Error::Denied)
    ));
    assert!(matches!(
        phone.node.agent_session_watch(pc_id, Some(FOLLOWED_SESSION.into())).await,
        Err(Error::Denied)
    ));
    assert!(
        !drain(&mut pc).iter().any(|e| matches!(e, NodeEvent::AgentSessionsRequested { .. })),
        "the prompt shows once"
    );
    // Nothing is pushed to it meanwhile; threads still work.
    pc.node.agent_session(Some(agent_session(FOLLOWED_SESSION, "Changed")), None).await.unwrap();
    assert!(with_timeout("threads", phone.node.agent_threads(pc_id)).await.is_ok());
    assert!(session_events(&mut phone).is_empty());
    assert_eq!(session_requests(&pc), 0, "none reach the platform");

    pc.node.set_device_toggle(phone_id, "agent_sessions", true).unwrap();
    let sessions = with_timeout("sessions", phone.node.agent_sessions(pc_id)).await.unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].title, "Fix the login test");

    // A PC that doesn't list sessions says so.
    let mut plain = device_with("Laptop", DeviceKind::Desktop, &[g7link_core::agent::HOST]).await;
    pair_qr(&mut plain, &mut phone).await;
    plain.node.set_device_toggle(phone_id, "agents", true).unwrap();
    plain.node.set_device_toggle(phone_id, "agent_sessions", true).unwrap();
    let plain_id = plain.node.device_id();
    assert!(matches!(phone.node.agent_sessions(plain_id).await, Err(Error::Unsupported)));
    match phone
        .node
        .debug_agent_request(plain_id, "agent.sessions", &g7link_core::agents::AgentWatch::default())
        .await
    {
        Err(Error::Unsupported) => {}
        other => panic!("not unsupported: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_lists_follows_and_continues_a_session() {
    let mut phone = follow_phone("Pixel").await;
    let pc = sessions_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    allow_sessions(&pc, &mut phone).await;

    let sessions = with_timeout("sessions", phone.node.agent_sessions(pc_id)).await.unwrap();
    assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), [FOLLOWED_SESSION, OPEN_SESSION]);
    assert_eq!(sessions[0].since, Some(1_795_000_000_000));

    with_timeout("watch", phone.node.agent_session_watch(pc_id, Some(FOLLOWED_SESSION.into())))
        .await
        .unwrap();
    let page = with_timeout("read", phone.node.agent_session_read(pc_id, FOLLOWED_SESSION.into(), None, 50))
        .await
        .unwrap();
    assert_eq!(page.session.id, FOLLOWED_SESSION);
    assert_eq!(page.items.iter().map(|i| i.seq).collect::<Vec<_>>(), [0, 5 << 6], "seqs from the file");
    assert!(page.left_out.is_empty());
    let whole =
        with_timeout("read", phone.node.agent_session_read_whole(pc_id, FOLLOWED_SESSION.into(), None))
            .await
            .unwrap();
    assert_eq!((whole.items.len(), whole.left_out.len()), (2, 1));
    let left = &whole.left_out[0];
    assert_eq!((left.from, left.to, left.steps), (1 << 6, 4 << 6, 300));
    assert!(left.files.iter().any(|f| f.path == "src/login.rs"));
    assert!(left.files.iter().all(|f| !f.path.contains("/home")), "a path of the PC never leaves it");
    assert!(pc.platform.agent_requests.lock().unwrap().iter().any(|(from, r)| *from == phone_id
        && *r == g7link_core::AgentRequest::SessionWatch { session: Some(FOLLOWED_SESSION.into()) }));

    // A finished step arrives, then the session changes and leaves.
    pc.node.agent_session_item(FOLLOWED_SESSION.into(), agent_text_at(9 << 6, "Done.")).await.unwrap();
    let (session, item) = wait_for(&mut phone, "session item", |e| match e {
        NodeEvent::AgentSessionItem { device, session, item } if *device == pc_id => {
            Some((session.clone(), item.clone()))
        }
        _ => None,
    })
    .await;
    assert_eq!((session.as_str(), item.seq, item.text.as_deref()), (FOLLOWED_SESSION, 9 << 6, Some("Done.")));

    // Continue: refused while open, a thread once it isn't.
    match phone.node.agent_session_continue(pc_id, OPEN_SESSION.into()).await {
        Err(Error::Protocol(reason)) => assert!(reason.starts_with("BUSY"), "{reason}"),
        other => panic!("an open session is the generic failure, not {other:?}"),
    }
    let thread = with_timeout("continue", phone.node.agent_session_continue(pc_id, FOLLOWED_SESSION.into()))
        .await
        .unwrap();
    assert_eq!(thread.id, AGENT_THREAD);
    assert!(thread.from_phone);
    assert!(pc.platform.agent_requests.lock().unwrap().iter().any(|(from, r)| *from == phone_id
        && *r == g7link_core::AgentRequest::SessionContinue { session: FOLLOWED_SESSION.into() }));
    pc.node.agent_session(None, Some(FOLLOWED_SESSION.into())).await.unwrap();
    let removed = wait_for(&mut phone, "removed", |e| match e {
        NodeEvent::AgentSession { session: None, removed: Some(id), .. } => Some(id.clone()),
        _ => None,
    })
    .await;
    assert_eq!(removed, FOLLOWED_SESSION);
    // The watch went with it: the platform is told, and no more items come.
    let deadline = tokio::time::Instant::now() + WAIT;
    while !pc
        .platform
        .agent_requests
        .lock()
        .unwrap()
        .iter()
        .any(|(from, r)| *from == phone_id && *r == g7link_core::AgentRequest::SessionWatch { session: None })
    {
        assert!(tokio::time::Instant::now() < deadline, "the platform wasn't told the watch ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Bad ids never leave the phone, and the PC refuses them.
    assert!(matches!(
        phone.node.agent_session_continue(pc_id, "../etc".into()).await,
        Err(Error::Protocol(_))
    ));
    let bad = g7link_core::agents::AgentSessionContinue { session: "/home/me".into() };
    match phone.node.debug_agent_request(pc_id, "agent.session.continue", &bad).await {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("a path is a bad message, not {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_watching_phone_gets_session_items() {
    let mut watcher = follow_phone("Pixel").await;
    let mut other = follow_phone("Galaxy").await;
    let mut pc = sessions_pc_with(&mut watcher).await;
    pair_qr(&mut pc, &mut other).await;
    let pc_id = pc.node.device_id();
    allow_sessions(&pc, &mut watcher).await;
    allow_sessions(&pc, &mut other).await;

    with_timeout("watch", watcher.node.agent_session_watch(pc_id, Some(FOLLOWED_SESSION.into())))
        .await
        .unwrap();
    with_timeout("watch other", other.node.agent_session_watch(pc_id, Some(OTHER_SESSION.into())))
        .await
        .unwrap();
    pc.node.agent_session_item(FOLLOWED_SESSION.into(), agent_text_at(0, "Hi")).await.unwrap();
    pc.node.agent_session(Some(agent_session(FOLLOWED_SESSION, "Changed")), None).await.unwrap();

    // The item went first, on the same stream: by the change, it's there or never comes.
    assert_eq!(session_events_until_change(&mut watcher).await, ["item", "change"], "the watcher gets it");
    assert_eq!(
        session_events_until_change(&mut other).await,
        ["change"],
        "the other watches another session"
    );
}

/// The §3 events `dev` gets up to and with the first session change.
async fn session_events_until_change(dev: &mut TestDevice) -> Vec<&'static str> {
    let mut seen = Vec::new();
    loop {
        let kind = wait_for(dev, "session event", |e| match e {
            NodeEvent::AgentSessionItem { .. } => Some("item"),
            NodeEvent::AgentSession { session: Some(_), .. } => Some("change"),
            _ => None,
        })
        .await;
        seen.push(kind);
        if kind == "change" {
            return seen;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn session_updates_are_limited_per_session() {
    let mut phone = follow_phone("Pixel").await;
    let pc = sessions_pc_with(&mut phone).await;
    allow_sessions(&pc, &mut phone).await;

    let started = tokio::time::Instant::now();
    for i in 0..10 {
        pc.node
            .agent_session(Some(agent_session(FOLLOWED_SESSION, &format!("Step {i}"))), None)
            .await
            .unwrap();
    }
    pc.node.agent_session(Some(agent_session(OTHER_SESSION, "Elsewhere")), None).await.unwrap();

    let mut followed = Vec::new();
    let mut other = Vec::new();
    while followed.last().map(String::as_str) != Some("Step 9") {
        let (id, title) = wait_for(&mut phone, "session", |e| match e {
            NodeEvent::AgentSession { session: Some(s), .. } => Some((s.id.clone(), s.title.clone())),
            _ => None,
        })
        .await;
        if id == FOLLOWED_SESSION { followed.push(title) } else { other.push(title) }
    }
    let waited = started.elapsed();
    assert_eq!(followed, ["Step 0", "Step 9"], "the first at once, then only the newest");
    assert!(waited >= Duration::from_millis(1_800), "the newest waited its turn ({waited:?})");
    // Another session isn't held back by this one.
    other.extend(session_events(&mut phone).into_iter().filter_map(|e| match e {
        NodeEvent::AgentSession { session: Some(s), .. } => Some(s.title),
        _ => None,
    }));
    assert_eq!(other, ["Elsewhere"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_sessions_off_ends_the_watch() {
    let mut phone = follow_phone("Pixel").await;
    let pc = sessions_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    allow_sessions(&pc, &mut phone).await;
    with_timeout("watch", phone.node.agent_session_watch(pc_id, Some(FOLLOWED_SESSION.into())))
        .await
        .unwrap();

    pc.node.set_device_toggle(phone_id, "agent_sessions", false).unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    while !pc
        .platform
        .agent_requests
        .lock()
        .unwrap()
        .iter()
        .any(|(from, r)| *from == phone_id && *r == g7link_core::AgentRequest::SessionWatch { session: None })
    {
        assert!(tokio::time::Instant::now() < deadline, "the platform wasn't told the watch ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    pc.node.agent_session_item(FOLLOWED_SESSION.into(), agent_text_at(0, "Hi")).await.unwrap();
    pc.node.agent_session(Some(agent_session(FOLLOWED_SESSION, "Changed")), None).await.unwrap();
    assert!(matches!(phone.node.agent_sessions(pc_id).await, Err(Error::Denied)));
    assert!(session_events(&mut phone).is_empty(), "nothing after the switch went off");

    // Back on, the watch is gone: no items until the phone watches again.
    pc.node.set_device_toggle(phone_id, "agent_sessions", true).unwrap();
    pc.node.agent_session_item(FOLLOWED_SESSION.into(), agent_text_at(1 << 6, "Again")).await.unwrap();
    assert!(with_timeout("sessions", phone.node.agent_sessions(pc_id)).await.is_ok());
    assert!(!session_events(&mut phone).iter().any(|e| matches!(e, NodeEvent::AgentSessionItem { .. })));

    // `agents` going off ends it too.
    with_timeout("watch again", phone.node.agent_session_watch(pc_id, Some(FOLLOWED_SESSION.into())))
        .await
        .unwrap();
    pc.node.set_device_toggle(phone_id, "agents", false).unwrap();
    wait_for(&mut phone, "last, empty catalog", |e| match e {
        NodeEvent::AgentCatalog { device, catalog: None, .. } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    pc.node.agent_session_item(FOLLOWED_SESSION.into(), agent_text_at(2 << 6, "More")).await.unwrap();
    assert!(matches!(phone.node.agent_threads(pc_id).await, Err(Error::Denied)));
    assert!(session_events(&mut phone).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_never_carries_a_path() {
    let mut phone = follow_phone("Pixel").await;
    let pc = sessions_pc_with(&mut phone).await;
    let pc_id = pc.node.device_id();
    allow_sessions(&pc, &mut phone).await;

    let pathed = g7link_core::AgentSession {
        folder: "/home/me/code/secret-project".into(),
        ..agent_session(FOLLOWED_SESSION, "Fix it")
    };
    *pc.platform.agent_sessions.lock().unwrap() = vec![pathed.clone()];
    let listed = with_timeout("sessions", phone.node.agent_sessions(pc_id)).await.unwrap();
    assert_eq!(listed[0].folder, "secret-project");
    let page = with_timeout("read", phone.node.agent_session_read(pc_id, FOLLOWED_SESSION.into(), None, 10))
        .await
        .unwrap();
    assert_eq!(page.session.folder, "secret-project");
    pc.node.agent_session(Some(pathed), None).await.unwrap();
    let pushed = wait_for(&mut phone, "session", |e| match e {
        NodeEvent::AgentSession { session: Some(s), .. } => Some(s.clone()),
        _ => None,
    })
    .await;
    assert_eq!(pushed.folder, "secret-project");
    assert!(!format!("{pushed:?}").contains("/home"));

    // A guess is never the agent's own "needs you".
    let guessed = g7link_core::AgentSession {
        state: "needs_you".into(),
        guess: true,
        ..agent_session(OTHER_SESSION, "Maybe")
    };
    pc.node.agent_session(Some(guessed), None).await.unwrap();
    let state = wait_for(&mut phone, "guessed", |e| match e {
        NodeEvent::AgentSession { session: Some(s), .. } if s.id == OTHER_SESSION => Some(s.state.clone()),
        _ => None,
    })
    .await;
    assert_eq!(state, "may_need_you");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_at_its_usage_limit_says_so_on_the_phone() {
    let mut phone = follow_phone("Pixel").await;
    let pc = sessions_pc_with(&mut phone).await;
    let pc_id = pc.node.device_id();
    allow_sessions(&pc, &mut phone).await;

    let limit = g7link_core::AgentSessionLimit { resets_ms: Some(1_795_010_000_000) };
    let limited = g7link_core::AgentSession {
        state: "idle".into(),
        limit: Some(limit),
        ..agent_session(FOLLOWED_SESSION, "Fix it")
    };
    *pc.platform.agent_sessions.lock().unwrap() =
        vec![limited.clone(), agent_session(OTHER_SESSION, "Still going")];
    let listed = with_timeout("sessions", phone.node.agent_sessions(pc_id)).await.unwrap();
    assert_eq!(listed[0].limit, Some(limit));
    assert_eq!(listed[1].limit, None);
    let page = with_timeout("read", phone.node.agent_session_read(pc_id, FOLLOWED_SESSION.into(), None, 10))
        .await
        .unwrap();
    assert_eq!(page.session.limit, Some(limit));
    pc.node.agent_session(Some(limited), None).await.unwrap();
    let pushed = wait_for(&mut phone, "limited session", |e| match e {
        NodeEvent::AgentSession { session: Some(s), .. } if s.id == FOLLOWED_SESSION => Some(s.clone()),
        _ => None,
    })
    .await;
    assert_eq!((pushed.state.as_str(), pushed.limit), ("idle", Some(limit)));
}
