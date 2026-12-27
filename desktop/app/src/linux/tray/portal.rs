// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes of the desktop's appearance, from its portal.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::{SharedHandler, TrayEvent};

/// Returns true when an `org.freedesktop.portal.Settings.SettingChanged`
/// signal (`namespace`, `key`) affects desktop appearance: the color scheme,
/// contrast or accent, or how much things animate (reduced motion, GNOME's
/// animations switch, KDE's animation speed).
pub fn is_portal_appearance_setting(namespace: &str, key: &str) -> bool {
    matches!(
        (namespace.trim(), key.trim()),
        ("org.freedesktop.appearance", "color-scheme" | "contrast" | "accent-color" | "reduced-motion")
            | ("org.gnome.desktop.interface", "enable-animations")
            | ("org.kde.kdeglobals.KDE", "AnimationDurationFactor")
    )
}

pub(super) fn spawn_portal_appearance_listener(stop: Arc<AtomicBool>, handler: Arc<SharedHandler>) {
    let _ = std::thread::Builder::new().name("tray-portal-monitor".into()).spawn(move || {
        let Ok(conn) = zbus::blocking::Connection::session() else { return };
        let Ok(rule) = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Settings")
            .and_then(|b| b.member("SettingChanged"))
            .map(|b| b.build())
        else {
            return;
        };
        let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return };
        if dbus.add_match_rule(rule).is_err() {
            return;
        }
        for msg in zbus::blocking::MessageIterator::from(&conn) {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok(msg) = msg else { break };
            let hdr = msg.header();
            if hdr.interface().map(|i| i.as_str()) == Some("org.freedesktop.portal.Settings")
                && hdr.member().map(|m| m.as_str()) == Some("SettingChanged")
                && let Ok((namespace, key, _val)) =
                    msg.body().deserialize::<(String, String, zbus::zvariant::OwnedValue)>()
                && is_portal_appearance_setting(&namespace, &key)
            {
                handler.emit(TrayEvent::AppearanceChanged);
            }
        }
    });
}
