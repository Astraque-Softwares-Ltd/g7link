// SPDX-License-Identifier: MPL-2.0
use std::net::SocketAddr;

use g7link_core::{
    Battery, DeviceKind, Error, FeatureState, LinkState, NodeEvent, PowerLevel,
    features::{Effort, Upgrade, UpgradeAction},
};

use crate::harness::{
    TestDevice, device, device_with, info, pair_qr, start_in, wait_feature, wait_for, with_timeout,
};

#[tokio::test(flavor = "multi_thread")]
async fn update_hints_reach_peers_now_and_on_connect() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    // Heard before the phone connects: it gets it once they're connected.
    pc.node.announce_update("stable".into(), "0.1.5".into()).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();
    let hint = |e: &NodeEvent| match e {
        NodeEvent::UpdateHint { device, channel, version } if *device == pc_id => {
            Some((channel.clone(), version.clone()))
        }
        _ => None,
    };
    assert_eq!(wait_for(&mut phone, "stored hint", hint).await, ("stable".to_owned(), "0.1.5".to_owned()));

    // Heard while connected: sent right away. A malformed one isn't sent.
    pc.node.announce_update("beta".into(), "0.1.6".into()).await;
    pc.node.announce_update("nightly".into(), "0.1.6-nightly.3".into()).await;
    assert_eq!(
        wait_for(&mut phone, "live hint", hint).await,
        ("nightly".to_owned(), "0.1.6-nightly.3".to_owned())
    );

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn local_stop_clears_the_initiators_ring_state() {
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut tablet = device("Tablet", DeviceKind::Phone).await;
    pair_qr(&mut phone, &mut pc).await;
    pair_qr(&mut phone, &mut tablet).await;

    for target in [&pc, &tablet] {
        let target_id = target.node.device_id();
        phone.node.ring(target_id, true).await.unwrap();
        wait_for(&mut phone, "remote ring started", |event| match event {
            NodeEvent::RemoteRing { device, on: true } if *device == target_id => Some(()),
            _ => None,
        })
        .await;

        target.node.stop_ringing().await;
        wait_for(&mut phone, "remote ring stopped", |event| match event {
            NodeEvent::RemoteRing { device, on: false } if *device == target_id => Some(()),
            _ => None,
        })
        .await;
        assert_eq!(*target.platform.rings.lock().unwrap(), [true, false]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ring_and_battery_flow_between_devices() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    with_timeout("ring", pc.node.ring(phone_id, true)).await.expect("ring succeeds");
    with_timeout("stop ring", pc.node.ring(phone_id, false)).await.expect("stop succeeds");
    assert_eq!(*phone.platform.rings.lock().unwrap(), vec![true, false]);

    let battery = Battery {
        level: 82,
        charging: true,
        plugged: Some("usb".into()),
        full_in: Some(28),
        cell_bars: Some(4),
        cell_type: Some("5G".into()),
        wifi_bars: Some(3),
    };
    phone.node.update_battery(battery.clone()).await;
    let received = wait_for(&mut pc, "battery", |e| match e {
        NodeEvent::Battery { device, battery } if *device == phone_id => Some(battery.clone()),
        _ => None,
    })
    .await;
    assert_eq!(received, battery);

    let mut renamed = info("Pixel 9 Pro", DeviceKind::Phone);
    renamed.accent = Some(0xFF65558F);
    renamed.screen = Some(g7link_core::ScreenShape {
        v: 1,
        aspect: 0.45,
        corners: Some(g7link_core::ScreenCorners { tl: 0.088, tr: 0.088, br: 0.088, bl: 0.088 }),
        cutouts: vec![g7link_core::ScreenRect { x: 0.46, y: 0.018, w: 0.08, h: 0.036 }],
        cutout_path: None,
    });
    phone.node.update_device_info(renamed.clone()).await;
    let info = wait_for(&mut pc, "rename", |e| match e {
        NodeEvent::PeerInfoChanged { device, info } if *device == phone_id && info.name == "Pixel 9 Pro" => {
            Some(info.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(info, renamed);
    let stored = &pc.node.paired_devices().unwrap()[0].info;
    assert_eq!(stored.name, "Pixel 9 Pro", "rename is persisted");
    assert_eq!(stored.screen, renamed.screen, "screen geometry is persisted");
    let _ = pc_id;
}

#[tokio::test(flavor = "multi_thread")]
async fn capabilities_follow_power_and_toggles() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Right after connecting, the PC knows what the phone offers.
    let matrix = pc.node.capabilities(phone_id).unwrap();
    assert_eq!(matrix.state("device.find_phone"), Some(FeatureState::Available));
    let elevated =
        Upgrade { action: UpgradeAction::RaisePower(PowerLevel::Elevated), effort: Effort::Minutes(2) };
    assert_eq!(matrix.state("clipboard.auto_phone_to_pc"), Some(FeatureState::Locked { upgrade: elevated }));
    // Both devices compute the same matrix for the pair.
    assert_eq!(phone.node.capabilities(pc_id).unwrap().features, matrix.features);

    // The phone is raised to Elevated and now offers automatic clipboard.
    phone.node.update_power(PowerLevel::Elevated, vec!["clip.read.auto".into(), "clip.write".into()]).await;
    wait_feature(&mut pc, phone_id, "clipboard.auto_phone_to_pc", |s| *s == FeatureState::Available).await;

    // The PC user turns clipboard off for this phone.
    pc.node.set_device_toggle(phone_id, "clipboard", false).unwrap();
    let state =
        wait_feature(&mut pc, phone_id, "clipboard.pc_to_phone", |s| *s != FeatureState::Available).await;
    assert_eq!(
        state,
        FeatureState::Locked {
            upgrade: Upgrade {
                action: UpgradeAction::EnableDeviceToggle("clipboard"),
                effort: Effort::Instant
            }
        }
    );
    let toggles = pc.node.device_toggles(phone_id).unwrap();
    assert!(toggles.contains(&("clipboard", false)) && toggles.contains(&("photos", true)));
    assert!(matches!(pc.node.set_device_toggle(phone_id, "no-such-toggle", true), Err(Error::Unsupported)));

    // What the phone offered is remembered while it's offline.
    phone.node.shutdown().await;
    wait_for(&mut pc, "peer offline", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    pc.node.set_device_toggle(phone_id, "clipboard", true).unwrap();
    let matrix = pc.node.capabilities(phone_id).unwrap();
    assert_eq!(matrix.state("clipboard.auto_phone_to_pc"), Some(FeatureState::Available));
}

/// A device relays Wake-on-LAN only for an address one of its paired PCs
/// gave as its own (#74 audit), never for any MAC another device names.
#[tokio::test(flavor = "multi_thread")]
async fn wake_relay_is_only_for_a_paired_pcs_own_address() {
    use g7link_core::{PC_WAKE, PcWakeInfo};
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[PC_WAKE]).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pc.node
        .set_wake_info(PcWakeInfo {
            macs: vec!["00:00:5E:00:53:01".into()],
            broadcasts: vec!["127.255.255.255".into()],
        })
        .await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    wait_for(&mut phone, "wake info", |e| match e {
        NodeEvent::WakeInfoChanged { device, can_wake: true } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    let loopback = Some(std::net::Ipv4Addr::new(127, 255, 255, 255));

    // The PC's own address: the phone relays it.
    with_timeout(
        "relay own",
        pc.node.wake_via_relay(&phone_id, [0x00, 0x00, 0x5e, 0x00, 0x53, 0x01], loopback),
    )
    .await
    .expect("a paired PC's own address is relayed");
    // Any other address: refused.
    let other = with_timeout(
        "relay other",
        pc.node.wake_via_relay(&phone_id, [0x02, 0x11, 0x22, 0x33, 0x44, 0x55], loopback),
    )
    .await;
    assert!(matches!(other, Err(Error::Denied)), "{other:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn wake_info_syncs_persists_respects_toggle_and_sends_magic_packet() {
    use g7link_core::{PC_WAKE, PcWakeInfo, magic_packet};
    use std::net::Ipv4Addr;

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[PC_WAKE]).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;

    pc.node
        .set_wake_info(PcWakeInfo {
            macs: vec!["00:00:5E:00:53:01".into()],
            broadcasts: vec!["192.168.1.255".into()],
        })
        .await;

    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Initial wake info arrives on connect and is stored on the phone.
    wait_for(&mut phone, "initial wake info", |e| match e {
        NodeEvent::WakeInfoChanged { device, can_wake: true } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(
        phone.node.wake_info(pc_id).unwrap(),
        Some(PcWakeInfo { macs: vec!["00:00:5e:00:53:01".into()], broadcasts: vec!["192.168.1.255".into()] })
    );
    assert!(phone.node.paired_devices().unwrap().iter().any(|d| d.id == pc_id && d.can_wake));

    // Adapter change on the PC updates connected phones immediately.
    pc.node
        .set_wake_info(PcWakeInfo {
            macs: vec!["00:00:5E:00:53:01".into(), "aa-bb-cc-dd-ee-ff".into()],
            broadcasts: vec!["192.168.1.255".into(), "10.0.0.255".into()],
        })
        .await;
    let phone_node = phone.node.clone();
    wait_for(&mut phone, "updated wake info", |e| match e {
        NodeEvent::WakeInfoChanged { device, can_wake: true }
            if *device == pc_id
                && phone_node
                    .wake_info(pc_id)
                    .ok()
                    .flatten()
                    .is_some_and(|w| w.macs.len() == 2 && w.broadcasts.len() == 2) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;

    // Turning `pc_actions` off on the PC clears the phone's stored wake info; turning it back on restores it.
    pc.node.set_device_toggle(phone_id, "pc_actions", false).unwrap();
    wait_for(&mut phone, "wake info cleared", |e| match e {
        NodeEvent::WakeInfoChanged { device, can_wake: false } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(phone.node.wake_info(pc_id).unwrap(), None);
    assert!(matches!(phone.node.wake(pc_id).await, Err(Error::Unsupported)));

    pc.node.set_device_toggle(phone_id, "pc_actions", true).unwrap();
    wait_for(&mut phone, "wake info restored", |e| match e {
        NodeEvent::WakeInfoChanged { device, can_wake: true } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;

    // The PC goes offline and the phone restarts: stored wake info survives across restarts.
    pc.node.shutdown().await;
    phone.node.shutdown().await;
    let TestDevice { node, dir, .. } = phone;
    drop(node);
    let phone = start_in(dir, "Pixel", DeviceKind::Phone).await;
    assert!(phone.node.paired_devices().unwrap().iter().any(|d| d.id == pc_id && d.can_wake));

    // Waking the offline PC sends the 102-byte magic packet over UDP.
    let listener = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    phone.node.wake_on_ports(pc_id, &[port], &[Ipv4Addr::LOCALHOST]).await.unwrap();

    let mut buf = [0u8; 256];
    let (n, _) = with_timeout("receive magic packet", listener.recv_from(&mut buf)).await.unwrap();
    assert_eq!(n, 102);
    assert_eq!(&buf[..102], &magic_packet(&[0x00, 0x00, 0x5E, 0x00, 0x53, 0x01])[..]);
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn material_you_accent_syncs_updates_live_and_persists_offline() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;

    // Set initial Material You seed on the phone before pairing.
    phone.node.update_accent(Some(0xFF8A_5100)).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    let paired = pc.node.paired_devices().unwrap();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].info.accent, Some(0xFF8A_5100));

    // Live wallpaper change on the phone sends HelloUpdate via update_accent.
    phone.node.update_accent(Some(0xFF00_FF00)).await;
    let info1 = wait_for(&mut pc, "accent updated to green", |e| match e {
        NodeEvent::PeerInfoChanged { device, info }
            if *device == phone_id && info.accent == Some(0xFF00_FF00) =>
        {
            Some(info.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(info1.accent, Some(0xFF00_FF00));
    assert_eq!(pc.node.paired_devices().unwrap()[0].info.accent, Some(0xFF00_FF00));

    // When the phone later updates DeviceInfo with accent = None (e.g. name change),
    // the PC preserves the phone's last stored seed in SQLite and in PeerInfoChanged.
    let mut renamed = info("Pixel Pro", DeviceKind::Phone);
    renamed.accent = None;
    phone.node.update_device_info(renamed).await;
    let info2 = wait_for(&mut pc, "renamed with preserved accent", |e| match e {
        NodeEvent::PeerInfoChanged { device, info } if *device == phone_id && info.name == "Pixel Pro" => {
            Some(info.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(info2.accent, Some(0xFF00_FF00));
    assert_eq!(pc.node.paired_devices().unwrap()[0].info.accent, Some(0xFF00_FF00));
}

#[tokio::test(flavor = "multi_thread")]
async fn battery_signal_strength_and_peer_diagnostics_flow() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (_pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // 1. Signal strength fields in Battery flow intact and clamp/sanitize on the wire.
    let signal_battery = Battery {
        level: 64,
        charging: false,
        plugged: None,
        full_in: None,
        cell_bars: Some(4),
        cell_type: Some("5G".into()),
        wifi_bars: Some(3),
    };
    phone.node.update_battery(signal_battery.clone()).await;
    let received = wait_for(&mut pc, "battery with signal", |e| match e {
        NodeEvent::Battery { device, battery } if *device == phone_id => Some(battery.clone()),
        _ => None,
    })
    .await;
    assert_eq!(received, signal_battery);

    // 2. PeerDiagnostics starts empty when mDNS is disabled in test harness, and records
    //    LAN sightings and dial failures accurately.
    let initial = pc.node.peer_diagnostics(&phone_id);
    assert_eq!(initial.mdns_seen_ago_secs, None);
    assert!(initial.mdns_addrs.is_empty());
    assert_eq!(initial.dial_failures, 0);

    let lan_addr: SocketAddr = "192.168.1.55:4242".parse().unwrap();
    pc.node.record_lan_sighting(phone_id, vec![lan_addr]);
    pc.node.record_dial_failure(phone_id);
    pc.node.record_dial_failure(phone_id);

    let diag = pc.node.peer_diagnostics(&phone_id);
    assert!(diag.mdns_seen_ago_secs.is_some_and(|s| s < 5));
    assert_eq!(diag.mdns_addrs, vec![lan_addr]);
    assert_eq!(diag.dial_failures, 2);

    // 3. Unpairing clears LAN sighting and dial failure diagnostics for the peer.
    with_timeout("unpair", pc.node.unpair(phone_id)).await.unwrap();
    let cleared = pc.node.peer_diagnostics(&phone_id);
    assert_eq!(cleared.mdns_seen_ago_secs, None);
    assert!(cleared.mdns_addrs.is_empty());
    assert_eq!(cleared.dial_failures, 0);

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lan_sightings_are_capped_and_paired_devices_keep_theirs() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    let addr = |i: u16| SocketAddr::from(([192, 168, 1, 2], 40_000 + i));
    let stranger = |i: u16| {
        let mut id = [0u8; 32];
        id[..2].copy_from_slice(&i.to_le_bytes());
        g7link_core::DeviceId(id)
    };
    pc.node.record_lan_sighting(phone_id, vec![addr(0)]);
    for i in 0..300 {
        pc.node.record_lan_sighting(stranger(i), (0..20).map(addr).collect());
    }

    // Anyone on the LAN can announce identities: the oldest strangers made room, the paired
    // phone kept its sighting, and each keeps a bounded number of addresses.
    assert_eq!(pc.node.peer_diagnostics(&stranger(0)).mdns_seen_ago_secs, None);
    assert_eq!(pc.node.peer_diagnostics(&stranger(299)).mdns_addrs.len(), 16);
    assert_eq!(pc.node.peer_diagnostics(&phone_id).mdns_addrs, vec![addr(0)]);

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}
