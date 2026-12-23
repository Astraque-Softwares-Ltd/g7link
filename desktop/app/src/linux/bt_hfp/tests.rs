// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::bluez::{
    BluezEndpoint, ManagedObjectsMap, connect_result, is_phone_capable_bluez_device, same_name,
};
use super::cards::{Card, card_listed, has_call_audio_node, parse_card, pick_call_profile};
use super::phone_media::{MediaLink, UUID_A2DP_SINK, phones_playing_here};
use super::watch::is_call_audio_change;
use super::*;

fn endpoint(path: &str, mac: &str, name: &str) -> BluezEndpoint {
    BluezEndpoint {
        object_path: path.into(),
        mac: mac.into(),
        name: name.into(),
        connected: true,
        adapter: Some("/org/bluez/hci0".into()),
    }
}

fn phone(id: &str, names: &[&str], address: Option<&str>) -> BtPhone {
    BtPhone {
        id: id.into(),
        label: names.first().copied().unwrap_or_default().into(),
        address: address.map(Into::into),
        names: names.iter().map(|&n| n.into()).collect(),
        not: Vec::new(),
        media_on_phone: true,
    }
}

#[test]
fn only_a_paired_phone_playing_here_loses_its_media_link() {
    let pixel = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01";
    let tablet = "/org/bluez/hci0/dev_11_22_33_44_55_66";
    let endpoints = [
        endpoint(pixel, "AA:BB:CC:DD:EE:01", "Pixel 8 Pro"),
        endpoint(tablet, "11:22:33:44:55:66", "Galaxy Tab"),
    ];
    let links = [
        MediaLink { device: pixel.into(), uuid: UUID_A2DP_SINK.into() },
        MediaLink { device: tablet.into(), uuid: UUID_A2DP_SINK.into() },
    ];
    let phones = [phone("a", &["Pixel 8 Pro"], None)];
    assert_eq!(phones_playing_here(&links, &endpoints, &phones), vec![pixel.to_owned()]);
    // No media link, nothing to close; a call's link isn't media.
    let call = [MediaLink { device: pixel.into(), uuid: UUID_HFP_AG.into() }];
    assert!(phones_playing_here(&call, &endpoints, &phones).is_empty());
    assert!(phones_playing_here(&[], &endpoints, &phones).is_empty());
    // No paired phones: never another device's.
    assert!(phones_playing_here(&links, &endpoints, &[]).is_empty());
    // A phone whose media may play here keeps its link.
    let allowed = [BtPhone { media_on_phone: false, ..phone("a", &["Pixel 8 Pro"], None) }];
    assert!(phones_playing_here(&links, &endpoints, &allowed).is_empty());
}

#[test]
fn a_recorded_address_finds_the_phone_whatever_it_is_called() {
    let endpoints = [
        endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01", "AA:BB:CC:DD:EE:01", "Pixel 8 Pro"),
        endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_02", "AA:BB:CC:DD:EE:02", "Galaxy S24"),
    ];
    // Its device is found by its address, not by a name naming another device.
    let pixel = phone("a", &["Galaxy S24"], Some("aa:bb:cc:dd:ee:01"));
    let found = phone_endpoint(&endpoints, &pixel, std::slice::from_ref(&pixel)).unwrap();
    assert_eq!(found.mac, "AA:BB:CC:DD:EE:01");
    // A recorded address that's no longer paired finds nothing.
    let gone = phone("a", &["Pixel 8 Pro"], Some("AA:BB:CC:DD:EE:09"));
    assert!(phone_endpoint(&endpoints, &gone, std::slice::from_ref(&gone)).is_none());
}

#[test]
fn a_name_never_finds_another_phones_device() {
    let galaxy = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_02";
    let endpoints = [
        endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01", "AA:BB:CC:DD:EE:01", "Pixel 8 Pro"),
        endpoint(galaxy, "AA:BB:CC:DD:EE:02", "Galaxy S24"),
    ];
    let links = [MediaLink { device: galaxy.into(), uuid: UUID_A2DP_SINK.into() }];
    // The Galaxy is another G7 Link phone's, recorded: a phone named like it doesn't get it.
    let owner = phone("b", &["Galaxy S24"], Some("AA:BB:CC:DD:EE:02"));
    let owner = BtPhone { media_on_phone: false, ..owner };
    let copycat = phone("a", &["Galaxy S24"], None);
    let phones = [copycat.clone(), owner];
    assert!(phone_endpoint(&endpoints, &copycat, &phones).is_none());
    assert!(phones_playing_here(&links, &endpoints, &phones).is_empty());
}

