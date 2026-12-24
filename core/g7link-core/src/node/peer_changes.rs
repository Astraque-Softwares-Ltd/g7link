// SPDX-License-Identifier: MPL-2.0
//! Capabilities worked out per device, and pairing or forgetting one.

use std::sync::Arc;

use g7link_protocol::{DeviceId, messages::DeviceInfo};

use super::{Shared, lock};
use crate::{
    Error, Result,
    events::{ConnectionPath, LinkState, NodeEvent, PairedDevice, PairingEvent},
    features::{self, CapabilityMatrix, DeviceFacts, MatrixInputs},
    session::CLOSE_NORMAL,
    transfer,
};

impl Shared {
    /// Computes the capability matrix for a paired device from its last known
    /// capabilities, this device's state and the user's toggles.
    pub fn capability_matrix(&self, peer: &DeviceId) -> Result<CapabilityMatrix> {
        let record = self.store.get_peer(peer)?.ok_or(Error::NotPaired)?;
        let toggles = self.store.toggles(peer)?;
        let local = {
            let local = self.local.read().unwrap_or_else(|e| e.into_inner());
            DeviceFacts::new(&local.device, local.capabilities().into_iter().collect(), local.power)
        };
        let remote = DeviceFacts::new(&record.info, record.caps, record.power);
        let mut paths = vec![ConnectionPath::Lan];
        if self.usb_peer_addr(peer).is_some()
            || self.session(peer).is_some_and(|s| s.path() == ConnectionPath::Usb)
        {
            paths.push(ConnectionPath::Usb);
        }
        if self.away_mode() {
            paths.push(ConnectionPath::Relay);
        }
        Ok(features::compute(
            *peer,
            MatrixInputs { local: &local, peer: &remote, paths: &paths, toggles: &toggles },
        ))
    }

    /// Recomputes a device's capability matrix and emits it if it changed.
    pub fn refresh_capabilities(&self, peer: &DeviceId) {
        let matrix = match self.capability_matrix(peer) {
            Ok(matrix) => matrix,
            Err(Error::NotPaired) => return,
            Err(e) => {
                tracing::warn!(peer = %peer.short(), error = %e, "failed to compute capabilities");
                return;
            }
        };
        let changed = lock(&self.matrices).insert(*peer, matrix.clone()).as_ref() != Some(&matrix);
        if changed {
            self.emit(NodeEvent::Capabilities(matrix));
        }
        self.route_caps_changed(peer);
    }

    /// Recomputes every paired device's matrix (after a local change).
    pub(super) fn refresh_all_capabilities(&self) {
        match self.store.list_peers() {
            Ok(peers) => peers.iter().for_each(|p| self.refresh_capabilities(&p.id)),
            Err(e) => tracing::warn!(error = %e, "failed to list peers"),
        }
    }

    /// Stores a newly paired device and starts keeping it connected.
    pub async fn complete_pairing(self: &Arc<Self>, peer: DeviceId, info: DeviceInfo) -> Result<()> {
        let info = info.sanitized();
        let paired_at = crate::now_unix();
        let mut reassigned_queue = false;
        // The same physical device paired again (after a reinstall it has a new identity):
        // move its history and queue to the new pairing and forget the old one. Only the
        // install ID decides; same-name devices (two family phones) stay separate.
        let online_peers: Vec<DeviceId> = self.live_sessions().into_iter().map(|s| s.peer).collect();
        let replaced: Vec<DeviceId> = match info.install_id.as_deref() {
            Some(install_id) => self
                .store
                .list_peers()
                .unwrap_or_default()
                .into_iter()
                .filter(|old| {
                    old.id != peer
                        && !online_peers.contains(&old.id)
                        && old.info.kind == info.kind
                        && old.info.install_id.as_deref() == Some(install_id)
                })
                .map(|old| old.id)
                .collect(),
            None => Vec::new(),
        };
        // Store the new pairing first: if that fails, the old one is untouched.
        // Storing it also moves the old entry's history and queue over.
        self.store.upsert_peer_skipping(&peer, &info, paired_at, &online_peers)?;
        self.refresh_peer_caps(&peer);
        for old in replaced {
            let _ = self.store.reassign_timeline(&old, &peer);
            let _ = self.store.reassign_send_queue_peer(&old, &peer);
            reassigned_queue = true;
            let _ = self.forget_peer(&old).await;
            // Its row is already gone, so forget_peer doesn't announce it.
            self.emit(NodeEvent::DeviceRemoved(old));
        }
        tracing::info!(peer = %peer.short(), "paired");
        let device = PairedDevice {
            id: peer,
            info,
            paired_at,
            link: LinkState::Offline { last_seen: None },
            can_wake: false,
            reconnect: true,
        };
        self.emit(NodeEvent::DeviceAdded(device.clone()));
        self.emit(NodeEvent::Pairing(PairingEvent::Paired(device)));
        if reassigned_queue {
            self.emit(NodeEvent::QueueChanged);
        }
        lock(&self.discovered).remove(&peer);
        self.start_supervisor(peer);
        self.queue_notify.notify_waiters();
        Ok(())
    }

