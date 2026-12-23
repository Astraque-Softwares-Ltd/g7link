// SPDX-License-Identifier: GPL-3.0-or-later
//! What the beacon holds, and keeping it registered with BlueZ.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use g7link_core::DeviceId;
use g7link_core::ble::{self, BEACON_SLOTS, TAG_LEN, TagKind, WINDOW_SLOTS};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, Value};

use super::advertisement::{
    Advertisement, ConnectAdvertisement, DefaultIntervalAdvertisement, FastAdvertisement, LegacyAdvertisement,
};
use super::worker::{Wake, Window};
use super::{
    ADAPTER, ADVERTISEMENT_PATH, ADVERTISING_MANAGER, BLUEZ, BeaconPhones, CONNECT_PATH,
    DEFAULT_INTERVAL_PATH, GATT_MANAGER, LEGACY_PATH, ManagedObjects, OBJECT_MANAGER, legacy_payload,
    set_can_link,
};
use crate::sys::ble_gatt::{self, LinkSender};

/// With more phones than fit in one beacon, each set is broadcast this long in turn.
pub(super) const TURN_SECS: u64 = 20;
/// The beacon changes up to this long after a window starts, a different
/// time on each run, so PCs don't change in step.
const MAX_ROTATE_DELAY_SECS: u64 = 60;

/// What the rotating beacon holds while it's registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shown {
    /// Presence, or "connect" during a window.
    kind: TagKind,
    pub(super) epoch: u64,
    /// Which set of phones, when they don't all fit.
    turn: u64,
    pub(super) keys: Vec<[u8; 32]>,
}

/// What the rotating beacon should hold at `now` for `phones`, or for the
/// window's phones while one is open; `None` when there's no one to
/// broadcast for.
pub(super) fn wanted(phones: &BeaconPhones, window: Option<&Window>, now: u64, delay: u64) -> Option<Shown> {
    if let Some(window) = window {
        let epoch = ble::epoch_at(now);
        let keys = window.keys.iter().take(WINDOW_SLOTS).copied().collect();
        return Some(Shown { kind: TagKind::Connect, epoch, turn: 0, keys });
    }
    if phones.keys.is_empty() {
        return None;
    }
    let epoch = ble::epoch_at(now.saturating_sub(delay));
    let turns = u64::try_from(phones.keys.len().div_ceil(BEACON_SLOTS)).unwrap_or(1);
    let turn = (now / TURN_SECS) % turns;
    let first = usize::try_from(turn).unwrap_or(0) * BEACON_SLOTS;
    let keys = phones.keys.iter().skip(first).take(BEACON_SLOTS).copied().collect();
    Some(Shown { kind: TagKind::Presence, epoch, turn, keys })
}

/// `0..n` in random order.
pub(super) fn shuffled(n: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        order.swap(i, rand::random_range(0..=i));
    }
    order
}

/// The manufacturer data for `shown`: a tag per phone and random bytes for
/// the rest, in random order.
pub(super) fn beacon_payload(shown: &Shown) -> Vec<u8> {
    let tags: Vec<[u8; TAG_LEN]> =
        shown.keys.iter().map(|key| ble::tag(key, shown.kind, shown.epoch)).collect();
    // A connectable advertisement has BlueZ's flags too: one slot fewer fits.
    let slots = if shown.kind == TagKind::Connect { WINDOW_SLOTS } else { BEACON_SLOTS };
    let filler: [u8; BEACON_SLOTS * TAG_LEN] = rand::random();
    ble::payload(&tags, slots, &filler, &shuffled(slots))
}

/// Keeps the beacons registered with the first powered adapter that can
/// advertise, following adapters as they are turned off and on, and the
/// rotating one's payload as windows pass and phones come and go.
pub(super) struct Beacon {
    adapter: Option<OwnedObjectPath>,
    payload: Arc<Mutex<Vec<u8>>>,
    released: Arc<AtomicBool>,
    legacy_released: Arc<AtomicBool>,
    /// What the rotating beacon holds, while it's registered.
    shown: Option<Shown>,
    /// The old beacon is registered.
    legacy: bool,
    /// The GATT service is registered with the adapter.
    gatt: bool,
    /// BlueZ refused the faster interval, so the beacon goes without it.
    default_interval: bool,
    /// How long after a window starts the beacon changes, on this run.
    pub(super) delay: u64,
    last_error: Option<String>,
}

