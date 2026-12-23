// SPDX-License-Identifier: GPL-3.0-or-later

use std::thread;

use fake_bluez::{Call, FakeManager, TestBus, fake_bluez, registered_for, registrations, served, test_env};
use g7link_core::ble::{BEACON_SLOTS, TAG_LEN, TagKind};
use zbus::zvariant::{ObjectPath, Value};

use super::advertisement::{MAX_INTERVAL_MS, MIN_INTERVAL_MS};
use super::beacon::{TURN_SECS, advertising_adapter, beacon_payload, serves_gatt, shuffled, wanted};
use super::worker::{BEACON_CHECK_INTERVAL, Change, WINDOW_END_SLACK, bluez_change, next_check};
use super::*;
use crate::sys::ble_gatt;

mod fake_bluez;

const AT: u64 = 1_710_000_000;

fn at() -> u64 {
    AT
}

fn extract_string(val: &OwnedValue) -> Option<String> {
    <&str>::try_from(val).ok().map(str::to_owned)
}

fn extract_mfg_ffff(val: &OwnedValue) -> Option<Vec<u8>> {
    let Value::Dict(dict) = &**val else {
        return None;
    };
    for (k, v) in dict.iter() {
        if u16::try_from(k).is_ok_and(|id| id == COMPANY_ID) {
            let inner = match v {
                Value::Value(inner) => inner.as_ref(),
                other => other,
            };
            if let Value::Array(bytes) = inner {
                return bytes.iter().map(|b| u8::try_from(b).ok()).collect();
            }
        }
    }
    None
}

fn key(n: u8) -> [u8; 32] {
    ble::beacon_key(&[n; 32])
}

fn for_phones(keys: &[[u8; 32]]) -> BeaconPhones {
    BeaconPhones { keys: keys.to_vec(), legacy: false, linkable: false }
}

#[test]
fn the_old_beacon_is_the_magic_and_the_id_prefix() {
    let id = DeviceId(std::array::from_fn(|i| (i as u8).wrapping_mul(7).wrapping_add(3)));
    let payload = legacy_payload(&id);
    assert_eq!(&payload[0..5], b"NCTR\x01");
    assert_eq!(&payload[5..13], &id.as_bytes()[0..8]);
}

#[test]
fn a_beacon_holds_each_phones_tag_and_nothing_stable() {
    let keys = [key(1), key(2)];
    let shown = wanted(&for_phones(&keys), None, AT, 0).unwrap();
    let (a, b) = (beacon_payload(&shown), beacon_payload(&shown));
    assert_eq!(a.len(), 2 + BEACON_SLOTS * TAG_LEN);
    for key in &keys {
        assert_eq!(ble::match_payload(&a, key, ble::epoch_at(AT)), Some(TagKind::Presence));
    }
    assert_eq!(ble::match_payload(&a, &key(3), ble::epoch_at(AT)), None);
    assert_ne!(a, b, "the filler and the order are new each time");
    assert!(wanted(&for_phones(&[]), None, AT, 0).is_none(), "no phones, no beacon");
}

#[test]
fn the_beacon_changes_with_the_window_a_little_late() {
    let phones = for_phones(&[key(1)]);
    let window = ble::epoch_at(AT) * ble::EPOCH_SECS;
    let delay = 30;
    let before = wanted(&phones, None, window + delay - 1, delay).unwrap();
    let after = wanted(&phones, None, window + delay, delay).unwrap();
    assert_eq!(before.epoch + 1, after.epoch);
}

#[test]
fn phones_that_dont_fit_take_turns() {
    let keys: Vec<[u8; 32]> = (1..=6).map(key).collect();
    let phones = for_phones(&keys);
    let first = wanted(&phones, None, 0, 0).unwrap();
    let second = wanted(&phones, None, TURN_SECS, 0).unwrap();
    let third = wanted(&phones, None, 2 * TURN_SECS, 0).unwrap();
    assert_eq!(first.keys, keys[..4]);
    assert_eq!(second.keys, keys[4..]);
    assert_eq!(third.keys, first.keys);
}

