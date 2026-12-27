// SPDX-License-Identifier: GPL-3.0-or-later
//! One phone: ringing and syncing it, what it may do here, and its quick settings.

use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{
    QHash, QHashPair_QString_QVariant, QList, QMap, QMapPair_QString_QVariant, QString, QVariant,
};
use g7link_core::{FeatureState, PhoneToggleValue, features::Upgrade};

use super::{
    any_thread::{describe, show_message},
    qobject,
    tasks::ring_device,
};
use crate::{core_host, state::Changes};

impl qobject::AppController {
    pub fn ring(self: Pin<&mut Self>, device: &QString, on: bool) {
        if let Some(id) = super::super::parse_device(device) {
            ring_device(id, on);
        }
    }

    pub fn toggle_notifications_paused(mut self: Pin<&mut Self>) {
        let paused = !crate::notifications::paused();
        crate::notifications::set_paused(paused);
        self.as_mut().set_notifications_paused(paused);
        if let Some(tray) = self.rust().tray.as_ref() {
            tray.set_notifications_paused(paused);
        }
    }

    pub fn sync_now(self: Pin<&mut Self>) {
        if let Some(node) = core_host::node() {
            core_host::spawn(async move { node.refresh().await });
        }
    }

    pub fn stop_ringing(self: Pin<&mut Self>) {
        if let Some(node) = core_host::node() {
            core_host::spawn(async move { node.stop_ringing().await });
        }
    }

    pub fn unpair(self: Pin<&mut Self>, device: &QString) {
        let (Some(id), Some(node)) = (super::super::parse_device(device), core_host::node()) else { return };
        core_host::spawn(async move {
            if let Err(e) = node.unpair(id).await {
                show_message(describe(&e));
            }
        });
    }

    pub fn set_reconnect(self: Pin<&mut Self>, device: &QString, on: bool) {
        let (Some(id), Some(node)) = (super::super::parse_device(device), core_host::node()) else { return };
        if let Err(e) = node.set_reconnect(id, on) {
            show_message(describe(&e));
        }
    }

    pub fn feature_state(&self, device: &QString, feature: &QString) -> QMap<QMapPair_QString_QVariant> {
        let feature = String::from(feature);
        let state = super::super::parse_device(device).and_then(|id| {
            core_host::host().hub.read(|s| s.matrices.get(&id).and_then(|m| m.state(&feature)))
        });
        feature_state_map(state)
    }

    pub fn wifi_networks(&self) -> QString {
        QString::from(
            &serde_json::to_string(&crate::sys::wifi::saved_networks()).unwrap_or_else(|_| "[]".into()),
        )
    }

    pub fn hotspot_network(&self, device: &QString) -> QString {
        let network = super::super::parse_device(device).and_then(crate::hotspot::network_for);
        QString::from(network.as_deref().unwrap_or(""))
    }

    pub fn set_hotspot_network(&self, device: &QString, network: &QString) {
        if let Some(id) = super::super::parse_device(device) {
            // Trimmed: it's matched against the networks this PC sees.
            let name = String::from(network).trim().to_owned();
            crate::hotspot::set_network(id, (!name.is_empty()).then_some(name));
        }
    }

    pub fn device_toggles(&self, device: &QString) -> QList<QVariant> {
        let mut list = QList::default();
        let (Some(id), Some(node)) = (super::super::parse_device(device), core_host::node()) else {
            return list;
        };
        for (name, on) in node.device_toggles(id).unwrap_or_default() {
            let mut item = QHash::<QHashPair_QString_QVariant>::default();
            item.insert(QString::from("name"), QVariant::from(&QString::from(name)));
            item.insert(QString::from("on"), QVariant::from(&on));
            list.append(QVariant::from(&item));
        }
        list
    }

    pub fn set_device_toggle(mut self: Pin<&mut Self>, device: &QString, name: &QString, on: bool) {
        let (Some(id), Some(node)) = (super::super::parse_device(device), core_host::node()) else { return };
        let name_str = String::from(name);
        if let Err(e) = node.set_device_toggle(id, &name_str, on) {
            show_message(describe(&e));
        }
        if name_str == g7link_core::AGENT_SESSIONS_TOGGLE && on {
            core_host::host().hub.update(|s| {
                if s.agent_sessions_prompt == Some(id) {
                    s.agent_sessions_prompt = None;
                    Changes::REMOTE
                } else {
                    Changes::NONE
                }
            });
        }
        if name_str == g7link_core::session_reply::TOGGLE && on {
            core_host::host().hub.update(|s| {
                if s.agent_reply_prompt == Some(id) {
                    s.agent_reply_prompt = None;
                    Changes::REMOTE
                } else {
                    Changes::NONE
                }
            });
        }
        if name_str == g7link_core::AGENTS_TOGGLE {
            crate::agents::wake();
            if on {
                core_host::host().hub.update(|s| {
                    if s.agents_prompt == Some(id) {
                        s.agents_prompt = None;
                        Changes::REMOTE
                    } else {
                        Changes::NONE
                    }
                });
            }
        }
        if name_str == "remote_input" {
            if !on {
                crate::remote::stop_all();
            }
            core_host::host().hub.update(|s| {
                if s.remote_prompt == Some(id) {
                    s.remote_prompt = None;
                    Changes::REMOTE
                } else {
                    Changes::NONE
                }
            });
            core_host::refresh_capabilities();
        }
        if name_str == g7link_core::BLE_LINK_TOGGLE {
            core_host::host().hub.update(|s| {
                if s.ble_prompt == Some(id) {
                    s.ble_prompt = None;
                    Changes::REMOTE
                } else {
                    Changes::NONE
                }
            });
            crate::sys::ble_beacon::phones_changed();
        }
        if name_str == "pc_mirror" {
            if !on {
                crate::pc_mirror::stop_for(&id);
            }
            core_host::host().hub.update(|s| {
                if s.pc_mirror_prompt.as_ref().is_some_and(|(d, _)| *d == id) {
                    s.pc_mirror_prompt = None;
                    Changes::REMOTE
                } else {
                    Changes::NONE
                }
            });
            core_host::refresh_capabilities();
        }
        if name_str == "storage" {
            crate::storage::sync();
        }
        if name_str == g7link_core::AGENT_APPS_TOGGLE && !on {
            crate::agents::phone_use::switched_off(id);
        }
        if name_str == g7link_core::BT_MEDIA_TOGGLE && !on {
            crate::sys::bt_hfp::recheck_phone_media();
        }
        let revision = self.toggles_revision.wrapping_add(1);
        self.as_mut().set_toggles_revision(revision);
    }

