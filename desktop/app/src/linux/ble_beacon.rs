// SPDX-License-Identifier: GPL-3.0-or-later
//! Bluetooth through BlueZ over D-Bus: the PC's rotating beacon
//! (docs/protocol/bluetooth.md), so paired phones set to "Wake when PC is
//! nearby" find it. Each paired phone recognises its own six-byte tag, made
//! from the secret the two share and the time: nothing in the beacon stays
//! the same from one 15-minute window to the next, and with no phone to
//! broadcast for there is no beacon. While a paired phone's app still looks
//! for the old beacon (it doesn't announce `ble.beacon2`), that one is
//! broadcast too. Never spawns `bluetoothctl` or starts a scan of its own.
//!
//! For phones the user lets use Bluetooth, it also serves the PC's GATT
//! service ([`super::ble_gatt`]). A connectable advertisement shows the PC's
//! public address, so the PC can be connected to only in short windows opened
//! for a reason ([`open_window`]): it then advertises a "connect" tag for the
//! phones wanted instead of the beacon.
//!
//! The beacon follows BlueZ as it reports changes: it is broadcast as soon as
//! BlueZ starts (also when that is after G7 Link), again after `bluetoothd`
//! restarts, and when Bluetooth is turned back on or the PC resumes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use g7link_core::ble::{self, WINDOW_SLOTS};
use g7link_core::{DeviceId, NodeEvent};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::ble_gatt::{LinkMsg, LinkSender};

mod advertisement;
mod beacon;
#[cfg(test)]
mod tests;
mod worker;

use worker::{Env, Window, Worker};

pub const COMPANY_ID: u16 = ble::COMPANY_ID;
/// The old beacon's first bytes, followed by 8 bytes of the device ID.
pub const MAGIC: &[u8; 5] = b"NCTR\x01";
/// What a phone whose app recognises the rotating beacon announces.
pub const BEACON2: &str = "ble.beacon2";
const DBUS_TIMEOUT: Duration = Duration::from_secs(5);

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const ADVERTISING_MANAGER: &str = "org.bluez.LEAdvertisingManager1";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const ADVERTISEMENT_PATH: &str = "/app/g7link/beacon";
/// The same beacon at the controller's default interval, for a BlueZ or a
/// controller that refuses the faster one.
const DEFAULT_INTERVAL_PATH: &str = "/app/g7link/beacon_default_interval";
/// The old beacon, for phones whose app doesn't know the new one yet.
const LEGACY_PATH: &str = "/app/g7link/beacon_legacy";
/// The advertisement a phone can connect to, during a window.
const CONNECT_PATH: &str = "/app/g7link/connect";
const GATT_MANAGER: &str = "org.bluez.GattManager1";

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
/// The link thread of the running worker.
static LINK: Mutex<Option<LinkSender>> = Mutex::new(None);
/// An adapter here can serve the GATT service, so phones may use Bluetooth with this PC.
static CAN_LINK: AtomicBool = AtomicBool::new(false);

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

/// The old beacon: [`MAGIC`] and the first 8 bytes of the device ID.
pub fn legacy_payload(device_id: &DeviceId) -> [u8; 13] {
    let mut out = [0u8; 13];
    out[0..5].copy_from_slice(MAGIC);
    out[5..13].copy_from_slice(&device_id.as_bytes()[0..8]);
    out
}

/// Who the beacon is for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct BeaconPhones {
    /// The beacon key of each paired phone this PC shares a secret with.
    keys: Vec<[u8; 32]>,
    /// Some paired phone's app looks for the old beacon.
    legacy: bool,
    /// Some paired phone may use Bluetooth with this PC: the GATT service is served.
    linkable: bool,
}

