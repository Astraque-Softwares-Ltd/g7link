// SPDX-License-Identifier: MPL-2.0
//! The timeline of what went between devices, and how long it is kept.

use g7link_protocol::DeviceId;
use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use crate::{
    Result,
    timeline::{
        DEFAULT_TIMELINE_PAGE_LIMIT, MAX_TIMELINE_PAGE_LIMIT, NewTimelineEntry, TimelineEntry, TimelineKind,
        TimelinePage, TimelineQuery, TimelineRetention,
    },
};

impl Store {
    // ---- Timeline ----

    pub fn timeline_retention(&self) -> Result<TimelineRetention> {
        self.with(read_retention_conn)
    }

    pub fn set_timeline_retention(&self, retention: TimelineRetention, now_unix: i64) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('timeline_max_days', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![retention.max_days.to_string()],
            )?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('timeline_max_entries', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![retention.max_entries.to_string()],
            )?;
            purge_timeline_conn(&tx, now_unix, retention)?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn insert_timeline(&self, entry: &NewTimelineEntry, now_unix: i64) -> Result<i64> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            let retention = read_retention_conn(&tx)?;
            tx.execute(
                "INSERT INTO timeline (
                    kind, device_id, device_name, incoming, timestamp,
                    title, detail, target, size_bytes, duration_secs, ref_id
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    entry.kind.as_str(),
                    entry.device_id.as_bytes().as_slice(),
                    entry.device_name,
                    i64::from(entry.incoming),
                    entry.timestamp,
                    entry.title,
                    entry.detail,
                    entry.target,
                    entry.size_bytes.min(i64::MAX as u64) as i64,
                    entry.duration_secs.min(i64::MAX as u64) as i64,
                    entry.ref_id,
                ],
            )?;
            let id = tx.last_insert_rowid();
            purge_timeline_conn(&tx, now_unix, retention)?;
            tx.commit()?;
            Ok(id)
        })
    }

    pub fn update_timeline_by_ref(
        &self,
        ref_id: &str,
        kind: TimelineKind,
        title: &str,
        detail: &str,
        target: &str,
        size_bytes: u64,
    ) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE timeline SET kind = ?2, title = ?3, detail = ?4, target = ?5, size_bytes = ?6
                 WHERE ref_id = ?1",
                params![ref_id, kind.as_str(), title, detail, target, size_bytes.min(i64::MAX as u64) as i64],
            )
            .map(|n| n > 0)
        })
    }

    pub fn update_timeline_kind_by_ref(&self, ref_id: &str, kind: TimelineKind) -> Result<bool> {
        self.with(|c| {
            c.execute("UPDATE timeline SET kind = ?2 WHERE ref_id = ?1", params![ref_id, kind.as_str()])
                .map(|n| n > 0)
        })
    }

    pub fn update_timeline_duration(&self, id: i64, duration_secs: u64) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE timeline SET duration_secs = ?2 WHERE id = ?1",
                params![id, duration_secs.min(i64::MAX as u64) as i64],
            )
            .map(|n| n > 0)
        })
    }

    pub fn delete_timeline(&self, id: i64) -> Result<bool> {
        self.with(|c| c.execute("DELETE FROM timeline WHERE id = ?1", [id]).map(|n| n > 0))
    }

    pub fn delete_timeline_by_ref(&self, ref_id: &str) -> Result<bool> {
        self.with(|c| c.execute("DELETE FROM timeline WHERE ref_id = ?1", [ref_id]).map(|n| n > 0))
    }

    pub fn delete_timeline_clips(&self) -> Result<usize> {
        self.with(|c| c.execute("DELETE FROM timeline WHERE kind = 'clip'", []))
    }

    pub fn clear_timeline(&self) -> Result<usize> {
        self.with(|c| c.execute("DELETE FROM timeline", []))
    }

    pub fn get_timeline(&self, id: i64) -> Result<Option<TimelineEntry>> {
        self.with(|c| {
            c.query_row(&format!("{SELECT_TIMELINE} WHERE id = ?1"), [id], row_to_timeline).optional()
        })
    }

    pub fn query_timeline(
        &self,
        query: &TimelineQuery,
        matching_clip_refs: &[String],
    ) -> Result<TimelinePage> {
        let limit = if query.limit == 0 {
            DEFAULT_TIMELINE_PAGE_LIMIT
        } else {
            query.limit.min(MAX_TIMELINE_PAGE_LIMIT)
        };
        let search_trimmed = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
        self.with(|c| {
            let mut clauses: Vec<String> = Vec::new();
            let mut values: Vec<rusqlite::types::Value> = Vec::new();

            if let Some(kind) = query.kind {
                values.push(rusqlite::types::Value::Text(kind.as_str().to_owned()));
                clauses.push(format!("kind = ?{}", values.len()));
            }
            if let Some(device) = &query.device {
                values.push(rusqlite::types::Value::Blob(device.as_bytes().to_vec()));
                clauses.push(format!("device_id = ?{}", values.len()));
            }
            if let Some(search) = search_trimmed {
                let pattern = format!("%{}%", escape_like(&search.to_lowercase()));
                values.push(rusqlite::types::Value::Text(pattern));
                let idx = values.len();
                let mut search_or = format!(
                    "(lower(title) LIKE ?{idx} ESCAPE '\\' \
                     OR lower(detail) LIKE ?{idx} ESCAPE '\\' \
                     OR lower(device_name) LIKE ?{idx} ESCAPE '\\'"
                );
                if !matching_clip_refs.is_empty() {
                    let mut placeholders = Vec::with_capacity(matching_clip_refs.len());
                    for r in matching_clip_refs {
                        values.push(rusqlite::types::Value::Text(r.clone()));
                        placeholders.push(format!("?{}", values.len()));
                    }
                    search_or.push_str(&format!(" OR ref_id IN ({})", placeholders.join(", ")));
                }
                search_or.push(')');
                clauses.push(search_or);
            }

            let where_sql = if clauses.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", clauses.join(" AND "))
            };

            let total_sql = format!("SELECT COUNT(*) FROM timeline{where_sql}");
            let total: i64 = c.query_row(
                &total_sql,
                rusqlite::params_from_iter(values.iter()),
                |r| r.get(0),
            )?;
            let total = u32::try_from(total.max(0)).unwrap_or(u32::MAX);

            values.push(rusqlite::types::Value::Integer(i64::from(limit)));
            let limit_idx = values.len();
            values.push(rusqlite::types::Value::Integer(i64::from(query.offset)));
            let offset_idx = values.len();

            let page_sql = format!(
                "{SELECT_TIMELINE}{where_sql} ORDER BY timestamp DESC, id DESC LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
            );
            let mut stmt = c.prepare_cached(&page_sql)?;
            let entries: Vec<TimelineEntry> = stmt
                .query_map(rusqlite::params_from_iter(values.iter()), row_to_timeline)?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let loaded = query.offset.saturating_add(entries.len() as u32);
            Ok(TimelinePage {
                entries,
                total,
                has_more: loaded < total,
            })
        })
    }

    pub fn delete_timeline_kind(&self, kind: TimelineKind) -> Result<u64> {
        self.with(|c| c.execute("DELETE FROM timeline WHERE kind = ?1", [kind.as_str()]).map(|n| n as u64))
    }

    pub fn timeline_count_by_kind(&self, kind: TimelineKind) -> Result<u32> {
        self.with(|c| {
            let n: i64 =
                c.query_row("SELECT COUNT(*) FROM timeline WHERE kind = ?1", [kind.as_str()], |r| r.get(0))?;
            Ok(u32::try_from(n.max(0)).unwrap_or(u32::MAX))
        })
    }

    pub fn timeline_total_count(&self) -> Result<u32> {
        self.with(|c| {
            let n: i64 = c.query_row("SELECT COUNT(*) FROM timeline", [], |r| r.get(0))?;
            Ok(u32::try_from(n.max(0)).unwrap_or(u32::MAX))
        })
    }
}

