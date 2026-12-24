// SPDX-License-Identifier: MPL-2.0
//! Paired devices: what is stored of each, its toggles and its marks.

use std::{
    collections::{BTreeSet, HashMap},
    net::SocketAddr,
    sync::Arc,
};

use g7link_protocol::{
    DeviceId,
    ble::LINK_SECRET_LEN,
    messages::{DeviceInfo, DeviceKind, PcWakeInfo, PowerLevel, ScreenShape},
};
use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use super::queue_types::QueuePayload;
use super::send_queue::cleanup_staged_payload;
use crate::{
    Error, Result,
    reach::{PeerAddress, PeerReach},
};

/// A paired device as stored on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerRecord {
    pub id: DeviceId,
    pub info: DeviceInfo,
    pub paired_at: i64,
    pub last_seen: Option<i64>,
    pub last_addrs: Vec<SocketAddr>,
    /// Capabilities from the device's last `hello`.
    pub caps: BTreeSet<String>,
    pub power: PowerLevel,
    /// Wake-on-LAN addresses from a paired PC's last `pc.wake_info`.
    pub wake_info: Option<PcWakeInfo>,
    /// What the device said in its last `device.reach`.
    pub reach: Option<PeerReach>,
    /// The address the user typed for the device.
    pub manual_addr: Option<PeerAddress>,
}

impl Store {
    /// Adds or replaces a paired device.
    pub fn upsert_peer(&self, id: &DeviceId, info: &DeviceInfo, paired_at: i64) -> Result<()> {
        self.upsert_peer_skipping(id, info, paired_at, &[])
    }