#[test]
fn several_devices_a_name_matches_are_not_guessed_between() {
    let endpoints = [
        endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01", "AA:BB:CC:DD:EE:01", "Pixel 8 Pro"),
        endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_02", "AA:BB:CC:DD:EE:02", "Pixel 8"),
        endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_03", "AA:BB:CC:DD:EE:03", "Pixel 8a"),
    ];
    // "Pixel" is in all three: none of them.
    let vague = phone("a", &["Pixel"], None);
    assert!(phone_endpoint(&endpoints, &vague, std::slice::from_ref(&vague)).is_none());
    // One is named exactly so, and only that one.
    let exact = phone("a", &["pixel 8"], None);
    let found = phone_endpoint(&endpoints, &exact, std::slice::from_ref(&exact)).unwrap();
    assert_eq!(found.mac, "AA:BB:CC:DD:EE:02");
}

#[test]
fn a_phone_is_never_another_device_whose_name_contains_its_own() {
    // Someone else's "Pixel 8 Pro" is paired; this phone, "Pixel 8", isn't.
    let endpoints = [endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01", "AA:BB:CC:DD:EE:01", "Pixel 8 Pro")];
    let pixel = phone("a", &["Pixel 8"], None);
    assert!(phone_endpoint(&endpoints, &pixel, std::slice::from_ref(&pixel)).is_none());
    let pro = phone("a", &["Pixel 8 Pro Max"], None);
    assert!(phone_endpoint(&endpoints, &pro, std::slice::from_ref(&pro)).is_none());
    assert!(same_name(" pixel 8 PRO ", "Pixel 8 Pro"));
    assert!(!same_name("Pixel 8 Pro", "Pixel 8"));
    assert!(!same_name("", "  "));
}

#[test]
fn a_device_the_user_said_isnt_the_phone_is_never_matched() {
    let endpoints = [endpoint("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01", "AA:BB:CC:DD:EE:01", "Pixel 8")];
    let pixel = BtPhone { not: vec!["aa:bb:cc:dd:ee:01".into()], ..phone("a", &["Pixel 8"], None) };
    assert!(phone_endpoint(&endpoints, &pixel, std::slice::from_ref(&pixel)).is_none());
    let links =
        [MediaLink { device: "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01".into(), uuid: UUID_A2DP_SINK.into() }];
    assert!(phones_playing_here(&links, &endpoints, std::slice::from_ref(&pixel)).is_empty());
}

#[test]
fn only_a_device_that_offers_a_phones_services_can_be_a_phone() {
    let uuids = |list: &[&str]| list.iter().map(|&u| u.to_owned()).collect::<Vec<_>>();
    assert!(is_phone_capable_bluez_device(true, &uuids(&[UUID_HFP_AG])));
    assert!(is_phone_capable_bluez_device(true, &uuids(&[UUID_A2DP_SOURCE.to_uppercase().as_str()])));
    // A headset (the hands-free side), and a device whose services aren't known yet.
    assert!(!is_phone_capable_bluez_device(true, &uuids(&["0000111e-0000-1000-8000-00805f9b34fb"])));
    assert!(!is_phone_capable_bluez_device(true, &[]));
    assert!(!is_phone_capable_bluez_device(false, &uuids(&[UUID_HFP_AG])));
}

#[test]
fn bluez_managed_objects_parser_filters_unpaired_and_non_audio_hid_devices() {
    use zbus::zvariant::{ObjectPath, Str};

    let mut objects: ManagedObjectsMap = HashMap::new();

    // 1. Paired phone advertising HFP Audio Gateway
    let mut phone_props = HashMap::new();
    phone_props.insert(
        "Address".to_owned(),
        OwnedValue::try_from(Value::from(Str::from("AA:BB:CC:DD:EE:FF"))).unwrap(),
    );
    phone_props
        .insert("Alias".to_owned(), OwnedValue::try_from(Value::from(Str::from("Pixel 9 Pro"))).unwrap());
    phone_props.insert("Paired".to_owned(), OwnedValue::from(true));
    phone_props.insert("Connected".to_owned(), OwnedValue::from(true));
    let adapter = ObjectPath::from_static_str_unchecked("/org/bluez/hci0");
    phone_props.insert("Adapter".to_owned(), OwnedValue::try_from(Value::from(adapter)).unwrap());
    let phone_uuids = vec![Str::from(UUID_HFP_AG)];
    phone_props.insert("UUIDs".to_owned(), OwnedValue::try_from(Value::from(phone_uuids)).unwrap());
    let mut phone_ifaces = HashMap::new();
    phone_ifaces.insert(DEVICE.to_owned(), phone_props);
    objects.insert(
        OwnedObjectPath::from(ObjectPath::from_static_str_unchecked("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF")),
        phone_ifaces,
    );

    // 2. Paired BLE mouse advertising only HID over GATT (00001812-...)
    let mut mouse_props = HashMap::new();
    mouse_props.insert(
        "Address".to_owned(),
        OwnedValue::try_from(Value::from(Str::from("11:22:33:44:55:66"))).unwrap(),
    );
    mouse_props
        .insert("Alias".to_owned(), OwnedValue::try_from(Value::from(Str::from("MX Master 3S"))).unwrap());
    mouse_props.insert("Paired".to_owned(), OwnedValue::from(true));
    mouse_props.insert("Connected".to_owned(), OwnedValue::from(true));
    let mouse_uuids = vec![Str::from("00001812-0000-1000-8000-00805f9b34fb")];
    mouse_props.insert("UUIDs".to_owned(), OwnedValue::try_from(Value::from(mouse_uuids)).unwrap());
    let mut mouse_ifaces = HashMap::new();
    mouse_ifaces.insert(DEVICE.to_owned(), mouse_props);
    objects.insert(
        OwnedObjectPath::from(ObjectPath::from_static_str_unchecked("/org/bluez/hci0/dev_11_22_33_44_55_66")),
        mouse_ifaces,
    );

    let parsed = parse_bluez_managed_objects(&objects);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].mac, "AA:BB:CC:DD:EE:FF");
    assert_eq!(parsed[0].name, "Pixel 9 Pro");
    assert_eq!(parsed[0].adapter.as_deref(), Some("/org/bluez/hci0"));
    assert!(parsed[0].connected);
}

