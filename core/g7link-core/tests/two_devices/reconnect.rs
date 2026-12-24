// SPDX-License-Identifier: MPL-2.0
use std::{net::SocketAddr, time::Duration};

use g7link_core::{DeviceKind, Error, LinkState, NodeEvent};

use crate::harness::{
    TestDevice, WAIT, device, drain, pair_qr, poll_until, start_in, wait_for, wait_online, with_timeout,
};
use crate::protocol::ping;
use crate::usb::{start_usb_device, start_usb_device_in};

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_says_how_it_is_reached_and_a_typed_address_lasts() {
    use g7link_core::reach::PeerAddressOutcome;

    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();

    // On connect the PC says how it's reached: Away mode off, and only its
    // tailnet addresses (this machine may have some; CI has none).
    let reach = poll_until("the PC's reach", || phone.node.peer_reach(pc_id).unwrap()).await;
    assert!(!reach.away);
    assert!(reach.tailnet.iter().all(|a| g7link_core::is_tailnet_ip(a.ip())), "only tailnet addresses");

    // A change of its Away mode is heard while connected.
    pc.node.set_away_mode(true);
    poll_until("the PC's Away mode on", || phone.node.peer_reach(pc_id).unwrap().filter(|r| r.away)).await;
    pc.node.set_away_mode(false);
    poll_until("the PC's Away mode off", || phone.node.peer_reach(pc_id).unwrap().filter(|r| !r.away)).await;

    // An address typed for the PC is saved and dialed, and both last a restart.
    let typed: SocketAddr = "100.64.0.9:5000".parse().unwrap();
    assert_eq!(
        phone.node.set_peer_address(pc_id, "100.64.0.9:5000").await.unwrap(),
        PeerAddressOutcome::Ready
    );
    assert!(phone.node.dial_addrs(pc_id).contains(&typed));
    phone.node.shutdown().await;
    let TestDevice { node, dir, .. } = phone;
    drop(node);
    let phone = start_in(dir, "Pixel", DeviceKind::Phone).await;
    assert_eq!(phone.node.peer_address(pc_id).unwrap().as_deref(), Some("100.64.0.9:5000"));
    assert!(phone.node.dial_addrs(pc_id).contains(&typed), "dialed after the restart");
    assert!(phone.node.peer_reach(pc_id).unwrap().is_some(), "what the PC said is kept");

    assert_eq!(phone.node.set_peer_address(pc_id, "").await.unwrap(), PeerAddressOutcome::Cleared);
    assert_eq!(phone.node.peer_address(pc_id).unwrap(), None);
    assert!(!phone.node.dial_addrs(pc_id).contains(&typed));
    assert_eq!(phone.node.set_peer_address(pc_id, "http://x").await.unwrap(), PeerAddressOutcome::Invalid);
    assert_eq!(phone.node.peer_address(pc_id).unwrap(), None, "nothing saved");

    // A public address with Away mode off: saved, never dialed.
    let public: std::net::IpAddr = "203.0.113.7".parse().unwrap();
    assert_eq!(
        phone.node.set_peer_address(pc_id, "203.0.113.7").await.unwrap(),
        PeerAddressOutcome::NotAllowed
    );
    assert_eq!(phone.node.peer_address(pc_id).unwrap().as_deref(), Some("203.0.113.7"));
    assert!(phone.node.dial_addrs(pc_id).iter().all(|a| a.ip() != public));
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnects_after_a_restart() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let old_ports: std::collections::BTreeSet<u16> =
        phone.node.direct_addrs().await.iter().map(SocketAddr::port).collect();
    // The phone restarts (app update, reboot...).
    phone.node.shutdown().await;
    wait_for(&mut pc, "peer offline", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    let ports = |addrs: Vec<SocketAddr>| {
        addrs.iter().map(SocketAddr::port).collect::<std::collections::BTreeSet<_>>()
    };
    // A restart is a new process: the old node and its sockets are gone.
    let TestDevice { node: old_node, dir, .. } = phone;
    drop(old_node);
    let mut phone = start_in(dir, "Pixel", DeviceKind::Phone).await;
    // The port is kept, unless something else took it in the meantime
    // (other tests run in parallel); then any free port is fine.
    let new_ports = ports(phone.node.direct_addrs().await);
    if new_ports != old_ports {
        let taken = old_ports.iter().any(|p| std::net::UdpSocket::bind(("0.0.0.0", *p)).is_err());
        assert!(taken, "the port is kept across restarts when it's free: {old_ports:?} -> {new_ports:?}");
    }
    assert_eq!(phone.node.device_id(), phone_id, "identity survives the restart");
    assert_eq!(phone.node.paired_devices().unwrap().len(), 1, "pairing survives the restart");

    wait_online(&mut phone, pc_id).await;
    wait_online(&mut pc, phone_id).await;
    with_timeout("ring after reconnect", pc.node.ring(phone_id, true)).await.expect("ring works again");
}

/// "Stop reconnecting" (GitHub #48): the device disconnects and stays
/// disconnected, though the other side keeps dialing, across a restart too,
/// until it's turned back on.
#[tokio::test(flavor = "multi_thread")]
async fn stop_reconnecting_keeps_a_device_disconnected_until_turned_back_on() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let offline = |dev: &TestDevice| {
        dev.node.paired_devices().unwrap().iter().all(|d| !matches!(d.link, LinkState::Online { .. }))
    };

    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_for(&mut phone, "reconnect off", |e| match e {
        NodeEvent::ReconnectChanged { device, on: false } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    wait_for(&mut pc, "peer offline", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(!phone.node.paired_devices().unwrap()[0].reconnect);
    assert!(pc.node.paired_devices().unwrap()[0].reconnect, "only the phone stopped");
    // The PC dials again with its backoff (1 s, then 2 s); the phone refuses.
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(offline(&pc) && offline(&phone), "still disconnected while the PC keeps dialing");

    // Kept across a restart.
    phone.node.shutdown().await;
    let TestDevice { node: old_node, dir, .. } = phone;
    drop(old_node);
    let mut phone = start_in(dir, "Pixel", DeviceKind::Phone).await;
    assert!(!phone.node.paired_devices().unwrap()[0].reconnect, "the setting survives a restart");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(offline(&pc) && offline(&phone), "still disconnected after the restart");

    // Reconnect: it dials right away.
    phone.node.set_reconnect(pc_id, true).unwrap();
    wait_online(&mut phone, pc_id).await;
    wait_online(&mut pc, phone_id).await;
    assert!(phone.node.paired_devices().unwrap()[0].reconnect);
    // Both sides dial at once after the switch, so the first link can still be replaced by the
    // second just after "online": the ring has to work within a moment, not on the first try.
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        match with_timeout("ring after reconnecting", pc.node.ring(phone_id, true)).await {
            Ok(_) => break,
            Err(_) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(e) => panic!("ring works again: {e:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_stopped_and_started_again_in_the_same_process_reconnects() {
    // With its background connection off, the phone app stops the node when it goes to the
    // background and starts a new one when it's opened, in the same process, while the old
    // handle may still be around. Stopping has to let go of everything a new node binds.
    let usb_base = loop {
        let base = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let Some(last) = base.checked_add(g7link_core::USB_PORT_COUNT) else { continue };
        if (base..=last).all(|p| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok()) {
            break base;
        }
    };
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = start_usb_device("Pixel", DeviceKind::Phone, Some(usb_base), &[]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let usb_port = phone.node.usb_port().expect("the USB listener is up");

    for round in 0..3 {
        phone.node.shutdown().await;
        wait_for(&mut pc, "the phone goes offline", |e| match e {
            NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if *device == phone_id => {
                Some(())
            }
            _ => None,
        })
        .await;
        assert!(phone.node.paired_devices().is_ok(), "a stopped node still answers what it stores");
        assert!(matches!(phone.node.ring(pc_id, true).await, Err(Error::Offline)), "and has no connections");

        let TestDevice { node: stopped, dir, .. } = phone;
        phone = start_usb_device_in(dir, "Pixel", DeviceKind::Phone, Some(usb_base), &[]).await;
        drop(stopped);
        assert_eq!(phone.node.device_id(), phone_id, "round {round}: same identity");
        assert_eq!(phone.node.usb_port(), Some(usb_port), "round {round}: the USB port was let go");

        wait_online(&mut phone, pc_id).await;
        wait_online(&mut pc, phone_id).await;
        with_timeout("ring after starting again", pc.node.ring(phone_id, round % 2 == 0))
            .await
            .expect("connected again");
    }
}

// ---- Disconnects (plans/disconnects.md §5) ----

#[tokio::test(flavor = "multi_thread")]
async fn a_network_change_doesnt_close_a_session_whose_peer_is_busy() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    phone.platform.set_delay("set_clipboard", Duration::from_secs(3));
    let copying = {
        let pc = pc.node.clone();
        tokio::spawn(async move { pc.send_clipboard(phone_id, "hello".into()).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    drain(&mut pc);
    pc.node.network_changed().await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let offline = drain(&mut pc).into_iter().any(|e| {
        matches!(e, NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if device == phone_id)
    });
    assert!(!offline, "the session closed");
    with_timeout("copy", copying).await.unwrap().unwrap();
    assert!(ping(&pc, phone_id).await < Duration::from_secs(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_of_network_changes_sends_one_ping() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let serials = (pc.node.debug_session_serial(phone_id), phone.node.debug_session_serial(pc_id));
    let pings = |dev: &TestDevice, peer| dev.node.wire_counters(peer).unwrap().heartbeat_pings;
    let before = (pings(&pc, phone_id), pings(&phone, pc_id));
    for _ in 0..20 {
        pc.node.network_changed().await;
        phone.node.network_changed().await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!((pc.node.debug_session_serial(phone_id), phone.node.debug_session_serial(pc_id)), serials);
    let after = (pings(&pc, phone_id), pings(&phone, pc_id));
    assert!(after.0 - before.0 <= 1 && after.1 - before.1 <= 1, "{before:?} → {after:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_survives_a_moment_with_no_direct_path() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    let serial = pc.node.debug_session_serial(phone_id);
    tokio::time::sleep(Duration::from_secs(5)).await;
    pc.node.debug_refuse_paths(true);
    pc.node.network_changed().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    pc.node.debug_refuse_paths(false);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(pc.node.debug_session_serial(phone_id), serial, "the session stayed up");
}

#[tokio::test(flavor = "multi_thread")]
async fn three_quick_drops_still_reconnect_at_once() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    for round in 0..3 {
        drain(&mut pc);
        pc.node.debug_close_session(phone_id);
        let started = std::time::Instant::now();
        wait_online(&mut pc, phone_id).await;
        assert!(started.elapsed() < Duration::from_secs(3), "round {round}: {:?}", started.elapsed());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dial_that_lands_on_a_live_session_doesnt_replace_it() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    // Settled, and heard from.
    tokio::time::sleep(Duration::from_secs(4)).await;
    ping(&pc, phone_id).await;
    let serial = pc.node.debug_session_serial(phone_id);
    with_timeout("dial", pc.node.debug_dial(phone_id)).await.unwrap();
    assert_eq!(pc.node.debug_session_serial(phone_id), serial);
    assert!(phone.node.debug_session_serial(pc_id).is_some());
    assert!(ping(&pc, phone_id).await < Duration::from_secs(1));
}
