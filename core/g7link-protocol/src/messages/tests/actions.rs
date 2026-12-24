// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn a_ble_key_round_trips_and_never_shows_its_secret() {
    use super::{BleKey, is_bt_addr};
    let key = BleKey { secret: vec![0xAB; 32], bt_addr: Some("AA:BB:CC:DD:EE:0F".into()) };
    let mut bytes = Vec::new();
    ciborium::into_writer(&key, &mut bytes).unwrap();
    let back: BleKey = ciborium::from_reader(bytes.as_slice()).unwrap();
    assert_eq!(back, key);
    assert_eq!(back.secret(), Some([0xAB; 32]));
    assert_eq!(back.bt_addr(), Some("AA:BB:CC:DD:EE:0F"));
    let shown = format!("{key:?}");
    assert!(!shown.contains("171") && !shown.to_lowercase().contains("ab, ab"), "{shown}");

    let short = BleKey { secret: vec![1; 31], bt_addr: Some("not an address".into()) };
    assert_eq!(short.secret(), None);
    assert_eq!(short.bt_addr(), None);
    assert!(!is_bt_addr("AA:BB:CC:DD:EE:F"));
    assert!(!is_bt_addr("AA-BB-CC-DD-EE-FF"));
    assert!(!is_bt_addr("GG:BB:CC:DD:EE:FF"));
}

#[test]
fn magic_packet_has_sync_header_and_sixteen_mac_copies() {
    let mac = parse_mac("00-00-5E-00-53-01").unwrap();
    assert_eq!(mac, [0x00, 0x00, 0x5e, 0x00, 0x53, 0x01]);
    assert_eq!(format_mac(&mac), "00:00:5e:00:53:01");
    let pkt = magic_packet(&mac);
    assert_eq!(pkt.len(), 102);
    assert_eq!(&pkt[..6], &[0xff; 6]);
    for i in 0..16 {
        assert_eq!(&pkt[6 + i * 6..12 + i * 6], &mac);
    }
}

#[test]
fn ipv4_broadcast_from_ip_and_prefix() {
    use std::net::Ipv4Addr;
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 24), Some(Ipv4Addr::new(192, 168, 1, 255)));
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(10, 0, 12, 5), 16), Some(Ipv4Addr::new(10, 0, 255, 255)));
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(172, 16, 5, 10), 20), Some(Ipv4Addr::new(172, 16, 15, 255)));
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 10, 1), 30), Some(Ipv4Addr::new(192, 168, 10, 3)));
    // Invalid prefix lengths or non-routable LAN addresses.
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 0), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 31), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 32), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::UNSPECIFIED, 24), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::LOCALHOST, 8), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(169, 254, 10, 20), 16), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::new(224, 0, 0, 1), 24), None);
    assert_eq!(ipv4_broadcast(Ipv4Addr::BROADCAST, 24), None);
}