const SELECT_TIMELINE: &str = "SELECT id, kind, device_id, device_name, incoming, timestamp, \
     title, detail, target, size_bytes, duration_secs, ref_id FROM timeline";

fn read_retention_conn(c: &Connection) -> rusqlite::Result<TimelineRetention> {
    let mut retention = TimelineRetention::default();
    if let Some(raw) = c
        .query_row("SELECT value FROM meta WHERE key = 'timeline_max_days'", [], |r| r.get::<_, String>(0))
        .optional()?
        && let Ok(v) = raw.parse::<u32>()
    {
        retention.max_days = v;
    }
    if let Some(raw) = c
        .query_row("SELECT value FROM meta WHERE key = 'timeline_max_entries'", [], |r| r.get::<_, String>(0))
        .optional()?
        && let Ok(v) = raw.parse::<u32>()
    {
        retention.max_entries = v;
    }
    Ok(retention)
}

fn purge_timeline_conn(c: &Connection, now_unix: i64, retention: TimelineRetention) -> rusqlite::Result<()> {
    if retention.max_days > 0 && now_unix > 0 {
        let cutoff = now_unix.saturating_sub(i64::from(retention.max_days) * 86_400);
        c.execute("DELETE FROM timeline WHERE timestamp < ?1", [cutoff])?;
    }
    if retention.max_entries > 0 {
        let boundary: Option<(i64, i64)> = c
            .query_row(
                "SELECT timestamp, id FROM timeline ORDER BY timestamp DESC, id DESC LIMIT 1 OFFSET ?1",
                [i64::from(retention.max_entries)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((ts, id)) = boundary {
            c.execute(
                "DELETE FROM timeline WHERE timestamp < ?1 OR (timestamp = ?1 AND id <= ?2)",
                params![ts, id],
            )?;
        }
    }
    Ok(())
}

fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn row_to_timeline(row: &rusqlite::Row<'_>) -> rusqlite::Result<TimelineEntry> {
    let id: i64 = row.get(0)?;
    let kind_str: String = row.get(1)?;
    let dev_bytes: Vec<u8> = row.get(2)?;
    let dev_arr: [u8; 32] = dev_bytes.try_into().map_err(|_| {
        rusqlite::Error::InvalidColumnType(2, "device_id".into(), rusqlite::types::Type::Blob)
    })?;
    let incoming: i64 = row.get(4)?;
    let size_bytes: i64 = row.get(9)?;
    let duration_secs: i64 = row.get(10)?;
    let kind = TimelineKind::from_str_opt(&kind_str).unwrap_or(TimelineKind::File);
    Ok(TimelineEntry {
        id,
        kind,
        device_id: DeviceId(dev_arr),
        device_name: row.get(3)?,
        incoming: incoming != 0,
        timestamp: row.get(5)?,
        title: row.get(6)?,
        detail: row.get(7)?,
        target: row.get(8)?,
        size_bytes: u64::try_from(size_bytes.max(0)).unwrap_or(0),
        duration_secs: u64::try_from(duration_secs.max(0)).unwrap_or(0),
        ref_id: row.get(11)?,
        clip_available: false,
        image_data_url: None,
    })
}
