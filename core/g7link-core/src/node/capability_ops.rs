// SPDX-License-Identifier: MPL-2.0
//! `Node`: capabilities.

use std::{sync::Arc, time::Duration};

use g7link_protocol::{DeviceId, Envelope, messages::types};

use super::{Node, RECONNECT_TOGGLE, lock};
use crate::{
    Error, Result,
    events::NodeEvent,
    features::{self, CapabilityMatrix},
    notifications,
    session::CLOSE_NORMAL,
};

impl Node {
    // ---- Capabilities ----

    /// What works with a paired device, and how to unlock what doesn't.
    /// Changes arrive as [`NodeEvent::Capabilities`]. Before the device has
    /// connected once, its capabilities are unknown and most features show
    /// as locked.
    pub fn capabilities(&self, peer: DeviceId) -> Result<CapabilityMatrix> {
        self.shared.capability_matrix(&peer)
    }

    /// The per-device toggles (see [`features::DEVICE_TOGGLES`]) with their
    /// current values.
    /// The key of the Bluetooth beacon this device shares with each paired
    /// device that has one (docs/protocol/bluetooth.md).
    pub fn ble_beacon_keys(&self) -> Vec<(DeviceId, [u8; 32])> {
        self.shared.ble_beacon_keys()
    }

    /// PC: a new end for a phone to open a Bluetooth link to
    /// (docs/protocol/bluetooth.md).
    pub fn ble_accept(&self) -> Arc<crate::BleEndpoint> {
        crate::BleEndpoint::accept(&self.shared)
    }

    /// Phone: starts a Bluetooth link with the PC `peer`. Refused unless both
    /// let the other use Bluetooth and share a secret.
    pub fn ble_connect(&self, peer: DeviceId) -> Result<Arc<crate::BleEndpoint>> {
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if !self.shared.ble_usable(&peer) {
            return Err(Error::Denied);
        }
        let secret = self.shared.store.link_secret(&peer)?.ok_or(Error::Denied)?;
        crate::BleEndpoint::connect(&self.shared, peer, secret)
    }

    /// Whether this device and `peer` may use a Bluetooth link with each other.
    pub fn ble_usable(&self, peer: DeviceId) -> bool {
        self.shared.ble_usable(&peer)
    }

    /// Whether a Bluetooth link with `peer` is up.
    pub fn ble_linked(&self, peer: DeviceId) -> bool {
        self.shared.ble_link(&peer).is_some()
    }

    /// Ends the Bluetooth link with `peer`, if there is one.
    pub fn close_ble_link(&self, peer: DeviceId) {
        self.shared.close_ble_link(&peer);
    }

    /// PC: whether the phone `peer` holds its Bluetooth link with this PC
    /// (`ble.use`): the link isn't closed once its session is back.
    pub fn ble_held(&self, peer: DeviceId) -> bool {
        self.shared.ble_held(&peer)
    }

    /// PC: the prompt raised by [`NodeEvent::BleLinkRequested`] for `peer`
    /// closed without the `ble_link` toggle being turned on ("Not now"): the
    /// phone is told no. Turning the toggle on answers it too.
    pub fn ble_prompt_closed(&self, peer: DeviceId) {
        self.shared.ble_prompt_closed(&peer);
    }

    /// Phone: asks the PC `peer` to keep a Bluetooth link with this phone
    /// (`on`) or to stop (`ble.use`, over the session or else the link);
    /// with `ask`, the PC may ask its user when its `ble_link` toggle is
    /// off. Renew it every 20 s while the touchpad shows: a hold that isn't
    /// renewed ends after 45 s. `Error::Unsupported` for a PC without
    /// `ble.remote`.
    pub async fn ble_use(&self, peer: DeviceId, on: bool, ask: bool) -> Result<crate::BleUseState> {
        Ok(self.ble_use_reply(peer, on, ask).await?.state)
    }

    /// Phone: [`ble_use`](Self::ble_use), with all the PC said: with `open`,
    /// a PC from 0.1.14 also says how long its connect window stays open
    /// (`window`, 0: none now) and, with none, when a renewal can open one
    /// (`retry`).
    pub async fn ble_use_reply(&self, peer: DeviceId, on: bool, ask: bool) -> Result<crate::BleUseReply> {
        self.send_ble_use(peer, g7link_protocol::messages::BleUse { on, ask, wait: false }).await
    }

    /// Phone: renews [`ble_use`](Self::ble_use) for a touchpad that shows.
    /// The PC opens a connect window only when this phone can `look` for it
    /// now and has a use for the link: not while the route is Auto and the
    /// network answers well. With no window for that reason the reply is
    /// `open` with `window` 0 and no `retry`.
    pub async fn ble_use_renew(&self, peer: DeviceId, look: bool) -> Result<crate::BleUseReply> {
        let wait = !look || self.shared.network_does(&peer);
        self.send_ble_use(peer, g7link_protocol::messages::BleUse { on: true, ask: false, wait }).await
    }