#[test]
fn bluez_card_name_for_mac_replaces_colons_with_underscores() {
    assert_eq!(bluez_card_name_for_mac("AA:BB:CC:DD:EE:FF"), "bluez_card.AA_BB_CC_DD_EE_FF");
}

const CARDS: &str = "\
Card #51
\tName: alsa_card.pci-0000_00_1f.3
\tDriver: alsa
\tProfiles:
\t\toff: Off (sinks: 0, sources: 0, priority: 0, available: yes)
\t\toutput:analog-stereo: Analog Stereo Output (sinks: 1, sources: 0, priority: 6500, available: yes)
\tActive Profile: output:analog-stereo
Card #52
\tName: bluez_card.AA_BB_CC_DD_EE_FF
\tDriver: module-bluez5-device.c
\tProperties:
\t\tdevice.description = \"Pixel 8 Pro\"
\tProfiles:
\t\toff: Off (sinks: 0, sources: 0, priority: 0, available: yes)
\t\ta2dp-sink: High Fidelity Playback (A2DP Sink) (sinks: 1, sources: 0, priority: 40, available: yes)
\t\taudio-gateway: Audio Gateway (A2DP Source & HSP/HFP AG) (sinks: 1, sources: 1, priority: 0, available: yes)
\tActive Profile: a2dp-sink
\tPorts:
\t\theadset-output: Headset (type: Headset, priority: 0, latency offset: 0 usec, available)
";

#[test]
fn reads_a_cards_profiles_and_active_profile() {
    let card = parse_card(CARDS, "bluez_card.AA_BB_CC_DD_EE_FF").unwrap();
    assert_eq!(
        card.profiles,
        [("off".to_owned(), true), ("a2dp-sink".to_owned(), true), ("audio-gateway".to_owned(), true)]
    );
    assert_eq!(card.active.as_deref(), Some("a2dp-sink"));
    assert_eq!(parse_card(CARDS, "bluez_card.11_22_33_44_55_66"), None);
    let short = "52\tbluez_card.AA_BB_CC_DD_EE_FF\tmodule-bluez5-device.c\n";
    assert!(card_listed(short, "bluez_card.AA_BB_CC_DD_EE_FF"));
    assert!(!card_listed("51\talsa_card.pci-0000_00_1f.3\talsa\n", "bluez_card.AA_BB_CC_DD_EE_FF"));
}

#[test]
fn picks_a_call_profile_and_never_a2dp() {
    let card = parse_card(CARDS, "bluez_card.AA_BB_CC_DD_EE_FF").unwrap();
    assert_eq!(pick_call_profile(&card), Some("audio-gateway"));

    let media_only = Card { profiles: vec![("a2dp-sink".into(), true)], active: None };
    assert_eq!(pick_call_profile(&media_only), None);

    let unavailable = Card { profiles: vec![("headset-audio-gateway".into(), false)], active: None };
    assert_eq!(pick_call_profile(&unavailable), None);
}

