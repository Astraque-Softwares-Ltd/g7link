// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: this device, its network and PC actions.

use g7link_core as core;

use crate::agent_catalog_records::with_built_in_capabilities;
use crate::device_records::{Battery, DeviceInfo, PowerLevel};
use crate::relay_records::{
    HomeRelay, RelayEdit, RelayEditResult, RelayProbe, RelayRegion, RelayRoute, RelayServer, RelaySnapshot,
};
use crate::transfer_records::{PcCaptureOutcome, capture_file};
use crate::{G7LinkError, G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- This device ----

    pub async fn update_battery(&self, battery: Battery) {
        let node = self.node.clone();
        self.run(async move { node.update_battery(battery.into()).await }).await;
    }

    /// Tells paired devices that `version` is out on `channel` (see
    /// `Node::announce_update`).
    pub async fn announce_update(&self, channel: String, version: String) {
        let node = self.node.clone();
        self.run(async move { node.announce_update(channel, version).await }).await;
    }

    pub async fn update_device_info(&self, info: DeviceInfo) {
        let node = self.node.clone();
        self.run(async move { node.update_device_info(info.into()).await }).await;
    }

    /// Updates this phone's Material You seed color (`0xFFRRGGBB` ARGB) and
    /// sends `HelloUpdate` to connected PCs if it changed.
    pub async fn update_accent(&self, accent: Option<u32>) {
        let node = self.node.clone();
        self.run(async move { node.update_accent(accent).await }).await;
    }

    /// Updates this phone's power level and the capabilities it offers on
    /// top of the built-in ones (they depend on permissions and power).
    pub async fn update_power(&self, power: PowerLevel, mut capabilities: Vec<String>) {
        with_built_in_capabilities(&mut capabilities);
        let node = self.node.clone();
        self.run(async move { node.update_power(power.into(), capabilities).await }).await;
    }

    /// Whether remote / mobile data connections outside the local Wi-Fi/LAN are allowed.
    pub fn away_mode(&self) -> bool {
        self.node.away_mode()
    }

    /// Enables or disables connecting over mobile data / non-LAN paths at runtime.
    pub fn set_away_mode(&self, enabled: bool) {
        self.node.set_away_mode(enabled);
    }

    pub fn relay_snapshot(&self) -> RelaySnapshot {
        use core::relays::RelayRegion as Region;
        let snapshot = self.node.relay_snapshot();
        RelaySnapshot {
            servers: snapshot
                .servers
                .into_iter()
                .map(|server| RelayServer {
                    url: server.url,
                    provider: server.provider,
                    region: match server.region {
                        Region::NorthAmericaEast => RelayRegion::NorthAmericaEast,
                        Region::NorthAmericaWest => RelayRegion::NorthAmericaWest,
                        Region::Europe => RelayRegion::Europe,
                        Region::AsiaPacific => RelayRegion::AsiaPacific,
                        Region::Custom => RelayRegion::Custom,
                    },
                    enabled: server.enabled,
                })
                .collect(),
            home: snapshot
                .home
                .into_iter()
                .map(|relay| HomeRelay { url: relay.url, connected: relay.connected, failed: relay.failed })
                .collect(),
            routes: snapshot
                .routes
                .into_iter()
                .map(|route| RelayRoute { device: route.device, url: route.url })
                .collect(),
        }
    }

    pub fn edit_relay(&self, url: String, action: RelayEdit) -> RelayEditResult {
        use core::relays::{RelayEdit as Edit, RelayEditError};
        let action = match action {
            RelayEdit::Add => Edit::Add,
            RelayEdit::Enable => Edit::Enable,
            RelayEdit::Disable => Edit::Disable,
            RelayEdit::Remove => Edit::Remove,
        };
        match self.node.edit_relay(&url, action) {
            Ok(()) => RelayEditResult::Saved,
            Err(RelayEditError::InvalidAddress) => RelayEditResult::InvalidAddress,
            Err(RelayEditError::Duplicate) => RelayEditResult::Duplicate,
            Err(RelayEditError::Limit) => RelayEditResult::Limit,
            Err(err) => {
                tracing::warn!(%err, "can't save relay settings");
                RelayEditResult::Failed
            }
        }
    }

    pub async fn check_relays(&self) -> Vec<RelayProbe> {
        let node = self.node.clone();
        self.run(async move { node.check_relays().await })
            .await
            .into_iter()
            .map(|probe| RelayProbe { url: probe.url, rtt_ms: probe.rtt_ms, timed_out: probe.timed_out })
            .collect()
    }

    /// Locks a paired PC (`sleep`: puts it to sleep instead).
    pub async fn pc_power(&self, id: String, sleep: bool) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let action = if sleep { core::PowerAction::Sleep } else { core::PowerAction::Lock };
        self.run(async move { Ok(node.pc_power(id, action).await?) }).await
    }

    /// Asks a paired PC for a screenshot (`pc.capture.shot`). The PNG then
    /// arrives as the transfer the answer names. Waits while the PC shows its
    /// screen-sharing dialog (`Event::PcCapturePrompt`).
    pub async fn pc_capture_shot(&self, pc_id: String) -> Result<PcCaptureOutcome> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(capture_file(node.pc_capture_shot(id).await)) }).await
    }

    /// Asks a paired PC to record its screen (`pc.capture.record.start`);
    /// answers once it records.
    pub async fn pc_capture_record_start(&self, pc_id: String) -> Result<PcCaptureOutcome> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move {
            Ok(match node.pc_capture_record_start(id).await {
                Ok(()) => PcCaptureOutcome::Started,
                Err(err) => err.into(),
            })
        })
        .await
    }

    /// Stops a recording of a PC's screen this phone started
    /// (`pc.capture.record.stop`); the video arrives as the transfer the answer names.
    pub async fn pc_capture_record_stop(&self, pc_id: String) -> Result<PcCaptureOutcome> {
        let id = parse_id(&pc_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(capture_file(node.pc_capture_record_stop(id).await)) }).await
    }

    /// Sends Wake-on-LAN magic packets for a paired PC over UDP to its stored
    /// subnet broadcasts and `255.255.255.255` on ports 9 and 7, repeated a
    /// few times over ~2 s.
    pub async fn wake(&self, id: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.wake(id).await?) }).await
    }

    /// Opens a web link on a paired PC, which asks its user first.
    pub async fn open_link(&self, id: String, url: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.open_link(id, url).await?) }).await
    }

    /// Opens a link the user shared from the system share sheet on a paired
    /// PC, which opens it without asking. Call it only from the share-sheet
    /// flow, never for links the app picked by itself.
    pub async fn open_shared_link(&self, id: String, url: String) -> Result<()> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.open_shared_link(id, url).await?) }).await
    }

    /// Reconnects to PCs that aren't connected and syncs connected ones.
    pub async fn refresh(&self) {
        let node = self.node.clone();
        self.run(async move { node.refresh().await }).await;
    }

    /// Whether the user has the app open: links are checked every 5 s
    /// instead of every 15 s then, and right away when it opens.
    pub fn set_interactive(&self, on: bool) {
        self.node.set_interactive(on);
    }

    /// Call when connectivity changes (Android doesn't tell native code).
    pub async fn network_changed(&self) {
        let node = self.node.clone();
        self.run(async move { node.network_changed().await }).await;
    }

    /// The phone's screen lit up with a paired PC offline: looks for it now.
    pub fn look_for_devices(&self) {
        self.node.look_for_devices();
    }

    /// Asks a connected paired peer on the target LAN to broadcast a Wake-on-LAN
    /// magic packet for `mac` (`pc.wake.relay`).
    pub fn wake_via_relay(&self, relay_peer: String, mac: String, broadcast: Option<String>) -> Result<()> {
        let peer_id = parse_id(&relay_peer)?;
        let mac_bytes = core::parse_mac(&mac)
            .ok_or_else(|| G7LinkError::Internal { reason: "invalid MAC address".into() })?;
        let bcast = match broadcast.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(
                s.parse::<std::net::Ipv4Addr>()
                    .map_err(|_| G7LinkError::Internal { reason: "invalid broadcast IPv4 address".into() })?,
            ),
            None => None,
        };
        let node = self.node.clone();
        self.block_on_rt(async move { Ok(node.wake_via_relay(&peer_id, mac_bytes, bcast).await?) })
    }
}
