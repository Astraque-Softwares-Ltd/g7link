// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: pairing and paired devices.

use std::sync::Arc;

use crate::ble_records::{BleBeaconKey, BleEndpoint};
use crate::conversions::features;
use crate::device_records::{DeviceToggle, DiscoveredDevice, Feature, PairedDevice};
use crate::relay_records::{AwayReach, PeerAddressResult};
use crate::{G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- Pairing ----

    /// Enters pairing mode and returns the link to show as a QR code.
    pub async fn pairing_start_qr(&self) -> Result<String> {
        let node = self.node.clone();
        self.run(async move { Ok(node.pairing_start_qr().await?.to_uri()) }).await
    }

    /// Pairs with the device whose pairing link was scanned.
    pub async fn pairing_join(&self, link: String) -> Result<()> {
        let node = self.node.clone();
        self.run(async move { Ok(node.pairing_join(&link).await?) }).await
    }

    /// Pairs with the device a pairing link names when another app opened
    /// the link: both devices show a fresh code to compare, which arrives as
    /// `Event::PairingCode`.
    pub async fn pairing_join_link(&self, link: String) -> Result<()> {
        let node = self.node.clone();
        self.run(async move { Ok(node.pairing_join_link(&link).await?) }).await
    }

    /// Starts nearby pairing with a discovered device in pairing mode; the
    /// code to compare arrives as `Event::PairingCode`.
    pub async fn pairing_start_nearby(&self, peer: String) -> Result<()> {
        let peer = parse_id(&peer)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.pairing_start_nearby(peer).await?) }).await
    }

    /// Answers the code comparison.
    pub fn pairing_confirm(&self, codes_match: bool) -> Result<()> {
        Ok(self.node.pairing_confirm(codes_match)?)
    }

    pub fn pairing_cancel(&self) {
        self.node.pairing_cancel();
    }

    /// Whether a list of nearby devices (pairing) is on screen: the LAN is
    /// then asked who's there often, and rarely otherwise, to save battery.
    pub fn set_discovery_fast(&self, fast: bool) {
        self.node.set_discovery_fast(fast);
    }

    pub fn discovered_devices(&self) -> Vec<DiscoveredDevice> {
        self.node.discovered_devices().into_iter().map(Into::into).collect()
    }

    // ---- Paired devices ----

    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>> {
        Ok(self.node.paired_devices()?.into_iter().map(Into::into).collect())
    }

    pub async fn unpair(&self, id: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.unpair(id).await?) }).await
    }

    /// Asks a PC to start this phone's Elevated helper
    /// (`docs/protocol/elevated-usb.md`): one this phone is plugged into over
    /// USB, or, with `adb_port` (this phone's Wireless debugging port), one
    /// that Wireless debugging has paired. Returns the helper's port.
    pub async fn elevated_usb_start(
        &self,
        pc_id: String,
        apk: String,
        token: String,
        grants: Vec<String>,
        adb_port: Option<u16>,
    ) -> Result<u16> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.elevated_usb_start(id, apk, token, grants, adb_port).await?) }).await
    }

    pub async fn ring(&self, id: String, on: bool) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.ring(id, on).await?) }).await
    }

    /// Saves the address typed for a paired PC (`""` clears it), looks a name
    /// up (up to 3 s) and redials. Throws for a device that isn't paired.
    pub async fn set_peer_address(&self, id: String, address: String) -> Result<PeerAddressResult> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.set_peer_address(id, &address).await?.into()) }).await
    }

    /// The address typed for a paired PC, if any.
    pub fn peer_address(&self, id: String) -> Result<Option<String>> {
        Ok(self.node.peer_address(parse_id(&id)?)?)
    }

    /// How a paired PC would be reached away from home; `tailnet_up`:
    /// Tailscale is up on this phone now.
    pub fn away_reach(&self, id: String, tailnet_up: bool) -> Result<AwayReach> {
        Ok(self.node.away_reach(parse_id(&id)?, tailnet_up)?.into())
    }

    pub async fn stop_ringing(&self) -> Result<()> {
        let node = self.node.clone();
        self.run(async move {
            node.stop_ringing().await;
            Ok(())
        })
        .await
    }

    /// Dismisses a paired phone's or tablet's notification there, after it
    /// was dismissed here (`notify.dismiss`).
    pub async fn dismiss_peer_notification(&self, id: String, key: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.dismiss_notification(id, key).await?) }).await
    }

    pub fn capabilities(&self, id: String) -> Result<Vec<Feature>> {
        Ok(features(&self.node.capabilities(parse_id(&id)?)?))
    }

    /// Starts a Bluetooth link with the PC `id`, whose beacon asked for one.
    /// Refused unless both let the other use Bluetooth.
    pub fn ble_connect(&self, id: String) -> Result<Arc<BleEndpoint>> {
        Ok(Arc::new(BleEndpoint(self.node.ble_connect(parse_id(&id)?)?)))
    }

    /// Whether this phone may use Bluetooth with the PC `id` (docs/protocol/bluetooth.md §1): turned
    /// on here, and the PC can. The PC keeps a switch of its own, which isn't known here.
    pub fn ble_usable(&self, id: String) -> bool {
        parse_id(&id).is_ok_and(|id| self.node.ble_usable(id))
    }

    /// The key of each paired PC's Bluetooth beacon (docs/protocol/bluetooth.md).
    pub fn ble_beacon_keys(&self) -> Vec<BleBeaconKey> {
        self.node
            .ble_beacon_keys()
            .into_iter()
            .map(|(id, key)| BleBeaconKey { id: id.to_string(), key: key.to_vec() })
            .collect()
    }

    pub fn device_toggles(&self, id: String) -> Result<Vec<DeviceToggle>> {
        Ok(self
            .node
            .device_toggles(parse_id(&id)?)?
            .into_iter()
            .map(|(name, enabled)| DeviceToggle { name: name.into(), enabled })
            .collect())
    }

    pub fn set_device_toggle(&self, id: String, name: String, enabled: bool) -> Result<()> {
        Ok(self.node.set_device_toggle(parse_id(&id)?, &name, enabled)?)
    }

    /// Turns reconnecting to a paired device by itself off ("Stop
    /// reconnecting": disconnects and stays disconnected, still paired) or
    /// back on (dials it right away). Kept across restarts.
    pub fn set_reconnect(&self, id: String, on: bool) -> Result<()> {
        Ok(self.node.set_reconnect(parse_id(&id)?, on)?)
    }
}