    /// Removes a paired device locally (after we or the peer unpaired).
    pub async fn forget_peer(self: &Arc<Self>, peer: &DeviceId) -> Result<()> {
        let peer_name = self.peer_name(peer);
        let dropped_count = self
            .store
            .list_send_queue(Some(peer))
            .map(|items| {
                u32::try_from(
                    items
                        .iter()
                        .filter(|i| {
                            matches!(i.status, crate::QueueStatus::Waiting | crate::QueueStatus::Sending)
                        })
                        .count(),
                )
                .unwrap_or(u32::MAX)
            })
            .unwrap_or(0);
        let active_transfer_ids: Vec<String> = lock(&self.transfers)
            .iter()
            .filter(|(_, ctrl)| &ctrl.peer == peer)
            .map(|(id, ctrl)| {
                ctrl.cancel.cancel();
                id.clone()
            })
            .collect();
        for id in active_transfer_ids {
            lock(&self.transfers).remove(&id);
        }
        // One transaction: an error leaves both the device and its queue.
        let (existed, dropped_queue) = self.store.remove_peer_with_queue(peer)?;
        self.refresh_peer_caps(peer);
        for (id, _) in &dropped_queue {
            transfer::cleanup_staging_id(self, id);
        }
        transfer::forget_incoming(&self.incoming_dir(), peer).await;
        if let Some(sup) = lock(&self.supervisors).remove(peer) {
            sup.cancel.cancel();
        }
        if let Some(session) = lock(&self.sessions).remove(peer) {
            session.close(CLOSE_NORMAL, b"unpaired");
        }
        lock(&self.links).remove(peer);
        lock(&self.lan_seen).remove(peer);
        // Its drops went with it in the store; its timer and reason go here.
        self.why.forget(peer);
        self.set_manual_name(peer, None);
        lock(&self.dial_failures).remove(peer);
        lock(&self.matrices).remove(peer);
        lock(&self.remote).remove_peer(peer);
        lock(&self.storage).remove_peer(peer);
        self.toggles.remove_peer(peer);
        self.deck.remove_peer(peer);
        if self.agents.remove_peer(peer) {
            crate::agents::unwatch_on_platform(self, *peer);
        }
        self.clear_remote_ring(*peer, None);
        let peer_id = *peer;
        self.stop_local_ring_if(move |ring| ring.peer == peer_id).await;
        self.notifications.clear_peer(peer);
        self.stop_webcam(peer);
        // The session was removed above, so `on_session_end` won't clear these:
        // a one-time "show my screen" must not outlive the pairing.
        lock(&self.pc_mirror_sessions).remove(peer);
        self.sound_sources.forget(peer);
        lock(&self.watch_offers).remove(peer);
        self.stop_mic(peer);
        self.stop_showing_all(peer);
        self.take_outgoing_mirror_sessions(peer);
        // Unpaired, it's a LocalSend device like any other again.
        if lock(&self.paired_localsend).remove(peer).is_some() {
            self.emit(NodeEvent::LocalSendChanged);
        }
        if !dropped_queue.is_empty() {
            self.emit(NodeEvent::QueueChanged);
            if dropped_count > 0 {
                self.emit(NodeEvent::QueueDroppedOnUnpair { peer: *peer, peer_name, dropped_count });
            }
        }
        self.close_ble_link(peer);
        self.forget_ble(peer);
        if existed {
            self.emit(NodeEvent::DeviceRemoved(*peer));
            self.emit(NodeEvent::BleKeysChanged);
        }
        Ok(())
    }
}
