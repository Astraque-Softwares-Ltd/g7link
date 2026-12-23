// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeping a phone's media on the phone: closing the media links it opens to this PC.

use std::collections::HashMap;
use std::sync::OnceLock;

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::bluez::{
    BluezEndpoint, ManagedObjectsMap, managed_objects, parse_bluez_managed_objects, phone_endpoint,
};
use super::{
    BLUEZ, BtPhone, CONNECT_TIMEOUT, DEVICE, MEDIA_TRANSPORT, OBJECT_MANAGER, UUID_A2DP_SOURCE, WATCH_RETRY,
    system_builder, system_bus,
};

/// A2DP sink: what this PC offers a phone that plays media to it.
pub(super) const UUID_A2DP_SINK: &str = "0000110b-0000-1000-8000-00805f9b34fb";

/// Lists the paired phones, to tell them from other Bluetooth devices.
type ListPhones = fn() -> Vec<BtPhone>;

/// The paired phones.
static PHONES: OnceLock<ListPhones> = OnceLock::new();

/// Sends media back to the phones that may no longer play it here, after one
/// of them stopped being allowed to.
pub fn recheck_phone_media() {
    if PHONES.get().is_none() {
        return;
    }
    let _ = std::thread::Builder::new().name("bt-media-off".into()).spawn(|| {
        if let Some(conn) = system_bus(CONNECT_TIMEOUT) {
            drop_phone_media(&conn);
        }
    });
}

/// Keeps paired phones' media on the phone. A phone that connects to this PC
/// over Bluetooth (for calls, or by the user) also opens a media link, and
/// Android then plays everything here instead of on its headphones. For the
/// `phones` whose media stays on the phone, that link is closed as it opens;
/// calls and other devices aren't touched, and nothing is recorded. One thread
/// for the app's lifetime.
pub fn keep_phone_media_on_phone(phones: fn() -> Vec<BtPhone>) {
    if PHONES.set(phones).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("bt-media-guard".into()).spawn(|| {
        loop {
            guard_phone_media();
            std::thread::sleep(WATCH_RETRY);
        }
    });
}

/// Follows media links opening until the system bus connection ends.
fn guard_phone_media() {
    let Ok(conn) = system_builder().and_then(|b| b.method_timeout(CONNECT_TIMEOUT).build()) else {
        return;
    };
    let messages = zbus::blocking::MessageIterator::from(&conn);
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else {
        return;
    };
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(BLUEZ)
        .and_then(|b| b.interface(OBJECT_MANAGER))
        .and_then(|b| b.member("InterfacesAdded"))
        .map(|b| b.build());
    let Ok(rule) = rule else { return };
    if let Err(error) = dbus.add_match_rule(rule) {
        tracing::debug!(%error, "Bluetooth: can't follow media links");
        return;
    }
    drop_phone_media(&conn);
    for message in messages {
        let Ok(message) = message else {
            break;
        };
        let header = message.header();
        if header.member().is_none_or(|m| m.as_str() != "InterfacesAdded") {
            continue;
        }
        let opened = message
            .body()
            .deserialize::<(OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>)>()
            .is_ok_and(|(_, interfaces)| interfaces.contains_key(MEDIA_TRANSPORT));
        if opened {
            drop_phone_media(&conn);
        }
    }
}

/// A media link open to this PC: the device it comes from and its profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MediaLink {
    pub device: String,
    pub uuid: String,
}

fn media_links(objects: &ManagedObjectsMap) -> Vec<MediaLink> {
    objects
        .values()
        .filter_map(|ifaces| {
            let transport = ifaces.get(MEDIA_TRANSPORT)?;
            let device = match &**transport.get("Device")? {
                Value::ObjectPath(p) => p.as_str().to_owned(),
                _ => return None,
            };
            let uuid = <&str>::try_from(&**transport.get("UUID")?).ok()?.to_ascii_lowercase();
            Some(MediaLink { device, uuid })
        })
        .collect()
}

/// The endpoints with a media link to this PC of the `phones` whose media stays
/// on the phone, never another device.
pub(crate) fn phones_playing_here(
    links: &[MediaLink],
    endpoints: &[BluezEndpoint],
    phones: &[BtPhone],
) -> Vec<String> {
    let mut playing: Vec<String> = phones
        .iter()
        .filter(|p| p.media_on_phone)
        .filter_map(|p| phone_endpoint(endpoints, p, phones))
        .filter(|e| {
            links.iter().any(|l| {
                l.device == e.object_path && (l.uuid == UUID_A2DP_SINK || l.uuid == UUID_A2DP_SOURCE)
            })
        })
        .map(|e| e.object_path.clone())
        .collect();
    playing.sort();
    playing.dedup();
    playing
}

/// Closes the media link of every phone in `PHONES` that keeps its media and plays here.
fn drop_phone_media(conn: &zbus::blocking::Connection) {
    let Some(&phones) = PHONES.get() else { return };
    let phones = phones();
    if !phones.iter().any(|p| p.media_on_phone) {
        return;
    }
    let Some(objects) = managed_objects(conn) else { return };
    let endpoints = parse_bluez_managed_objects(&objects);
    for device in phones_playing_here(&media_links(&objects), &endpoints, &phones) {
        let path = device.as_str();
        let result = super::super::non_tokio(|| {
            conn.call_method(Some(BLUEZ), path, Some(DEVICE), "DisconnectProfile", &(UUID_A2DP_SOURCE,))
                .map(|_| ())
        });
        match result {
            Ok(()) => tracing::info!("Bluetooth: kept a phone's media on the phone"),
            Err(error) => tracing::info!(%error, "Bluetooth: couldn't keep a phone's media on the phone"),
        }
    }
}