    /// Adds or replaces a paired device, leaving any peer in `skip_ids` (such as
    /// currently online peers) untouched during duplicate-install cleanup.
    pub fn upsert_peer_skipping(
        &self,
        id: &DeviceId,
        info: &DeviceInfo,
        paired_at: i64,
        skip_ids: &[DeviceId],
    ) -> Result<()> {
        let screen = encode_screen(info.screen.as_ref());
        self.with(|c| {
            c.execute(
                "INSERT INTO peers (id, name, kind, os, os_ver, model, accent, paired_at, screen, install_id,
                     maker, distro)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name, kind = excluded.kind, os = excluded.os,
                    os_ver = excluded.os_ver, model = excluded.model,
                    accent = COALESCE(excluded.accent, peers.accent),
                    paired_at = excluded.paired_at,
                    screen = CASE WHEN excluded.screen = '' THEN peers.screen ELSE excluded.screen END,
                    install_id = COALESCE(excluded.install_id, peers.install_id),
                    maker = excluded.maker, distro = excluded.distro",
                params![
                    id.as_bytes().as_slice(),
                    info.name,
                    kind_to_str(info.kind),
                    info.os,
                    info.os_ver,
                    info.model,
                    info.accent.map(i64::from),
                    paired_at,
                    screen,
                    valid_install_id(info),
                    listed_maker(info.maker.clone()),
                    listed_distro(info.distro.clone()),
                ],
            )?;
            cleanup_peers(c, Some(id), skip_ids)?;
            // A stale copy of this device may be gone, toggles and all.
            self.toggle_cache().clear();
            Ok(())
        })
    }

    /// Reassigns timeline entries from `from` to `to` when deduplicating a
    /// re-paired physical device.
    pub fn reassign_timeline(&self, from: &DeviceId, to: &DeviceId) -> Result<usize> {
        self.with(|c| {
            c.execute(
                "UPDATE timeline SET device_id = ?1 WHERE device_id = ?2",
                params![to.as_bytes().as_slice(), from.as_bytes().as_slice()],
            )
        })
    }

    /// Updates the stored description of a device (e.g. after a rename).
    ///
    /// Never its install ID: that is recorded only when the user pairs the
    /// device, so a paired device can't later claim to be another one and
    /// take over its pairing and history.
    pub fn update_info(&self, id: &DeviceId, info: &DeviceInfo) -> Result<()> {
        let screen = encode_screen(info.screen.as_ref());
        // The device and its timeline name change together.
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "UPDATE peers SET name = ?2, kind = ?3, os = ?4, os_ver = ?5, model = ?6,
                    accent = COALESCE(?7, accent),
                    screen = CASE WHEN ?8 = '' THEN screen ELSE ?8 END,
                    maker = ?9, distro = ?10
                 WHERE id = ?1",
                params![
                    id.as_bytes().as_slice(),
                    info.name,
                    kind_to_str(info.kind),
                    info.os,
                    info.os_ver,
                    info.model,
                    info.accent.map(i64::from),
                    screen,
                    listed_maker(info.maker.clone()),
                    listed_distro(info.distro.clone()),
                ],
            )?;
            tx.execute(
                "UPDATE timeline SET device_name = ?2 WHERE device_id = ?1 AND device_name IS NOT ?2",
                params![id.as_bytes().as_slice(), info.name],
            )?;
            tx.commit()
        })
    }

    /// Records a successful connection and the peer's current direct addresses.
    pub fn record_seen(&self, id: &DeviceId, at: i64, addrs: &[SocketAddr]) -> Result<()> {
        let addrs: Vec<String> = addrs.iter().map(ToString::to_string).collect();
        self.with(|c| {
            c.execute(
                "UPDATE peers SET last_seen = ?2, last_addrs = ?3 WHERE id = ?1",
                params![id.as_bytes().as_slice(), at, addrs.join(",")],
            )
            .map(drop)
        })
    }

    /// Records the capabilities and power level a device last announced.
    /// `None` keeps the stored value.
    pub fn update_capabilities(
        &self,
        id: &DeviceId,
        caps: Option<&BTreeSet<String>>,
        power: Option<PowerLevel>,
    ) -> Result<()> {
        let caps = caps.map(|c| c.iter().map(String::as_str).collect::<Vec<_>>().join(","));
        self.with(|c| {
            c.execute(
                "UPDATE peers SET caps = coalesce(?2, caps), power = coalesce(?3, power) WHERE id = ?1",
                params![id.as_bytes().as_slice(), caps, power.map(power_to_str)],
            )
            .map(drop)
        })
    }

    /// Records or clears the Wake-on-LAN addresses reported by a paired PC.
    pub fn update_wake_info(&self, id: &DeviceId, info: Option<&PcWakeInfo>) -> Result<()> {
        let encoded = info.map(PcWakeInfo::to_storage_string).unwrap_or_default();
        self.with(|c| {
            c.execute(
                "UPDATE peers SET wake_info = ?2 WHERE id = ?1",
                params![id.as_bytes().as_slice(), encoded],
            )
            .map(drop)
        })
    }

    /// Records what a paired device said in `device.reach`, or forgets it.
    pub fn update_reach(&self, id: &DeviceId, reach: Option<&PeerReach>) -> Result<()> {
        let encoded = reach.map(PeerReach::to_storage_string).unwrap_or_default();
        self.with(|c| {
            c.execute("UPDATE peers SET reach = ?2 WHERE id = ?1", params![id.as_bytes().as_slice(), encoded])
                .map(drop)
        })
    }

    /// Saves the address the user typed for a paired device, or clears it.
    pub fn set_manual_addr(&self, id: &DeviceId, addr: Option<&PeerAddress>) -> Result<()> {
        let encoded = addr.map(ToString::to_string).unwrap_or_default();
        self.with(|c| {
            c.execute(
                "UPDATE peers SET manual_addr = ?2 WHERE id = ?1",
                params![id.as_bytes().as_slice(), encoded],
            )
            .map(drop)
        })
    }

    /// The per-device toggles the user has set. Unset toggles are absent;
    /// callers apply the defaults.
    pub fn toggles(&self, id: &DeviceId) -> Result<HashMap<String, bool>> {
        Ok((*self.cached_toggles(id)?).clone())
    }

    /// One toggle as the user set it, or `None` if they never did.
    pub fn toggle(&self, id: &DeviceId, toggle: &str) -> Result<Option<bool>> {
        Ok(self.cached_toggles(id)?.get(toggle).copied())
    }

    fn cached_toggles(&self, id: &DeviceId) -> Result<Arc<HashMap<String, bool>>> {
        if let Some(toggles) = self.toggle_cache().get(id) {
            return Ok(toggles.clone());
        }
        self.with(|c| {
            let mut stmt = c.prepare_cached("SELECT toggle, enabled FROM peer_toggles WHERE peer = ?1")?;
            let toggles: HashMap<String, bool> = stmt
                .query_map([id.as_bytes().as_slice()], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let toggles = Arc::new(toggles);
            self.toggle_cache().insert(*id, toggles.clone());
            Ok(toggles)
        })
    }

    pub fn set_toggle(&self, id: &DeviceId, toggle: &str, enabled: bool) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO peer_toggles (peer, toggle, enabled) VALUES (?1, ?2, ?3)
                 ON CONFLICT(peer, toggle) DO UPDATE SET enabled = excluded.enabled",
                params![id.as_bytes().as_slice(), toggle, i64::from(enabled)],
            )?;
            self.toggle_cache().remove(id);
            Ok(())
        })
    }

    /// A toggle both devices keep the same and when it was last changed (Unix
    /// ms), or `None` if it wasn't since devices started recording that.
    pub fn stamped_toggle(&self, id: &DeviceId, toggle: &str) -> Result<Option<(bool, i64)>> {
        self.with(|c| {
            c.query_row(
                "SELECT enabled, changed_ms FROM peer_toggles
                 WHERE peer = ?1 AND toggle = ?2 AND changed_ms IS NOT NULL",
                params![id.as_bytes().as_slice(), toggle],
                |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)?)),
            )
            .optional()
        })
    }

    /// Sets a toggle the user changed on this device, stamped `now` or just
    /// after the last change this device knows of if that's later (its clock
    /// was set back, or the other device's clock is ahead), so a change made
    /// after another always wins. Returns the stamp.
    pub fn set_toggle_changed(&self, id: &DeviceId, toggle: &str, enabled: bool, now: i64) -> Result<i64> {
        self.with(|c| {
            let stamp = last_changed_ms(c, id, toggle)?.map_or(now, |last| now.max(last.saturating_add(1)));
            c.execute(
                "INSERT INTO peer_toggles (peer, toggle, enabled, changed_ms) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(peer, toggle) DO UPDATE
                 SET enabled = excluded.enabled, changed_ms = excluded.changed_ms",
                params![id.as_bytes().as_slice(), toggle, i64::from(enabled), stamp],
            )?;
            self.toggle_cache().remove(id);
            Ok(stamp)
        })
    }

    /// Sets a toggle the other device changed at `changed_ms`, unless the one
    /// here changed at the same time or later. Returns whether it was set.
    pub fn set_toggle_if_newer(
        &self,
        id: &DeviceId,
        toggle: &str,
        enabled: bool,
        changed_ms: i64,
    ) -> Result<bool> {
        self.with(|c| {
            let set = c.execute(
                "INSERT INTO peer_toggles (peer, toggle, enabled, changed_ms) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(peer, toggle) DO UPDATE
                 SET enabled = excluded.enabled, changed_ms = excluded.changed_ms
                 WHERE peer_toggles.changed_ms IS NULL OR peer_toggles.changed_ms < excluded.changed_ms",
                params![id.as_bytes().as_slice(), toggle, i64::from(enabled), changed_ms],
            )? > 0;
            if set {
                self.toggle_cache().remove(id);
            }
            Ok(set)
        })
    }

    /// Removes a device. Returns whether it existed.
    /// The device alone; the app unpairs with [`Store::remove_peer_with_queue`].
    #[cfg(test)]
    pub fn remove_peer(&self, id: &DeviceId) -> Result<bool> {
        let peer_str = id.to_string();
        self.with(|c| {
            let _ = c.execute("DELETE FROM chat_messages WHERE peer = ?1", [&peer_str]);
            let _ = c.execute("DELETE FROM chat_threads WHERE peer = ?1", [&peer_str]);
            let removed = c.execute("DELETE FROM peers WHERE id = ?1", [id.as_bytes().as_slice()])? > 0;
            // Its toggles went with it.
            self.toggle_cache().remove(id);
            Ok(removed)
        })
    }

    /// Removes a device and its send queue together, so unpairing never drops
    /// the queue but keeps the device (or the reverse). Returns whether it
    /// existed and the queue items that went with it.
    pub fn remove_peer_with_queue(&self, id: &DeviceId) -> Result<(bool, Vec<(String, QueuePayload)>)> {
        let peer_str = id.to_string();
        let (existed, rows) = self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let rows: Vec<(String, String)> = {
                let mut stmt =
                    tx.prepare_cached("SELECT id, payload_json FROM send_queue WHERE peer_id = ?1")?;
                stmt.query_map([&peer_str], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            tx.execute("DELETE FROM send_queue WHERE peer_id = ?1", [&peer_str])?;
            tx.execute("DELETE FROM chat_messages WHERE peer = ?1", [&peer_str])?;
            tx.execute("DELETE FROM chat_threads WHERE peer = ?1", [&peer_str])?;
            let existed = tx.execute("DELETE FROM peers WHERE id = ?1", [id.as_bytes().as_slice()])? > 0;
            tx.commit()?;
            Ok((existed, rows))
        })?;
        // Its toggles went with it.
        self.toggle_cache().remove(id);
        let dropped: Vec<(String, QueuePayload)> = rows
            .into_iter()
            .filter_map(|(id, json)| self.queue_seal.payload(&json).map(|p| (id, p)))
            .collect();
        // After the commit: files are only removed once nothing refers to them.
        for (id, payload) in &dropped {
            cleanup_staged_payload(self.data_dir.as_deref(), id, Some(payload));
        }
        Ok((existed, dropped))
    }

    /// The Bluetooth link secret shared with `id`, when there is one this
    /// device can still read.
    pub(crate) fn link_secret(&self, id: &DeviceId) -> Result<Option<[u8; LINK_SECRET_LEN]>> {
        let sealed: Option<Vec<u8>> = self.with(|c| {
            c.query_row("SELECT link_secret FROM peers WHERE id = ?1", [id.as_bytes().as_slice()], |r| {
                r.get(0)
            })
            .optional()
            .map(Option::flatten)
        })?;
        Ok(sealed.and_then(|sealed| self.queue_seal.open(&sealed)).and_then(|plain| plain.try_into().ok()))
    }

    /// Keeps `secret` as the Bluetooth link secret shared with `id`. Returns
    /// whether it changed: false when it was kept already or `id` isn't paired.
    pub(crate) fn set_link_secret(&self, id: &DeviceId, secret: &[u8; LINK_SECRET_LEN]) -> Result<bool> {
        if self.link_secret(id)?.as_ref() == Some(secret) {
            return Ok(false);
        }
        let sealed = self.queue_seal.seal(secret)?;
        self.with(|c| {
            Ok(c.execute(
                "UPDATE peers SET link_secret = ?2 WHERE id = ?1",
                params![id.as_bytes().as_slice(), sealed],
            )? > 0)
        })
    }

    pub fn get_peer(&self, id: &DeviceId) -> Result<Option<PeerRecord>> {
        self.with(|c| {
            c.query_row(&format!("{SELECT} WHERE id = ?1"), [id.as_bytes().as_slice()], row_to_peer)
                .optional()
        })
    }

    pub fn is_paired(&self, id: &DeviceId) -> Result<bool> {
        Ok(self.get_peer(id)?.is_some())
    }

    pub fn list_peers(&self) -> Result<Vec<PeerRecord>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!("{SELECT} ORDER BY paired_at"))?;
            stmt.query_map([], row_to_peer)?.collect()
        })
    }

    pub(crate) fn relay_settings(&self) -> Result<crate::relays::RelaySettings> {
        let json: Option<String> = self.with(|c| {
            c.query_row("SELECT value FROM meta WHERE key = 'relay_settings'", [], |r| r.get(0)).optional()
        })?;
        json.map(|json| serde_json::from_str(&json).map_err(|e| Error::Storage(e.to_string())))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(crate) fn save_relay_settings(&self, settings: &crate::relays::RelaySettings) -> Result<()> {
        let json = serde_json::to_string(settings).map_err(|e| Error::Storage(e.to_string()))?;
        self.with(|c| {
            c.execute(
                "INSERT INTO meta (key, value) VALUES ('relay_settings', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [json],
            )?;
            Ok(())
        })
    }
}

