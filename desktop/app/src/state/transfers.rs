// SPDX-License-Identifier: GPL-3.0-or-later
//! File transfers, and what waits for a device that's away.

use std::time::Instant;

use g7link_core::{Transfer, TransferState};

use super::{AppState, Changes, MAX_FINISHED_TRANSFERS, TransferView};

impl AppState {
    /// Replaces the outbound send queue snapshot from the core.
    pub fn set_send_queue(&mut self, items: Vec<g7link_core::QueueItem>) -> Changes {
        self.send_queue = items;
        Changes::QUEUE | Changes::TRANSFERS
    }

    /// Adds or updates a transfer, keeping a smoothed speed.
    pub fn update_transfer(&mut self, transfer: Transfer, now: Instant) -> Changes {
        let mut queue_updated = false;
        if let Some(q) = self.send_queue.iter_mut().find(|q| q.id == transfer.id) {
            q.bytes_done = transfer.done;
            if transfer.total > 0 {
                q.bytes_total = transfer.total;
            }
            queue_updated = true;
        }
        match self.transfers.iter_mut().find(|t| t.transfer.id == transfer.id) {
            Some(view) => {
                let running = transfer.state == TransferState::Running;
                let was_running = view.transfer.state == TransferState::Running;
                if !running || !was_running {
                    // State transition (e.g. Preparing/Waiting -> Running or Running -> Waiting):
                    // reset rate and anchor timestamp to current `done` baseline.
                    view.rate = 0.0;
                    view.sampled = now;
                    view.transfer = transfer;
                } else if transfer.done < view.transfer.done {
                    // Retry rolled back un-acknowledged buffered bytes after a disconnect.
                    view.rate = 0.0;
                    view.sampled = now;
                    view.transfer = transfer;
                } else if transfer.done > view.transfer.done {
                    let elapsed = now.saturating_duration_since(view.sampled).as_secs_f64();
                    if elapsed >= 0.15 {
                        // Cap single-window instantaneous rate to 500 MB/s so initial QUIC
                        // socket buffer fills cannot display multi-GB/s spikes.
                        let raw_instant = (transfer.done - view.transfer.done) as f64 / elapsed;
                        let instant = raw_instant.min(500.0 * 1024.0 * 1024.0);
                        view.rate =
                            if view.rate == 0.0 { instant } else { view.rate * 0.72 + instant * 0.28 };
                        view.sampled = now;
                        view.transfer = transfer;
                    } else {
                        // Keep `view.sampled` and `view.transfer.done` anchored until at least
                        // 150ms have elapsed so bytes accumulate over a meaningful window.
                        let baseline_done = view.transfer.done;
                        view.transfer = transfer;
                        view.transfer.done = baseline_done;
                    }
                } else {
                    // Duplicate or metadata-only update while running: if stalled > 2.5s, decay rate.
                    let elapsed = now.saturating_duration_since(view.sampled).as_secs_f64();
                    if elapsed > 2.5 {
                        view.rate = 0.0;
                    }
                    view.transfer = transfer;
                }
            }
            // Unpairing cancels a phone's transfers after removing their rows.
            None if transfer.state == TransferState::Cancelled => return Changes::NONE,
            None => self.transfers.insert(0, TransferView { transfer, rate: 0.0, sampled: now }),
        }
        // Keep every unfinished transfer and the latest finished ones.
        let mut finished = 0;
        self.transfers.retain(|t| {
            if !t.transfer.state.is_finished() {
                return true;
            }
            finished += 1;
            finished <= MAX_FINISHED_TRANSFERS
        });
        if queue_updated { Changes::TRANSFERS | Changes::QUEUE } else { Changes::TRANSFERS }
    }

    /// Forgets a transfer, finished or not.
    pub fn forget_transfer(&mut self, id: &str) -> Changes {
        let before = self.transfers.len();
        self.transfers.retain(|t| t.transfer.id != id);
        if self.transfers.len() == before { Changes::NONE } else { Changes::TRANSFERS }
    }

    /// Forgets finished transfers.
    pub fn clear_finished_transfers(&mut self) -> Changes {
        let before = self.transfers.len();
        self.transfers.retain(|t| !t.transfer.state.is_finished());
        if self.transfers.len() == before { Changes::NONE } else { Changes::TRANSFERS }
    }

    /// Clears finished transfer records from in-memory state.
    pub fn clear_transfer_history(&mut self) -> Changes {
        self.clear_finished_transfers()
    }
}