impl Beacon {
    /// Connects with the beacons served. They have to be served from the
    /// builder: adding them to a connection afterwards needs a tokio runtime.
    pub(super) fn serve(
        builder: zbus::blocking::connection::Builder<'_>,
        device_id: &DeviceId,
        wake: Arc<Wake>,
        to_link: LinkSender,
    ) -> zbus::Result<(zbus::blocking::Connection, Self)> {
        let released = Arc::new(AtomicBool::new(false));
        let legacy_released = Arc::new(AtomicBool::new(false));
        let payload = Arc::new(Mutex::new(Vec::new()));
        let advertisement =
            Advertisement { payload: payload.clone(), released: released.clone(), wake: wake.clone() };
        let legacy = Advertisement {
            payload: Arc::new(Mutex::new(legacy_payload(device_id).to_vec())),
            released: legacy_released.clone(),
            wake,
        };
        let conn = builder
            .serve_at(ADVERTISEMENT_PATH, FastAdvertisement(advertisement.clone()))?
            .serve_at(DEFAULT_INTERVAL_PATH, DefaultIntervalAdvertisement(advertisement.clone()))?
            .serve_at(LEGACY_PATH, LegacyAdvertisement(legacy))?
            .serve_at(CONNECT_PATH, ConnectAdvertisement(advertisement))?
            .serve_at(ble_gatt::APP_PATH, zbus::fdo::ObjectManager)?
            .serve_at(ble_gatt::SERVICE_PATH, ble_gatt::Service)?
            .serve_at(ble_gatt::RX_PATH, ble_gatt::Rx { to_link })?
            .serve_at(ble_gatt::TX_PATH, ble_gatt::Tx)?
            .build()?;
        let beacon = Self {
            adapter: None,
            payload,
            released,
            legacy_released,
            shown: None,
            legacy: false,
            gatt: false,
            default_interval: false,
            delay: rand::random_range(0..=MAX_ROTATE_DELAY_SECS),
            last_error: None,
        };
        Ok((conn, beacon))
    }

    /// Where the advertisement for `kind` is served.
    fn path(&self, kind: TagKind) -> &'static str {
        match kind {
            TagKind::Connect => CONNECT_PATH,
            TagKind::Presence if self.default_interval => DEFAULT_INTERVAL_PATH,
            TagKind::Presence => ADVERTISEMENT_PATH,
        }
    }

    /// BlueZ went away, and its registrations with it.
    pub(super) fn forget(&mut self) {
        self.adapter = None;
        self.shown = None;
        self.legacy = false;
        self.gatt = false;
    }

    /// Says a failure once, however often it's tried again.
    fn failed(&mut self, error: &zbus::Error) {
        let error = error.to_string();
        if self.last_error.as_ref() != Some(&error) {
            tracing::warn!(%error, "this PC can't broadcast its Bluetooth beacon");
            self.last_error = Some(error);
        }
    }

    pub(super) fn sync(
        &mut self,
        conn: &zbus::blocking::Connection,
        objects: &ManagedObjects,
        phones: &BeaconPhones,
        window: Option<&Window>,
        now: u64,
    ) {
        if self.released.swap(false, Ordering::SeqCst) {
            self.shown = None;
        }
        if self.legacy_released.swap(false, Ordering::SeqCst) {
            self.legacy = false;
        }
        let adapter = advertising_adapter(objects);
        if self.adapter != adapter {
            if let Some(previous) = self.adapter.take() {
                self.unregister_all(conn, &previous);
            }
            self.adapter = adapter;
        }
        let can_gatt = serves_gatt(objects, self.adapter.as_ref());
        set_can_link(can_gatt);
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let gatt_wanted = phones.linkable && can_gatt;
        if gatt_wanted && !self.gatt {
            match register_application(conn, &adapter) {
                Ok(()) => self.gatt = true,
                Err(error) => self.failed(&error),
            }
        } else if !gatt_wanted && self.gatt {
            unregister_application(conn, &adapter);
            self.gatt = false;
        }
        // A window needs the service to connect to.
        let window = window.filter(|_| self.gatt);

        let wanted = wanted(phones, window, now, self.delay);
        if wanted != self.shown {
            let was_connect = self.shown.as_ref().is_some_and(|s| s.kind == TagKind::Connect);
            if let Some(shown) = self.shown.take() {
                unregister(conn, &adapter, self.path(shown.kind));
            }
            if was_connect && wanted.as_ref().is_none_or(|w| w.kind != TagKind::Connect) {
                tracing::info!("Bluetooth: the connect window closed");
            }
            if let Some(wanted) = wanted {
                *self.payload.lock().unwrap_or_else(|e| e.into_inner()) = beacon_payload(&wanted);
                let registered = match wanted.kind {
                    TagKind::Connect => register_advertisement(conn, &adapter, CONNECT_PATH),
                    TagKind::Presence => self.register(conn, &adapter),
                };
                match registered {
                    Ok(()) => {
                        if wanted.kind == TagKind::Connect && !was_connect {
                            let left = window
                                .map_or(0, |w| w.until.saturating_duration_since(Instant::now()).as_secs());
                            tracing::info!(
                                phones = wanted.keys.len(),
                                secs = left,
                                "Bluetooth: a connect window is open: phones can connect"
                            );
                        }
                        self.shown = Some(wanted);
                        self.last_error = None;
                    }
                    Err(error) => self.failed(&error),
                }
            }
        }

        if phones.legacy && !self.legacy {
            match register_advertisement(conn, &adapter, LEGACY_PATH) {
                Ok(()) => {
                    self.legacy = true;
                    tracing::info!("broadcasting the old Bluetooth beacon for a phone that needs it");
                }
                Err(error) => self.failed(&error),
            }
        } else if !phones.legacy && self.legacy {
            unregister(conn, &adapter, LEGACY_PATH);
            self.legacy = false;
        }
    }

    fn register(&mut self, conn: &zbus::blocking::Connection, adapter: &OwnedObjectPath) -> zbus::Result<()> {
        if !self.default_interval {
            let Err(error) = register_advertisement(conn, adapter, ADVERTISEMENT_PATH) else {
                tracing::debug!(
                    adapter = adapter.as_str(),
                    "broadcasting the Bluetooth beacon every 100-200 ms"
                );
                return Ok(());
            };
            // An older BlueZ, or a controller that can't advertise that often.
            if register_advertisement(conn, adapter, DEFAULT_INTERVAL_PATH).is_err() {
                return Err(error);
            }
            self.default_interval = true;
            tracing::info!(
                adapter = adapter.as_str(),
                %error,
                "broadcasting the Bluetooth beacon at the default interval: 100-200 ms was refused"
            );
            return Ok(());
        }
        register_advertisement(conn, adapter, DEFAULT_INTERVAL_PATH)
    }

    fn unregister_all(&mut self, conn: &zbus::blocking::Connection, adapter: &OwnedObjectPath) {
        if let Some(shown) = self.shown.take() {
            unregister(conn, adapter, self.path(shown.kind));
        }
        if self.legacy {
            unregister(conn, adapter, LEGACY_PATH);
            self.legacy = false;
        }
        if self.gatt {
            unregister_application(conn, adapter);
            self.gatt = false;
        }
    }

    pub(super) fn stop(&mut self, conn: &zbus::blocking::Connection) {
        if let Some(adapter) = self.adapter.take() {
            self.unregister_all(conn, &adapter);
        }
    }
}