const SELECT: &str = "SELECT id, name, kind, os, os_ver, model, accent, paired_at, last_seen, last_addrs, \
     caps, power, wake_info, screen, install_id, reach, manual_addr, maker, distro FROM peers";

/// The device's install ID when it's well formed (others are never stored).
fn valid_install_id(info: &DeviceInfo) -> Option<&str> {
    info.install_id.as_deref().filter(|id| g7link_protocol::messages::is_valid_install_id(id))
}

/// A maker token when it's listed, written or read: one dropped from a later
/// release reads as none.
fn listed_maker(token: Option<String>) -> Option<String> {
    token.filter(|t| g7link_protocol::marks::is_maker(t))
}

/// A distribution token when it's listed, written or read.
fn listed_distro(token: Option<String>) -> Option<String> {
    token.filter(|t| g7link_protocol::marks::is_distro(t))
}

fn encode_screen(screen: Option<&ScreenShape>) -> String {
    screen
        .cloned()
        .and_then(ScreenShape::sanitized)
        .and_then(|s| serde_json::to_string(&s).ok())
        .unwrap_or_default()
}

fn decode_screen(s: &str) -> Option<ScreenShape> {
    if s.is_empty() {
        return None;
    }
    serde_json::from_str::<ScreenShape>(s).ok().and_then(ScreenShape::sanitized)
}

