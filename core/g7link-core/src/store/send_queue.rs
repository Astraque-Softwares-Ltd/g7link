// SPDX-License-Identifier: MPL-2.0
//! The persistent outgoing send queue.

use std::{collections::BTreeSet, path::Path};

use g7link_protocol::DeviceId;
use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use super::queue_seal::{QueueSeal, SEALED_PREFIX};
use super::queue_types::{
    MAX_QUEUE_ACTIVE_BYTES, MAX_QUEUE_ACTIVE_ITEMS, MAX_QUEUE_CLIPBOARD_IMAGE_BYTES, QueueItem, QueueKind,
    QueuePayload, QueueStatus,
};
use crate::{Error, Result};

impl Store {
    /// Removes queued items of `kinds` whatever their state, for clearing
    /// what the user asked to forget. Returns how many went.
    pub fn remove_queue_items_of_kinds(&self, kinds: &[QueueKind]) -> Result<usize> {
        self.with(|c| {
            let mut removed = 0;
            for kind in kinds {
                removed += c.execute("DELETE FROM send_queue WHERE kind = ?1", [kind.as_str()])?;
            }
            if removed > 0 {
                let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            }
            Ok(removed)
        })
    }

    /// Whether a queue item is still there: it may have been cleared while it was being sent.
    pub fn has_queue_item(&self, id: &str) -> bool {
        self.with(|c| {
            c.query_row("SELECT 1 FROM send_queue WHERE id = ?1", [id], |_| Ok(()))
                .optional()
                .map(|r| r.is_some())
        })
        .unwrap_or(false)
    }

    // ---- Persistent Outgoing Send Queue ----

    /// On node startup, resets any items left in `'sending'` state back to `'waiting'`
    /// (`next_retry_ms = 0`) so they resume cleanly when the peer reconnects.
    pub fn reset_interrupted_sending(&self) -> Result<usize> {
        self.with(|c| {
            c.execute(
                "UPDATE send_queue
                 SET status = 'waiting', next_retry_ms = 0, error_msg = NULL
                 WHERE status = 'sending'",
                [],
            )
        })
    }

    /// Resets `next_retry_ms = 0` on all `'waiting'` queue items for `peer` when the peer disconnects.
    pub fn clear_send_queue_retry_delays(&self, peer: &DeviceId) -> Result<usize> {
        let peer_str = peer.to_string();
        self.with(|c| {
            c.execute(
                "UPDATE send_queue
                 SET next_retry_ms = 0
                 WHERE peer_id = ?1 AND status = 'waiting' AND next_retry_ms != 0",
                [&peer_str],
            )
        })
    }

    /// Reassigns queued outgoing items from `from` to `to` when deduplicating a re-paired device.
    pub fn reassign_send_queue_peer(&self, from: &DeviceId, to: &DeviceId) -> Result<usize> {
        let from_str = from.to_string();
        let to_str = to.to_string();
        self.with(|c| {
            c.execute("UPDATE send_queue SET peer_id = ?1 WHERE peer_id = ?2", params![to_str, from_str])
        })
    }

