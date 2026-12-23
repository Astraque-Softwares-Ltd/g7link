// SPDX-License-Identifier: GPL-3.0-or-later
//! The beacon's thread, what wakes it, and the watcher of BlueZ's signals.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use g7link_core::DeviceId;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::beacon::{Beacon, managed_objects};
use super::{
    ADAPTER, ADVERTISEMENT_PATH, ADVERTISING_MANAGER, BLUEZ, BeaconPhones, DBUS_TIMEOUT, DEVICE, LINK,
    OBJECT_MANAGER, set_can_link,
};
use crate::sys::ble_gatt::{self, LinkMsg, LinkSender};

/// How often the beacon is checked, in case a change in BlueZ went
/// unreported, and for its next window.
pub(super) const BEACON_CHECK_INTERVAL: Duration = Duration::from_secs(15);
/// The worker wakes this long after a connect window's end, so the window
/// reads as over when it looks.
pub(super) const WINDOW_END_SLACK: Duration = Duration::from_millis(50);
/// How long the signal watcher gets to subscribe, and to stop.
const WATCHER_TIMEOUT: Duration = Duration::from_secs(2);
/// Where the signal watcher is told to stop.
const WATCHER_INTERFACE: &str = "app.g7link.BeaconWatcher";

/// What the worker is woken for.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Wakeup {
    stopped: bool,
    /// Something in BlueZ changed: look again now.
    pub(super) resync: bool,
    /// BlueZ started, stopped or restarted, so it holds no registration.
    bluez_changed: bool,
    /// A device connected or disconnected.
    devices: bool,
}

impl Wakeup {
    fn pending(&self) -> bool {
        self.stopped || self.resync || self.bluez_changed || self.devices
    }
}

/// A time the PC can be connected to, and the phones it's for.
#[derive(Debug, Clone)]
pub(super) struct Window {
    pub(super) keys: Vec<[u8; 32]>,
    pub(super) until: Instant,
}

#[derive(Debug, Default)]
pub(super) struct Wake {
    state: Mutex<Wakeup>,
    cv: Condvar,
    pub(super) window: Mutex<Option<Window>>,
}

impl Wake {
    pub(super) fn set(&self, change: impl FnOnce(&mut Wakeup)) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut state);
        drop(state);
        self.cv.notify_all();
    }

    fn stopped(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).stopped
    }

    /// The window, while it's open.
    fn window(&self) -> Option<Window> {
        let mut window = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if window.as_ref().is_some_and(|w| w.until <= Instant::now()) {
            *window = None;
        }
        window.clone()
    }

    /// Waits until woken or `timeout` passes, and takes what it was woken for.
    fn wait(&self, timeout: Duration) -> Wakeup {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let waited = self.cv.wait_timeout_while(state, timeout, |w| !w.pending());
        let (mut state, _) = waited.unwrap_or_else(|e| e.into_inner());
        let woken = *state;
        state.resync = false;
        state.bluez_changed = false;
        state.devices = false;
        woken
    }
}

/// Where the worker connects (the system bus, or a test's own) and what it reads.
type Connect = Arc<dyn Fn() -> zbus::Result<zbus::blocking::connection::Builder<'static>> + Send + Sync>;

pub(super) struct Env {
    pub(super) connect: Connect,
    /// Who the beacon is for.
    pub(super) phones: Arc<dyn Fn() -> BeaconPhones + Send + Sync>,
    /// Unix seconds.
    pub(super) now: fn() -> u64,
    /// A new end for a phone that starts a Bluetooth link.
    pub(super) accept: ble_gatt::Accept,
}

pub(super) struct Worker {
    pub(super) wake: Arc<Wake>,
    pub(super) thread: JoinHandle<()>,
}

impl Worker {
    pub(super) fn spawn(env: Env, device_id: DeviceId) -> Option<Self> {
        let wake = Arc::new(Wake::default());
        let worker_wake = wake.clone();
        let thread = thread::Builder::new()
            .name("ble-beacon".into())
            .spawn(move || run_worker(&env, &device_id, &worker_wake))
            .ok()?;
        Some(Self { wake, thread })
    }

    pub(super) fn stop(self) {
        self.wake.set(|w| w.stopped = true);
        let _ = self.thread.join();
    }
}

