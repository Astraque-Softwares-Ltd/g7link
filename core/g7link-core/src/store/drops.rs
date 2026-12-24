// SPDX-License-Identifier: MPL-2.0
//! When a paired device was offline, and why (`crate::why`).

use g7link_protocol::DeviceId;
use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use crate::Result;

/// Drops kept per device, and for how long.
pub(crate) const MAX_DROPS_PER_PEER: u32 = 50;
pub(crate) const DROP_MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

/// A time a paired device was offline, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DropRow {
    pub id: i64,
    pub peer: DeviceId,
    /// Unix seconds.
    pub started: i64,
    /// `None` while it is still offline.
    pub ended: Option<i64>,
    /// `None` for a code this build doesn't know.
    pub cause: Option<crate::Cause>,
}

const SELECT_DROP: &str = "SELECT id, peer, started, ended, cause FROM drops";

fn row_to_drop(r: &rusqlite::Row<'_>) -> rusqlite::Result<DropRow> {
    let peer: Vec<u8> = r.get(1)?;
    let peer: [u8; 32] = peer
        .try_into()
        .map_err(|_| rusqlite::Error::InvalidColumnType(1, "peer".into(), rusqlite::types::Type::Blob))?;
    let cause: String = r.get(4)?;
    Ok(DropRow {
        id: r.get(0)?,
        peer: DeviceId(peer),
        started: r.get(2)?,
        ended: r.get(3)?,
        cause: crate::Cause::from_wire(&cause),
    })
}

/// Removes drops that began over 30 days before `now`, and all but the newest
/// 50 of each device.
fn prune_drop_rows(c: &Connection, now: i64) -> rusqlite::Result<usize> {
    let old = c.execute("DELETE FROM drops WHERE started < ?1", [now.saturating_sub(DROP_MAX_AGE_SECS)])?;
    let extra = c.execute(
        "DELETE FROM drops WHERE id IN (
             SELECT id FROM (
                 SELECT id, ROW_NUMBER() OVER (PARTITION BY peer ORDER BY started DESC, id DESC) AS n
                 FROM drops
             ) WHERE n > ?1
         )",
        [MAX_DROPS_PER_PEER],
    )?;
    Ok(old + extra)
}

impl Store {
    // ---- Drops: when a paired device was offline, and why (`crate::why`) ----

    /// Keeps that `peer` is offline since `started`. A device has one open
    /// drop at most: with one open already, that one stays and is returned.
    pub(crate) fn open_drop(
        &self,
        peer: &DeviceId,
        started: i64,
        cause: crate::Cause,
        now: i64,
    ) -> Result<i64> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let open: Option<i64> = tx
                .query_row(
                    "SELECT id FROM drops WHERE peer = ?1 AND ended IS NULL ORDER BY started DESC LIMIT 1",
                    [peer.as_bytes().as_slice()],
                    |r| r.get(0),
                )
                .optional()?;
            let id = match open {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO drops (peer, started, cause) VALUES (?1, ?2, ?3)",
                        params![peer.as_bytes().as_slice(), started, cause.wire()],
                    )?;
                    let id = tx.last_insert_rowid();
                    prune_drop_rows(&tx, now)?;
                    id
                }
            };
            tx.commit()?;
            Ok(id)
        })
    }

    /// Ends `peer`'s open drop at `ended`, and returns it as it then is.
    pub(crate) fn close_drop(&self, peer: &DeviceId, ended: i64) -> Result<Option<DropRow>> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let open: Option<DropRow> = tx
                .query_row(
                    &format!("{SELECT_DROP} WHERE peer = ?1 AND ended IS NULL ORDER BY started DESC LIMIT 1"),
                    [peer.as_bytes().as_slice()],
                    row_to_drop,
                )
                .optional()?;
            let Some(mut row) = open else { return Ok(None) };
            // A clock set back mustn't end a drop before it began.
            let ended = ended.max(row.started);
            tx.execute(
                "UPDATE drops SET ended = ?2 WHERE peer = ?1 AND ended IS NULL",
                params![peer.as_bytes().as_slice(), ended],
            )?;
            tx.commit()?;
            row.ended = Some(ended);
            Ok(Some(row))
        })
    }

    /// Opens `peer`'s drop `id` again: the device was back too briefly to
    /// count. Not while another drop of its is open. Returns whether it did.
    pub(crate) fn reopen_drop(&self, peer: &DeviceId, id: i64) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE drops SET ended = NULL
                 WHERE id = ?2 AND peer = ?1
                   AND NOT EXISTS (SELECT 1 FROM drops WHERE peer = ?1 AND ended IS NULL)",
                params![peer.as_bytes().as_slice(), id],
            )? > 0)
        })
    }

    /// Changes the cause of drop `id`. Returns whether there was such a drop.
    pub(crate) fn set_drop_cause(&self, id: i64, cause: crate::Cause) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute("UPDATE drops SET cause = ?2 WHERE id = ?1", params![id, cause.wire()])? > 0)
        })
    }

    /// `peer`'s drop `id`, if it ended at `since` or later.
    pub(crate) fn drop_closed_since(&self, peer: &DeviceId, id: i64, since: i64) -> Result<Option<DropRow>> {
        self.with(|c| {
            c.query_row(
                &format!("{SELECT_DROP} WHERE peer = ?1 AND id = ?2 AND ended >= ?3"),
                params![peer.as_bytes().as_slice(), id, since],
                row_to_drop,
            )
            .optional()
        })
    }

    /// Adds a drop that is over, unless one of `peer`'s drops overlaps it.
    /// Returns whether it was added.
    pub(crate) fn insert_closed_drop(
        &self,
        peer: &DeviceId,
        started: i64,
        ended: i64,
        cause: crate::Cause,
        now: i64,
    ) -> Result<bool> {
        if ended < started {
            return Ok(false);
        }
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let added = tx.execute(
                "INSERT INTO drops (peer, started, ended, cause)
                 SELECT ?1, ?2, ?3, ?4
                 WHERE NOT EXISTS (
                     SELECT 1 FROM drops
                     WHERE peer = ?1 AND started <= ?3 AND (ended IS NULL OR ended >= ?2)
                 )",
                params![peer.as_bytes().as_slice(), started, ended, cause.wire()],
            )? > 0;
            if added {
                prune_drop_rows(&tx, now)?;
            }
            tx.commit()?;
            Ok(added)
        })
    }

    /// The newest drops, of `peer` or of every device; 50 at most.
    pub(crate) fn recent_drops(&self, peer: Option<&DeviceId>, limit: u32) -> Result<Vec<DropRow>> {
        let limit = limit.min(MAX_DROPS_PER_PEER);
        self.with(|c| match peer {
            Some(peer) => {
                let mut stmt = c.prepare_cached(&format!(
                    "{SELECT_DROP} WHERE peer = ?1 ORDER BY started DESC, id DESC LIMIT ?2"
                ))?;
                stmt.query_map(params![peer.as_bytes().as_slice(), limit], row_to_drop)?.collect()
            }
            None => {
                let mut stmt =
                    c.prepare_cached(&format!("{SELECT_DROP} ORDER BY started DESC, id DESC LIMIT ?1"))?;
                stmt.query_map([limit], row_to_drop)?.collect()
            }
        })
    }

    /// Removes drops past their age or count. Returns how many went.
    pub(crate) fn prune_drops(&self, now: i64) -> Result<usize> {
        self.with(|c| prune_drop_rows(c, now))
    }
}
