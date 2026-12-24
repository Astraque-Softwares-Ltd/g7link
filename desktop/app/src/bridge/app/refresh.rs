// SPDX-License-Identifier: GPL-3.0-or-later
//! The properties made again from the shared state when it changes.

use std::{pin::Pin, sync::atomic::Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use g7link_core::{DeviceId, LinkState};

use super::{
    any_thread::{controller, describe, show_message},
    qobject,
    tasks::format_tray_device_summary,
};
use crate::{
    core_host,
    i18n::tr,
    state::{Changes, CoreStatus},
    sys,
};

/// A power saver and notifications check is running.
static PROBING_TOASTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl qobject::AppController {
    pub(super) fn refresh(mut self: Pin<&mut Self>) {
        let hub = &core_host::host().hub;
        let (
            status,
            devices,
            ringing,
            ringing_devices,
            online,
            caps_version,
            toggles_version,
            battery,
            remote_prompt,
            agents_prompt,
            agent_sessions_prompt,
            agent_reply_prompt,
            ble_prompt,
            pc_mirror_prompt,
            pc_mirror_peer_name,
            laser,
            wake_adapter,
            wake_state,
            wake_wired,
            waiting_count,
        ) = hub.read(|s| {
            let ringing =
                s.ringing_from.map(|id| s.name_of(&id).unwrap_or_else(|| id.short())).unwrap_or_default();
            let ringing_devices = s.ringing_devices.iter().map(|id| QString::from(&id.to_string())).collect();
            let remote_prompt = s.remote_prompt.map(|id| {
                let name = s.name_of(&id).unwrap_or_else(|| id.short());
                (id.to_string(), name)
            });
            let agents_prompt = s.agents_prompt.map(|id| {
                let name = s.name_of(&id).unwrap_or_else(|| id.short());
                (id.to_string(), name)
            });
            let agent_sessions_prompt = s.agent_sessions_prompt.map(|id| {
                let name = s.name_of(&id).unwrap_or_else(|| id.short());
                (id.to_string(), name)
            });
            let agent_reply_prompt = s.agent_reply_prompt.map(|id| {
                let name = s.name_of(&id).unwrap_or_else(|| id.short());
                (id.to_string(), name)
            });
            let ble_prompt = s.ble_prompt.map(|id| {
                let name = s.name_of(&id).unwrap_or_else(|| id.short());
                (id.to_string(), name)
            });
            let pc_mirror_prompt = s.pc_mirror_prompt.as_ref().map(|(id, _)| {
                let name = s.name_of(id).unwrap_or_else(|| id.short());
                (id.to_string(), name)
            });
            let pc_mirror_peer_name =
                crate::pc_mirror::active_peer().map(|id| s.name_of(&id).unwrap_or_else(|| id.short()));
            let connected: Vec<_> =
                s.devices.iter().filter(|d| matches!(d.link, LinkState::Online { .. })).collect();
            // With one phone connected, the tray shows its battery and signal strength.
            let battery = match connected.as_slice() {
                [one] => one.battery.as_ref().map(|b| format_tray_device_summary(&one.info.name, b)),
                _ => None,
            };
            let wake_adapter = s.wake.primary().map(|a| a.label.clone()).unwrap_or_default();
            let wake_state = s.wake.state_str();
            let wake_wired = s.wake.primary().is_some_and(|a| a.wired);
            let waiting_count = s
                .send_queue
                .iter()
                .filter(|i| {
                    matches!(i.status, g7link_core::QueueStatus::Waiting | g7link_core::QueueStatus::Sending)
                })
                .count();
            (
                s.core_status(),
                s.devices.len(),
                ringing,
                ringing_devices,
                connected.len(),
                s.matrices_version,
                s.toggles_version,
                battery,
                remote_prompt,
                agents_prompt,
                agent_sessions_prompt,
                agent_reply_prompt,
                ble_prompt,
                pc_mirror_prompt,
                pc_mirror_peer_name,
                s.laser,
                wake_adapter,
                wake_state,
                wake_wired,
                waiting_count,
            )
        });
        let (status_text, error) = match &status {
            CoreStatus::Starting => ("starting", String::new()),
            CoreStatus::Ready { device_id, name } => {
                self.as_mut().set_device_name(QString::from(name));
                self.as_mut().set_device_id(QString::from(&device_id.to_string()));
                ("ready", String::new())
            }
            CoreStatus::Failed(message) => ("failed", message.clone()),
        };
        self.as_mut().set_status(QString::from(status_text));
        self.as_mut().set_error(QString::from(&error));
        self.as_mut().set_has_devices(devices > 0);
        self.as_mut().set_ringing_from(QString::from(&ringing));
        self.as_mut().set_ringing_devices(ringing_devices);
        let (prompt_id, prompt_name) = remote_prompt.unwrap_or_default();
        self.as_mut().set_remote_prompt_device_id(QString::from(&prompt_id));
        self.as_mut().set_remote_prompt_device_name(QString::from(&prompt_name));
        let (agents_prompt_id, agents_prompt_name) = agents_prompt.unwrap_or_default();
        self.as_mut().set_agents_prompt_device_id(QString::from(&agents_prompt_id));
        self.as_mut().set_agents_prompt_device_name(QString::from(&agents_prompt_name));
        let (sessions_prompt_id, sessions_prompt_name) = agent_sessions_prompt.unwrap_or_default();
        self.as_mut().set_agent_sessions_prompt_device_id(QString::from(&sessions_prompt_id));
        self.as_mut().set_agent_sessions_prompt_device_name(QString::from(&sessions_prompt_name));
        let (reply_prompt_id, reply_prompt_name) = agent_reply_prompt.unwrap_or_default();
        self.as_mut().set_agent_reply_prompt_device_id(QString::from(&reply_prompt_id));
        self.as_mut().set_agent_reply_prompt_device_name(QString::from(&reply_prompt_name));
        let (ble_prompt_id, ble_prompt_name) = ble_prompt.unwrap_or_default();
        self.as_mut().set_ble_prompt_device_id(QString::from(&ble_prompt_id));
        self.as_mut().set_ble_prompt_device_name(QString::from(&ble_prompt_name));
        let (mirror_prompt_id, mirror_prompt_name) = pc_mirror_prompt.unwrap_or_default();
        self.as_mut().set_pc_mirror_prompt_device_id(QString::from(&mirror_prompt_id));
        self.as_mut().set_pc_mirror_prompt_device_name(QString::from(&mirror_prompt_name));
        self.as_mut().set_pc_mirror_active(pc_mirror_peer_name.is_some());
        self.as_mut().set_pc_mirror_device_name(QString::from(&pc_mirror_peer_name.unwrap_or_default()));
        match laser {
            Some((_, x, y)) => {
                self.as_mut().set_laser_x(x);
                self.as_mut().set_laser_y(y);
                self.as_mut().set_laser_active(true);
            }
            None => {
                self.as_mut().set_laser_active(false);
            }
        }
        self.as_mut().set_wake_adapter(QString::from(&wake_adapter));
        self.as_mut().set_wake_state(QString::from(wake_state));
        self.as_mut().set_wake_wired(wake_wired);
        // Truncation is fine: QML only compares revisions for equality.
        self.as_mut().set_caps_revision(caps_version as i32);
        self.as_mut().set_phone_toggles_revision(toggles_version as i32);

        let mut tooltip = match (devices, online) {
            (0, _) => tr!("App", "G7 Link · no devices paired"),
            (_, 0) => tr!("App", "G7 Link · not connected"),
            (_, 1) => battery.map_or_else(
                || tr!("App", "G7 Link · 1 device connected"),
                |b| tr!("App", "G7 Link · %1", b),
            ),
            (_, n) => tr!("App", "G7 Link · %1 devices connected", n),
        };
        if waiting_count > 0 {
            tooltip.push_str(&format!(" · {waiting_count} waiting"));
        }
        let tooltip_changed = self.rust().last_tray_tooltip != tooltip;
        if let Some(tray) = self.rust().tray.as_ref() {
            tray.set_find_phone_enabled(devices > 0);
            if tooltip_changed {
                tray.set_tooltip(&tooltip);
            }
        }
        if tooltip_changed {
            self.as_mut().rust_mut().last_tray_tooltip = tooltip;
        }
    }

    pub(super) fn refresh_continuity(mut self: Pin<&mut Self>) {
        let view = crate::continuity_camera::view();
        self.as_mut().set_continuity_camera_busy(view.busy);
        self.as_mut().set_continuity_camera_mode(QString::from(&view.mode));
        self.as_mut().set_continuity_camera_status(QString::from(&view.status));
        self.as_mut().set_continuity_paste_prompt_visible(view.paste_prompt_visible);
        self.as_mut().set_continuity_paste_prompt_title(QString::from(&view.paste_prompt_title));
        self.as_mut().set_continuity_paste_prompt_body(QString::from(&view.paste_prompt_body));
        self.as_mut().set_continuity_paste_target_name(QString::from(&view.paste_target_name));
    }

    pub(super) fn refresh_palette(mut self: Pin<&mut Self>) {
        let was_open = self.command_palette_open;
        let is_open = crate::command_palette::is_open();
        self.as_mut().set_command_palette_open(is_open);
        self.as_mut().set_command_palette_open_ms(crate::command_palette::last_open_ms());
        if is_open && !was_open {
            let results = crate::command_palette::search("");
            self.as_mut().set_command_palette_results(QString::from(&results));
        }
    }

    pub(super) fn refresh_localsend_state(mut self: Pin<&mut Self>) {
        let (enabled, receiving, peers) = match core_host::node() {
            Some(node) => (node.localsend_enabled(), node.localsend_receiving(), node.localsend_peers()),
            None => (false, false, Vec::new()),
        };
        core_host::host().hub.update(|s| {
            s.localsend_enabled = enabled;
            s.localsend_receiving = receiving;
            s.localsend_peers = peers.clone();
            Changes::NONE
        });
        let entries: Vec<serde_json::Value> = peers
            .into_iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id.to_string(),
                    "alias": p.alias,
                    "deviceModel": p.device_model.unwrap_or_default(),
                    "deviceType": p.device_type,
                    "fingerprint": p.fingerprint,
                    "ip": p.ip,
                    "port": p.port,
                    "protocol": p.protocol,
                })
            })
            .collect();
        let json = serde_json::Value::Array(entries).to_string();
        self.as_mut().set_localsend_enabled(enabled);
        self.as_mut().set_localsend_receiving(receiving);
        self.as_mut().set_localsend_peers_json(QString::from(&json));
    }

    pub fn toggle_localsend(mut self: Pin<&mut Self>, enabled: bool) {
        if let Some(node) = core_host::node()
            && let Err(e) = node.set_localsend_enabled(enabled)
        {
            show_message(describe(&e));
        }
        self.as_mut().refresh_localsend_state();
        core_host::host().hub.changed(Changes::LOCALSEND);
    }

    pub fn refresh_localsend(mut self: Pin<&mut Self>) {
        if let Some(node) = core_host::node() {
            node.refresh_localsend();
        }
        self.as_mut().refresh_localsend_state();
    }

    pub(super) fn refresh_appearance(mut self: Pin<&mut Self>) {
        self.as_mut().set_system_dark(sys::system_dark());
        self.as_mut().set_reduce_motion(sys::reduce_motion());
        self.as_mut().set_motion_factor(sys::animation_factor());
        // Power saver too.
        self.refresh_toasts_enabled();
    }

    pub fn refresh_toasts_enabled(self: Pin<&mut Self>) {
        // Also when the window comes back to the front: battery saver may
        // have changed meanwhile. The probes ask D-Bus (and gsettings), so
        // they run off the GUI thread, one at a time.
        core_host::spawn(core_host::refresh_wake());
        if PROBING_TOASTS.swap(true, Ordering::AcqRel) {
            return;
        }
        let qt = self.qt_thread();
        let spawned = std::thread::Builder::new().name("toast-probes".into()).spawn(move || {
            let probes = std::panic::catch_unwind(|| (sys::power_saver(), sys::toast::enabled()));
            PROBING_TOASTS.store(false, Ordering::Release);
            if let Ok((power_saver, toasts_enabled)) = probes {
                let _ = qt.queue(move |mut object| {
                    object.as_mut().set_power_saver(power_saver);
                    object.set_toasts_enabled(toasts_enabled);
                });
            }
        });
        if spawned.is_err() {
            PROBING_TOASTS.store(false, Ordering::Release);
        }
    }
}

