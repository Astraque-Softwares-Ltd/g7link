// SPDX-License-Identifier: MPL-2.0
//! `Node`: pairing and paired devices.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{HelloUpdate, Ring, types},
    pairing::PairingUri,
};

use super::lan_discovery::{install_mdns, search_again_on_new_cards, sync_name_on_lan};
use super::{Node, STREAM_RECONNECT_WAIT, lock};
use crate::{
    Error, Result,
    events::{DiscoveredDevice, PairedDevice},
    pairing,
    session::{REQUEST_TIMEOUT, Session},
};

impl Node {
    // ---- Pairing ----

    /// Enters pairing mode and returns the link to show as a QR code.
    pub async fn pairing_start_qr(&self) -> Result<PairingUri> {
        pairing::start_host(&self.shared).await
    }

    /// Pairs with the device whose pairing link was scanned.
    pub async fn pairing_join(&self, uri: &str) -> Result<()> {
        let uri = PairingUri::parse(uri)?;
        if uri.id == self.shared.id {
            return Err(Error::Protocol("cannot pair a device with itself".into()));
        }
        pairing::join_qr(&self.shared, &uri).await
    }

    /// Pairs with the device a pairing link names when the link came from
    /// another app: both devices show a fresh 6-digit code to compare, as in
    /// nearby pairing; the link's secret isn't used. The code arrives as
    /// [`PairingEvent::SasCode`]; answer with [`Node::pairing_confirm`].
    pub async fn pairing_join_link(&self, uri: &str) -> Result<()> {
        let uri = PairingUri::parse(uri)?;
        if uri.id == self.shared.id {
            return Err(Error::Protocol("cannot pair a device with itself".into()));
        }
        pairing::join_link(&self.shared, &uri).await
    }

    /// Starts nearby pairing with a discovered device. The other device must
    /// be in pairing mode (showing its pairing screen). The 6-digit code
    /// arrives as [`PairingEvent::SasCode`] on both devices.
    pub async fn pairing_start_nearby(&self, peer: DeviceId) -> Result<()> {
        pairing::start_nearby(&self.shared, peer).await
    }

    /// Answers the 6-digit code comparison shown via
    /// [`PairingEvent::SasCode`].
    pub fn pairing_confirm(&self, codes_match: bool) -> Result<()> {
        self.shared.pairing.decide(codes_match)
    }

    /// Leaves pairing mode and abandons any code comparison.
    pub fn pairing_cancel(&self) {
        pairing::cancel(&self.shared);
        let _runtime = self.shared.runtime.enter();
        sync_name_on_lan(&self.shared);
    }

    /// Whether this device is currently showing a pairing code.
    pub fn is_pairing(&self) -> bool {
        self.shared.pairing.is_hosting()
    }

    /// Adds addresses where a device can be reached. Used for "connect by IP"
    /// when local discovery is blocked (some routers and VPNs filter mDNS).
    pub fn add_known_addrs(&self, peer: DeviceId, addrs: &[SocketAddr]) {
        self.shared.remember_addrs(&peer, addrs);
        self.shared.wake_supervisor(&peer);
    }

    /// Tells the core whether the user has the app open. Links are then
    /// checked every 5 s instead of every 15 s, so one that died shows
    /// sooner; turning it on checks them right away.
    pub fn set_interactive(&self, on: bool) {
        self.shared.interactive.set(on);
    }

    /// Tells the core the network may have changed (Wi-Fi switched, resumed
    /// from sleep). Paths are re-checked and offline devices are dialed right
    /// away instead of after their backoff. Harmless when nothing changed.
    pub async fn network_changed(&self) {
        self.shared.endpoint.network_change().await;
        let shared = self.shared.clone();
        let _ = tokio::task::spawn_blocking(move || {
            shared.refresh_gateways();
            search_again_on_new_cards(&shared);
        })
        .await;
        self.shared.reach_network_changed();
        self.look_for_devices();
        // With a device offline, the change may be why (none: nothing runs).
        for peer in self.shared.away_peers() {
            crate::why::poke(&self.shared, peer);
        }
        // Each session's heartbeat pings now and judges by its own rule:
        // a change here is no reason to close a session by itself.
        for session in self.shared.live_sessions() {
            session.wake_heartbeat();
        }
    }

    /// Looks for the paired devices that aren't connected now: asks the LAN
    /// who's there and dials them, rather than at the next round of either.
    /// For a moment that may be short, such as a phone's screen lighting up.
    pub fn look_for_devices(&self) {
        self.shared.lan_ask.notify_one();
        self.shared.nudge_reconnect();
    }

    /// What a "refresh" button does: reconnects to devices that aren't
    /// connected, and brings connected ones back in sync both ways (their
    /// notifications and media here, this device's there).
    pub async fn refresh(&self) {
        self.shared.usb_poke.notify_one();
        self.shared.retry_usb_auto_pair();
        self.network_changed().await;
        self.shared.refresh_all_capabilities();
        self.shared.localsend.refresh(&self.shared);
        let local_device = self.shared.local.read().unwrap_or_else(|e| e.into_inner()).device.clone();
        let hello_env = Envelope::new(
            types::HELLO_UPDATE,
            &HelloUpdate { device: Some(local_device), ..Default::default() },
        )
        .ok();
        for session in self.shared.live_sessions() {
            if let Some(ref env) = hello_env {
                let _ = session.send(env.clone()).await;
            }
            let _ = session.send(Envelope::empty(types::NOTIFY_SYNC)).await;
            let _ = session.send(Envelope::empty(types::MEDIA_SYNC)).await;
            self.shared.send_notification_snapshot(&session).await;
            self.shared.send_media_state(&session).await;
            self.shared.send_toggles_state(&session).await;
            crate::actions::send_wake_info(&self.shared, &session).await;
            crate::actions::send_active_tasks(&self.shared, &session).await;
            self.shared.send_deck(&session).await;
        }
    }

