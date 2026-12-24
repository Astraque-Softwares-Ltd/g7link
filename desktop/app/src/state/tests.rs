// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use g7link_core::{ConnectionPath, DeviceKind, NodeEvent, PairingEvent};

use super::*;

mod notifications;
mod transfers;

fn paired(n: u8, at: i64) -> PairedDevice {
    PairedDevice {
        id: DeviceId([n; 32]),
        info: DeviceInfo {
            name: format!("Phone {n}"),
            kind: DeviceKind::Phone,
            os: "android".into(),
            os_ver: "16".into(),
            model: None,
            accent: None,
            screen: None,
            install_id: None,
            maker: None,
            distro: None,
        },
        paired_at: at,
        link: LinkState::Offline { last_seen: None },
        can_wake: false,
        reconnect: true,
    }
}

#[test]
fn devices_follow_core_events() {
    let mut s = AppState::default();
    assert_eq!(s.apply(&NodeEvent::DeviceAdded(paired(2, 20))), Changes::DEVICES);
    assert_eq!(s.apply(&NodeEvent::DeviceAdded(paired(1, 10))), Changes::DEVICES);
    assert_eq!(s.devices.iter().map(|d| d.paired_at).collect::<Vec<_>>(), [10, 20], "kept in pairing order");

    let online = LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 4 };
    let id = DeviceId([1; 32]);
    assert_eq!(
        s.apply(&NodeEvent::LinkChanged { device: id, link: online.clone() }),
        Changes::DEVICES | Changes::DEVICE_METRICS
    );
    assert_eq!(
        s.apply(&NodeEvent::LinkChanged { device: id, link: online }),
        Changes::NONE,
        "no change, no refresh"
    );
    assert_eq!(
        s.apply(&NodeEvent::LinkChanged {
            device: id,
            link: LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 9 }
        }),
        Changes::DEVICE_METRICS,
        "RTT-only update emits DEVICE_METRICS without DEVICES"
    );
    let battery = Battery {
        level: 50,
        charging: false,
        plugged: None,
        full_in: None,
        cell_bars: None,
        cell_type: None,
        wifi_bars: None,
    };
    assert_eq!(
        s.apply(&NodeEvent::Battery { device: id, battery: battery.clone() }),
        Changes::DEVICE_METRICS
    );
    assert_eq!(s.device(&id).unwrap().battery, Some(battery));

    // Events about unknown devices are ignored.
    assert_eq!(
        s.apply(&NodeEvent::PeerPowerChanged { device: DeviceId([9; 32]), power: PowerLevel::Elevated }),
        Changes::NONE
    );

    assert_eq!(s.apply(&NodeEvent::DeviceRemoved(id)), Changes::DEVICES);
    assert_eq!(s.devices.len(), 1);
}

#[test]
fn the_reason_a_device_is_offline_goes_when_it_connects() {
    use g7link_core::Cause;
    let mut s = AppState::default();
    s.apply(&NodeEvent::DeviceAdded(paired(1, 10)));
    let id = DeviceId([1; 32]);
    let why = Some(Why { cause: Cause::PeerAsleep, own_net_ok: false, on_wifi: false, on_peer: false });
    let said = NodeEvent::WhyOffline { device: id, why };
    assert_eq!(s.apply(&said), Changes::DEVICES);
    assert_eq!(s.device(&id).unwrap().why, why);
    assert_eq!(s.apply(&said), Changes::NONE, "the same reason again");
    s.apply(&NodeEvent::LinkChanged { device: id, link: LinkState::Connecting });
    assert_eq!(s.device(&id).unwrap().why, why, "trying isn't connected");

    let online = LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 4 };
    s.apply(&NodeEvent::LinkChanged { device: id, link: online });
    assert_eq!(s.device(&id).unwrap().why, None);
    // One that was on its way when the device connected.
    assert_eq!(s.apply(&said), Changes::NONE);
    s.apply(&NodeEvent::LinkChanged { device: id, link: LinkState::Offline { last_seen: Some(5) } });
    assert_eq!(s.device(&id).unwrap().why, None, "a new drop starts without one");

    s.apply(&said);
    assert_eq!(s.apply(&NodeEvent::WhyOffline { device: id, why: None }), Changes::DEVICES);
    assert_eq!(s.device(&id).unwrap().why, None);
}