/// The phone list on screen went from `before` to `now` (each phone, and
/// whether it's online): the one selected stays selected, wherever it is now.
pub(in crate::bridge) fn devices_shown(before: Vec<(DeviceId, bool)>, now: Vec<(DeviceId, bool)>) {
    if let Some(qt) = controller() {
        let _ = qt.queue(move |object| {
            let row = selected_row(&before, &now, *object.current_device());
            if row != *object.current_device() {
                object.set_current_device(row);
            }
        });
    }
}

/// The row to select in `now` when `current` was in `before`: the same phone's,
/// or the first one's when it's offline and others are back after none was
/// (online ones come first).
pub(super) fn selected_row(before: &[(DeviceId, bool)], now: &[(DeviceId, bool)], current: i32) -> i32 {
    let any_online = |phones: &[(DeviceId, bool)]| phones.iter().any(|(_, online)| *online);
    let back = any_online(now) && !any_online(before);
    let current = usize::try_from(current).ok();
    let selected = current.and_then(|row| before.get(row));
    selected
        .and_then(|(id, _)| now.iter().position(|(phone, _)| phone == id))
        .or(current)
        .filter(|row| now.get(*row).is_some_and(|(_, online)| *online || !back))
        .and_then(|row| i32::try_from(row).ok())
        .unwrap_or(0)
}