    pub fn phone_toggles(&self, device: &QString) -> QString {
        let Some(id) = super::super::parse_device(device) else { return QString::default() };
        let json = core_host::host()
            .hub
            .read(|s| s.toggles.get(&id).and_then(|t| serde_json::to_string(t).ok()))
            .unwrap_or_default();
        QString::from(&json)
    }

    pub fn set_phone_toggle(self: Pin<&mut Self>, device: &QString, id: &QString, value: &QString) {
        let (Some(device), Some(node)) = (super::super::parse_device(device), core_host::node()) else {
            return;
        };
        let id = String::from(id);
        let raw = String::from(value);
        let parsed = match id.as_str() {
            "dnd" | "flashlight" | "wifi" | "bluetooth" | "hotspot" | "pc_active" => {
                Some(PhoneToggleValue::Bool(raw == "true"))
            }
            "volume" | "brightness" => raw.parse::<u8>().ok().map(|v| PhoneToggleValue::Level(v.min(100))),
            "ringer" => Some(PhoneToggleValue::Mode(raw)),
            _ => None,
        };
        let Some(val) = parsed else { return };
        // Optimistically update local state so buttons and sliders don't snap back while the RPC runs.
        core_host::host().hub.update(|s| {
            let Some(t) = s.toggles.get(&device).cloned() else { return Changes::NONE };
            let mut next = t;
            match (id.as_str(), &val) {
                ("dnd", PhoneToggleValue::Bool(on)) => next.dnd = *on,
                ("flashlight", PhoneToggleValue::Bool(on)) => next.flashlight = Some(*on),
                ("wifi", PhoneToggleValue::Bool(on)) => next.wifi = *on,
                ("bluetooth", PhoneToggleValue::Bool(on)) => next.bluetooth = *on,
                ("hotspot", PhoneToggleValue::Bool(on)) if next.hotspot.is_some() => next.hotspot = Some(*on),
                ("volume", PhoneToggleValue::Level(v)) => next.volume = *v,
                ("brightness", PhoneToggleValue::Level(v)) => next.brightness = *v,
                ("ringer", PhoneToggleValue::Mode(m)) => next.ringer.clone_from(m),
                _ => {}
            }
            s.set_toggles(device, Some(next))
        });
        let hotspot_on = id == "hotspot" && val == PhoneToggleValue::Bool(true);
        let qt = self.qt_thread();
        let failed_id = id.clone();
        core_host::spawn(async move {
            // Turning the hotspot on also joins it, learning its network the first time.
            let done = if hotspot_on {
                crate::hotspot::turn_on(device, crate::hotspot::Tell::Window).await.map(|_| ())
            } else {
                node.set_phone_toggle(device, id, val).await.map_err(|e| describe(&e))
            };
            if let Err(message) = done {
                let latest = node.phone_toggles(device);
                core_host::host().hub.update(|s| s.set_toggles(device, latest));
                show_message(message);
                let _ = qt.queue(move |mut object| {
                    object
                        .as_mut()
                        .phone_toggle_failed(QString::from(&device.to_string()), QString::from(&failed_id));
                });
            }
        });
    }

    pub fn open_phone_storage(&self, device: &QString) {
        let Some(id) = super::super::parse_device(device) else { return };
        if let Err(e) = crate::storage::open_in_explorer(id) {
            show_message(e);
        }
    }
}

/// Flattens a feature state for QML.
fn feature_state_map(state: Option<FeatureState>) -> QMap<QMapPair_QString_QVariant> {
    let mut map = QMap::<QMapPair_QString_QVariant>::default();
    let mut put = |key: &str, value: QVariant| map.insert(QString::from(key), value);
    let text = |s: &str| QVariant::from(&QString::from(s));
    let upgrade_fields = |put: &mut dyn FnMut(&str, QVariant), upgrade: &Upgrade| {
        let (action, target) = upgrade.action.describe();
        put("action", text(action));
        put("target", text(&target));
        put("minutes", QVariant::from(&i32::from(upgrade.effort.minutes())));
    };
    match state {
        None => put("state", text("unknown")),
        Some(FeatureState::Available) => put("state", text("available")),
        Some(FeatureState::Partial { limit, upgrade }) => {
            put("state", text("partial"));
            put("limit", text(limit));
            if let Some(upgrade) = upgrade {
                upgrade_fields(&mut put, &upgrade);
            }
        }
        Some(FeatureState::Locked { upgrade }) => {
            put("state", text("locked"));
            upgrade_fields(&mut put, &upgrade);
        }
        Some(FeatureState::Unsupported { reason }) => {
            put("state", text("unsupported"));
            put("reason", text(&reason.describe()));
        }
    }
    map
}