fn row_to_peer(row: &rusqlite::Row<'_>) -> rusqlite::Result<PeerRecord> {
    let id: Vec<u8> = row.get(0)?;
    let id: [u8; 32] = id
        .try_into()
        .map_err(|_| rusqlite::Error::InvalidColumnType(0, "id".into(), rusqlite::types::Type::Blob))?;
    let kind: String = row.get(2)?;
    let accent: Option<i64> = row.get(6)?;
    let addrs: String = row.get(9)?;
    let caps: String = row.get(10)?;
    let power: String = row.get(11)?;
    let wake_info: String = row.get(12)?;
    let screen: String = row.get(13)?;
    let reach: String = row.get(15)?;
    let manual_addr: String = row.get(16)?;
    Ok(PeerRecord {
        id: DeviceId(id),
        info: DeviceInfo {
            name: row.get(1)?,
            kind: kind_from_str(&kind),
            os: row.get(3)?,
            os_ver: row.get(4)?,
            model: row.get(5)?,
            accent: accent.and_then(|a| u32::try_from(a).ok()),
            screen: decode_screen(&screen),
            install_id: row.get(14)?,
            maker: listed_maker(row.get(17)?),
            distro: listed_distro(row.get(18)?),
        },
        paired_at: row.get(7)?,
        last_seen: row.get(8)?,
        // Skip entries that no longer parse instead of failing the whole read.
        last_addrs: addrs.split(',').filter_map(|a| a.parse().ok()).collect(),
        caps: caps.split(',').filter(|c| !c.is_empty()).map(str::to_owned).collect(),
        power: power_from_str(&power),
        wake_info: PcWakeInfo::from_storage_str(&wake_info),
        // Unreadable text is no value, not a failed read.
        reach: PeerReach::from_storage_str(&reach),
        manual_addr: PeerAddress::parse(&manual_addr),
    })
}