#[test]
fn status_tells_a_media_link_from_call_audio() {
    let up = Link { powered: true, linked: true, ..Link::default() };
    let media = status_of("Pixel", up);
    assert!(media.available && media.link_connected && !media.call_audio_ready);
    assert_ne!(media.detail, status_of("Pixel", Link { in_call: true, ..up }).detail);

    let calls = status_of("Pixel", Link { call_node: true, ..up });
    assert!(calls.link_connected && calls.call_audio_ready);

    let down = status_of("Pixel", Link { linked: false, call_node: true, ..up });
    assert!(down.available && !down.link_connected && !down.call_audio_ready);

    let off = status_of("Pixel", Link { powered: false, call_node: true, ..up });
    assert!(!off.available && !off.link_connected && !off.call_audio_ready);
}

/// A Pixel on PipeWire's `audio-gateway` playing media, with another
/// phone's call audio up.
const MEDIA_NODES: &str = "\
Source #93
\tState: SUSPENDED
\tName: bluez_input.AA_BB_CC_DD_EE_02.2
\tProperties:
\t\tapi.bluez5.address = \"AA:BB:CC:DD:EE:02\"
\t\tapi.bluez5.codec = \"aac\"
\t\tapi.bluez5.profile = \"a2dp-source\"
\t\tfactory.name = \"api.bluez5.a2dp.source\"
\t\tmedia.class = \"Audio/Source\"
\tFormats:
\t\tpcm
Source #94
\tName: bluez_input.11_22_33_44_55_66.0
\tProperties:
\t\tapi.bluez5.address = \"11:22:33:44:55:66\"
\t\tapi.bluez5.profile = \"headset-audio-gateway\"
\t\tmedia.class = \"Audio/Source\"
";

/// The Pixel's call audio, as PipeWire makes it for SCO.
const CALL_NODES: &str = "\
Sink #95
\tName: bluez_output.AA_BB_CC_DD_EE_02.1
\tProperties:
\t\tapi.bluez5.address = \"AA:BB:CC:DD:EE:02\"
\t\tapi.bluez5.codec = \"msbc\"
\t\tapi.bluez5.profile = \"headset-audio-gateway\"
\t\tfactory.name = \"api.bluez5.sco.sink\"
\t\tmedia.class = \"Audio/Sink\"
";

#[test]
fn call_audio_is_a_hands_free_node_not_media() {
    let pixel = "aa:bb:cc:dd:ee:02";
    assert!(!has_call_audio_node(MEDIA_NODES, pixel));
    assert!(has_call_audio_node(CALL_NODES, pixel));
    assert!(has_call_audio_node(&format!("{MEDIA_NODES}{CALL_NODES}"), pixel));
    assert!(!has_call_audio_node(CALL_NODES, "11:22:33:44:55:66"));
    assert!(!has_call_audio_node("", pixel));

    let sco_only = CALL_NODES.replace("headset-audio-gateway", "");
    assert!(has_call_audio_node(&sco_only, pixel));
}

#[test]
fn bluez_errors_mean_what_the_user_sees() {
    assert_eq!(connect_result(None), Ok(()));
    assert_eq!(connect_result(Some("org.bluez.Error.AlreadyConnected")), Ok(()));
    assert_eq!(connect_result(Some("org.bluez.Error.NotReady")), Err(ConnectFailure::Off));
    assert_eq!(connect_result(Some("org.bluez.Error.NotSupported")), Err(ConnectFailure::Unsupported));
    assert_eq!(connect_result(Some("org.bluez.Error.NotAvailable")), Err(ConnectFailure::Unsupported));
    assert_eq!(connect_result(Some("org.bluez.Error.Failed")), Err(ConnectFailure::Unreachable));
    assert_eq!(connect_result(Some("")), Err(ConnectFailure::Unreachable));
}

const PHONE_PATH: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

fn signal<B>(interface: &str, member: &str, body: &B) -> zbus::Message
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    zbus::Message::signal(PHONE_PATH, interface, member).unwrap().build(body).unwrap()
}

#[test]
fn follows_connection_changes_but_not_signal_strength() {
    let props = |interface: &str, key: &str| {
        let changed = HashMap::from([(key.to_owned(), Value::from(true))]);
        let body = (interface, changed, Vec::<String>::new());
        signal("org.freedesktop.DBus.Properties", "PropertiesChanged", &body)
    };
    assert!(is_call_audio_change(&props(DEVICE, "Connected")));
    assert!(is_call_audio_change(&props(ADAPTER, "Powered")));
    assert!(!is_call_audio_change(&props(DEVICE, "RSSI")));
    assert!(!is_call_audio_change(&props("org.bluez.GattCharacteristic1", "Connected")));

    let path = zbus::zvariant::ObjectPath::try_from(PHONE_PATH).unwrap();
    let removed = signal(OBJECT_MANAGER, "InterfacesRemoved", &(path, vec![MEDIA_TRANSPORT]));
    assert!(is_call_audio_change(&removed));
    let restarted = signal("org.freedesktop.DBus", "NameOwnerChanged", &(BLUEZ, ":1.4", ""));
    assert!(is_call_audio_change(&restarted));
    let other = signal("org.freedesktop.DBus", "NameOwnerChanged", &("org.example", ":1.4", ""));
    assert!(!is_call_audio_change(&other));
}