#[test]
fn wake_info_validates_sanitizes_and_round_trips() {
    let info = PcWakeInfo {
        macs: vec!["00:00:5e:00:53:01".into(), "00:00:5e:00:53:02".into()],
        broadcasts: vec!["192.168.1.255".into()],
    };
    assert!(info.is_valid());
    let debug = format!("{info:?}");
    assert!(!debug.contains("38:a7") && !debug.contains("192.168"), "{debug}");

    let env = Envelope::new(types::PC_WAKE_INFO, &info).unwrap();
    let back: PcWakeInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, info);

    let stored = info.to_storage_string();
    assert_eq!(PcWakeInfo::from_storage_str(&stored), Some(info.clone()));
    assert_eq!(PcWakeInfo::from_storage_str(""), None);

    // Empty wake_info (sent when pc_actions is turned off) is valid on the wire.
    let empty = PcWakeInfo::default();
    assert!(empty.is_valid());
    assert_eq!(empty.to_storage_string(), "");

    // Invalid MACs and broadcast addresses are rejected by is_valid and stripped by sanitized.
    for bad_mac in [
        "",
        "00:00:00:00:00:00",
        "ff:ff:ff:ff:ff:ff",
        "FF-FF-FF-FF-FF-FF",
        "00:00:5e:00:53",
        "00:00:5e:00:53:01:00",
        "00:00:5e:00:53:zz",
    ] {
        assert!(!PcWakeInfo { macs: vec![bad_mac.into()], broadcasts: vec![] }.is_valid(), "{bad_mac}");
    }
    for bad_ip in ["", "0.0.0.0", "127.0.0.1", "169.254.1.255", "224.0.0.251", "not-an-ip"] {
        assert!(
            !PcWakeInfo { macs: vec!["00:00:5e:00:53:01".into()], broadcasts: vec![bad_ip.into()] }
                .is_valid(),
            "{bad_ip}"
        );
    }

    let messy = PcWakeInfo {
        macs: vec!["00-00-5E-00-53-01".into(), "00:00:5e:00:53:01".into(), "00:00:00:00:00:00".into()],
        broadcasts: vec!["192.168.1.255".into(), "192.168.1.255".into(), "127.0.0.1".into()],
    }
    .sanitized();
    assert_eq!(messy.macs, vec!["00:00:5e:00:53:01"]);
    assert_eq!(messy.broadcasts, vec!["192.168.1.255"]);
}

#[test]
fn link_open_says_whether_the_user_shared_it() {
    #[derive(Serialize)]
    struct OldLinkOpen {
        url: String,
    }
    let old = Envelope::new(types::LINK_OPEN, &OldLinkOpen { url: "https://a.example".into() }).unwrap();
    let back: LinkOpen = Envelope::from_cbor(&old.to_cbor()).unwrap().body().unwrap();
    assert!(!back.user_shared, "an older sender's link asks first");

    let shared = LinkOpen { url: "https://a.example".into(), title: None, user_shared: true };
    let env = Envelope::new(types::LINK_OPEN, &shared).unwrap();
    let back: LinkOpen = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, shared);

    let asked = LinkOpen { user_shared: false, ..shared };
    let plain = Envelope::new(types::LINK_OPEN, &asked).unwrap();
    assert_eq!(plain.to_cbor(), old.to_cbor(), "false isn't sent");
}

#[test]
fn task_notify_validates_round_trips_and_formats_duration() {
    let running = TaskNotify {
        id: "task-1234".into(),
        title: "cargo build --release".into(),
        active: true,
        elapsed_ms: 38_400,
        exit_code: None,
    };
    assert!(running.is_valid());
    assert!(!format!("{running:?}").contains("cargo build"));
    let env = Envelope::new(types::TASK_NOTIFY, &running).unwrap();
    let back: TaskNotify = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, running);

    let done = TaskNotify {
        id: "task-1234".into(),
        title: "cargo build --release".into(),
        active: false,
        elapsed_ms: 252_000,
        exit_code: Some(0),
    };
    assert!(done.is_valid());
    assert_eq!(done.clone().sanitized(), Some(done));

    // Active tasks cannot carry an exit code.
    let dirty = TaskNotify { exit_code: Some(1), ..running.clone() };
    assert!(!dirty.is_valid());
    assert_eq!(dirty.sanitized().unwrap().exit_code, None);

    // Blank title or invalid ID is rejected.
    assert!(!TaskNotify { id: "".into(), ..running.clone() }.is_valid());
    assert!(!TaskNotify { title: "   ".into(), ..running }.is_valid());

    assert_eq!(TaskNotify::format_took(38_000), "Took 38s");
    assert_eq!(TaskNotify::format_took(252_000), "Took 4m 12s");
    assert_eq!(TaskNotify::format_took(3_840_000), "Took 1h 04m");
}

#[test]
fn wake_relay_cbor_roundtrip() {
    let req =
        WakeRelay { mac: [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff], broadcast: Some("192.168.1.255".into()) };
    let env = crate::Envelope::new(types::PC_WAKE_RELAY, &req).unwrap();
    let decoded: WakeRelay = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(decoded, req);
}