    async fn send_ble_use(
        &self,
        peer: DeviceId,
        request: g7link_protocol::messages::BleUse,
    ) -> Result<crate::BleUseReply> {
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if !self.shared.peer_offers_ble_remote(&peer) {
            return Err(Error::Unsupported);
        }
        let env = Envelope::new(types::BLE_USE, &request)?;
        let reply = if self.shared.session(&peer).is_some() {
            self.request(peer, env).await?
        } else if self.shared.ble_link(&peer).is_some() {
            self.shared.ble_request(peer, env, crate::ble_link::REQUEST_TIMEOUT).await?
        } else {
            return Err(Error::Offline);
        };
        Ok(reply.expect_body(types::BLE_USE)?)
    }

    /// Whether this device can reach `peer` for touchpad input and the
    /// typing box: over a session or a Bluetooth link.
    pub fn input_reachable(&self, peer: DeviceId) -> bool {
        self.shared.input_reachable(&peer)
    }

    /// Phone: the route the user picked for the touchpad of the PC `peer`
    /// (kept by the app, which sets it at start and on change). The path
    /// changes once nothing is mid-gesture; [`NodeEvent::RemoteRouteChanged`]
    /// says when.
    pub fn set_remote_route(&self, peer: DeviceId, route: crate::RemoteRoute) -> Result<()> {
        self.shared.set_remote_route(&peer, route)
    }

    /// Phone: where the touchpad route of the PC `peer` stands; the default
    /// for a device that isn't paired.
    pub fn remote_route_state(&self, peer: DeviceId) -> crate::RouteState {
        self.shared.remote_route_state(&peer)
    }

    /// Phone: a touchpad for the PC `peer` shows (`active`) or no longer
    /// does. While it shows, both paths are measured every 2 s.
    pub fn set_remote_active(&self, peer: DeviceId, active: bool) -> Result<()> {
        self.shared.set_remote_active(&peer, active)
    }

    /// Checks the Bluetooth link with `peer` answers; how long it took.
    pub async fn ble_ping(&self, peer: DeviceId) -> Result<Duration> {
        let started = std::time::Instant::now();
        let reply =
            self.shared.ble_request(peer, Envelope::empty(types::PING), Duration::from_secs(10)).await?;
        reply.expect(types::PONG)?;
        Ok(started.elapsed())
    }

    /// Whether paired `peer` offered `capability` when it last connected.
    pub fn peer_offers(&self, peer: DeviceId, capability: &str) -> bool {
        self.shared.store.get_peer(&peer).ok().flatten().is_some_and(|p| p.caps.contains(capability))
    }

    pub fn device_toggles(&self, peer: DeviceId) -> Result<Vec<(&'static str, bool)>> {
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        let set = self.shared.store.toggles(&peer)?;
        Ok(features::DEVICE_TOGGLES
            .iter()
            .map(|(name, default)| (*name, set.get(*name).copied().unwrap_or(*default)))
            .collect())
    }

    /// Turns reconnecting to a paired device by itself off or back on.
    ///
    /// Off ("Stop reconnecting"): this device disconnects from it if
    /// connected, stops dialing it, and refuses its connections, until it's
    /// turned back on. It stays paired, and the setting is kept across
    /// restarts. On ("Reconnect"): it dials the device right away.
    pub fn set_reconnect(&self, peer: DeviceId, on: bool) -> Result<()> {
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if self.shared.reconnects(&peer) == on {
            return Ok(());
        }
        self.shared.store.set_toggle(&peer, RECONNECT_TOGGLE, on)?;
        tracing::info!(peer = %peer.short(), on, "reconnecting");
        if on {
            lock(&self.shared.dial_failures).remove(&peer);
            self.shared.wake_supervisor(&peer);
        } else if let Some(session) = self.shared.session(&peer) {
            session.close(CLOSE_NORMAL, b"reconnect off");
        }
        self.shared.emit(NodeEvent::ReconnectChanged { device: peer, on });
        Ok(())
    }