fn register_advertisement(
    conn: &zbus::blocking::Connection,
    adapter: &OwnedObjectPath,
    path: &'static str,
) -> zbus::Result<()> {
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    let path = ObjectPath::from_static_str_unchecked(path);
    conn.call_method(
        Some(BLUEZ),
        adapter,
        Some(ADVERTISING_MANAGER),
        "RegisterAdvertisement",
        &(path, options),
    )?;
    Ok(())
}

/// Asks BlueZ to serve the G7 Link GATT service, which it reads from
/// [`ble_gatt::APP_PATH`]'s object manager.
fn register_application(conn: &zbus::blocking::Connection, adapter: &OwnedObjectPath) -> zbus::Result<()> {
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    let path = ObjectPath::from_static_str_unchecked(ble_gatt::APP_PATH);
    conn.call_method(Some(BLUEZ), adapter, Some(GATT_MANAGER), "RegisterApplication", &(path, options))?;
    Ok(())
}

fn unregister_application(conn: &zbus::blocking::Connection, adapter: &OwnedObjectPath) {
    let path = ObjectPath::from_static_str_unchecked(ble_gatt::APP_PATH);
    let _ = conn.call_method(Some(BLUEZ), adapter, Some(GATT_MANAGER), "UnregisterApplication", &(path,));
}

fn unregister(conn: &zbus::blocking::Connection, adapter: &OwnedObjectPath, path: &'static str) {
    let path = ObjectPath::from_static_str_unchecked(path);
    // Fails when the adapter is gone, which takes the beacon with it.
    let _ = conn.call_method(
        Some(BLUEZ),
        adapter,
        Some(ADVERTISING_MANAGER),
        "UnregisterAdvertisement",
        &(path,),
    );
}

/// Whether `adapter` (the one the beacon uses) can serve the GATT service.
/// No adapter, none.
pub(super) fn serves_gatt(objects: &ManagedObjects, adapter: Option<&OwnedObjectPath>) -> bool {
    adapter.and_then(|adapter| objects.get(adapter)).is_some_and(|ifaces| ifaces.contains_key(GATT_MANAGER))
}

/// The first powered adapter (by path, so the choice is stable) that can
/// advertise.
pub(super) fn advertising_adapter(objects: &ManagedObjects) -> Option<OwnedObjectPath> {
    objects
        .iter()
        .filter(|(_, ifaces)| {
            ifaces.contains_key(ADVERTISING_MANAGER)
                && ifaces
                    .get(ADAPTER)
                    .and_then(|props| props.get("Powered"))
                    .and_then(|v| bool::try_from(v).ok())
                    .unwrap_or(false)
        })
        .map(|(path, _)| path)
        .min_by(|a, b| a.as_str().cmp(b.as_str()))
        .cloned()
}

pub(super) fn managed_objects(conn: &zbus::blocking::Connection) -> Option<ManagedObjects> {
    let reply = conn.call_method(Some(BLUEZ), "/", Some(OBJECT_MANAGER), "GetManagedObjects", &()).ok()?;
    reply.body().deserialize::<ManagedObjects>().ok()
}