    /// Enqueues a new outgoing item for `peer` in `send_queue`.
    ///
    /// - Enforces `MAX_QUEUE_ACTIVE_ITEMS` (200), `MAX_QUEUE_ACTIVE_BYTES` (10 GiB), and
    ///   `MAX_QUEUE_CLIPBOARD_IMAGE_BYTES` (50 MiB) across active (`waiting` + `sending`) items,
    ///   returning `Error::QueueFull` if exceeded.
    /// - If `payload` is `Clipboard` or `ClipboardImage` and there is already a `waiting`
    ///   clipboard item for `peer`, replaces it and assigns a new `seq = MAX(seq) + 1` so it
    ///   moves to the end of the queue.
    pub fn enqueue_send_item(
        &self,
        id: &str,
        peer: &DeviceId,
        payload: &QueuePayload,
        payload_blob: Option<&[u8]>,
        now_ms: i64,
    ) -> Result<QueueItem> {
        let kind = payload.kind();
        if kind == QueueKind::ClipboardImage {
            let blob_len = payload_blob.map_or(0, <[u8]>::len);
            if blob_len > MAX_QUEUE_CLIPBOARD_IMAGE_BYTES
                || bytes_from_len(blob_len) > MAX_QUEUE_CLIPBOARD_IMAGE_BYTES as u64
            {
                return Err(Error::QueueFull(
                    "Clipboard image exceeds the 50 MB offline queue limit.".into(),
                ));
            }
        }
        let ttl_ms = kind.ttl_ms();
        let expires_at = now_ms.saturating_add(ttl_ms);
        let (title, detail) = payload.title_and_detail();
        let (bytes_total, files_total) = payload.totals(payload_blob);
        let payload_json = serde_json::to_string(payload).map_err(|e| Error::Internal(e.to_string()))?;
        // Sealed content goes to disk under a plain label: the real title is
        // worked out from the payload when it's read back.
        let sealed_blob;
        let (stored_title, stored_detail, stored_json, stored_blob) = if kind.is_sealed() {
            let (t, d) = payload.stored_title_and_detail();
            sealed_blob = payload_blob.map(|b| self.queue_seal.seal(b)).transpose()?;
            (t, d, self.queue_seal.seal_json(&payload_json)?, sealed_blob.as_deref())
        } else {
            (title.clone(), detail.clone(), payload_json, payload_blob)
        };
        let peer_str = peer.to_string();
        let files = payload.files_vec();

        let conn = self.conn.lock().map_err(|_| Error::Internal("store lock poisoned".into()))?;
        let tx = conn.unchecked_transaction()?;
        let peer_name = lookup_peer_name_conn(&tx, peer);

        if kind.is_clipboard() {
            let existing: Option<(String, i64)> = tx
                .query_row(
                    "SELECT id, seq FROM send_queue
                     WHERE peer_id = ?1 AND status = 'waiting'
                       AND kind IN ('clipboard', 'clipboard_image')
                     ORDER BY seq ASC LIMIT 1",
                    [&peer_str],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((old_id, _old_seq)) = existing {
                tx.execute(
                    "DELETE FROM send_queue
                     WHERE peer_id = ?1 AND status = 'waiting'
                       AND kind IN ('clipboard', 'clipboard_image')
                       AND id != ?2",
                    params![peer_str, old_id],
                )?;
                if kind == QueueKind::ClipboardImage {
                    let active_file_bytes: i64 = tx.query_row(
                        "SELECT COALESCE(SUM(bytes_total), 0) FROM send_queue
                         WHERE status IN ('waiting', 'sending')
                           AND kind IN ('files', 'folder', 'handoff_document', 'recording', 'clipboard_image')
                           AND id != ?1",
                        [&old_id],
                        |r| r.get(0),
                    )?;
                    let current_bytes = u64::try_from(active_file_bytes.max(0)).unwrap_or(u64::MAX);
                    if current_bytes.saturating_add(bytes_total) > MAX_QUEUE_ACTIVE_BYTES {
                        return Err(Error::QueueFull("Queue is full (10 GB of files waiting).".into()));
                    }
                }
                let new_seq: i64 =
                    tx.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM send_queue", [], |r| r.get(0))?;
                tx.execute(
                    "UPDATE send_queue
                     SET id = ?1, seq = ?2, kind = ?3, created_at = ?4, expires_at = ?5,
                         next_retry_ms = 0, attempts = 0, title = ?6, detail = ?7,
                         payload_json = ?8, payload_blob = ?9,
                         bytes_total = ?10, bytes_done = 0, files_total = 0, files_done = 0,
                         error_msg = NULL
                     WHERE id = ?11",
                    params![
                        id,
                        new_seq,
                        kind.as_str(),
                        now_ms,
                        expires_at,
                        stored_title,
                        stored_detail,
                        stored_json,
                        stored_blob,
                        bytes_total as i64,
                        old_id
                    ],
                )?;
                tx.commit()?;
                return Ok(QueueItem {
                    id: id.to_owned(),
                    seq: new_seq,
                    peer: *peer,
                    peer_name,
                    kind,
                    status: QueueStatus::Waiting,
                    created_at: now_ms,
                    expires_at,
                    attempts: 0,
                    title,
                    detail,
                    bytes_total,
                    bytes_done: 0,
                    files_total: 0,
                    files_done: 0,
                    files: Vec::new(),
                });
            }
        }

        let active_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM send_queue WHERE status IN ('waiting', 'sending')",
            [],
            |r| r.get(0),
        )?;
        if usize::try_from(active_count.max(0)).unwrap_or(usize::MAX) >= MAX_QUEUE_ACTIVE_ITEMS {
            return Err(Error::QueueFull(format!(
                "Queue is full ({MAX_QUEUE_ACTIVE_ITEMS} items waiting). Send or clear existing queued items first."
            )));
        }

        if kind.is_file_based() || kind == QueueKind::ClipboardImage {
            let active_file_bytes: i64 = tx.query_row(
                "SELECT COALESCE(SUM(bytes_total), 0) FROM send_queue
                 WHERE status IN ('waiting', 'sending')
                   AND kind IN ('files', 'folder', 'handoff_document', 'recording', 'clipboard_image')",
                [],
                |r| r.get(0),
            )?;
            let current_bytes = u64::try_from(active_file_bytes.max(0)).unwrap_or(u64::MAX);
            if current_bytes.saturating_add(bytes_total) > MAX_QUEUE_ACTIVE_BYTES {
                return Err(Error::QueueFull("Queue is full (10 GB of files waiting).".into()));
            }
        }

        let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM send_queue", [], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO send_queue (
                id, seq, peer_id, kind, status, created_at, expires_at, next_retry_ms, attempts,
                title, detail, payload_json, payload_blob, bytes_total, bytes_done, files_total, files_done, error_msg
            ) VALUES (?1, ?2, ?3, ?4, 'waiting', ?5, ?6, 0, 0, ?7, ?8, ?9, ?10, ?11, 0, ?12, 0, NULL)",
            params![
                id,
                seq,
                peer_str,
                kind.as_str(),
                now_ms,
                expires_at,
                stored_title,
                stored_detail,
                stored_json,
                stored_blob,
                bytes_total as i64,
                i64::from(files_total),
            ],
        )?;
        tx.commit()?;

        Ok(QueueItem {
            id: id.to_owned(),
            seq,
            peer: *peer,
            peer_name,
            kind,
            status: QueueStatus::Waiting,
            created_at: now_ms,
            expires_at,
            attempts: 0,
            title,
            detail,
            bytes_total,
            bytes_done: 0,
            files_total,
            files_done: 0,
            files,
        })
    }

    /// Marks any `'waiting'` queue items whose `expires_at <= now_ms` as `'expired'`
    /// with the appropriate per-type expiry message and deletes any staged files.
    /// Returns how many items expired.
    pub fn expire_stale_queue_items(&self, now_ms: i64) -> Result<usize> {
        // Staged files stay, as for a failed item, so Retry still has them;
        // clearing finished items removes them.
        let expired: Vec<String> = self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, kind FROM send_queue WHERE status = 'waiting' AND expires_at <= ?1",
            )?;
            let stale: Vec<(String, String)> = stmt
                .query_map([now_ms], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if stale.is_empty() {
                return Ok(Vec::new());
            }
            let tx = c.unchecked_transaction()?;
            let mut out = Vec::with_capacity(stale.len());
            for (id, kind_str) in stale {
                let kind = QueueKind::from_str_opt(&kind_str).unwrap_or(QueueKind::Files);
                // Nothing keeps a clip or link past its deadline, not even for Retry.
                if kind.is_sealed() {
                    if tx.execute("DELETE FROM send_queue WHERE id = ?1", [&id])? > 0 {
                        out.push(id);
                    }
                    continue;
                }
                let msg = kind.expiry_error_message();
                let updated = tx.execute(
                    "UPDATE send_queue
                     SET status = 'expired', next_retry_ms = 0, error_msg = ?2
                     WHERE id = ?1 AND status = 'waiting'",
                    params![id, msg],
                )?;
                if updated > 0 {
                    out.push(id);
                }
            }
            tx.commit()?;
            Ok(out)
        })?;
        Ok(expired.len())
    }

    /// Lists items in `send_queue` (for `peer` when `Some`, or all peers when `None`),
    /// ordered by `seq ASC`.
    pub fn list_send_queue(&self, peer: Option<&DeviceId>) -> Result<Vec<QueueItem>> {
        self.with(|c| {
            let rows: Vec<RawQueueRow> = if let Some(p) = peer {
                let peer_str = p.to_string();
                let mut stmt =
                    c.prepare_cached(&format!("{SELECT_SEND_QUEUE} WHERE peer_id = ?1 ORDER BY seq ASC"))?;
                let mapped = stmt.query_map([&peer_str], raw_queue_row)?;
                mapped.collect::<rusqlite::Result<Vec<_>>>()?
            } else {
                let mut stmt = c.prepare_cached(&format!("{SELECT_SEND_QUEUE} ORDER BY seq ASC"))?;
                let mapped = stmt.query_map([], raw_queue_row)?;
                mapped.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let mut out = Vec::with_capacity(rows.len());
            for raw in rows {
                if let Some((item, _, _, _)) = decode_queue_row(c, &self.queue_seal, raw, false) {
                    out.push(item);
                }
            }
            Ok(out)
        })
    }

    /// Returns whether `peer` has any `'waiting'` or `'sending'` items in `send_queue`.
    pub fn has_active_queue_for_peer(&self, peer: &DeviceId) -> Result<bool> {
        let peer_str = peer.to_string();
        self.with(|c| {
            let count: i64 = c.query_row(
                "SELECT COUNT(*) FROM send_queue WHERE peer_id = ?1 AND status IN ('waiting', 'sending')",
                [&peer_str],
                |r| r.get(0),
            )?;
            Ok(count > 0)
        })
    }

    /// Returns the head-of-line (`seq ASC LIMIT 1`) `'waiting'` item for `peer` along with its
    /// decoded `QueuePayload`, optional `payload_blob`, and `next_retry_ms`.
    pub fn head_waiting_item_for_peer(&self, peer: &DeviceId) -> Result<Option<DecodedQueueRow>> {
        let peer_str = peer.to_string();
        self.with(|c| {
            let raw = c
                .query_row(
                    &format!(
                        "{SELECT_SEND_QUEUE_WITH_BLOB}
                         WHERE peer_id = ?1 AND status = 'waiting'
                         ORDER BY seq ASC LIMIT 1"
                    ),
                    [&peer_str],
                    raw_queue_row_with_blob,
                )
                .optional()?;
            Ok(raw.and_then(|r| decode_queue_row(c, &self.queue_seal, r, true)))
        })
    }

    /// Returns a specific queue item by `id` along with its `QueuePayload`, `payload_blob`, and `next_retry_ms`.
    pub fn get_queue_item(&self, id: &str) -> Result<Option<DecodedQueueRow>> {
        self.with(|c| {
            let raw = c
                .query_row(
                    &format!("{SELECT_SEND_QUEUE_WITH_BLOB} WHERE id = ?1"),
                    [id],
                    raw_queue_row_with_blob,
                )
                .optional()?;
            Ok(raw.and_then(|r| decode_queue_row(c, &self.queue_seal, r, true)))
        })
    }

    /// Distinct peers that currently have at least one `'waiting'` item in `send_queue`.
    pub fn peers_with_waiting_queue(&self) -> Result<Vec<DeviceId>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT DISTINCT peer_id FROM send_queue WHERE status = 'waiting' ORDER BY seq ASC",
            )?;
            let peer_strs: Vec<String> =
                stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(peer_strs.into_iter().filter_map(|s| s.parse::<DeviceId>().ok()).collect())
        })
    }

    /// Computes the earliest wakeup timestamp (`expires_at` across all waiting items, or
    /// `next_retry_ms` across waiting items for `online_peers`), or `None` if no items are waiting.
    pub fn next_queue_wake_ms(&self, online_peers: &[DeviceId]) -> Result<Option<i64>> {
        self.with(|c| {
            let min_expire: Option<i64> = c
                .query_row(
                    "SELECT MIN(expires_at) FROM send_queue WHERE status = 'waiting'",
                    [],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let min_retry: Option<i64> = if online_peers.is_empty() {
                None
            } else {
                let mut stmt = c.prepare_cached(
                    "SELECT peer_id, next_retry_ms FROM send_queue WHERE status = 'waiting' AND next_retry_ms > 0",
                )?;
                let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
                let online_strs: BTreeSet<String> = online_peers.iter().map(ToString::to_string).collect();
                let mut best: Option<i64> = None;
                for row in rows {
                    let (peer_str, retry_ms) = row?;
                    if online_strs.contains(&peer_str) {
                        best = Some(best.map_or(retry_ms, |b| b.min(retry_ms)));
                    }
                }
                best
            };
            Ok(match (min_expire, min_retry) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            })
        })
    }

    /// Transitions a queue item from `'waiting'` to `'sending'`.
    pub fn mark_queue_sending(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            // Only a live item: one that just expired or failed stays that way.
            c.execute(
                "UPDATE send_queue SET status = 'sending', error_msg = NULL
                 WHERE id = ?1 AND status IN ('waiting', 'sending')",
                [id],
            )
            .map(|n| n > 0)
        })
    }

    /// Updates byte and file progress for an in-flight queue item.
    pub fn update_queue_progress(&self, id: &str, bytes_done: u64, files_done: u32) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE send_queue SET bytes_done = ?2, files_done = ?3 WHERE id = ?1",
                params![id, bytes_done as i64, i64::from(files_done)],
            )
            .map(|n| n > 0)
        })
    }

    /// Removes a completed queue item from `send_queue` and returns its decoded `QueuePayload`
    /// after cleaning up any staged files.
    pub fn complete_queue_item(&self, id: &str) -> Result<Option<QueuePayload>> {
        let payload = self.with(|c| {
            let payload_json: Option<String> = c
                .query_row("SELECT payload_json FROM send_queue WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            c.execute("DELETE FROM send_queue WHERE id = ?1", [id])?;
            Ok(payload_json.and_then(|j| self.queue_seal.payload(&j)))
        })?;
        cleanup_staged_payload(self.data_dir.as_deref(), id, payload.as_ref());
        Ok(payload)
    }

    /// Transitions a queue item back to `'waiting'` after a disconnect or transient error,
    /// recording `attempts` and `next_retry_ms`.
    pub fn mark_queue_retry_or_wait(
        &self,
        id: &str,
        attempts: u32,
        next_retry_ms: i64,
        last_error: Option<&str>,
    ) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE send_queue
                 SET status = 'waiting', attempts = ?2, next_retry_ms = ?3, error_msg = ?4
                 WHERE id = ?1 AND status IN ('waiting', 'sending')",
                params![id, i64::from(attempts), next_retry_ms, last_error],
            )
            .map(|n| n > 0)
        })
    }

    /// Marks a queue item as permanently `'failed'` with a human-readable `error` reason.
    pub fn mark_queue_failed(&self, id: &str, error: &str) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE send_queue
                 SET status = 'failed', next_retry_ms = 0, error_msg = ?2
                 WHERE id = ?1",
                params![id, error],
            )
            .map(|n| n > 0)
        })
    }

    /// Resets a `'failed'` or `'expired'` queue item back to `'waiting'` with `attempts = 0`,
    /// `next_retry_ms = 0`, and a fresh `expires_at` window starting at `now_ms`.
    pub fn retry_queue_item(&self, id: &str, now_ms: i64) -> Result<bool> {
        let conn = self.conn.lock().map_err(|_| Error::Internal("store lock poisoned".into()))?;
        let tx = conn.unchecked_transaction()?;
        let row: Option<(String, String, String, i64)> = tx
            .query_row("SELECT peer_id, kind, status, bytes_total FROM send_queue WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        let Some((peer_str, kind_str, status_str, bytes_total_raw)) = row else {
            return Ok(false);
        };
        if status_str != "failed" && status_str != "expired" {
            return Ok(false);
        }
        let kind = QueueKind::from_str_opt(&kind_str).unwrap_or(QueueKind::Files);
        let bytes_total = u64::try_from(bytes_total_raw.max(0)).unwrap_or(0);
        if kind.is_clipboard() {
            tx.execute(
                "DELETE FROM send_queue
                 WHERE peer_id = ?1 AND status = 'waiting'
                   AND kind IN ('clipboard', 'clipboard_image')
                   AND id != ?2",
                params![peer_str, id],
            )?;
        }
        let active_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM send_queue WHERE status IN ('waiting', 'sending')",
            [],
            |r| r.get(0),
        )?;
        if usize::try_from(active_count.max(0)).unwrap_or(usize::MAX) >= MAX_QUEUE_ACTIVE_ITEMS {
            return Err(Error::QueueFull(format!(
                "Queue is full ({MAX_QUEUE_ACTIVE_ITEMS} items waiting). Send or clear existing queued items first."
            )));
        }
        if kind.is_file_based() || kind == QueueKind::ClipboardImage {
            let active_file_bytes: i64 = tx.query_row(
                "SELECT COALESCE(SUM(bytes_total), 0) FROM send_queue
                 WHERE status IN ('waiting', 'sending')
                   AND kind IN ('files', 'folder', 'handoff_document', 'recording', 'clipboard_image')",
                [],
                |r| r.get(0),
            )?;
            let current_bytes = u64::try_from(active_file_bytes.max(0)).unwrap_or(u64::MAX);
            if current_bytes.saturating_add(bytes_total) > MAX_QUEUE_ACTIVE_BYTES {
                return Err(Error::QueueFull(
                    "Queue is full (10 GB of files waiting). Send or clear existing queued items first."
                        .into(),
                ));
            }
        }
        let expires_at = now_ms.saturating_add(kind.ttl_ms());
        let updated = tx.execute(
            "UPDATE send_queue
             SET status = 'waiting', attempts = 0, next_retry_ms = 0,
                 expires_at = ?2, error_msg = NULL, bytes_done = 0, files_done = 0
             WHERE id = ?1",
            params![id, expires_at],
        )?;
        tx.commit()?;
        Ok(updated > 0)
    }

    /// Resets all `'failed'` and `'expired'` items (for `peer` when `Some`, or all peers when `None`)
    /// back to `'waiting'` with fresh TTLs. Returns the count of reset items.
    pub fn retry_all_failed_queue_items(&self, peer: Option<&DeviceId>, now_ms: i64) -> Result<u32> {
        let conn = self.conn.lock().map_err(|_| Error::Internal("store lock poisoned".into()))?;
        let rows: Vec<(String, String, String, i64)> = if let Some(p) = peer {
            let peer_str = p.to_string();
            let mut stmt = conn.prepare_cached(
                "SELECT id, peer_id, kind, bytes_total FROM send_queue
                 WHERE peer_id = ?1 AND status IN ('failed', 'expired')
                 ORDER BY seq ASC",
            )?;
            let mapped = stmt.query_map([&peer_str], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            let mut stmt = conn.prepare_cached(
                "SELECT id, peer_id, kind, bytes_total FROM send_queue
                 WHERE status IN ('failed', 'expired')
                 ORDER BY seq ASC",
            )?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if rows.is_empty() {
            return Ok(0);
        }
        let tx = conn.unchecked_transaction()?;
        let mut count = 0u32;
        for (id, peer_str, kind_str, bytes_total_raw) in rows {
            let kind = QueueKind::from_str_opt(&kind_str).unwrap_or(QueueKind::Files);
            let bytes_total = u64::try_from(bytes_total_raw.max(0)).unwrap_or(0);
            if kind.is_clipboard() {
                tx.execute(
                    "DELETE FROM send_queue
                     WHERE peer_id = ?1 AND status = 'waiting'
                       AND kind IN ('clipboard', 'clipboard_image')
                       AND id != ?2",
                    params![peer_str, id],
                )?;
            }
            let active_count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM send_queue WHERE status IN ('waiting', 'sending')",
                [],
                |r| r.get(0),
            )?;
            if usize::try_from(active_count.max(0)).unwrap_or(usize::MAX) >= MAX_QUEUE_ACTIVE_ITEMS {
                break;
            }
            if kind.is_file_based() || kind == QueueKind::ClipboardImage {
                let active_file_bytes: i64 = tx.query_row(
                    "SELECT COALESCE(SUM(bytes_total), 0) FROM send_queue
                     WHERE status IN ('waiting', 'sending')
                       AND kind IN ('files', 'folder', 'handoff_document', 'recording', 'clipboard_image')",
                    [],
                    |r| r.get(0),
                )?;
                let current_bytes = u64::try_from(active_file_bytes.max(0)).unwrap_or(u64::MAX);
                if current_bytes.saturating_add(bytes_total) > MAX_QUEUE_ACTIVE_BYTES {
                    continue;
                }
            }
            let expires_at = now_ms.saturating_add(kind.ttl_ms());
            let updated = tx.execute(
                "UPDATE send_queue
                 SET status = 'waiting', attempts = 0, next_retry_ms = 0,
                     expires_at = ?2, error_msg = NULL, bytes_done = 0, files_done = 0
                 WHERE id = ?1",
                params![id, expires_at],
            )?;
            count = count.saturating_add(u32::try_from(updated).unwrap_or(0));
        }
        tx.commit()?;
        Ok(count)
    }

    /// Deletes a queue item by `id`, cleans up any staged files, and returns its `(QueueItem, QueuePayload)`.
    pub fn remove_queue_item(&self, id: &str) -> Result<Option<(QueueItem, QueuePayload)>> {
        let removed = self.with(|c| {
            let raw =
                c.query_row(&format!("{SELECT_SEND_QUEUE} WHERE id = ?1"), [id], raw_queue_row).optional()?;
            let Some(raw) = raw else {
                return Ok(None);
            };
            c.execute("DELETE FROM send_queue WHERE id = ?1", [id])?;
            Ok(decode_queue_row(c, &self.queue_seal, raw, false).map(|(item, payload, _, _)| (item, payload)))
        })?;
        if let Some((_, ref payload)) = removed {
            cleanup_staged_payload(self.data_dir.as_deref(), id, Some(payload));
        } else {
            cleanup_staged_payload(self.data_dir.as_deref(), id, None);
        }
        Ok(removed)
    }

    /// Removes all `'failed'` and `'expired'` items (for `peer` when `Some`, or all peers when `None`),
    /// cleans up their staged files, and returns their `(id, payload)` pairs.
    pub fn clear_finished_queue_items(&self, peer: Option<&DeviceId>) -> Result<Vec<(String, QueuePayload)>> {
        let removed: Vec<(String, QueuePayload)> = self.with(|c| {
            let rows: Vec<(String, String)> = if let Some(p) = peer {
                let peer_str = p.to_string();
                let mut stmt = c.prepare_cached(
                    "SELECT id, payload_json FROM send_queue
                     WHERE peer_id = ?1 AND status IN ('failed', 'expired')",
                )?;
                let mapped = stmt.query_map([&peer_str], |r| Ok((r.get(0)?, r.get(1)?)))?;
                mapped.collect::<rusqlite::Result<Vec<_>>>()?
            } else {
                let mut stmt = c.prepare_cached(
                    "SELECT id, payload_json FROM send_queue
                     WHERE status IN ('failed', 'expired')",
                )?;
                let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                mapped.collect::<rusqlite::Result<Vec<_>>>()?
            };
            if rows.is_empty() {
                return Ok(Vec::new());
            }
            if let Some(p) = peer {
                c.execute(
                    "DELETE FROM send_queue WHERE peer_id = ?1 AND status IN ('failed', 'expired')",
                    [p.to_string()],
                )?;
            } else {
                c.execute("DELETE FROM send_queue WHERE status IN ('failed', 'expired')", [])?;
            }
            Ok(rows
                .into_iter()
                .filter_map(|(id, json)| self.queue_seal.payload(&json).map(|p| (id, p)))
                .collect())
        })?;
        for (id, payload) in &removed {
            cleanup_staged_payload(self.data_dir.as_deref(), id, Some(payload));
        }
        Ok(removed)
    }
}