fn power_to_str(power: PowerLevel) -> &'static str {
    match power {
        PowerLevel::Basic | PowerLevel::Unknown => "basic",
        PowerLevel::Assist => "assist",
        PowerLevel::Elevated => "elevated",
        PowerLevel::NotApplicable => "n/a",
    }
}

fn power_from_str(power: &str) -> PowerLevel {
    match power {
        "assist" => PowerLevel::Assist,
        "elevated" => PowerLevel::Elevated,
        "n/a" => PowerLevel::NotApplicable,
        _ => PowerLevel::Basic,
    }
}

fn kind_to_str(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Phone => "phone",
        DeviceKind::Tablet => "tablet",
        DeviceKind::Desktop => "desktop",
        DeviceKind::Laptop => "laptop",
        DeviceKind::Unknown => "unknown",
    }
}

fn kind_from_str(kind: &str) -> DeviceKind {
    match kind {
        "phone" => DeviceKind::Phone,
        "tablet" => DeviceKind::Tablet,
        "desktop" => DeviceKind::Desktop,
        "laptop" => DeviceKind::Laptop,
        _ => DeviceKind::Unknown,
    }
}

fn last_changed_ms(conn: &Connection, id: &DeviceId, toggle: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT changed_ms FROM peer_toggles WHERE peer = ?1 AND toggle = ?2",
        params![id.as_bytes().as_slice(), toggle],
        |r| r.get::<_, Option<i64>>(0),
    )
    .optional()
    .map(Option::flatten)
}