/// The paired phones the beacon is for, as the core knows them.
fn paired_phones() -> BeaconPhones {
    let Some(node) = crate::core_host::node() else { return BeaconPhones::default() };
    let keys = node.ble_beacon_keys().into_iter().map(|(_, key)| key).collect();
    let phones: Vec<DeviceId> = node
        .paired_devices()
        .unwrap_or_default()
        .into_iter()
        .filter(|d| {
            matches!(d.info.kind, g7link_core::DeviceKind::Phone | g7link_core::DeviceKind::Tablet)
                || d.info.os == "android"
        })
        .map(|d| d.id)
        .collect();
    let legacy = phones.iter().any(|&id| !node.peer_offers(id, BEACON2));
    let linkable = phones.iter().any(|&id| node.ble_usable(id));
    BeaconPhones { keys, legacy, linkable }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn start(device_id: DeviceId) {
    let env = Env {
        connect: Arc::new(zbus::blocking::connection::Builder::system),
        phones: Arc::new(paired_phones),
        now: unix_now,
        accept: Arc::new(|| crate::core_host::node().map(|node| node.ble_accept())),
    };
    start_in(&WORKER, env, device_id);
}

pub fn stop() {
    stop_in(&WORKER);
}

/// Who the beacon is for may have changed: it's looked at again now.
pub fn phones_changed() {
    if let Some(worker) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        worker.wake.set(|w| w.resync = true);
    }
}

/// Follows the core's events that change who the beacon is for, and hands
/// the link thread what the core has to send.
pub fn on_event(event: &NodeEvent) {
    match event {
        NodeEvent::BleKeysChanged
        | NodeEvent::Capabilities(_)
        | NodeEvent::DeviceAdded(_)
        | NodeEvent::DeviceRemoved(_)
        | NodeEvent::DeviceToggleChanged { .. } => phones_changed(),
        NodeEvent::BleOutbound { .. } => tell_link(LinkMsg::Outbound),
        _ => {}
    }
}

fn tell_link(message: LinkMsg) {
    if let Some(link) = LINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = link.try_send(message);
    }
}

/// Whether an adapter here can serve the GATT service a phone connects to.
pub fn can_link() -> bool {
    CAN_LINK.load(Ordering::Relaxed)
}

/// Records whether an adapter here can serve GATT; phones are told when it changes.
fn set_can_link(can: bool) {
    if CAN_LINK.swap(can, Ordering::Relaxed) != can {
        crate::core_host::refresh_capabilities();
    }
}

/// Lets the phones whose beacon keys are `keys` connect over Bluetooth for
/// `open`: the PC advertises their "connect" tags, and can be connected to,
/// until the window closes or a link is up. Phones already in an open window
/// stay in it, as many as fit.
pub fn open_window(keys: Vec<[u8; 32]>, open: Duration) {
    if keys.is_empty() {
        return;
    }
    if let Some(worker) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let now = Instant::now();
        let mut window = worker.wake.window.lock().unwrap_or_else(|e| e.into_inner());
        *window = Some(merged(window.as_ref(), keys, now + open, now));
        drop(window);
        worker.wake.set(|w| w.resync = true);
    }
}

/// A window for `keys` until `until`, with the phones of `current` (while it's
/// still open) after them, as many as a window has slots for.
fn merged(current: Option<&Window>, keys: Vec<[u8; 32]>, until: Instant, now: Instant) -> Window {
    let current = current.filter(|w| w.until > now);
    let mut all: Vec<[u8; 32]> = Vec::with_capacity(WINDOW_SLOTS);
    for key in keys.into_iter().chain(current.iter().flat_map(|w| w.keys.iter().copied())) {
        if !all.contains(&key) {
            all.push(key);
        }
    }
    all.truncate(WINDOW_SLOTS);
    let until = current.map_or(until, |w| w.until.max(until));
    Window { keys: all, until }
}

/// Ends the window early (a phone connected).
pub fn close_window() {
    if let Some(worker) = WORKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let closed = worker.wake.window.lock().unwrap_or_else(|e| e.into_inner()).take().is_some();
        if closed {
            worker.wake.set(|w| w.resync = true);
        }
    }
}

fn start_in(slot: &Mutex<Option<Worker>>, env: Env, device_id: DeviceId) {
    let mut worker = slot.lock().unwrap_or_else(|e| e.into_inner());
    if worker.is_none() {
        *worker = Worker::spawn(env, device_id);
    }
}

fn stop_in(slot: &Mutex<Option<Worker>>) {
    let worker = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(worker) = worker {
        worker.stop();
    }
}