#[test]
fn shuffled_is_a_permutation() {
    for _ in 0..50 {
        let mut order = shuffled(BEACON_SLOTS);
        order.sort_unstable();
        assert_eq!(order, (0..BEACON_SLOTS).collect::<Vec<_>>());
    }
}

fn adapter(path: &str, powered: bool, can_advertise: bool) -> ManagedObjects {
    let mut ifaces = HashMap::from([(
        "org.bluez.Adapter1".to_owned(),
        HashMap::from([("Powered".to_owned(), powered.into())]),
    )]);
    if can_advertise {
        ifaces.insert(ADVERTISING_MANAGER.to_owned(), HashMap::new());
    }
    HashMap::from([(OwnedObjectPath::try_from(path).unwrap(), ifaces)])
}

/// A powered adapter that can advertise and serve GATT services.
fn gatt_adapter() -> ManagedObjects {
    let mut objects = adapter("/org/bluez/hci0", true, true);
    for ifaces in objects.values_mut() {
        ifaces.insert(GATT_MANAGER.to_owned(), HashMap::new());
    }
    objects
}

#[test]
fn only_an_adapter_in_use_that_serves_gatt_can_link() {
    let objects = gatt_adapter();
    let hci0 = OwnedObjectPath::try_from("/org/bluez/hci0").unwrap();
    assert!(serves_gatt(&objects, Some(&hci0)));
    assert!(!serves_gatt(&objects, None), "Bluetooth turned off: no adapter in use");
    assert!(!serves_gatt(&adapter("/org/bluez/hci0", true, true), Some(&hci0)), "no GattManager1");
    assert!(!serves_gatt(&HashMap::new(), Some(&hci0)), "the adapter went");
}

#[test]
fn a_window_asked_for_while_one_is_open_keeps_its_phones() {
    let now = Instant::now();
    let first = Window { keys: vec![key(1)], until: now + Duration::from_secs(40) };
    let both = merged(Some(&first), vec![key(2)], now + Duration::from_secs(30), now);
    assert_eq!(both.keys, [key(2), key(1)]);
    assert_eq!(both.until, first.until, "the later end");
    let again = merged(Some(&both), vec![key(1)], now + Duration::from_secs(45), now);
    assert_eq!(again.keys, [key(1), key(2)], "no phone twice");
    assert_eq!(again.until, now + Duration::from_secs(45));
    let full = merged(Some(&again), vec![key(3), key(4)], now + Duration::from_secs(30), now);
    assert_eq!(full.keys.len(), WINDOW_SLOTS);
    assert_eq!(full.keys[..2], [key(3), key(4)], "the new phones first");
    let closed = Window { keys: vec![key(1)], until: now };
    assert_eq!(merged(Some(&closed), vec![key(2)], now + Duration::from_secs(30), now).keys, [key(2)]);
}

#[test]
fn beacon_uses_the_first_powered_adapter_that_can_advertise() {
    let mut objects = adapter("/org/bluez/hci2", true, true);
    objects.extend(adapter("/org/bluez/hci0", false, true));
    objects.extend(adapter("/org/bluez/hci1", true, false));
    objects.extend(adapter("/org/bluez/hci3", true, true));
    assert_eq!(advertising_adapter(&objects).unwrap().as_str(), "/org/bluez/hci2");
    assert_eq!(advertising_adapter(&adapter("/org/bluez/hci0", false, true)), None);
    assert_eq!(advertising_adapter(&HashMap::new()), None);
}