    /// Devices discovered on the local network that aren't paired yet.
    /// Asks the LAN who's there often while a list of nearby devices is on
    /// screen (pairing), and rarely otherwise, which keeps phones asleep.
    /// No-op without LAN discovery.
    /// Also says whether this device's pairing screen is open: its name is
    /// on the LAN only then, and a phone takes pairing over USB only then.
    pub fn set_discovery_fast(&self, fast: bool) {
        self.shared.pairing.set_screen_open(fast);
        let _runtime = self.shared.runtime.enter();
        if fast {
            self.shared.pair_with_plugged_in_pcs();
        }
        let running = lock(&self.shared.lan_discovery).as_ref().map(|(_, f)| *f);
        if running.is_none_or(|f| f == fast) {
            sync_name_on_lan(&self.shared);
            return;
        }
        if let Err(e) = install_mdns(&self.shared, fast) {
            tracing::warn!(error = %e, fast, "can't change how often mDNS asks");
        }
    }

    pub fn discovered_devices(&self) -> Vec<DiscoveredDevice> {
        lock(&self.shared.discovered).values().cloned().collect()
    }

    // ---- Paired devices ----

    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>> {
        Ok(self
            .shared
            .store
            .list_peers()?
            .into_iter()
            .map(|p| PairedDevice {
                link: self.shared.link(&p.id, p.last_seen),
                can_wake: p.wake_info.as_ref().is_some_and(|w| !w.macs.is_empty()),
                reconnect: self.shared.reconnects(&p.id),
                id: p.id,
                info: p.info,
                paired_at: p.paired_at,
            })
            .collect())
    }

    /// Unpairs a device, telling it if it's connected.
    pub async fn unpair(&self, peer: DeviceId) -> Result<()> {
        if !self.shared.store.is_paired(&peer)? {
            return Err(Error::NotPaired);
        }
        if let Some(session) = self.shared.session(&peer) {
            let _ = session.send(Envelope::empty(types::PAIR_REVOKE)).await;
            // Let the revoke reach the peer before the connection closes.
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        self.shared.forget_peer(&peer).await
    }

    /// Asks a device to start or stop ringing: over the session, or over the
    /// Bluetooth link when there's no session and the two may use one.
    pub async fn ring(&self, peer: DeviceId, on: bool) -> Result<()> {
        if self.shared.session(&peer).is_none() && self.shared.ble_usable(&peer) {
            return self.ble_ring(peer, on).await;
        }
        let session = self.connected(&peer)?;
        let _command = session.ring_command.lock().await;
        let token =
            if on { Some(self.shared.start_remote_ring(peer)) } else { self.shared.remote_ring_token(peer) };
        let reply = self.request(peer, Envelope::new(types::DEVICE_RING, &Ring { on, token })?).await;
        let result = reply.and_then(|reply| Ok(reply.expect(types::OK)?));
        if !on || result.is_err() {
            self.shared.clear_remote_ring(peer, token);
        }
        result
    }

    /// Asks a device to start or stop ringing over the Bluetooth link, which
    /// the PC asks the phone to open when there's none.
    pub async fn ble_ring(&self, peer: DeviceId, on: bool) -> Result<()> {
        let token =
            if on { Some(self.shared.start_remote_ring(peer)) } else { self.shared.remote_ring_token(peer) };
        let env = Envelope::new(types::DEVICE_RING, &Ring { on, token })?;
        let reply = self.shared.ble_request(peer, env, Duration::from_secs(30)).await;
        let result = reply.and_then(|reply| Ok(reply.expect(types::OK)?));
        if !on || result.is_err() {
            self.shared.clear_remote_ring(peer, token);
        }
        result
    }

    /// Stops the local alarm and informs the device that started it.
    pub async fn stop_ringing(&self) {
        self.shared.stop_local_ring_if(|_| true).await;
    }

    /// Sends a request to a connected device. If the connection is replaced
    /// mid-request (e.g. a duplicate connection was resolved), retries once
    /// on the new one, so requests must be idempotent.
    pub(super) async fn request(&self, peer: DeviceId, env: Envelope) -> Result<Envelope> {
        let first = self.connected(&peer)?;
        match first.request_tracked(env.clone(), REQUEST_TIMEOUT).await {
            // The connection was replaced before the request went out: send it
            // on the new one. Once it went out it may have run (a reply to a
            // chat, a notification's action), so it isn't sent twice.
            (Err(Error::Offline), false) => match self.shared.session(&peer) {
                Some(next) if !Arc::ptr_eq(&next, &first) => next.request(env, REQUEST_TIMEOUT).await,
                _ => Err(Error::Offline),
            },
            (other, _) => other,
        }
    }

    pub(super) fn connected(&self, peer: &DeviceId) -> Result<Arc<Session>> {
        if !self.shared.store.is_paired(peer)? {
            return Err(Error::NotPaired);
        }
        self.shared.session(peer).ok_or(Error::Offline)
    }

    /// Like [`connected`](Self::connected), but waits up to [`STREAM_RECONNECT_WAIT`]
    /// for a connection that just dropped or was replaced to come back.
    pub(super) async fn connected_soon(&self, peer: &DeviceId) -> Result<Arc<Session>> {
        let deadline = tokio::time::Instant::now() + STREAM_RECONNECT_WAIT;
        loop {
            match self.connected(peer) {
                Err(Error::Offline) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                other => return other,
            }
        }
    }
}
