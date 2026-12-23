// SPDX-License-Identifier: GPL-3.0-or-later
//! Following BlueZ for changes that may change call audio.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{
    ADAPTER, BLUEZ, DBUS_TIMEOUT, DEVICE, MEDIA_TRANSPORT, OBJECT_MANAGER, WATCH_RETRY, system_builder,
};

/// Calls `changed` whenever Bluetooth changes in a way that may change call
/// audio: BlueZ starts or stops, an adapter is turned on or off, a device
/// connects, disconnects or is paired, or an audio link comes or goes. One
/// thread for the app's lifetime; later calls do nothing.
pub fn watch(changed: fn()) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("hfp-watch".into()).spawn(move || {
        let mut first = true;
        loop {
            follow_bluez(changed, first);
            first = false;
            std::thread::sleep(WATCH_RETRY);
        }
    });
    if spawned.is_err() {
        STARTED.store(false, Ordering::Release);
    }
}

/// Follows BlueZ's signals until the system bus connection ends.
fn follow_bluez(changed: fn(), first: bool) {
    let Ok(conn) = system_builder().and_then(|b| b.method_timeout(DBUS_TIMEOUT).build()) else {
        return;
    };
    // Made before subscribing, so it has every signal from then on.
    let messages = zbus::blocking::MessageIterator::from(&conn);
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else {
        return;
    };
    for rule in watched_signals() {
        if let Err(error) = dbus.add_match_rule(rule) {
            tracing::debug!(%error, "Bluetooth call audio: can't follow one of BlueZ's signals");
        }
    }
    // Anything may have changed while the bus was out of reach.
    if !first {
        changed();
    }
    for message in messages {
        let Ok(message) = message else {
            break;
        };
        if is_call_audio_change(&message) {
            changed();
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
    ]
    .into_iter()
    .filter_map(|rule| rule.map(|b| b.build()).ok())
    .collect()
}

fn is_watched_interface(name: &str) -> bool {
    name == ADAPTER || name == DEVICE || name == MEDIA_TRANSPORT
}

/// Whether `message` may change call audio. A device's signal strength and
/// the like change often and don't.
pub(super) fn is_call_audio_change(message: &zbus::Message) -> bool {
    let header = message.header();
    let (Some(interface), Some(member)) = (header.interface(), header.member()) else {
        return false;
    };
    let body = message.body();
    match (interface.as_str(), member.as_str()) {
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            body.deserialize::<(String, String, String)>().is_ok_and(|(name, _, _)| name == BLUEZ)
        }
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
            let Ok((interface, changed, invalidated)) =
                body.deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
            else {
                return false;
            };
            let keys: &[&str] = match interface.as_str() {
                ADAPTER => &["Powered"],
                DEVICE => &["Connected", "Paired", "ServicesResolved", "Alias", "UUIDs"],
                _ => return false,
            };
            changed.keys().chain(invalidated.iter()).any(|key| keys.contains(&key.as_str()))
        }
        (OBJECT_MANAGER, "InterfacesAdded") => body
            .deserialize::<(OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>)>()
            .is_ok_and(|(_, interfaces)| interfaces.keys().any(|i| is_watched_interface(i))),
        (OBJECT_MANAGER, "InterfacesRemoved") => body
            .deserialize::<(OwnedObjectPath, Vec<String>)>()
            .is_ok_and(|(_, interfaces)| interfaces.iter().any(|i| is_watched_interface(i))),
        _ => false,
    }
}
