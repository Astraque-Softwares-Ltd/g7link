// SPDX-License-Identifier: MPL-2.0
//! `Node`: local state reported by the app.

use g7link_protocol::{
    Envelope,
    messages::{Battery, DeviceInfo, HelloUpdate, PowerLevel, types},
};

use super::{Node, lock};

impl Node {
    // ---- Local state reported by the app ----

    /// Reports this device's battery; forwarded to connected devices.
    pub async fn update_battery(&self, battery: Battery) {
        let battery = battery.sanitized();
        let changed = {
            let mut local = self.shared.local.write().unwrap_or_else(|e| e.into_inner());
            let changed = local.battery.as_ref() != Some(&battery);
            local.battery = Some(battery.clone());
            changed
        };
        if changed && let Ok(env) = Envelope::new(types::DEVICE_BATTERY, &battery) {
            self.shared.broadcast(env).await;
        }
    }

    /// Tells connected devices, and ones that connect later, that `version`
    /// of G7 Link is out on `channel` ("stable" or "nightly"), so they can
    /// check without polling themselves. Only devices that take hints get it;
    /// a hint that isn't new for its channel isn't sent again.
    pub async fn announce_update(&self, channel: String, version: String) {
        let Some(hint) = g7link_protocol::messages::UpdateHint { channel, version }.sanitized() else {
            return;
        };
        let new = lock(&self.shared.update_hints).insert(hint.channel.clone(), hint.version.clone()).as_ref()
            != Some(&hint.version);
        if !new {
            return;
        }
        let Ok(env) = Envelope::new(types::DEVICE_UPDATE, &hint) else { return };
        for session in self.shared.live_sessions() {
            if self.shared.offers(&session.peer, g7link_protocol::messages::UPDATE_HINT).unwrap_or(false)
                && let Err(e) = session.send(env.clone()).await
            {
                tracing::debug!(peer = %session.peer.short(), error = %e, "update hint not sent");
            }
        }
    }

    /// Updates this device's description (e.g. after a rename).
    pub async fn update_device_info(&self, device: DeviceInfo) {
        let device = device.sanitized();
        self.shared.local.write().unwrap_or_else(|e| e.into_inner()).device = device.clone();
        let update = HelloUpdate { device: Some(device), ..Default::default() };
        if let Ok(env) = Envelope::new(types::HELLO_UPDATE, &update) {
            self.shared.broadcast(env).await;
        }
        self.shared.refresh_all_capabilities();
    }

    /// Updates this device's Material You seed color (`accent`, ARGB) and
    /// broadcasts it to connected peers (`hello.update`).
    pub async fn update_accent(&self, accent: Option<u32>) {
        let device = {
            let mut local = self.shared.local.write().unwrap_or_else(|e| e.into_inner());
            if local.device.accent == accent {
                return;
            }
            local.device.accent = accent;
            local.device.clone()
        };
        let update = HelloUpdate { device: Some(device), ..Default::default() };
        if let Ok(env) = Envelope::new(types::HELLO_UPDATE, &update) {
            self.shared.broadcast(env).await;
        }
    }

    /// Updates this device's power level and the capabilities it offers
    /// beyond the built-in ones (they depend on permissions and add-ons).
    pub async fn update_power(&self, power: PowerLevel, extra_capabilities: Vec<String>) {
        let caps = {
            let mut local = self.shared.local.write().unwrap_or_else(|e| e.into_inner());
            local.power = power;
            local.extra_capabilities = extra_capabilities;
            local.capabilities()
        };
        let update = HelloUpdate { power: Some(power), caps: Some(caps), device: None };
        if let Ok(env) = Envelope::new(types::HELLO_UPDATE, &update) {
            self.shared.broadcast(env).await;
        }
        self.shared.refresh_all_capabilities();
        for session in self.shared.live_sessions() {
            self.shared.send_deck(&session).await;
        }
        crate::agents::refresh_catalogs(&self.shared, None).await;
    }
}