    /// Allows or disallows something for one device, e.g. `"clipboard"`.
    /// `bt_media` is sent to the device too, which keeps the same.
    pub fn set_device_toggle(&self, peer: DeviceId, toggle: &str, enabled: bool) -> Result<()> {
        if features::toggle_default(toggle).is_none() {
            return Err(Error::Unsupported);
        }
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if toggle == crate::media::BT_MEDIA_TOGGLE {
            self.shared.set_bt_media(peer, enabled)?;
        } else {
            self.shared.store.set_toggle(&peer, toggle, enabled)?;
        }
        self.shared.refresh_capabilities(&peer);
        if toggle == notifications::TOGGLE {
            self.notifications_toggled(peer, enabled);
        }
        if toggle == crate::media::TOGGLE {
            self.shared.media_toggled(peer, enabled);
        }
        if toggle == crate::toggles::TOGGLE {
            self.shared.toggles_toggled(peer, enabled);
        }
        if toggle == crate::BLE_LINK_TOGGLE {
            self.shared.ble_toggled(peer, enabled);
        }
        if (toggle == crate::actions::POWER_TOGGLE || toggle == crate::deck::INPUT_TOGGLE)
            && let Some(session) = self.shared.session(&peer)
        {
            let shared = self.shared.clone();
            let is_power = toggle == crate::actions::POWER_TOGGLE;
            self.shared.runtime.spawn(async move {
                if is_power {
                    crate::actions::send_wake_info(&shared, &session).await;
                }
                shared.send_deck(&session).await;
            });
        }
        if toggle == crate::agents::TOGGLE {
            crate::agents::toggled(&self.shared, peer, enabled);
        }
        if toggle == crate::agents::SESSIONS_TOGGLE {
            crate::agents::sessions_toggled(&self.shared, peer, enabled);
        }
        if toggle == crate::agent_git::git::PUSH_TOGGLE {
            crate::agent_git::push_toggled(&self.shared, peer);
        }
        if toggle == crate::agent_folders::agent_places::TOGGLE {
            // Its catalog says so again, as `agent_push`'s does.
            crate::agent_git::push_toggled(&self.shared, peer);
        }
        if toggle == crate::storage::TOGGLE {
            let mut st = self.shared.storage.lock().unwrap_or_else(|e| e.into_inner());
            if enabled {
                st.clear_prompted(&peer);
            } else {
                st.remove_peer(&peer);
            }
        }
        if (toggle == crate::mirror::TOGGLE || toggle == crate::mirror::PC_MIRROR_TOGGLE) && !enabled {
            if toggle == crate::mirror::PC_MIRROR_TOGGLE {
                lock(&self.shared.pc_mirror_sessions).remove(&peer);
            }
            let mut sessions_to_stop = self.shared.stop_showing_all(&peer);
            for s in self.shared.take_outgoing_mirror_sessions(&peer) {
                if !sessions_to_stop.contains(&s) {
                    sessions_to_stop.push(s);
                }
            }
            if !sessions_to_stop.contains(&crate::MIRROR_SCREEN) {
                sessions_to_stop.push(crate::MIRROR_SCREEN);
            }
            let platform = self.shared.platform.clone();
            let local_sessions = sessions_to_stop.clone();
            drop(self.shared.runtime.spawn_blocking(move || {
                for s in local_sessions {
                    platform.mirror_stop_requested(&peer, s);
                }
            }));
            if let Some(session) = self.shared.session(&peer) {
                self.shared.runtime.spawn(async move {
                    for s in sessions_to_stop {
                        let _ = crate::mirror::stop(&session, s).await;
                    }
                });
            }
        }
        if toggle == crate::mic::TOGGLE && !enabled {
            self.shared.stop_mic(&peer);
            let platform = self.shared.platform.clone();
            drop(self.shared.runtime.spawn_blocking(move || platform.mic_stop_requested(&peer)));
            if let Some(session) = self.shared.session(&peer) {
                self.shared.runtime.spawn(async move {
                    let _ = crate::mic::stop(&session).await;
                });
            }
        }
        if toggle == crate::webcam::TOGGLE && !enabled {
            self.shared.stop_webcam(&peer);
            let platform = self.shared.platform.clone();
            drop(self.shared.runtime.spawn_blocking(move || platform.webcam_stop_requested(&peer)));
            if let Some(session) = self.shared.session(&peer) {
                self.shared.runtime.spawn(async move {
                    let _ = crate::webcam::stop(&session).await;
                });
            }
        }
        Ok(())
    }

    /// Grants or revokes one-time reverse-mirror consent (`pc_mirror`) for `peer`
    /// for the duration of its current session without persisting a toggle change.
    pub fn set_pc_mirror_session_allowed(&self, peer: DeviceId, allowed: bool) {
        let mut set = lock(&self.shared.pc_mirror_sessions);
        if allowed {
            set.insert(peer);
        } else {
            set.remove(&peer);
        }
    }

    /// Brings both sides in line after the user allowed or stopped
    /// notifications for a device.
    fn notifications_toggled(&self, peer: DeviceId, enabled: bool) {
        let shared = &self.shared;
        if shared.notifications.is_active() {
            // This phone: send the PC everything, or clear it.
            if let Some(session) = shared.session(&peer) {
                let task = shared.clone();
                shared.runtime.spawn(async move { task.send_notification_snapshot(&session).await });
            }
        } else if enabled {
            // This PC: ask the phone for what it shows now.
            if let Some(session) = shared.session(&peer) {
                shared.runtime.spawn(async move {
                    let _ = session.send(Envelope::empty(types::NOTIFY_SYNC)).await;
                });
            }
        } else {
            shared.emit(NodeEvent::NotificationsReset { device: peer, items: Vec::new() });
        }
    }
}