#[test]
fn beacon_registers_with_bluez_and_follows_its_adapter() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let manager = FakeManager::default();
    let bluez = fake_bluez(&bus, &manager);
    let id = DeviceId([0x5A; 32]);
    let (conn, mut beacon) = served(&bus, &id);
    let phones = for_phones(&[key(1)]);
    let unregister = Call::Unregister(ADVERTISEMENT_PATH.into());
    let (on, off) = (adapter("/org/bluez/hci0", true, true), adapter("/org/bluez/hci0", false, true));

    beacon.sync(&conn, &on, &phones, None, AT);
    beacon.sync(&conn, &on, &phones, None, AT + 1);
    let calls = manager.take();
    registered_for(&calls, ADVERTISEMENT_PATH, &key(1), AT);
    assert!(matches!(
        &calls[0],
        Call::Register { kind, interval: Some((MIN_INTERVAL_MS, MAX_INTERVAL_MS)), .. } if kind == "broadcast"
    ));

    // BlueZ dropped it, so it goes back.
    bluez
        .call_method(
            conn.unique_name().map(|n| n.as_str()),
            ADVERTISEMENT_PATH,
            Some("org.bluez.LEAdvertisement1"),
            "Release",
            &(),
        )
        .unwrap();
    beacon.sync(&conn, &on, &phones, None, AT);
    registered_for(&manager.take(), ADVERTISEMENT_PATH, &key(1), AT);

    // Bluetooth turned off, then on again.
    beacon.sync(&conn, &off, &phones, None, AT);
    beacon.sync(&conn, &off, &phones, None, AT);
    assert_eq!(manager.take(), std::slice::from_ref(&unregister));
    beacon.sync(&conn, &on, &phones, None, AT);
    registered_for(&manager.take(), ADVERTISEMENT_PATH, &key(1), AT);

    beacon.stop(&conn);
    assert_eq!(manager.take(), [unregister]);
}

#[test]
fn beacon_changes_with_each_window_and_goes_with_the_last_phone() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let manager = FakeManager::default();
    let _bluez = fake_bluez(&bus, &manager);
    let (conn, mut beacon) = served(&bus, &DeviceId([0x4D; 32]));
    let on = adapter("/org/bluez/hci0", true, true);
    let phones = for_phones(&[key(1)]);

    beacon.sync(&conn, &on, &phones, None, AT);
    let first = registered_for(&manager.take(), ADVERTISEMENT_PATH, &key(1), AT);

    let next = AT + ble::EPOCH_SECS;
    beacon.sync(&conn, &on, &phones, None, next);
    let calls = manager.take();
    assert_eq!(calls[0], Call::Unregister(ADVERTISEMENT_PATH.into()));
    let second = registered_for(&calls[1..], ADVERTISEMENT_PATH, &key(1), next);
    assert_ne!(first[2..], second[2..]);

    // A phone paired: it's in the beacon from now on.
    let two = for_phones(&[key(1), key(2)]);
    beacon.sync(&conn, &on, &two, None, next);
    let calls = manager.take();
    let data = registered_for(&calls[1..], ADVERTISEMENT_PATH, &key(2), next);
    assert_eq!(ble::match_payload(&data, &key(1), ble::epoch_at(next)), Some(TagKind::Presence));

    // The last phone unpaired: no beacon at all.
    beacon.sync(&conn, &on, &for_phones(&[]), None, next);
    assert_eq!(manager.take(), [Call::Unregister(ADVERTISEMENT_PATH.into())]);
    beacon.sync(&conn, &on, &for_phones(&[]), None, next + ble::EPOCH_SECS);
    assert_eq!(manager.take(), []);
}

