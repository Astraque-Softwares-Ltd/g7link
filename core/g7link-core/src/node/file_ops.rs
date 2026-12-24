// SPDX-License-Identifier: MPL-2.0
//! `Node`: files, the outgoing send queue and LocalSend.

use std::time::Duration;

use g7link_protocol::{DeviceId, Envelope, messages::types};

use super::{Node, lock};
use crate::{Result, events::NodeEvent, session, transfer};

impl Node {
    // ---- Files (docs/protocol/files.md) ----

    /// Sends files to a paired device; returns the transfer's ID. Progress
    /// and the outcome arrive as [`NodeEvent::Transfer`]; the transfer
    /// waits for the device to connect and resumes after interruptions.
    pub async fn send_files(&self, peer: DeviceId, files: Vec<transfer::OutgoingFile>) -> Result<String> {
        transfer::send(&self.shared, peer, files).await
    }

    /// Hands off a document to a paired device and asks the receiver to open it
    /// with the default application once it arrives (`docs/protocol/files.md`).
    pub async fn send_handoff_files(
        &self,
        peer: DeviceId,
        files: Vec<transfer::OutgoingFile>,
    ) -> Result<String> {
        transfer::send_handoff(&self.shared, peer, files).await
    }

    /// Sends a voice recording and its markers to a paired PC; returns the
    /// transfer's ID. Progress and the outcome arrive as
    /// [`NodeEvent::Transfer`]; the transfer waits for the PC to connect and
    /// resumes after interruptions.
    pub async fn send_recording(
        &self,
        peer: DeviceId,
        file: transfer::OutgoingFile,
        markers: Vec<transfer::RecordingMarker>,
    ) -> Result<String> {
        transfer::send_recording(&self.shared, peer, file, markers).await
    }

    /// Accepts an incoming transfer waiting for user confirmation (LocalSend).
    pub fn accept_transfer(&self, id: &str) {
        self.shared.localsend.resolve_transfer_approval(id, true);
    }

    /// Pauses an active transfer in either direction, preserving partial files
    /// on the receiver so it can be resumed later. Unknown IDs are ignored.
    pub fn pause_transfer(&self, id: &str) {
        if let Some(ctrl) = lock(&self.shared.transfers).get(id) {
            let _ = ctrl.paused.send(true);
        }
    }

    /// Resumes a manually paused transfer in either direction. Unknown IDs are ignored.
    pub fn resume_transfer(&self, id: &str) {
        let target = {
            let mut map = lock(&self.shared.transfers);
            if let Some(ctrl) = map.get_mut(id) {
                let _ = ctrl.paused.send(false);
                ctrl.paused_transfer = None;
                Some((ctrl.peer, ctrl.direction))
            } else {
                None
            }
        };
        if let Some((peer, transfer::Direction::Incoming)) = target
            && peer != DeviceId([0; 32])
            && let Some(session) = self.shared.session(&peer)
            && let Ok(env) = Envelope::new(
                types::FILES_RESUME,
                &g7link_protocol::messages::FilesControl { id: id.to_owned() },
            )
        {
            self.shared.runtime.spawn(async move {
                let _ = session.send(env).await;
            });
        }
    }

    /// Cancels a transfer in either direction (or declines a pending incoming
    /// LocalSend transfer). Unknown IDs are ignored.
    pub fn cancel_transfer(&self, id: &str) {
        let _ = self.shared.cancel_queue_or_transfer(id);
    }

    // ---- Persistent outgoing send queue ----

    /// Lists items in the persistent outgoing send queue (ordered by `seq ASC`),
    /// optionally filtered to a single paired `peer`.
    pub fn send_queue(&self, peer: Option<DeviceId>) -> Result<Vec<crate::QueueItem>> {
        self.shared.store.list_send_queue(peer.as_ref())
    }

    /// Returns the ID of the most recently queued active (`Waiting` or `Sending`)
    /// item for `peer`, if any.
    pub fn latest_queued_id_for_peer(&self, peer: DeviceId) -> Option<String> {
        self.shared
            .store
            .list_send_queue(Some(&peer))
            .ok()?
            .into_iter()
            .rev()
            .find(|i| matches!(i.status, crate::QueueStatus::Waiting | crate::QueueStatus::Sending))
            .map(|i| i.id)
    }

    /// Cancels and removes a single item from the outgoing send queue (and cancels
    /// its active file transfer and cleans up staged files if applicable).
    pub fn cancel_queue_item(&self, id: &str) -> Result<bool> {
        self.shared.cancel_queue_or_transfer(id)
    }

    /// Cancels all active (`Waiting` or `Sending`) items in the outgoing send queue
    /// for `peer` and returns the number of items cancelled.
    pub fn cancel_queue_for_peer(&self, peer: DeviceId) -> Result<u32> {
        self.cancel_all_queue_items(Some(peer))
    }

