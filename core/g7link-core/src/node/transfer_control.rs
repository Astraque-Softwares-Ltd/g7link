// SPDX-License-Identifier: MPL-2.0
//! Transfers under way: where they are saved, pausing, resuming and cancelling.

use std::sync::Arc;

use g7link_protocol::{DeviceId, Envelope, messages::types};
use tokio_util::sync::CancellationToken;

use super::{EARLY_RESUME_WINDOW, Shared, TransferControl, lock};
use crate::{Result, events::NodeEvent, transfer};

impl Shared {
    /// Where partly received files wait until complete.
    pub fn incoming_dir(&self) -> std::path::PathBuf {
        self.data_dir.join("incoming")
    }

    /// Where staged files for the persistent outgoing send queue live until delivered or cancelled.
    pub fn queue_staging_dir(&self) -> std::path::PathBuf {
        self.data_dir.join("queue_staging")
    }

    pub fn register_transfer(&self, id: &str, cancel: CancellationToken) {
        let (paused, _) = tokio::sync::watch::channel(false);
        lock(&self.transfers).insert(
            id.to_owned(),
            TransferControl {
                cancel,
                paused,
                peer: DeviceId([0; 32]),
                direction: transfer::Direction::Incoming,
                paused_transfer: None,
                running: true,
                early_resume: None,
            },
        );
    }

    /// Waits for this incoming transfer's turn: one that's still running (its
    /// connection just dropped, and it may still be writing) is told to stop,
    /// and this returns once it has. Two receivers on one part file would
    /// scramble it. The turn lasts as long as the returned guard.
    pub(crate) async fn incoming_turn(self: &Arc<Self>, id: &str) -> transfer::IncomingTurn {
        let (lock, stop) = {
            let mut turns = lock(&self.incoming_turns);
            let entry = turns
                .entry(id.to_owned())
                .or_insert_with(|| (Arc::new(tokio::sync::Mutex::new(())), CancellationToken::new()));
            entry.1.cancel();
            entry.1 = CancellationToken::new();
            (entry.0.clone(), entry.1.clone())
        };
        let held = lock.lock_owned().await;
        transfer::IncomingTurn { shared: self.clone(), id: id.to_owned(), stop, held: Some(held) }
    }

    pub(crate) fn register_transfer_control(
        &self,
        id: &str,
        peer: DeviceId,
        direction: transfer::Direction,
        cancel: CancellationToken,
    ) -> tokio::sync::watch::Receiver<bool> {
        let (paused, rx) = tokio::sync::watch::channel(false);
        let running = direction == transfer::Direction::Incoming;
        lock(&self.transfers).insert(
            id.to_owned(),
            TransferControl {
                cancel,
                paused,
                peer,
                direction,
                paused_transfer: None,
                running,
                early_resume: None,
            },
        );
        rx
    }

    pub(crate) fn ensure_transfer_control(
        &self,
        id: &str,
        peer: DeviceId,
        direction: transfer::Direction,
    ) -> (CancellationToken, tokio::sync::watch::Receiver<bool>) {
        let mut map = lock(&self.transfers);
        if let Some(ctrl) = map.get_mut(id) {
            ctrl.running = true;
            return (ctrl.cancel.clone(), ctrl.paused.subscribe());
        }
        let cancel = CancellationToken::new();
        let (paused, rx) = tokio::sync::watch::channel(false);
        map.insert(
            id.to_owned(),
            TransferControl {
                cancel: cancel.clone(),
                paused,
                peer,
                direction,
                paused_transfer: None,
                running: true,
                early_resume: None,
            },
        );
        (cancel, rx)
    }

    pub(crate) fn mark_transfer_idle(&self, id: &str) {
        if let Some(ctrl) = lock(&self.transfers).get_mut(id) {
            ctrl.running = false;
        }
    }

    /// A send attempt ended paused, by this side or the receiver: stays
    /// paused and returns true, unless the receiver already resumed it
    /// ([`TransferControl::early_resume`]), when sending goes on.
    pub(crate) fn transfer_paused_by_attempt(&self, id: &str) -> bool {
        let mut transfers = lock(&self.transfers);
        let Some(ctrl) = transfers.get_mut(id) else { return true };
        if *ctrl.paused.borrow() {
            return true;
        }
        if ctrl.early_resume.take().is_some_and(|at| at.elapsed() < EARLY_RESUME_WINDOW) {
            return false;
        }
        let _ = ctrl.paused.send(true);
        true
    }

    pub(crate) fn mark_transfer_paused(&self, id: &str, transfer: transfer::Transfer) {
        if let Some(ctrl) = lock(&self.transfers).get_mut(id)
            && !ctrl.cancel.is_cancelled()
        {
            let _ = ctrl.paused.send(true);
            ctrl.paused_transfer = Some(transfer);
        }
    }

    pub(crate) fn resume_transfer_from_peer(&self, id: &str, peer: DeviceId) {
        if let Some(ctrl) = lock(&self.transfers).get_mut(id)
            && (ctrl.peer == peer || ctrl.peer == DeviceId([0; 32]))
        {
            if !*ctrl.paused.borrow() && ctrl.direction == transfer::Direction::Outgoing {
                ctrl.early_resume = Some(std::time::Instant::now());
            }
            let _ = ctrl.paused.send(false);
            ctrl.paused_transfer = None;
        }
    }