/// Connects with the beacons served, trying again until it connects or is
/// stopped.
/// Connects with the beacons and the GATT service served, trying again until
/// it connects or is stopped; also gives what the service's writes arrive on.
fn connect(
    env: &Env,
    device_id: &DeviceId,
    wake: &Arc<Wake>,
) -> Option<(zbus::blocking::Connection, Beacon, LinkSender, mpsc::Receiver<LinkMsg>)> {
    loop {
        let (to_link, writes) = ble_gatt::channel();
        match (env.connect)()
            .map(|b| b.method_timeout(DBUS_TIMEOUT))
            .and_then(|b| Beacon::serve(b, device_id, wake.clone(), to_link.clone()))
        {
            Ok((conn, beacon)) => return Some((conn, beacon, to_link, writes)),
            Err(e) => tracing::debug!(error = %e, "BLE beacon: can't serve it on the system D-Bus"),
        }
        if wake.wait(BEACON_CHECK_INTERVAL).stopped {
            return None;
        }
    }
}

/// How long the worker waits for its next look: until the open window ends,
/// and otherwise its regular check.
pub(super) fn next_check(window: Option<&Window>, now: Instant) -> Duration {
    window.map_or(BEACON_CHECK_INTERVAL, |w| {
        w.until.saturating_duration_since(now).min(BEACON_CHECK_INTERVAL) + WINDOW_END_SLACK
    })
}

fn run_worker(env: &Env, device_id: &DeviceId, wake: &Arc<Wake>) {
    let Some((conn, mut beacon, to_link, writes)) = connect(env, device_id, wake) else {
        return;
    };
    let links = ble_gatt::spawn_links(conn.clone(), writes, env.accept.clone());
    *LINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(to_link.clone());
    let watcher = Watcher::spawn(env, wake.clone());
    let mut woken = Wakeup::default();

    loop {
        // BlueZ is called only while it runs: a call would start it.
        let bluez_running = super::super::dbus_name_has_owner(&conn, BLUEZ);
        if woken.bluez_changed || !bluez_running {
            beacon.forget();
        }
        if !bluez_running {
            set_can_link(false);
        }
        if bluez_running && let Some(objects) = managed_objects(&conn) {
            let window = wake.window();
            beacon.sync(&conn, &objects, &(env.phones)(), window.as_ref(), (env.now)());
        }
        if woken.devices {
            let _ = to_link.try_send(LinkMsg::DeviceChanged);
        }
        woken = wake.wait(next_check(wake.window().as_ref(), Instant::now()));
        if woken.stopped {
            break;
        }
    }
    *LINK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(links) = links {
        let _ = to_link.send(LinkMsg::Stop);
        let _ = links.join();
    }
    if super::super::dbus_name_has_owner(&conn, BLUEZ) {
        beacon.stop(&conn);
    }
    if let Some(watcher) = watcher {
        watcher.stop();
    }
}

/// Wakes the worker as soon as BlueZ starts, stops or restarts, an adapter
/// comes, goes or is turned on or off, or the PC resumes.
struct Watcher {
    conn: zbus::blocking::Connection,
    /// Disconnected once the watcher has stopped.
    done: mpsc::Receiver<()>,
    thread: JoinHandle<()>,
}

impl Watcher {
    fn spawn(env: &Env, wake: Arc<Wake>) -> Option<Self> {
        let conn = (env.connect)()
            .and_then(|b| b.method_timeout(DBUS_TIMEOUT).build())
            .inspect_err(|error| tracing::debug!(%error, "BLE beacon: can't follow BlueZ's signals"))
            .ok()?;
        let (ready, done) = mpsc::channel();
        let watched = conn.clone();
        let thread = thread::Builder::new()
            .name("ble-beacon-watch".into())
            .spawn(move || watch(&watched, &wake, &ready))
            .ok()?;
        // Subscribed before the first check, so no change falls in between.
        let _ = done.recv_timeout(WATCHER_TIMEOUT);
        Some(Self { conn, done, thread })
    }

    fn stop(self) {
        // Its stop flag is set; a message gets it to look.
        if let Some(name) = self.conn.unique_name() {
            let _ = self.conn.emit_signal(
                Some(name.as_str()),
                ADVERTISEMENT_PATH,
                WATCHER_INTERFACE,
                "Stop",
                &(),
            );
        }
        let deadline = Instant::now() + WATCHER_TIMEOUT;
        loop {
            match self.done.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = self.thread.join();
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    tracing::debug!("BLE beacon: the signal watcher didn't stop; it ends with the app");
                    return;
                }
            }
        }
    }
}

