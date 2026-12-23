// SPDX-License-Identifier: GPL-3.0-or-later
//! Paired Bluetooth device inspection and Hands-Free Profile (HFP) call audio
//! routing on Linux: BlueZ (`org.bluez` on the system D-Bus) connects the
//! phone's hands-free profile, and PipeWire/PulseAudio (`pactl`) switches its
//! card to call audio.

use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::i18n::tr;

mod bluez;
mod cards;
mod phone_media;
#[cfg(test)]
mod tests;
mod watch;

use bluez::{
    adapter_powered, connect_link, display_name, managed_objects, parse_bluez_managed_objects, phone_endpoint,
};
use cards::{bluez_card_name_for_mac, call_audio_node, pactl, route_call_audio, wait_for_call_audio};
pub use phone_media::{keep_phone_media_on_phone, recheck_phone_media};
pub use watch::watch;

const UUID_HFP_AG: &str = "0000111f-0000-1000-8000-00805f9b34fb";
const UUID_A2DP_SOURCE: &str = "0000110a-0000-1000-8000-00805f9b34fb";

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const MEDIA_TRANSPORT: &str = "org.bluez.MediaTransport1";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

/// BlueZ answers everything but a connect at once.
const DBUS_TIMEOUT: Duration = Duration::from_secs(3);
/// A connect pages the phone, which can take several seconds.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
/// The watcher tries the system bus again after this when it can't reach it.
const WATCH_RETRY: Duration = Duration::from_secs(30);

/// A G7 Link phone as Bluetooth knows it. Its device is the one at `address`
/// once that's recorded, and until then the one device named exactly as one of
/// its `names`: never one picked by a name the phone reports later, nor one the
/// user said isn't it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BtPhone {
    /// Its device id in G7 Link.
    pub id: String,
    /// What it's called in messages.
    pub label: String,
    /// The Bluetooth address recorded for its device.
    pub address: Option<String>,
    /// The names its device may be paired under.
    pub names: Vec<String>,
    /// Addresses of devices the user said aren't this phone.
    pub not: Vec<String>,
    /// Its media stays on the phone rather than playing here.
    pub media_on_phone: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HfpStatus {
    /// The phone is paired over Bluetooth and Bluetooth is on.
    pub available: bool,
    /// The phone's Bluetooth link is up, for any profile (media, calls...).
    pub link_connected: bool,
    /// The phone's calls play on this PC: the audio server has a hands-free
    /// (SCO) node for it, not just media.
    pub call_audio_ready: bool,
    pub device_name: String,
    pub detail: String,
    /// The Bluetooth address of the phone's device, when it was found.
    pub address: Option<String>,
}

/// Why call audio couldn't be connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConnectFailure {
    /// BlueZ isn't running, or the system bus can't be reached.
    NotRunning,
    Off,
    NotPaired,
    Unreachable,
    Unsupported,
    /// The audio server refused the call profile.
    NotSwitched,
    /// The phone connected but keeps its calls' audio.
    StillOnPhone,
}

impl ConnectFailure {
    fn message(self, name: &str) -> String {
        match self {
            ConnectFailure::NotRunning => tr!("Calls", "Bluetooth isn't running on this PC."),
            ConnectFailure::Off => tr!("Calls", "Bluetooth is off."),
            ConnectFailure::NotPaired => tr!("Calls", "%1 isn't paired with this PC over Bluetooth.", name),
            ConnectFailure::Unreachable => tr!("Calls", "Couldn't reach %1 over Bluetooth.", name),
            ConnectFailure::Unsupported => tr!("Calls", "This PC can't take call audio over Bluetooth."),
            ConnectFailure::NotSwitched => tr!("Calls", "Couldn't switch this PC to call audio."),
            ConnectFailure::StillOnPhone => tr!("Calls", "%1 is still using its own audio.", name),
        }
    }
}

