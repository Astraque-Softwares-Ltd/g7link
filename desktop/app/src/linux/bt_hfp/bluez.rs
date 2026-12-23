// SPDX-License-Identifier: GPL-3.0-or-later
//! BlueZ's devices and adapters: which one is the phone, and connecting its hands-free
//! profile.

use std::collections::HashMap;

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{ADAPTER, BLUEZ, BtPhone, ConnectFailure, DEVICE, OBJECT_MANAGER, UUID_A2DP_SOURCE, UUID_HFP_AG};

pub(super) type ManagedObjectsMap = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BluezEndpoint {
    pub object_path: String,
    pub mac: String,
    pub name: String,
    pub connected: bool,
    /// The adapter it's paired through.
    pub adapter: Option<String>,
}

pub(crate) fn is_valid_bt_mac(mac: &str) -> bool {
    !mac.is_empty()
        && !mac.starts_with('-')
        && mac.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'-')
}

/// Whether a Bluetooth device called `device_name` is named `phone_name`:
/// the same name, ignoring case and surrounding spaces. "Pixel 8" is not
/// "Pixel 8 Pro".
pub(crate) fn same_name(device_name: &str, phone_name: &str) -> bool {
    let (device, phone) = (device_name.trim(), phone_name.trim());
    !phone.is_empty() && device.eq_ignore_ascii_case(phone)
}

/// `phone`'s endpoint: the one at its recorded address, or else the one device
/// named exactly as one of its names that no other of `phones` has recorded
/// and the user hasn't said isn't it. None rather than a guess between several.
pub(crate) fn phone_endpoint<'a>(
    endpoints: &'a [BluezEndpoint],
    phone: &BtPhone,
    phones: &[BtPhone],
) -> Option<&'a BluezEndpoint> {
    if let Some(address) = &phone.address {
        return endpoints.iter().find(|e| e.mac.eq_ignore_ascii_case(address));
    }
    let taken = |e: &BluezEndpoint| {
        let at = |p: &BtPhone| p.address.as_ref().is_some_and(|a| e.mac.eq_ignore_ascii_case(a));
        phones.iter().any(|p| p.id != phone.id && at(p))
            || phone.not.iter().any(|a| e.mac.eq_ignore_ascii_case(a))
    };
    let matches: Vec<&BluezEndpoint> = endpoints
        .iter()
        .filter(|&e| !taken(e))
        .filter(|e| phone.names.iter().any(|n| same_name(&e.name, n)))
        .collect();
    match matches.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// Whether a paired device can be a phone: it offers a phone's side of calls
/// (HFP audio gateway) or plays media out (A2DP source). Headsets, speakers,
/// mice and devices whose services aren't known yet are not.
pub(crate) fn is_phone_capable_bluez_device(paired: bool, uuids: &[String]) -> bool {
    paired
        && uuids.iter().any(|u| {
            let lower = u.trim().to_ascii_lowercase();
            lower == UUID_HFP_AG || lower == UUID_A2DP_SOURCE
        })
}

pub(crate) fn parse_bluez_managed_objects(objects: &ManagedObjectsMap) -> Vec<BluezEndpoint> {
    let mut out = Vec::new();
    for (path, ifaces) in objects {
        let Some(dev) = ifaces.get(DEVICE) else {
            continue;
        };
        let paired = dev.get("Paired").and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        let uuids: Vec<String> = dev
            .get("UUIDs")
            .and_then(|v| v.try_clone().ok())
            .and_then(|owned| Vec::<String>::try_from(owned).ok())
            .unwrap_or_default();
        if !is_phone_capable_bluez_device(paired, &uuids) {
            continue;
        }
        let Some(mac) = dev
            .get("Address")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::trim)
            .filter(|m| is_valid_bt_mac(m))
        else {
            continue;
        };
        let name = dev
            .get("Alias")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                dev.get("Name")
                    .and_then(|v| <&str>::try_from(v).ok())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_default()
            .to_owned();
        let connected = dev.get("Connected").and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        let adapter = dev.get("Adapter").and_then(|v| match &**v {
            Value::ObjectPath(p) => Some(p.as_str().to_owned()),
            _ => None,
        });
        out.push(BluezEndpoint {
            object_path: path.as_str().to_owned(),
            mac: mac.to_owned(),
            name,
            connected,
            adapter,
        });
    }
    out.sort_by(|a, b| a.mac.cmp(&b.mac));
    out
}