#[test]
fn the_old_beacon_goes_out_only_while_a_phone_needs_it() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let manager = FakeManager::default();
    let _bluez = fake_bluez(&bus, &manager);
    let id = DeviceId([0x2E; 32]);
    let (conn, mut beacon) = served(&bus, &id);
    let on = adapter("/org/bluez/hci0", true, true);

    let old_app = BeaconPhones { keys: Vec::new(), legacy: true, linkable: false };
    beacon.sync(&conn, &on, &old_app, None, AT);
    beacon.sync(&conn, &on, &old_app, None, AT);
    let legacy = Call::Register {
        path: LEGACY_PATH.into(),
        kind: "broadcast".into(),
        data: Some(legacy_payload(&id).to_vec()),
        interval: None,
    };
    assert_eq!(manager.take(), [legacy]);

    beacon.sync(&conn, &on, &for_phones(&[key(1)]), None, AT);
    let calls = manager.take();
    assert_eq!(calls.len(), 2, "{calls:?}");
    registered_for(&calls[..1], ADVERTISEMENT_PATH, &key(1), AT);
    assert_eq!(calls[1], Call::Unregister(LEGACY_PATH.into()));

    beacon.stop(&conn);
    assert_eq!(manager.take(), [Call::Unregister(ADVERTISEMENT_PATH.into())]);
}

#[test]
fn a_window_serves_the_link_and_lets_the_phone_connect() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let manager = FakeManager::default();
    let _bluez = fake_bluez(&bus, &manager);
    let (conn, mut beacon) = served(&bus, &DeviceId([0x7E; 32]));
    let on = gatt_adapter();
    let phones = BeaconPhones { keys: vec![key(1)], legacy: false, linkable: true };

    beacon.sync(&conn, &on, &phones, None, AT);
    let calls = manager.take();
    let service = vec![
        (ble::RX_UUID.to_owned(), vec!["write".to_owned()]),
        (ble::TX_UUID.to_owned(), vec!["notify".to_owned()]),
    ];
    let mut sorted = service.clone();
    sorted.sort();
    assert_eq!(calls[0], Call::RegisterApp(sorted));
    registered_for(&calls[1..], ADVERTISEMENT_PATH, &key(1), AT);

    // A window: the beacon gives way to a connectable advertisement with a connect tag.
    let window = Window { keys: vec![key(1)], until: Instant::now() + Duration::from_secs(30) };
    beacon.sync(&conn, &on, &phones, Some(&window), AT);
    let calls = manager.take();
    assert_eq!(calls[0], Call::Unregister(ADVERTISEMENT_PATH.into()));
    let Call::Register { path, kind, data: Some(data), .. } = &calls[1] else { panic!("{calls:?}") };
    assert_eq!((path.as_str(), kind.as_str()), (CONNECT_PATH, "peripheral"));
    assert_eq!(data.len(), 2 + WINDOW_SLOTS * TAG_LEN);
    assert_eq!(ble::match_payload(data, &key(1), ble::epoch_at(AT)), Some(TagKind::Connect));

    // Closed: the beacon comes back. No phone may link any more: the service goes.
    beacon.sync(&conn, &on, &phones, None, AT);
    let calls = manager.take();
    assert_eq!(calls[0], Call::Unregister(CONNECT_PATH.into()));
    registered_for(&calls[1..], ADVERTISEMENT_PATH, &key(1), AT);
    beacon.sync(&conn, &on, &for_phones(&[key(1)]), None, AT);
    assert_eq!(manager.take(), [Call::UnregisterApp]);

    // Without the service, a window opens nothing.
    beacon.sync(&conn, &on, &for_phones(&[key(1)]), Some(&window), AT);
    assert_eq!(manager.take(), []);
}

#[test]
fn writes_are_taken_only_from_the_start_and_from_a_device() {
    let device = OwnedValue::from(ObjectPath::from_static_str_unchecked("/org/bluez/hci0/dev_AA"));
    let ok = HashMap::from([
        ("device".to_owned(), device.try_clone().unwrap()),
        ("mtu".to_owned(), OwnedValue::from(185u16)),
    ]);
    let LinkMsg::Write { mtu, value, .. } = ble_gatt::parse_write(vec![1, 2], &ok).unwrap() else { panic!() };
    assert_eq!((mtu, value), (Some(185), vec![1, 2]));
    let offset =
        HashMap::from([("device".to_owned(), device), ("offset".to_owned(), OwnedValue::from(5u16))]);
    assert!(ble_gatt::parse_write(vec![1], &offset).is_err());
    assert!(ble_gatt::parse_write(vec![1], &HashMap::new()).is_err());
}