/// The phone whose card this app switched to call audio, and the profile it
/// was on before, to put back when the call ends.
struct Held {
    mac: String,
    previous: Option<String>,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn held<T>(f: impl FnOnce(&mut Option<Held>) -> T) -> T {
    f(&mut HELD.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Builds every system bus connection this module makes.
fn system_builder() -> zbus::Result<zbus::blocking::connection::Builder<'static>> {
    zbus::blocking::connection::Builder::system()
}

/// The shared system bus connection whose calls give up after `timeout`
/// ([`DBUS_TIMEOUT`] or [`CONNECT_TIMEOUT`]), so a stuck `bluetoothd` can't
/// hang a thread.
fn system_bus(timeout: Duration) -> Option<zbus::blocking::Connection> {
    static SHORT: OnceLock<zbus::blocking::Connection> = OnceLock::new();
    static LONG: OnceLock<zbus::blocking::Connection> = OnceLock::new();
    let slot = if timeout == CONNECT_TIMEOUT { &LONG } else { &SHORT };
    if let Some(conn) = slot.get() {
        return Some(conn.clone());
    }
    let conn = super::non_tokio(|| system_builder().and_then(|b| b.method_timeout(timeout).build()))
        .inspect_err(|error| tracing::debug!(%error, "Bluetooth call audio: no system bus"))
        .ok()?;
    Some(slot.get_or_init(|| conn).clone())
}

/// What the phone's Bluetooth link and audio add up to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Link {
    pub powered: bool,
    pub linked: bool,
    /// The audio server has a hands-free node for it.
    pub call_node: bool,
    /// A call is ringing or going on on the phone.
    pub in_call: bool,
}

pub(crate) fn status_of(name: &str, link: Link) -> HfpStatus {
    let Link { powered, linked, call_node, in_call } = link;
    let call_audio_ready = powered && linked && call_node;
    let detail = if !powered {
        tr!("Calls", "Bluetooth is off.")
    } else if call_audio_ready {
        tr!("Calls", "On PC over Bluetooth (%1).", name)
    } else if linked && in_call {
        ConnectFailure::StillOnPhone.message(name)
    } else if linked {
        tr!("Calls", "Connected for media only (%1).", name)
    } else {
        tr!("Calls", "%1 is paired but not connected.", name)
    };
    HfpStatus {
        available: powered,
        link_connected: powered && linked,
        call_audio_ready,
        device_name: name.to_owned(),
        detail,
        address: None,
    }
}

fn not_available(phone_name: Option<&str>, detail: String) -> HfpStatus {
    HfpStatus { device_name: phone_name.unwrap_or_default().to_owned(), detail, ..HfpStatus::default() }
}

/// The phone's call audio status; `in_call` says whether a call is ringing or
/// going on on it.
pub fn probe_status(phone: Option<&BtPhone>, phones: &[BtPhone], in_call: bool) -> HfpStatus {
    let phone_name = phone.map(|p| p.label.as_str());
    let Some(objects) = system_bus(DBUS_TIMEOUT).and_then(|conn| managed_objects(&conn)) else {
        return not_available(phone_name, ConnectFailure::NotRunning.message(""));
    };
    let endpoints = parse_bluez_managed_objects(&objects);
    let Some(endpoint) = phone.and_then(|phone| phone_endpoint(&endpoints, phone, phones)) else {
        return not_available(
            phone_name,
            tr!("Calls", "Pair your phone over system Bluetooth to route call audio through this PC."),
        );
    };
    let display = display_name(endpoint, phone_name);
    let powered = adapter_powered(&objects, endpoint.adapter.as_deref()) != Some(false);
    let linked = endpoint.connected;
    let call_node = powered && linked && call_audio_node(&endpoint.mac);
    let status = status_of(&display, Link { powered, linked, call_node, in_call });
    HfpStatus { address: Some(endpoint.mac.clone()), ..status }
}

/// Connects the phone's call audio to this PC; `in_call` says whether a call
/// is ringing or going on on it. Outside a call the phone may only open its
/// call audio when one comes, so a missing hands-free node isn't a failure then.
pub fn connect_audio(
    phone: Option<&BtPhone>,
    phones: &[BtPhone],
    in_call: bool,
) -> Result<HfpStatus, String> {
    let phone_name = phone.map(|p| p.label.as_str());
    let fallback = phone_name.map(str::trim).filter(|s| !s.is_empty()).unwrap_or_default().to_owned();
    let (Some(short), Some(long)) = (system_bus(DBUS_TIMEOUT), system_bus(CONNECT_TIMEOUT)) else {
        return Err(ConnectFailure::NotRunning.message(&fallback));
    };
    let endpoint = connect_link(&short, &long, phone, phones)
        .map_err(|(failure, display)| failure.message(display.as_deref().unwrap_or(&fallback)))?;
    let display = display_name(&endpoint, phone_name);
    route_call_audio(&endpoint.mac).map_err(|failure| failure.message(&display))?;
    let call_node = wait_for_call_audio(&endpoint.mac);
    if in_call && !call_node {
        return Err(ConnectFailure::StillOnPhone.message(&display));
    }
    let status = status_of(&display, Link { powered: true, linked: true, call_node, in_call });
    Ok(HfpStatus { address: Some(endpoint.mac), ..status })
}

/// Whether this app switched a phone's card to call audio and hasn't put it back.
pub fn holds_call_audio() -> bool {
    held(|slot| slot.is_some())
}

/// Puts the card of the device at `mac` back, if this app switched it.
pub fn disconnect_audio_of(mac: &str) {
    if held(|slot| slot.as_ref().is_some_and(|h| h.mac.eq_ignore_ascii_case(mac))) {
        disconnect_audio();
    }
}

/// Puts the phone's card back on the profile it had before call audio.
pub fn disconnect_audio() {
    let Some(Held { mac, previous }) = held(Option::take) else {
        return;
    };
    if let Some(previous) = previous {
        let card = bluez_card_name_for_mac(&mac);
        if pactl(&["set-card-profile", &card, &previous]).is_none() {
            tracing::info!(card = %card, "Bluetooth call audio: couldn't put the card back");
        }
    }
}

pub fn open_bluetooth_settings() {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_kde = desktop.contains("kde") || desktop.contains("plasma");

    if is_kde
        && (Command::new("systemsettings").arg("kcm_bluetooth").spawn().is_ok()
            || Command::new("kcmshell6").arg("kcm_bluetooth").spawn().is_ok())
    {
        return;
    }

    let _ = Command::new("gnome-control-center")
        .arg("bluetooth")
        .spawn()
        .or_else(|_| Command::new("systemsettings").arg("kcm_bluetooth").spawn())
        .or_else(|_| Command::new("kcmshell6").arg("kcm_bluetooth").spawn())
        .or_else(|_| Command::new("blueman-manager").spawn())
        .or_else(|_| Command::new("overskride").spawn())
        .or_else(|_| Command::new("xdg-open").arg("settings://bluetooth").spawn());
}