    /// Cancels all active (`Waiting` or `Sending`) items in the outgoing send queue
    /// (optionally filtered to `peer`) and returns the number of items cancelled.
    pub fn cancel_all_queue_items(&self, peer: Option<DeviceId>) -> Result<u32> {
        let items = self.shared.store.list_send_queue(peer.as_ref())?;
        let mut count: u32 = 0;
        for item in items {
            if matches!(item.status, crate::QueueStatus::Waiting | crate::QueueStatus::Sending)
                && self.shared.cancel_queue_or_transfer(&item.id).unwrap_or(false)
            {
                count = count.saturating_add(1);
            }
        }
        Ok(count)
    }

    /// Resets a failed or expired queue item back to `Waiting` so it retries immediately.
    pub fn retry_queue_item(&self, id: &str) -> Result<bool> {
        let retried = self.shared.store.retry_queue_item(id, crate::now_unix_ms())?;
        if retried {
            self.shared.emit(NodeEvent::QueueChanged);
            self.shared.queue_notify.notify_waiters();
        }
        Ok(retried)
    }

    /// Resets all failed or expired queue items (optionally filtered to `peer`)
    /// back to `Waiting` and returns the number of items reset.
    pub fn retry_all_failed_queue_items(&self, peer: Option<DeviceId>) -> Result<u32> {
        let count = self.shared.store.retry_all_failed_queue_items(peer.as_ref(), crate::now_unix_ms())?;
        if count > 0 {
            self.shared.emit(NodeEvent::QueueChanged);
            self.shared.queue_notify.notify_waiters();
        }
        Ok(count)
    }

    /// Removes all failed and expired items from the outgoing send queue
    /// (optionally filtered to `peer`), cleans up their staged files, and returns
    /// the number of items removed.
    pub fn clear_finished_queue_items(&self, peer: Option<DeviceId>) -> Result<u32> {
        let removed = self.shared.store.clear_finished_queue_items(peer.as_ref())?;
        for (id, _) in &removed {
            transfer::cleanup_staging_id(&self.shared, id);
        }
        let count = u32::try_from(removed.len()).unwrap_or(u32::MAX);
        if count > 0 {
            self.shared.emit(NodeEvent::QueueChanged);
        }
        Ok(count)
    }

    /// Alias for [`Node::clear_finished_queue_items`].
    pub fn clear_finished_queue(&self, peer: Option<DeviceId>) -> Result<u32> {
        self.clear_finished_queue_items(peer)
    }

    /// Marks any `Waiting` queue items whose TTL has elapsed as `Expired` and
    /// returns the number of items expired.
    pub fn expire_stale_queue_items(&self) -> Result<u32> {
        let expired = self.shared.store.expire_stale_queue_items(crate::now_unix_ms())?;
        let count = u32::try_from(expired).unwrap_or(u32::MAX);
        if count > 0 {
            self.shared.emit(NodeEvent::QueueChanged);
        }
        Ok(count)
    }

