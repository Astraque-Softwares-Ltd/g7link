// SPDX-License-Identifier: GPL-3.0-or-later
//! A private bus with BlueZ's advertising and GATT managers played on it.

use std::thread;

use g7link_core::ble::TagKind;

use super::super::beacon::Beacon;
use super::super::*;
use super::{at, extract_mfg_ffff, extract_string};
use crate::sys::ble_gatt;

/// A private bus from `dbus-daemon`, stopped when dropped.
pub(super) struct TestBus {
    daemon: std::process::Child,
    address: String,
}

impl TestBus {
    pub(super) fn start() -> Option<Self> {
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

    fn connect(&self) -> zbus::blocking::connection::Builder<'static> {
        zbus::blocking::connection::Builder::address(self.address.as_str()).unwrap()
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// What the fake advertising manager was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Call {
    Register {
        path: String,
        kind: String,
        data: Option<Vec<u8>>,
        interval: Option<(u32, u32)>,
    },
    Unregister(String),
    /// A GATT application, with the UUIDs and flags of its characteristics.
    RegisterApp(Vec<(String, Vec<String>)>),
    UnregisterApp,
}

impl Call {
    pub(super) fn registered(&self) -> Option<(&str, &[u8])> {
        match self {
            Call::Register { path, data: Some(data), .. } => Some((path, data)),
            _ => None,
        }
    }
}

/// Stands in for BlueZ's advertising manager: reads each beacon back the
/// way BlueZ does and records what it was asked.
#[derive(Clone, Default)]
pub(super) struct FakeManager {
    pub(super) calls: Arc<Mutex<Vec<Call>>>,
    /// Refuses a beacon with an advertising interval, as an older BlueZ may.
    pub(super) reject_intervals: bool,
}

impl FakeManager {
    pub(super) fn take(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    /// The calls so far, once `done` holds for them or five seconds have
    /// passed: well before the worker's 15-second check.
    pub(super) fn wait_for(&self, done: impl Fn(&[Call]) -> bool) -> Vec<Call> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let calls = self.calls.lock().unwrap().clone();
            if done(&calls) || Instant::now() > deadline {
                return calls;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[zbus::interface(name = "org.bluez.LEAdvertisingManager1")]
impl FakeManager {
    async fn register_advertisement(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        path: OwnedObjectPath,
        _options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        let reply = conn
            .call_method(
                header.sender().map(|s| s.as_str()),
                &path,
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.bluez.LEAdvertisement1",),
            )
            .await?;
        let props: HashMap<String, OwnedValue> = reply.body().deserialize()?;
        let kind = props.get("Type").and_then(extract_string).unwrap_or_default();
        let data = props.get("ManufacturerData").and_then(extract_mfg_ffff);
        let interval = |name: &str| props.get(name).and_then(|v| u32::try_from(v).ok());
        let interval = interval("MinInterval").zip(interval("MaxInterval"));
        if self.reject_intervals && interval.is_some() {
            return Err(zbus::fdo::Error::InvalidArgs("Failed to parse advertisement".into()));
        }
        let call = Call::Register { path: path.as_str().to_owned(), kind, data, interval };
        self.calls.lock().unwrap().push(call);
        Ok(())
    }

    fn unregister_advertisement(&self, path: OwnedObjectPath) {
        self.calls.lock().unwrap().push(Call::Unregister(path.as_str().to_owned()));
    }
}

/// Stands in for BlueZ's GATT manager: reads the application's objects
/// the way BlueZ does.
#[derive(Clone)]
struct FakeGatt(FakeManager);

#[zbus::interface(name = "org.bluez.GattManager1")]
impl FakeGatt {
    async fn register_application(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
        app: OwnedObjectPath,
        _options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        let reply = conn
            .call_method(
                header.sender().map(|s| s.as_str()),
                &app,
                Some(OBJECT_MANAGER),
                "GetManagedObjects",
                &(),
            )
            .await?;
        let objects: ManagedObjects = reply.body().deserialize()?;
        let mut characteristics: Vec<(String, Vec<String>)> = objects
            .values()
            .filter_map(|ifaces| ifaces.get("org.bluez.GattCharacteristic1"))
            .map(|props| {
                let uuid = props.get("UUID").and_then(extract_string).unwrap_or_default();
                let flags = props
                    .get("Flags")
                    .and_then(|v| v.try_clone().ok())
                    .and_then(|v| Vec::<String>::try_from(v).ok())
                    .unwrap_or_default();
                (uuid, flags)
            })
            .collect();
        characteristics.sort();
        self.0.calls.lock().unwrap().push(Call::RegisterApp(characteristics));
        Ok(())
    }

    fn unregister_application(&self, _app: OwnedObjectPath) {
        self.0.calls.lock().unwrap().push(Call::UnregisterApp);
    }
}

/// A powered adapter, as BlueZ lists it.
struct FakeAdapter;

#[zbus::interface(name = "org.bluez.Adapter1")]
impl FakeAdapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        true
    }
}

/// BlueZ with one powered adapter that can advertise.
pub(super) fn fake_bluez(bus: &TestBus, manager: &FakeManager) -> zbus::blocking::Connection {
    bus.connect()
        .name(BLUEZ)
        .unwrap()
        .serve_at("/", zbus::fdo::ObjectManager)
        .unwrap()
        .serve_at("/org/bluez/hci0", manager.clone())
        .unwrap()
        .serve_at("/org/bluez/hci0", FakeGatt(manager.clone()))
        .unwrap()
        .serve_at("/org/bluez/hci0", FakeAdapter)
        .unwrap()
        .build()
        .unwrap()
}

pub(super) fn test_env(bus: &TestBus, phones: BeaconPhones) -> Env {
    let address = bus.address.clone();
    Env {
        connect: Arc::new(move || zbus::blocking::connection::Builder::address(address.as_str())),
        phones: Arc::new(move || phones.clone()),
        now: at,
        accept: Arc::new(|| None),
    }
}

pub(super) fn served(bus: &TestBus, id: &DeviceId) -> (zbus::blocking::Connection, Beacon) {
    let (to_link, _) = ble_gatt::channel();
    let (conn, mut beacon) = Beacon::serve(bus.connect(), id, Arc::default(), to_link).unwrap();
    beacon.delay = 0;
    (conn, beacon)
}

/// The one call in `calls`, a registration of `path` that `key` recognises in the window at `now`.
pub(super) fn registered_for(calls: &[Call], path: &str, key: &[u8; 32], now: u64) -> Vec<u8> {
    let [call] = calls else { panic!("one call expected: {calls:?}") };
    let (at, data) = call.registered().unwrap_or_else(|| panic!("a registration expected: {call:?}"));
    assert_eq!(at, path);
    assert_eq!(ble::match_payload(data, key, ble::epoch_at(now)), Some(TagKind::Presence));
    data.to_vec()
}

pub(super) fn registrations(calls: &[Call]) -> usize {
    calls.iter().filter(|c| matches!(c, Call::Register { .. })).count()
}