    pub(crate) async fn cancel_transfer_from_peer(&self, id: &str, peer: DeviceId) {
        let (found_active, paused) = {
            let mut map = lock(&self.transfers);
            if let Some(ctrl) = map.get_mut(id)
                && (ctrl.peer == peer || ctrl.peer == DeviceId([0; 32]))
            {
                ctrl.cancel.cancel();
                let paused = ctrl.paused_transfer.take();
                if paused.is_some() {
                    map.remove(id);
                }
                (paused.is_none(), paused)
            } else {
                (false, None)
            }
        };
        if !found_active {
            let dir = self.incoming_dir().join(peer.to_string()).join(id);
            let _ = tokio::fs::remove_dir_all(&dir).await;
            if let Some(parent) = dir.parent() {
                let _ = tokio::fs::remove_dir(parent).await;
            }
        }
        if let Some(mut t) = paused {
            t.state = transfer::TransferState::Cancelled;
            self.emit(NodeEvent::Transfer(t));
        }
    }

    pub(crate) fn cancel_queue_or_transfer(self: &Arc<Self>, id: &str) -> Result<bool> {
        self.localsend.resolve_transfer_approval(id, false);
        // The live transfer is cancelled first, so a database error can't
        // leave it running.
        let target = {
            let mut map = lock(&self.transfers);
            if let Some(ctrl) = map.get_mut(id) {
                ctrl.cancel.cancel();
                let peer = ctrl.peer;
                let direction = ctrl.direction;
                let paused = ctrl.paused_transfer.take();
                let running = ctrl.running;
                if paused.is_some() || !running {
                    map.remove(id);
                }
                Some((peer, direction, paused, running))
            } else {
                None
            }
        };
        let removed_queue = match self.store.remove_queue_item(id) {
            Ok(removed) => removed,
            // Only an error when there was nothing live to cancel either.
            Err(e) if target.is_none() => return Err(e),
            Err(e) => {
                tracing::warn!(error = %e, %id, "can't remove a cancelled send from the queue");
                None
            }
        };

        if let Some((ref q_item, ref payload)) = removed_queue {
            transfer::cleanup_staging_id(self, id);
            self.emit(NodeEvent::QueueChanged);
            self.queue_notify.notify_waiters();
            let was_running = target.as_ref().is_some_and(|(_, _, _, running)| *running);
            if !was_running {
                let is_file_item = matches!(
                    payload,
                    crate::QueuePayload::Files { .. }
                        | crate::QueuePayload::Folder { .. }
                        | crate::QueuePayload::HandoffDocument { .. }
                        | crate::QueuePayload::Recording { .. }
                );
                if is_file_item {
                    let (recording, markers, open_on_arrival) = match payload {
                        crate::QueuePayload::Recording { markers, .. } => (true, markers.clone(), false),
                        crate::QueuePayload::HandoffDocument { .. } => (false, Vec::new(), true),
                        _ => (false, Vec::new(), false),
                    };
                    let mut names: Vec<String> = Vec::new();
                    let mut last_folder: Option<String> = None;
                    for spec in &q_item.files {
                        match spec.folder.as_deref().map(|f| f.split('/').next().unwrap_or(f)) {
                            Some(top) if last_folder.as_deref() == Some(top) => {}
                            Some(top) => {
                                names.push(top.to_owned());
                                last_folder = Some(top.to_owned());
                            }
                            None => {
                                names.push(spec.name.clone());
                                last_folder = None;
                            }
                        }
                    }
                    self.emit(NodeEvent::Transfer(transfer::Transfer {
                        id: q_item.id.clone(),
                        device: q_item.peer,
                        direction: transfer::Direction::Outgoing,
                        names,
                        files: q_item.files_total as usize,
                        total: q_item.bytes_total,
                        done: q_item.bytes_done,
                        state: transfer::TransferState::Cancelled,
                        recording,
                        markers,
                        open_on_arrival,
                    }));
                }
            }
        }

        if let Some((peer, direction, paused, _running)) = target {
            let was_paused = paused.is_some();
            if let Some(mut t) = paused {
                t.state = transfer::TransferState::Cancelled;
                self.emit(NodeEvent::Transfer(t));
            }
            if peer != DeviceId([0; 32]) {
                let shared = self.clone();
                let id_owned = id.to_owned();
                self.runtime.spawn(async move {
                    if was_paused && direction == transfer::Direction::Incoming {
                        let dir = shared.incoming_dir().join(peer.to_string()).join(&id_owned);
                        let _ = tokio::fs::remove_dir_all(&dir).await;
                        if let Some(parent) = dir.parent() {
                            let _ = tokio::fs::remove_dir(parent).await;
                        }
                    }
                    if let Some(session) = shared.session(&peer)
                        && let Ok(env) = Envelope::new(
                            types::FILES_CANCEL,
                            &g7link_protocol::messages::FilesControl { id: id_owned },
                        )
                    {
                        let _ = session.send(env).await;
                    }
                });
            }
            return Ok(true);
        }

        Ok(removed_queue.is_some())
    }

    pub fn unregister_transfer(&self, id: &str) {
        lock(&self.transfers).remove(id);
    }
}