fn watch(conn: &zbus::blocking::Connection, wake: &Wake, ready: &mpsc::Sender<()>) {
    // Made before subscribing, so it has every signal from then on.
    let messages = zbus::blocking::MessageIterator::from(conn);
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(conn) else {
        return;
    };
    for rule in watched_signals() {
        if let Err(error) = dbus.add_match_rule(rule) {
            tracing::debug!(%error, "BLE beacon: can't follow one of BlueZ's signals");
        }
    }
    let _ = ready.send(());

    for message in messages {
        if wake.stopped() {
            break;
        }
        let Ok(message) = message else {
            break;
        };
        match bluez_change(&message) {
            Some(Change::Bluez) => wake.set(|w| w.bluez_changed = true),
            Some(Change::Adapters) => wake.set(|w| w.resync = true),
            Some(Change::Devices) => wake.set(|w| w.devices = true),
            None => {}
        }
    }
}

fn watched_signals() -> Vec<zbus::MatchRule<'static>> {
    let signal = || zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal);
    [
        signal()
            .sender("org.freedesktop.DBus")
            .and_then(|b| b.interface("org.freedesktop.DBus"))
            .and_then(|b| b.member("NameOwnerChanged"))
            .and_then(|b| b.arg(0, BLUEZ)),
        signal()
            .sender(BLUEZ)
            .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
            .and_then(|b| b.member("PropertiesChanged"))
            .and_then(|b| b.arg(0, ADAPTER)),
        signal()
            .sender(BLUEZ)
            .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
            .and_then(|b| b.member("PropertiesChanged"))
            .and_then(|b| b.arg(0, DEVICE)),
        signal()
            .sender(BLUEZ)
            .and_then(|b| b.interface(OBJECT_MANAGER))
            .and_then(|b| b.member("InterfacesAdded")),
        signal()
            .sender(BLUEZ)
            .and_then(|b| b.interface(OBJECT_MANAGER))
            .and_then(|b| b.member("InterfacesRemoved")),
        signal()
            .sender("org.freedesktop.login1")
            .and_then(|b| b.interface("org.freedesktop.login1.Manager"))
            .and_then(|b| b.member("PrepareForSleep")),
    ]
    .into_iter()
    .filter_map(|rule| rule.map(|b| b.build()).ok())
    .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// BlueZ started, stopped or restarted.
    Bluez,
    /// An adapter came, went or was turned on or off, or the PC resumed.
    Adapters,
    /// A device connected or disconnected.
    Devices,
}

fn is_adapter_interface(name: &str) -> bool {
    name == ADAPTER || name == ADVERTISING_MANAGER
}

pub(super) fn bluez_change(message: &zbus::Message) -> Option<Change> {
    let header = message.header();
    let interface = header.interface()?.as_str();
    let member = header.member()?.as_str();
    let body = message.body();
    match (interface, member) {
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let (name, _, _): (String, String, String) = body.deserialize().ok()?;
            (name == BLUEZ).then_some(Change::Bluez)
        }
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
            let (interface, changed, invalidated): (String, HashMap<String, OwnedValue>, Vec<String>) =
                body.deserialize().ok()?;
            let has = |name: &str| changed.contains_key(name) || invalidated.iter().any(|p| p == name);
            match interface.as_str() {
                ADAPTER if has("Powered") => Some(Change::Adapters),
                DEVICE if has("Connected") => Some(Change::Devices),
                _ => None,
            }
        }
        (OBJECT_MANAGER, "InterfacesAdded") => {
            let (_, interfaces): (OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>) =
                body.deserialize().ok()?;
            interfaces.keys().any(|i| is_adapter_interface(i)).then_some(Change::Adapters)
        }
        (OBJECT_MANAGER, "InterfacesRemoved") => {
            let (_, interfaces): (OwnedObjectPath, Vec<String>) = body.deserialize().ok()?;
            interfaces.iter().any(|i| is_adapter_interface(i)).then_some(Change::Adapters)
        }
        ("org.freedesktop.login1.Manager", "PrepareForSleep") => {
            let sleeping: bool = body.deserialize().ok()?;
            (!sleeping).then_some(Change::Adapters)
        }
        _ => None,
    }
}