/// A private bus from `dbus-daemon`, stopped when dropped.
struct TestBus {
    daemon: std::process::Child,
    address: String,
}

impl TestBus {
    fn start() -> Option<Self> {
        use std::io::BufRead;
        let mut daemon = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .ok()?;
        let mut address = String::new();
        std::io::BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
        Some(Self { daemon, address: address.trim().to_owned() })
    }

    fn connect(&self) -> zbus::blocking::Connection {
        zbus::blocking::connection::Builder::address(self.address.as_str())
            .unwrap()
            .method_timeout(DBUS_TIMEOUT)
            .build()
            .unwrap()
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum FakeError {
    #[zbus(error)]
    ZBus(zbus::Error),
    AlreadyConnected(String),
}

struct FakeAdapter {
    powered: bool,
}

#[zbus::interface(name = "org.bluez.Adapter1")]
impl FakeAdapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.powered
    }
}

/// A paired phone that's already connected for calls, recording each connect.
#[derive(Clone, Default)]
struct FakePhone {
    connects: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.bluez.Device1")]
impl FakePhone {
    fn connect_profile(&self, uuid: String) -> Result<(), FakeError> {
        self.connects.lock().unwrap().push(uuid);
        Err(FakeError::AlreadyConnected("Already Connected".into()))
    }

    #[zbus(property)]
    fn address(&self) -> String {
        "AA:BB:CC:DD:EE:FF".into()
    }

    #[zbus(property)]
    fn alias(&self) -> String {
        "Pixel 8 Pro".into()
    }

    #[zbus(property)]
    fn paired(&self) -> bool {
        true
    }

    #[zbus(property, name = "UUIDs")]
    fn uuids(&self) -> Vec<String> {
        vec![UUID_HFP_AG.into(), UUID_A2DP_SOURCE.into()]
    }

    #[zbus(property)]
    fn connected(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn adapter(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/org/bluez/hci0").unwrap()
    }
}

fn fake_bluez(bus: &TestBus, powered: bool, phone: &FakePhone) -> zbus::blocking::Connection {
    zbus::blocking::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .name(BLUEZ)
        .unwrap()
        .serve_at("/", zbus::fdo::ObjectManager)
        .unwrap()
        .serve_at("/org/bluez/hci0", FakeAdapter { powered })
        .unwrap()
        .serve_at(PHONE_PATH, phone.clone())
        .unwrap()
        .build()
        .unwrap()
}

#[test]
fn a_phone_already_connected_for_calls_is_a_success() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let fake = FakePhone::default();
    let _bluez = fake_bluez(&bus, true, &fake);
    let conn = bus.connect();
    let pixel = phone("a", &["Pixel 8 Pro"], None);
    let endpoint = connect_link(&conn, &conn, Some(&pixel), &[]).unwrap();
    assert_eq!(endpoint.mac, "AA:BB:CC:DD:EE:FF");
    assert_eq!(*fake.connects.lock().unwrap(), [UUID_HFP_AG]);
}

#[test]
fn bluetooth_off_is_said_without_paging_the_phone() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let fake = FakePhone::default();
    let _bluez = fake_bluez(&bus, false, &fake);
    let conn = bus.connect();
    let pixel = phone("a", &["Pixel 8 Pro"], None);
    let failure = connect_link(&conn, &conn, Some(&pixel), &[]).unwrap_err().0;
    assert_eq!(failure, ConnectFailure::Off);
    assert!(fake.connects.lock().unwrap().is_empty());
}

#[test]
fn no_bluez_is_said_without_waiting_for_it() {
    let Some(bus) = TestBus::start() else {
        eprintln!("skipped: dbus-daemon isn't installed");
        return;
    };
    let conn = bus.connect();
    let started = Instant::now();
    let pixel = phone("a", &["Pixel"], None);
    assert_eq!(connect_link(&conn, &conn, Some(&pixel), &[]).unwrap_err().0, ConnectFailure::NotRunning);
    assert!(started.elapsed() < DBUS_TIMEOUT);
}