#[test]
fn ble_use_says_where_a_hold_stands_and_reads_newer_states_as_off() {
    let ask = BleUse { on: true, ask: true, wait: true };
    let env = Envelope::new(types::BLE_USE, &ask).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<BleUse>().unwrap(), ask);
    // `ask` and `wait` are left out when false, and missing reads as false.
    let plain = BleUse { on: true, ask: false, wait: false };
    let renew = Envelope::new(types::BLE_USE, &plain).unwrap();
    let map = renew.body::<ciborium::Value>().unwrap();
    assert_eq!(map.as_map().unwrap().len(), 1, "only `on`");
    assert_eq!(renew.body::<BleUse>().unwrap(), plain);

    for (state, text) in [
        (BleUseState::Linked, "linked"),
        (BleUseState::Open, "open"),
        (BleUseState::Asking, "asking"),
        (BleUseState::Off, "off"),
        (BleUseState::Unavailable, "unavailable"),
        (BleUseState::Busy, "busy"),
    ] {
        let reply = BleUseReply { lease: Some(45), ..BleUseReply::new(state) };
        let env = Envelope::new(types::BLE_USE, &reply).unwrap();
        let body = env.body::<ciborium::Value>().unwrap();
        let sent = body.as_map().unwrap().iter().find(|(k, _)| k.as_text() == Some("state")).unwrap();
        assert_eq!(sent.1.as_text(), Some(text));
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<BleUseReply>().unwrap(), reply);
    }
    let newer = ciborium::Value::Map(vec![(
        ciborium::Value::Text("state".into()),
        ciborium::Value::Text("roaming".into()),
    )]);
    let reply: BleUseReply = newer.deserialized().unwrap();
    assert_eq!(reply, BleUseReply::new(BleUseState::Off));
}

#[test]
fn ble_use_says_whether_the_window_is_open_and_older_devices_agree() {
    let keys = |env: &Envelope| -> Vec<String> {
        let body = env.body::<ciborium::Value>().unwrap();
        body.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text().map(str::to_owned)).collect()
    };
    let round_trip = |reply: &BleUseReply| {
        let env = Envelope::new(types::BLE_USE, reply).unwrap();
        Envelope::from_cbor(&env.to_cbor()).unwrap().body::<BleUseReply>().unwrap()
    };
    let open = BleUseReply { lease: Some(45), window: Some(30), ..BleUseReply::new(BleUseState::Open) };
    assert_eq!(round_trip(&open), open);
    assert_eq!(open.window_open(), Some(true));
    let spent = BleUseReply {
        lease: Some(45),
        window: Some(0),
        retry: Some(140),
        ..BleUseReply::new(BleUseState::Open)
    };
    assert_eq!(round_trip(&spent), spent);
    assert_eq!(spent.window_open(), Some(false));

    // Without the new fields nothing new is sent: what a 0.1.13 PC sent, and reads.
    let old = BleUseReply { lease: Some(45), ..BleUseReply::new(BleUseState::Open) };
    let env = Envelope::new(types::BLE_USE, &old).unwrap();
    assert_eq!(keys(&env), ["state", "lease"]);
    assert_eq!(round_trip(&old), old);
    assert_eq!(old.window_open(), None, "an older PC doesn't say");
    let from_old_pc = ciborium::Value::Map(vec![
        (ciborium::Value::Text("state".into()), ciborium::Value::Text("open".into())),
        (ciborium::Value::Text("lease".into()), ciborium::Value::Integer(45.into())),
    ]);
    assert_eq!(from_old_pc.deserialized::<BleUseReply>().unwrap(), old);

    // A 0.1.13 phone reads the new reply as the old one: it skips what it doesn't know.
    #[derive(Debug, PartialEq, Deserialize)]
    struct OldReply {
        state: BleUseState,
        #[serde(default)]
        lease: Option<u32>,
    }
    let env = Envelope::new(types::BLE_USE, &spent).unwrap();
    assert_eq!(keys(&env), ["state", "lease", "window", "retry"]);
    let seen: OldReply = env.body().unwrap();
    assert_eq!(seen, OldReply { state: BleUseState::Open, lease: Some(45) });
}