#[test]
fn online_devices_sort_before_offline_devices() {
    let mut s = AppState::default();
    s.apply(&NodeEvent::DeviceAdded(paired(1, 10)));
    s.apply(&NodeEvent::DeviceAdded(paired(2, 20)));
    assert_eq!(s.devices[0].id, DeviceId([1; 32]));
    assert_eq!(s.devices[1].id, DeviceId([2; 32]));

    let online = LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 3 };
    assert_eq!(
        s.apply(&NodeEvent::LinkChanged { device: DeviceId([2; 32]), link: online }),
        Changes::DEVICES | Changes::DEVICE_METRICS
    );
    assert_eq!(s.devices[0].id, DeviceId([2; 32]), "online device moves to index 0");
    assert_eq!(s.devices[1].id, DeviceId([1; 32]));
}

#[test]
fn pairing_flow() {
    let mut s = AppState::default();
    let peer = DeviceId([3; 32]);
    // A failure nobody is looking at doesn't open the pairing screen.
    assert_eq!(s.apply(&NodeEvent::Pairing(PairingEvent::Failed(PairingFailure::Rejected))), Changes::NONE);

    s.set_pairing(PairingView::Starting);
    let code = PairingEvent::SasCode { peer, code: "123456".into() };
    assert_eq!(s.apply(&NodeEvent::Pairing(code)), Changes::PAIRING);
    assert_eq!(s.pairing, PairingView::Comparing { peer, code: "123456".into() });

    let mut device = paired(3, 30);
    device.info.name = "Pixel".into();
    s.apply(&NodeEvent::Pairing(PairingEvent::Paired(device)));
    assert_eq!(s.pairing, PairingView::Paired { device: peer, name: "Pixel".into() });

    s.apply(&NodeEvent::Pairing(PairingEvent::Failed(PairingFailure::Expired)));
    assert_eq!(s.pairing, PairingView::Failed(PairingFailure::Expired));
}

#[test]
fn a_phone_asking_for_bluetooth_shows_until_it_is_removed() {
    let mut s = AppState::default();
    s.apply(&NodeEvent::DeviceAdded(paired(5, 10)));
    let id = DeviceId([5; 32]);
    assert_eq!(s.apply(&NodeEvent::BleLinkRequested { device: id }), Changes::REMOTE);
    assert_eq!(s.ble_prompt, Some(id));
    assert_eq!(s.apply(&NodeEvent::BleLinkRequested { device: id }), Changes::NONE);
    assert!(s.apply(&NodeEvent::DeviceRemoved(id)).intersects(Changes::REMOTE));
    assert_eq!(s.ble_prompt, None);
}

#[test]
fn the_agents_prompt_appears_once_and_clears_on_unpair() {
    let mut s = AppState::default();
    s.apply(&NodeEvent::DeviceAdded(paired(6, 10)));
    let id = DeviceId([6; 32]);
    assert_eq!(s.apply(&NodeEvent::AgentsRequested { device: id }), Changes::REMOTE);
    assert_eq!(s.agents_prompt, Some(id));
    assert_eq!(s.apply(&NodeEvent::AgentsRequested { device: id }), Changes::NONE, "once");
    assert_eq!(s.remote_prompt, None, "its own prompt, not the remote input one");
    assert!(s.apply(&NodeEvent::DeviceRemoved(id)).intersects(Changes::REMOTE));
    assert_eq!(s.agents_prompt, None);
}

#[test]
fn the_sessions_prompt_appears_once_and_clears_on_unpair() {
    let mut s = AppState::default();
    s.apply(&NodeEvent::DeviceAdded(paired(6, 10)));
    let id = DeviceId([6; 32]);
    assert_eq!(s.apply(&NodeEvent::AgentSessionsRequested { device: id }), Changes::REMOTE);
    assert_eq!(s.agent_sessions_prompt, Some(id));
    assert_eq!(s.apply(&NodeEvent::AgentSessionsRequested { device: id }), Changes::NONE, "once");
    assert_eq!(s.agents_prompt, None, "its own prompt, not the first one");
    assert!(s.apply(&NodeEvent::DeviceRemoved(id)).intersects(Changes::REMOTE));
    assert_eq!(s.agent_sessions_prompt, None);
}