#[test]
fn beacon_goes_without_the_fast_interval_when_bluez_refuses_it() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let manager = FakeManager { reject_intervals: true, ..FakeManager::default() };
    let _bluez = fake_bluez(&bus, &manager);
    let (conn, mut beacon) = served(&bus, &DeviceId([0x6B; 32]));
    let on = adapter("/org/bluez/hci0", true, true);
    let phones = for_phones(&[key(1)]);

    beacon.sync(&conn, &on, &phones, None, AT);
    registered_for(&manager.take(), DEFAULT_INTERVAL_PATH, &key(1), AT);

    // Bluetooth turned off and on: straight to the beacon BlueZ took.
    beacon.sync(&conn, &adapter("/org/bluez/hci0", false, true), &phones, None, AT);
    beacon.sync(&conn, &on, &phones, None, AT);
    let calls = manager.take();
    assert_eq!(calls[0], Call::Unregister(DEFAULT_INTERVAL_PATH.into()));
    registered_for(&calls[1..], DEFAULT_INTERVAL_PATH, &key(1), AT);

    beacon.stop(&conn);
    assert_eq!(manager.take(), [Call::Unregister(DEFAULT_INTERVAL_PATH.into())]);
}

#[test]
fn worker_waits_for_bluez_and_registers_again_when_it_restarts() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let id = DeviceId([0x3C; 32]);
    let manager = FakeManager::default();
    let slot = Mutex::new(None);
    start_in(&slot, test_env(&bus, for_phones(&[key(1)])), id);

    // BlueZ isn't running yet: the worker waits for it.
    thread::sleep(Duration::from_millis(300));
    assert!(slot.lock().unwrap().as_ref().is_some_and(|w: &Worker| !w.thread.is_finished()));

    let first = fake_bluez(&bus, &manager);
    let calls = manager.wait_for(|calls| registrations(calls) >= 1);
    let (path, data) = calls[0].registered().unwrap();
    assert_eq!(path, ADVERTISEMENT_PATH);
    assert!(ble::match_payload(data, &key(1), ble::epoch_at(AT)).is_some());

    // bluetoothd restarts: the same adapter path, and a BlueZ that holds
    // no beacon.
    first.release_name(BLUEZ).unwrap();
    let _second = fake_bluez(&bus, &manager);
    let calls = manager.wait_for(|calls| registrations(calls) >= 2);
    assert_eq!(registrations(&calls), 2, "{calls:?}");

    stop_in(&slot);
    assert!(slot.lock().unwrap().is_none());
}

#[test]
fn the_worker_wakes_when_a_window_ends() {
    let now = Instant::now();
    let window = Window { keys: vec![key(1)], until: now + Duration::from_secs(3) };
    assert_eq!(next_check(Some(&window), now), Duration::from_secs(3) + WINDOW_END_SLACK);
    let long = Window { keys: vec![key(1)], until: now + Duration::from_secs(45) };
    assert_eq!(next_check(Some(&long), now), BEACON_CHECK_INTERVAL + WINDOW_END_SLACK);
    assert_eq!(next_check(None, now), BEACON_CHECK_INTERVAL);
}