/// Whether the adapter at `path` is on; `None` when BlueZ doesn't list it.
pub(super) fn adapter_powered(objects: &ManagedObjectsMap, path: Option<&str>) -> Option<bool> {
    let (_, ifaces) = objects.iter().find(|(p, _)| Some(p.as_str()) == path)?;
    ifaces.get(ADAPTER)?.get("Powered").and_then(|v| bool::try_from(v).ok())
}

/// BlueZ's devices and adapters, or `None` when BlueZ isn't running (a call
/// would otherwise start it, or wait for it).
pub(super) fn managed_objects(conn: &zbus::blocking::Connection) -> Option<ManagedObjectsMap> {
    super::super::non_tokio(|| {
        if !super::super::dbus_name_has_owner(conn, BLUEZ) {
            return None;
        }
        let reply =
            conn.call_method(Some(BLUEZ), "/", Some(OBJECT_MANAGER), "GetManagedObjects", &()).ok()?;
        let body = reply.body();
        body.deserialize::<ManagedObjectsMap>()
            .ok()
            .or_else(|| body.deserialize::<(ManagedObjectsMap,)>().ok().map(|(m,)| m))
    })
}

pub(super) fn display_name(endpoint: &BluezEndpoint, phone_name: Option<&str>) -> String {
    if !endpoint.name.trim().is_empty() {
        return endpoint.name.clone();
    }
    phone_name.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(endpoint.mac.as_str()).to_owned()
}

/// What a `ConnectProfile` error from BlueZ means for call audio.
pub(crate) fn connect_result(error_name: Option<&str>) -> Result<(), ConnectFailure> {
    let Some(name) = error_name else { return Ok(()) };
    match name.strip_prefix("org.bluez.Error.") {
        Some("AlreadyConnected" | "InProgress") => Ok(()),
        Some("NotReady") => Err(ConnectFailure::Off),
        Some("NotAvailable" | "NotSupported") => Err(ConnectFailure::Unsupported),
        _ => Err(ConnectFailure::Unreachable),
    }
}

/// Connects the phone's hands-free profile: `short` reads BlueZ's objects,
/// `long` makes the connect (it pages the phone). A failure comes with the
/// phone's name when it was found.
pub(crate) fn connect_link(
    short: &zbus::blocking::Connection,
    long: &zbus::blocking::Connection,
    phone: Option<&BtPhone>,
    phones: &[BtPhone],
) -> Result<BluezEndpoint, (ConnectFailure, Option<String>)> {
    let objects = managed_objects(short).ok_or((ConnectFailure::NotRunning, None))?;
    let endpoints = parse_bluez_managed_objects(&objects);
    let endpoint = phone
        .and_then(|phone| phone_endpoint(&endpoints, phone, phones))
        .cloned()
        .ok_or((ConnectFailure::NotPaired, None))?;
    let display = display_name(&endpoint, phone.map(|p| p.label.as_str()));
    if adapter_powered(&objects, endpoint.adapter.as_deref()) == Some(false) {
        return Err((ConnectFailure::Off, Some(display)));
    }
    let path = endpoint.object_path.as_str();
    let reply = super::super::non_tokio(|| {
        long.call_method(Some(BLUEZ), path, Some(DEVICE), "ConnectProfile", &(UUID_HFP_AG,)).map(|_| ())
    });
    let error_name = match &reply {
        Ok(()) => None,
        Err(zbus::Error::MethodError(name, _, _)) => Some(name.as_str()),
        Err(error) => {
            tracing::info!(%error, "Bluetooth call audio: connect failed");
            Some("")
        }
    };
    match connect_result(error_name) {
        Ok(()) => Ok(endpoint),
        Err(failure) => Err((failure, Some(display))),
    }
}