#[test]
fn the_reply_prompt_appears_once_and_clears_on_unpair() {
    let mut s = AppState::default();
    s.apply(&NodeEvent::DeviceAdded(paired(7, 10)));
    let id = DeviceId([7; 32]);
    assert_eq!(s.apply(&NodeEvent::AgentReplyRequested { device: id }), Changes::REMOTE);
    assert_eq!(s.agent_reply_prompt, Some(id));
    assert_eq!(s.apply(&NodeEvent::AgentReplyRequested { device: id }), Changes::NONE, "once");
    assert_eq!(s.agent_sessions_prompt, None, "its own prompt, not the sessions one");
    assert!(s.apply(&NodeEvent::DeviceRemoved(id)).intersects(Changes::REMOTE));
    assert_eq!(s.agent_reply_prompt, None);
}

#[test]
fn ringing_and_discovery() {
    let mut s = AppState::default();
    let id = DeviceId([4; 32]);
    assert_eq!(s.apply(&NodeEvent::Ring { device: id, on: true }), Changes::RINGING);
    assert_eq!(s.ringing_from, Some(id));
    assert_eq!(s.apply(&NodeEvent::Ring { device: id, on: true }), Changes::NONE);
    s.apply(&NodeEvent::Ring { device: id, on: false });
    assert_eq!(s.ringing_from, None);

    let found = DiscoveredDevice { id, name: Some("Pixel".into()) };
    assert_eq!(s.apply(&NodeEvent::Discovered(found.clone())), Changes::DISCOVERED);
    assert_eq!(s.apply(&NodeEvent::Discovered(found)), Changes::NONE);
    assert_eq!(s.name_of(&id).as_deref(), Some("Pixel"));
    assert_eq!(s.apply(&NodeEvent::DiscoveryExpired(id)), Changes::DISCOVERED);
    assert!(s.discovered.is_empty());
}

#[test]
fn hub_notifies_interested_listeners_and_drops_dead_ones() {
    let hub = Hub::new();
    let devices = Arc::new(AtomicUsize::new(0));
    let pairing = Arc::new(AtomicUsize::new(0));
    let d = devices.clone();
    hub.subscribe(Changes::DEVICES, move || {
        d.fetch_add(1, Ordering::SeqCst);
        true
    });
    let p = pairing.clone();
    hub.subscribe(Changes::PAIRING, move || p.fetch_add(1, Ordering::SeqCst) < 1);
    assert_eq!((devices.load(Ordering::SeqCst), pairing.load(Ordering::SeqCst)), (1, 1), "initial sync");

    hub.update(|s| s.apply(&NodeEvent::DeviceAdded(paired(1, 1))));
    assert_eq!(devices.load(Ordering::SeqCst), 2);
    assert_eq!(pairing.load(Ordering::SeqCst), 1, "not interested");

    // The pairing listener reports it's gone on its next call...
    hub.update(|s| s.set_pairing(PairingView::Starting));
    hub.update(|s| s.set_pairing(PairingView::Idle));
    // ...and isn't called again.
    assert_eq!(pairing.load(Ordering::SeqCst), 2);
    hub.update(|_| Changes::NONE);
    assert_eq!(devices.load(Ordering::SeqCst), 2, "empty changes notify nobody");
}

#[test]
fn phone_toggles_follow_events_and_clear_on_offline_or_unpair() {
    let mut s = AppState::default();
    let phone = DeviceId([1; 32]);
    s.apply(&NodeEvent::DeviceAdded(paired(1, 10)));
    let online = LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 4 };
    s.apply(&NodeEvent::LinkChanged { device: phone, link: online });

    let toggles = PhoneToggles {
        dnd: false,
        ringer: "ring".into(),
        flashlight: Some(false),
        volume: 60,
        brightness: 70,
        wifi: true,
        bluetooth: true,
        hotspot: None,
    };
    assert_eq!(
        s.apply(&NodeEvent::PhoneToggles { device: phone, toggles: toggles.clone() }),
        Changes::TOGGLES
    );
    assert_eq!(s.toggles.get(&phone), Some(&toggles));
    assert_eq!(s.apply(&NodeEvent::PhoneToggles { device: phone, toggles: toggles.clone() }), Changes::NONE);

    let offline = LinkState::Offline { last_seen: Some(100) };
    let changes = s.apply(&NodeEvent::LinkChanged { device: phone, link: offline });
    assert!(changes.intersects(Changes::TOGGLES));
    assert!(!s.toggles.contains_key(&phone));

    s.apply(&NodeEvent::PhoneToggles { device: phone, toggles });
    assert!(s.apply(&NodeEvent::DeviceRemoved(phone)).intersects(Changes::TOGGLES));
    assert!(s.toggles.is_empty());
}
