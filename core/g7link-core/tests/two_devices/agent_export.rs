// SPDX-License-Identifier: MPL-2.0
use g7link_core::{DeviceKind, Error, NodeEvent};

use crate::agent_sessions::{FOLLOWED_SESSION, OTHER_SESSION, big_export, follow_phone, sessions_pc_with};
use crate::agents::{AGENT_THREAD, BUSY_THREAD, agents_pc_with, allow_agents};
use crate::harness::{device, device_with, pair_qr, wait_for, with_timeout};

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_exports_a_thread_bigger_than_a_control_message() {
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let mut pc = agents_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Off: refused, and the PC's user is asked once.
    assert!(matches!(
        phone.node.agent_export(pc_id, Some(AGENT_THREAD.into()), None).await,
        Err(Error::Denied)
    ));
    wait_for(&mut pc, "agents prompt", |e| match e {
        NodeEvent::AgentsRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(pc.platform.agent_requests.lock().unwrap().is_empty());

    allow_agents(&pc, &mut phone).await;
    let export = with_timeout("export", phone.node.agent_export(pc_id, Some(AGENT_THREAD.into()), None))
        .await
        .unwrap();
    assert_eq!(export.text, big_export("List the files here."));
    assert!(export.text.len() > 1024 * 1024, "more than a control message carries");
    assert!(!export.truncated);
    assert_eq!(export.file_name, "claude-list-the-files-here-2026-11-19.md");
    assert!(pc.platform.agent_requests.lock().unwrap().iter().any(|(from, r)| *from == phone_id
        && *r == g7link_core::AgentRequest::Export { thread: Some(AGENT_THREAD.into()), session: None }));

    // The PC keeps what it sends within the limits.
    let big = with_timeout("big export", phone.node.agent_export(pc_id, Some(BUSY_THREAD.into()), None))
        .await
        .unwrap();
    assert!(big.truncated && big.text.len() == g7link_core::agent::MAX_EXPORT_BYTES);
    assert!(big.text.starts_with("# Big\n"), "no controls");
    assert_eq!(big.file_name, "-home-me-big.md");

    assert!(matches!(
        phone.node.agent_export(pc_id, Some("00000000000000000000000000000000".into()), None).await,
        Err(Error::NotFound)
    ));
    // One of the two, never neither: the phone doesn't send it, and the PC refuses it.
    assert!(matches!(phone.node.agent_export(pc_id, None, None).await, Err(Error::Protocol(_))));
    match phone.node.debug_agent_export(pc_id, g7link_core::agents::AgentExportRequest::default()).await {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("neither is a bad message, not {other:?}"),
    }
    let pathed = g7link_core::agents::AgentExportRequest { thread: Some("../etc".into()), session: None };
    match phone.node.debug_agent_export(pc_id, pathed).await {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("a path is a bad message, not {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn exporting_a_session_needs_both_switches() {
    let mut phone = follow_phone("Pixel").await;
    let mut pc = sessions_pc_with(&mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    allow_agents(&pc, &mut phone).await;

    assert!(matches!(
        phone.node.agent_export(pc_id, None, Some(FOLLOWED_SESSION.into())).await,
        Err(Error::Denied)
    ));
    wait_for(&mut pc, "sessions prompt", |e| match e {
        NodeEvent::AgentSessionsRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    // A thread needs only `agents`.
    assert!(
        with_timeout("thread export", phone.node.agent_export(pc_id, Some(AGENT_THREAD.into()), None))
            .await
            .is_ok()
    );

    pc.node.set_device_toggle(phone_id, "agent_sessions", true).unwrap();
    let export =
        with_timeout("session export", phone.node.agent_export(pc_id, None, Some(FOLLOWED_SESSION.into())))
            .await
            .unwrap();
    assert!(export.text.starts_with("# Fix the login test\n"));
    assert_eq!(export.text.len(), big_export("Fix the login test").len());
    assert!(matches!(
        phone.node.agent_export(pc_id, None, Some(OTHER_SESSION.into())).await,
        Err(Error::NotFound)
    ));
    // Never both: the phone doesn't send it, and the PC refuses it.
    assert!(matches!(
        phone.node.agent_export(pc_id, Some(AGENT_THREAD.into()), Some(FOLLOWED_SESSION.into())).await,
        Err(Error::Protocol(_))
    ));
    let both = g7link_core::agents::AgentExportRequest {
        thread: Some(AGENT_THREAD.into()),
        session: Some(FOLLOWED_SESSION.into()),
    };
    match phone.node.debug_agent_export(pc_id, both).await {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("both is a bad message, not {other:?}"),
    }

    // A PC that doesn't list sessions doesn't export them.
    let mut plain = device_with("Laptop", DeviceKind::Desktop, &[g7link_core::agent::HOST]).await;
    pair_qr(&mut plain, &mut phone).await;
    let plain_id = plain.node.device_id();
    assert!(matches!(
        phone.node.agent_export(plain_id, None, Some(FOLLOWED_SESSION.into())).await,
        Err(Error::Unsupported)
    ));
}