    /// Returns the number of wake-up ticks executed by the background send-queue coordinator.
    #[doc(hidden)]
    pub fn queue_coordinator_ticks(&self) -> usize {
        self.shared.queue_coordinator_ticks.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Sets `attempts` and `next_retry_ms` on a waiting queue item and wakes the queue coordinator.
    #[doc(hidden)]
    pub fn debug_set_queue_retry_ms(&self, id: &str, attempts: u32, next_retry_ms: i64) -> Result<bool> {
        let updated =
            self.shared.store.mark_queue_retry_or_wait(id, attempts, next_retry_ms, Some("test retry"))?;
        self.shared.queue_notify.notify_waiters();
        Ok(updated)
    }

    /// The wire counters of the session with `peer` (`plans/protocol-v1-contract.md`
    /// §3), if one is up. For tests and diagnostics.
    #[doc(hidden)]
    pub fn wire_counters(&self, peer: DeviceId) -> Option<crate::WireCounters> {
        self.shared.session(&peer).map(|s| s.wire_counters())
    }

    /// How many session tasks run now, across sessions. For tests.
    #[doc(hidden)]
    pub fn debug_session_tasks(&self) -> usize {
        self.shared.session_tasks.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Test hook: while on, heartbeats find no allowed path for their sessions.
    #[doc(hidden)]
    pub fn debug_refuse_paths(&self, on: bool) {
        self.shared.debug_refuse_paths.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Test hook: RPCs a session opened from now on may have in flight.
    #[doc(hidden)]
    pub fn debug_set_outgoing_rpc_limit(&self, limit: usize) {
        self.shared.outgoing_rpc_limit.store(limit.max(1), std::sync::atomic::Ordering::Relaxed);
    }

    /// Test hook: dials `peer` now, as the reconnect loop does.
    #[doc(hidden)]
    pub async fn debug_dial(&self, peer: DeviceId) -> Result<()> {
        self.shared.dial(peer).await.map(|_| ())
    }

    /// Test hook: closes the session with `peer` as a dead link would end it.
    #[doc(hidden)]
    pub fn debug_close_session(&self, peer: DeviceId) {
        if let Some(session) = self.shared.session(&peer) {
            session.close(session::CLOSE_NORMAL, b"test");
        }
    }

    /// Test hook: a number that tells the session with `peer` from any other.
    #[doc(hidden)]
    pub fn debug_session_serial(&self, peer: DeviceId) -> Option<u64> {
        self.shared.session(&peer).map(|s| s.serial)
    }

    /// Test hook: ends the lanes this side opened to `peer` as a failed
    /// stream would; the next message on each opens it again.
    #[doc(hidden)]
    pub fn debug_fail_lanes(&self, peer: DeviceId) {
        if let Some(session) = self.shared.session(&peer) {
            session.lanes.fail_all();
        }
    }

    /// Test hook: opens a stream to `peer` with header `svc`/`op` and keeps it
    /// open for `hold`; returns the first frame the other side answers with
    /// within half a second, if any.
    #[doc(hidden)]
    pub async fn debug_open_stream(
        &self,
        peer: DeviceId,
        svc: &str,
        op: &str,
        hold: Duration,
    ) -> Result<Option<Envelope>> {
        let session = self.connected(&peer)?;
        let (mut send, mut recv) = session.open_bi().await?;
        let header = g7link_protocol::messages::StreamHeader { svc: svc.into(), op: op.into(), v: 1 };
        g7link_protocol::write_frame(&mut send, &Envelope::new(types::STREAM, &header)?.to_cbor()).await?;
        let first =
            tokio::time::timeout(Duration::from_millis(500), g7link_protocol::read_frame(&mut recv)).await;
        let answer = match first {
            Ok(Ok(Some(frame))) => Some(Envelope::from_cbor(&frame)?),
            _ => None,
        };
        tokio::spawn(async move {
            tokio::time::sleep(hold).await;
            drop((send, recv));
        });
        Ok(answer)
    }

    /// Test hook: whether `peer` asked this device to hold its notifications.
    #[doc(hidden)]
    pub fn debug_notifications_held(&self, peer: DeviceId) -> bool {
        self.shared.session(&peer).is_some_and(|s| s.notifications_held())
    }

    /// Test hook: sends `t` with `body` to `peer` as a request on its lane,
    /// RPC stream or control, as the type says, and returns the answer.
    #[doc(hidden)]
    pub async fn debug_request(&self, peer: DeviceId, env: Envelope, wait: Duration) -> Result<Envelope> {
        self.connected(&peer)?.request(env, wait).await
    }

    // ---- LocalSend compatibility (docs/protocol/v1.md §15) ----

    /// Whether LocalSend v2.1 compatibility is enabled on this device.
    pub fn localsend_enabled(&self) -> bool {
        self.shared.localsend.enabled()
    }

    /// Turns LocalSend v2.1 compatibility on or off (persisted encrypted on disk).
    pub fn set_localsend_enabled(&self, enabled: bool) -> Result<()> {
        self.shared.localsend.set_enabled(&self.shared, enabled)
    }

    /// Whether this device's LocalSend HTTP/HTTPS server is actively bound and
    /// able to receive incoming files (false when turned off, or when TCP port
    /// 53317 is already owned by a standalone LocalSend process, or by G7 Link
    /// in another Android profile, on the same device: that one receives).
    pub fn localsend_receiving(&self) -> bool {
        self.shared.localsend.receiving()
    }

    /// Returns the LocalSend peers currently discovered on the local network.
    /// LocalSend devices nearby, apart from paired devices that also answer
    /// LocalSend (a G7 Link phone does): those are reached as themselves.
    pub fn localsend_peers(&self) -> Vec<crate::LocalSendPeer> {
        let paired =
            lock(&self.shared.paired_localsend).values().cloned().collect::<std::collections::HashSet<_>>();
        let mut peers = self.shared.localsend.peers();
        peers.retain(|p| !paired.contains(&p.fingerprint.to_ascii_lowercase()));
        peers
    }

    /// Broadcasts a fresh LocalSend UDP multicast announcement and probes local ports.
    pub fn refresh_localsend(&self) {
        self.shared.localsend.refresh(&self.shared);
    }

    /// Probes `host:port` via the LocalSend v2.1 HTTP/HTTPS API and adds the peer if found.
    pub async fn probe_localsend_peer(&self, host: &str, port: u16) -> Result<crate::LocalSendPeer> {
        crate::localsend::probe_peer(&self.shared, host, port).await
    }
}