const fn bytes_from_len(len: usize) -> u64 {
    len as u64
}

pub(super) fn cleanup_staged_payload(data_dir: Option<&Path>, id: &str, payload: Option<&QueuePayload>) {
    // Staged copies live in `<data_dir>/queue_staging/<id>/` and nowhere else,
    // so nothing outside it is deleted, whatever a (damaged) row says.
    let Some(dir) = data_dir else { return };
    if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\']) {
        return;
    }
    let stage = dir.join("queue_staging").join(id);
    let _ = std::fs::remove_dir_all(&stage);
    if let Some(p) = payload {
        for spec in p.files_vec() {
            let inside = spec.path.starts_with(&stage)
                && !spec.path.components().any(|c| matches!(c, std::path::Component::ParentDir));
            if spec.staged && inside {
                let _ = std::fs::remove_file(&spec.path);
            }
        }
    }
}

const SELECT_SEND_QUEUE: &str = "SELECT id, seq, peer_id, kind, status, created_at, expires_at, \
     next_retry_ms, attempts, title, detail, payload_json, bytes_total, bytes_done, \
     files_total, files_done, error_msg FROM send_queue";

const SELECT_SEND_QUEUE_WITH_BLOB: &str = "SELECT id, seq, peer_id, kind, status, created_at, expires_at, \
     next_retry_ms, attempts, title, detail, payload_json, bytes_total, bytes_done, \
     files_total, files_done, error_msg, payload_blob FROM send_queue";