/// Merges entries for the same physical device paired again after a reinstall (which
/// creates a new identity), keeping timeline history under the current entry.
///
/// Devices count as the same only when they report the same install ID. Name and model
/// never do: two family phones of the same model often share a default name, and
/// merging them would silently unpair one.
pub(super) fn cleanup_peers(
    conn: &Connection,
    keep_id: Option<&DeviceId>,
    skip_ids: &[DeviceId],
) -> rusqlite::Result<()> {
    struct PeerRow {
        id: DeviceId,
        kind: String,
        install_id: String,
        paired_at: i64,
        last_seen: Option<i64>,
    }

    let rows: Vec<PeerRow> = {
        let mut stmt = conn.prepare(
            "SELECT id, kind, install_id, paired_at, last_seen FROM peers
             WHERE install_id IS NOT NULL AND install_id != ''",
        )?;
        let mapped = stmt.query_map([], |r| {
            let bytes: Vec<u8> = r.get(0)?;
            let arr: [u8; 32] = bytes.try_into().map_err(|_| {
                rusqlite::Error::InvalidColumnType(0, "id".into(), rusqlite::types::Type::Blob)
            })?;
            Ok(PeerRow {
                id: DeviceId(arr),
                kind: r.get(1)?,
                install_id: r.get(2)?,
                paired_at: r.get(3)?,
                last_seen: r.get(4)?,
            })
        })?;
        mapped.collect::<rusqlite::Result<Vec<_>>>()?
    };

    let mut groups: Vec<Vec<PeerRow>> = Vec::new();
    for row in rows {
        if let Some(group) =
            groups.iter_mut().find(|g| g[0].install_id == row.install_id && g[0].kind == row.kind)
        {
            group.push(row);
        } else {
            groups.push(vec![row]);
        }
    }

    for group in groups {
        if group.len() <= 1 {
            continue;
        }
        let winner_id = if let Some(keep) = keep_id
            && group.iter().any(|r| &r.id == keep)
        {
            *keep
        } else {
            group.iter().max_by_key(|r| (r.last_seen.unwrap_or(0), r.paired_at)).expect("non-empty group").id
        };
        let winner_str = winner_id.to_string();
        for row in &group {
            if row.id == winner_id || skip_ids.contains(&row.id) {
                continue;
            }
            let stale_str = row.id.to_string();
            let _ = conn.execute(
                "INSERT OR IGNORE INTO peer_toggles (peer, toggle, enabled, changed_ms)
                 SELECT ?1, toggle, enabled, changed_ms FROM peer_toggles WHERE peer = ?2",
                params![winner_id.as_bytes().as_slice(), row.id.as_bytes().as_slice()],
            );
            let _ = conn.execute(
                "UPDATE timeline SET device_id = ?1 WHERE device_id = ?2",
                params![winner_id.as_bytes().as_slice(), row.id.as_bytes().as_slice()],
            );
            let _ = conn.execute(
                "UPDATE send_queue SET peer_id = ?1 WHERE peer_id = ?2",
                params![&winner_str, &stale_str],
            );
            let _ = conn.execute("DELETE FROM chat_messages WHERE peer = ?1", [&stale_str]);
            let _ = conn.execute("DELETE FROM chat_threads WHERE peer = ?1", [&stale_str]);
            conn.execute("DELETE FROM peers WHERE id = ?1", [row.id.as_bytes().as_slice()])?;
        }
    }

    Ok(())
}