#[test]
fn a_connect_window_ends_on_time() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let manager = FakeManager::default();
    let _bluez = fake_bluez(&bus, &manager);
    let phones = BeaconPhones { keys: vec![key(1)], legacy: false, linkable: true };
    let slot = Mutex::new(None);
    start_in(&slot, test_env(&bus, phones), DeviceId([0x19; 32]));
    let registered = |path: &'static str| {
        move |calls: &[Call]| calls.iter().any(|c| matches!(c, Call::Register { path: p, .. } if p == path))
    };
    manager.wait_for(registered(ADVERTISEMENT_PATH));

    let ends = Instant::now() + Duration::from_secs(1);
    {
        let worker = slot.lock().unwrap();
        let wake = &worker.as_ref().unwrap().wake;
        *wake.window.lock().unwrap() = Some(Window { keys: vec![key(1)], until: ends });
        wake.set(|w| w.resync = true);
    }
    let calls = manager.wait_for(registered(CONNECT_PATH));
    assert!(registered(CONNECT_PATH)(&calls), "{calls:?}");
    let closed = Call::Unregister(CONNECT_PATH.into());
    let calls = manager.wait_for(|calls| calls.contains(&closed));
    assert!(calls.contains(&closed), "{calls:?}");
    assert!(
        Instant::now() < ends + Duration::from_secs(1),
        "within a second of its end, not at the next check"
    );
    stop_in(&slot);
}

#[test]
fn start_and_stop_are_idempotent_without_bluez() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let id = DeviceId([0x24; 32]);
    let slot = Mutex::new(None);
    start_in(&slot, test_env(&bus, BeaconPhones::default()), id);
    start_in(&slot, test_env(&bus, BeaconPhones::default()), id);
    stop_in(&slot);
    stop_in(&slot);
    assert!(slot.lock().unwrap().is_none());
}

fn no_bus() -> zbus::Result<zbus::blocking::connection::Builder<'static>> {
    Err(zbus::Error::Unsupported)
}

#[test]
fn stop_ends_a_worker_that_has_no_bus() {
    let env = Env {
        connect: Arc::new(no_bus),
        phones: Arc::new(BeaconPhones::default),
        now: at,
        accept: Arc::new(|| None),
    };
    let slot = Mutex::new(None);
    start_in(&slot, env, DeviceId([0x11; 32]));
    let started = Instant::now();
    stop_in(&slot);
    assert!(started.elapsed() < BEACON_CHECK_INTERVAL);
}

fn signal<B>(interface: &str, member: &str, body: &B) -> zbus::Message
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    zbus::Message::signal("/", interface, member).unwrap().build(body).unwrap()
}

#[test]
fn only_bluez_and_its_adapters_wake_the_worker() {
    let owner = |name: &str| signal("org.freedesktop.DBus", "NameOwnerChanged", &(name, "", ":1.7"));
    assert_eq!(bluez_change(&owner(BLUEZ)), Some(Change::Bluez));
    assert_eq!(bluez_change(&owner("org.example.Other")), None);

    let changed = |interface: &str, property: &str| {
        let props = HashMap::from([(property, Value::from(true))]);
        let invalidated = Vec::<&str>::new();
        signal("org.freedesktop.DBus.Properties", "PropertiesChanged", &(interface, props, invalidated))
    };
    assert_eq!(bluez_change(&changed(ADAPTER, "Powered")), Some(Change::Adapters));
    assert_eq!(bluez_change(&changed(ADAPTER, "Discovering")), None);
    assert_eq!(bluez_change(&changed("org.bluez.Device1", "Powered")), None);

    let removed = |interface: &str| {
        let path = ObjectPath::from_static_str_unchecked("/org/bluez/hci0");
        signal(OBJECT_MANAGER, "InterfacesRemoved", &(path, vec![interface]))
    };
    assert_eq!(bluez_change(&removed(ADVERTISING_MANAGER)), Some(Change::Adapters));
    assert_eq!(bluez_change(&removed("org.bluez.Device1")), None);

    let sleep = |sleeping: bool| signal("org.freedesktop.login1.Manager", "PrepareForSleep", &sleeping);
    assert_eq!(bluez_change(&sleep(false)), Some(Change::Adapters));
    assert_eq!(bluez_change(&sleep(true)), None);
}