struct RawQueueRow {
    id: String,
    seq: i64,
    peer_str: String,
    kind_str: String,
    status_str: String,
    created_at: i64,
    expires_at: i64,
    next_retry_ms: i64,
    attempts: i64,
    title: String,
    detail: String,
    payload_json: String,
    bytes_total: i64,
    bytes_done: i64,
    files_total: i64,
    files_done: i64,
    error_msg: Option<String>,
    payload_blob: Option<Vec<u8>>,
}

fn raw_queue_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawQueueRow> {
    Ok(RawQueueRow {
        id: row.get(0)?,
        seq: row.get(1)?,
        peer_str: row.get(2)?,
        kind_str: row.get(3)?,
        status_str: row.get(4)?,
        created_at: row.get(5)?,
        expires_at: row.get(6)?,
        next_retry_ms: row.get(7)?,
        attempts: row.get(8)?,
        title: row.get(9)?,
        detail: row.get(10)?,
        payload_json: row.get(11)?,
        bytes_total: row.get(12)?,
        bytes_done: row.get(13)?,
        files_total: row.get(14)?,
        files_done: row.get(15)?,
        error_msg: row.get(16)?,
        payload_blob: None,
    })
}

fn raw_queue_row_with_blob(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawQueueRow> {
    let mut r = raw_queue_row(row)?;
    r.payload_blob = row.get(17)?;
    Ok(r)
}

fn lookup_peer_name_conn(c: &Connection, peer: &DeviceId) -> String {
    c.query_row("SELECT name FROM peers WHERE id = ?1", [peer.as_bytes().as_slice()], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .filter(|s| !s.trim().is_empty())
    .unwrap_or_else(|| peer.short().to_owned())
}

/// Decoded row from `send_queue`: `(item, payload, payload_blob, next_retry_ms)`.
pub type DecodedQueueRow = (QueueItem, QueuePayload, Option<Vec<u8>>, i64);

fn decode_queue_row(
    c: &Connection,
    seal: &QueueSeal,
    mut raw: RawQueueRow,
    include_blob: bool,
) -> Option<DecodedQueueRow> {
    // A row this version can't read is left out of the queue; say so, so it
    // doesn't just vanish.
    let decoded = raw.peer_str.parse::<DeviceId>().ok().zip(seal.payload(&raw.payload_json));
    let Some((peer, payload)) = decoded else {
        tracing::warn!(id = %raw.id, "can't read a queued send; leaving it out of the queue");
        return None;
    };
    let kind = QueueKind::from_str_opt(&raw.kind_str).unwrap_or_else(|| payload.kind());
    if raw.payload_json.starts_with(SEALED_PREFIX) {
        (raw.title, raw.detail) = payload.title_and_detail();
        if include_blob && let Some(sealed) = raw.payload_blob.take() {
            let Some(blob) = seal.open(&sealed) else {
                tracing::warn!(id = %raw.id, "can't open a queued image; leaving it out of the queue");
                return None;
            };
            raw.payload_blob = Some(blob);
        }
    }
    let status = match raw.status_str.as_str() {
        "sending" => QueueStatus::Sending,
        "failed" => QueueStatus::Failed { error: raw.error_msg.unwrap_or_else(|| "Failed to send".into()) },
        "expired" => QueueStatus::Expired {
            error: raw.error_msg.unwrap_or_else(|| kind.expiry_error_message().into()),
        },
        _ => QueueStatus::Waiting,
    };
    let peer_name = lookup_peer_name_conn(c, &peer);
    let files = payload.files_vec();
    let item = QueueItem {
        id: raw.id,
        seq: raw.seq,
        peer,
        peer_name,
        kind,
        status,
        created_at: raw.created_at,
        expires_at: raw.expires_at,
        attempts: u32::try_from(raw.attempts.max(0)).unwrap_or(0),
        title: raw.title,
        detail: raw.detail,
        bytes_total: u64::try_from(raw.bytes_total.max(0)).unwrap_or(0),
        bytes_done: u64::try_from(raw.bytes_done.max(0)).unwrap_or(0),
        files_total: u32::try_from(raw.files_total.max(0)).unwrap_or(0),
        files_done: u32::try_from(raw.files_done.max(0)).unwrap_or(0),
        files,
    };
    let blob = if include_blob { raw.payload_blob } else { None };
    Some((item, payload, blob, raw.next_retry_ms))
}
