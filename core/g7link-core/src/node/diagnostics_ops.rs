// SPDX-License-Identifier: MPL-2.0
//! `Node`: Connection Doctor, and why a device is offline.

use std::{net::SocketAddr, time::Duration};

use g7link_protocol::{DeviceId, Envelope, messages::types};

use super::{Node, lock};
use crate::{LinkDrop, LocalNet, Result, Why};

impl Node {
    // ---- Connection Doctor diagnostics ----

    /// Returns LAN mDNS sighting and consecutive dial failure diagnostics for `peer`.
    pub fn peer_diagnostics(&self, peer: &DeviceId) -> PeerDiagnostics {
        let (mdns_seen_ago_secs, mdns_addrs) = match lock(&self.shared.lan_seen).get(peer) {
            Some((seen_at, addrs)) => (Some(seen_at.elapsed().as_secs()), addrs.clone()),
            None => (None, Vec::new()),
        };
        let dial_failures = lock(&self.shared.dial_failures).get(peer).copied().unwrap_or(0);
        PeerDiagnostics { mdns_seen_ago_secs, mdns_addrs, dial_failures }
    }

    /// Records a LAN discovery sighting for `peer` (e.g. from mDNS or LocalSend).
    pub fn record_lan_sighting(&self, peer: DeviceId, addrs: Vec<SocketAddr>) {
        self.shared.remember_lan_sighting(peer, addrs);
    }

    /// Increments the consecutive dial failure counter for `peer`.
    pub fn record_dial_failure(&self, peer: DeviceId) {
        *lock(&self.shared.dial_failures).entry(peer).or_insert(0) += 1;
    }

    // ---- Why a device is offline (crate::why) ----

    /// The reason last judged for an offline device. Cheap; reads memory.
    pub fn why_offline(&self, peer: &DeviceId) -> Option<Why> {
        self.shared.why.why(peer)
    }

    /// Judges now. Blocking: not on the runtime (the Doctor's thread).
    pub fn recheck_why(&self, peer: &DeviceId) -> Option<Why> {
        if !self.shared.store.is_paired(peer).unwrap_or(false) {
            return None;
        }
        crate::why::judge_now(&self.shared, *peer, crate::why::Trigger::Asked)
    }

    /// Newest first; `limit` is capped at 50. `None`: every device.
    pub fn recent_drops(&self, peer: Option<DeviceId>, limit: u32) -> Result<Vec<LinkDrop>> {
        let rows = self.shared.store.recent_drops(peer.as_ref(), limit)?;
        Ok(rows
            .into_iter()
            .map(|row| LinkDrop { peer: row.peer, started: row.started, ended: row.ended, cause: row.cause })
            .collect())
    }

    /// The phone's network, from its own callbacks. Linux never calls it:
    /// there the kernel is asked when a reason is judged, unless this was
    /// called (tests do, for a network that doesn't depend on the machine).
    pub fn set_local_net(&self, net: LocalNet) {
        // A change is judged by itself: a phone without Wi-Fi may never
        // say `network_changed`.
        if self.shared.why.set_net(net) {
            for peer in self.shared.away_peers() {
                crate::why::net_changed(&self.shared, peer);
            }
        }
    }

    /// The PC is about to sleep: notes it, tells connected peers, waits at
    /// most 250 ms.
    pub async fn going_to_sleep(&self) {
        use g7link_protocol::messages::{LinkBye, link_why};
        const BYE_WAIT: Duration = Duration::from_millis(250);
        let shared = &self.shared;
        if shared.why.is_off() {
            return;
        }
        shared.why.sleeping(crate::why::When::now());
        let Ok(bye) = Envelope::new(types::LINK_BYE, &LinkBye { why: link_why::BYE_SLEEP.into() }) else {
            return;
        };
        let mut asks = tokio::task::JoinSet::new();
        for session in shared.live_sessions() {
            if shared.peer_offers_cap(&session.peer, link_why::CAPABILITY) {
                let bye = bye.clone();
                asks.spawn(async move {
                    let _ = session.request(bye, BYE_WAIT).await;
                });
            }
        }
        // Whatever hasn't been answered by then is left: the PC is going down.
        let _ = tokio::time::timeout(BYE_WAIT, async { while asks.join_next().await.is_some() {} }).await;
    }

    /// The PC is awake again.
    pub fn woke_up(&self) {
        self.shared.why.woke(std::time::Instant::now());
    }

    /// Test hook: how long a device is offline before its reason is judged
    /// and the drop is kept.
    #[doc(hidden)]
    pub fn debug_set_drop_settle(&self, settle: Duration) {
        self.shared.why.set_settle(settle);
    }

    /// Test hook: behave as a build before `link.why`: don't offer or send
    /// it, and follow no drops. Call it before the device connects.
    #[doc(hidden)]
    pub fn debug_without_link_why(&self) {
        self.shared.why.turn_off();
        self.shared.local.write().unwrap_or_else(|e| e.into_inner()).without_link_why = true;
    }

    /// Test hook: how many drop timers run now.
    #[doc(hidden)]
    pub fn debug_why_timers(&self) -> usize {
        self.shared.why.timers()
    }
}

/// Per-peer discovery and connection diagnostics for the Connection Doctor.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeerDiagnostics {
    /// Seconds since this peer was last seen announcing itself on LAN mDNS, if seen in this session.
    pub mdns_seen_ago_secs: Option<u64>,
    /// Last LAN IP/port addresses announced by this peer over mDNS.
    pub mdns_addrs: Vec<SocketAddr>,
    /// Consecutive direct/QUIC dial failures since the peer last connected.
    pub dial_failures: u32,
}
