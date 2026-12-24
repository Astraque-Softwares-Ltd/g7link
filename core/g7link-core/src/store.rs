// SPDX-License-Identifier: MPL-2.0
//! SQLite storage: the trust store of paired devices, their last known
//! addresses and capabilities, and per-device settings.

mod chat_migration;
mod chats;
mod drops;
mod peers;
mod queue_seal;
mod queue_types;
mod send_queue;
#[cfg(test)]
mod tests;
mod timeline;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use g7link_protocol::DeviceId;
use rusqlite::Connection;

use crate::{Error, Result};
use chat_migration::migrate_chat_rows;
use chats::CHAT_IDENTITY_VERSION;
use peers::cleanup_peers;
use queue_seal::QueueSeal;

pub use chats::{
    CHAT_KEPT_IDLE_SECS, CHAT_RETIRED_GRACE_SECS, ChatMessageRecord, ChatThreadRecord,
    MAX_CHAT_MESSAGES_PER_THREAD, MAX_CHAT_THREADS_PER_PEER, chat_thread_id,
};
pub(crate) use drops::DropRow;
pub(crate) use peers::PeerRecord;
pub use queue_types::{
    MAX_QUEUE_ACTIVE_BYTES, MAX_QUEUE_ACTIVE_ITEMS, MAX_QUEUE_CLIPBOARD_IMAGE_BYTES, QueueItem, QueueKind,
    QueuePayload, QueueStatus, QueuedFileSpec, file_mtime_ms,
};

const FILE_NAME: &str = "g7link.db";

/// Schema migrations, applied in order. Index + 1 is the schema version.
const MIGRATIONS: &[&str] = &[
    // v1: trust store
    "CREATE TABLE peers (
        id          BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 32),
        name        TEXT NOT NULL,
        kind        TEXT NOT NULL,
        os          TEXT NOT NULL,
        os_ver      TEXT NOT NULL,
        model       TEXT,
        accent      INTEGER,
        paired_at   INTEGER NOT NULL,
        last_seen   INTEGER,
        last_addrs  TEXT NOT NULL DEFAULT ''
    ) STRICT;",
    // v2: last known capabilities and power level (for the capability matrix
    // while a device is offline), and per-device toggles.
    "ALTER TABLE peers ADD COLUMN caps TEXT NOT NULL DEFAULT '';
     ALTER TABLE peers ADD COLUMN power TEXT NOT NULL DEFAULT 'basic';
     CREATE TABLE peer_toggles (
        peer        BLOB NOT NULL REFERENCES peers(id) ON DELETE CASCADE,
        toggle      TEXT NOT NULL,
        enabled     INTEGER NOT NULL CHECK (enabled IN (0, 1)),
        PRIMARY KEY (peer, toggle)
     ) STRICT;",
    // v3: Wake-on-LAN adapter MAC and subnet broadcast addresses per paired PC.
    "ALTER TABLE peers ADD COLUMN wake_info TEXT NOT NULL DEFAULT '';",
    // v4: measured phone/tablet front-screen geometry (`DeviceInfo.screen`).
    "ALTER TABLE peers ADD COLUMN screen TEXT NOT NULL DEFAULT '';",
    // v5: local timeline of items shared between devices (files/folders, clips
    // linked by ID without content duplication, links, saved photos, voice
    // recordings, and mirroring/webcam sessions) and key-value settings.
    "CREATE TABLE timeline (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        kind          TEXT NOT NULL,
        device_id     BLOB NOT NULL CHECK (length(device_id) = 32),
        device_name   TEXT NOT NULL,
        incoming      INTEGER NOT NULL CHECK (incoming IN (0, 1)),
        timestamp     INTEGER NOT NULL,
        title         TEXT NOT NULL DEFAULT '',
        detail        TEXT NOT NULL DEFAULT '',
        target        TEXT NOT NULL DEFAULT '',
        size_bytes    INTEGER NOT NULL DEFAULT 0,
        duration_secs INTEGER NOT NULL DEFAULT 0,
        ref_id        TEXT
     ) STRICT;
     CREATE INDEX idx_timeline_time ON timeline(timestamp DESC, id DESC);
     CREATE INDEX idx_timeline_ref ON timeline(ref_id) WHERE ref_id IS NOT NULL;
     CREATE TABLE meta (
        key           TEXT PRIMARY KEY NOT NULL,
        value         TEXT NOT NULL
     ) STRICT;",
    // v6: unified conversations persisted from MessagingStyle notifications.
    "CREATE TABLE IF NOT EXISTS chat_threads (
        peer             TEXT NOT NULL,
        thread_id        TEXT NOT NULL,
        app              TEXT NOT NULL,
        app_name         TEXT NOT NULL,
        notification_key TEXT NOT NULL,
        reply_action_id  TEXT,
        title            TEXT NOT NULL,
        is_group         INTEGER NOT NULL DEFAULT 0,
        snippet          TEXT NOT NULL DEFAULT '',
        last_sender      TEXT,
        updated_ms       INTEGER NOT NULL,
        unread           INTEGER NOT NULL DEFAULT 0,
        active           INTEGER NOT NULL DEFAULT 1,
        avatar           BLOB,
        app_icon         BLOB,
        PRIMARY KEY (peer, thread_id)
    );
    CREATE INDEX IF NOT EXISTS idx_chat_threads_peer_updated
        ON chat_threads (peer, updated_ms DESC);

    CREATE TABLE IF NOT EXISTS chat_messages (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        peer       TEXT NOT NULL,
        thread_id  TEXT NOT NULL,
        sender     TEXT,
        text       TEXT NOT NULL,
        time_ms    INTEGER NOT NULL,
        self_sent  INTEGER NOT NULL DEFAULT 0,
        avatar     BLOB
    );
    CREATE INDEX IF NOT EXISTS idx_chat_messages_thread_time
        ON chat_messages (peer, thread_id, time_ms DESC, id DESC);",
    // v7: persistent bidirectional outgoing send queue.
    "CREATE TABLE IF NOT EXISTS send_queue (
        id              TEXT PRIMARY KEY,
        seq             INTEGER NOT NULL,
        peer_id         TEXT NOT NULL,
        kind            TEXT NOT NULL,
        status          TEXT NOT NULL,
        created_at      INTEGER NOT NULL,
        expires_at      INTEGER NOT NULL,
        next_retry_ms   INTEGER NOT NULL DEFAULT 0,
        attempts        INTEGER NOT NULL DEFAULT 0,
        title           TEXT NOT NULL,
        detail          TEXT NOT NULL,
        payload_json    TEXT NOT NULL,
        payload_blob    BLOB,
        bytes_total     INTEGER NOT NULL DEFAULT 0,
        bytes_done      INTEGER NOT NULL DEFAULT 0,
        files_total     INTEGER NOT NULL DEFAULT 0,
        files_done      INTEGER NOT NULL DEFAULT 0,
        error_msg       TEXT
    );
    CREATE INDEX IF NOT EXISTS idx_send_queue_peer_fifo
        ON send_queue(peer_id, status, seq ASC);
    CREATE INDEX IF NOT EXISTS idx_send_queue_status_wake
        ON send_queue(status, next_retry_ms ASC, expires_at ASC);",
    // v8: a device's install-stable ID, the only key used to merge re-paired entries
    "ALTER TABLE peers ADD COLUMN install_id TEXT;",
    // v9: when a toggle both devices keep the same (`bt_media`) was last changed,
    // in Unix ms, so the later change wins when they reconnect.
    "ALTER TABLE peer_toggles ADD COLUMN changed_ms INTEGER;",
    // v10: the secret a phone and a PC share for Bluetooth (its beacon and its
    // channel), sealed; it goes with the device.
    "ALTER TABLE peers ADD COLUMN link_secret BLOB;",
    // v11: chats keyed by conversation (`conv_id`, the phone's ID for it, when it
    // has one), with a lifetime: `retired_ms` is when the notification left the
    // phone (NULL exactly while `active`), and `kept` holds a chat replied to from
    // this PC, or pinned. `merge_chat_rows` runs with it.
    "ALTER TABLE chat_threads ADD COLUMN conv_id    TEXT;
     ALTER TABLE chat_threads ADD COLUMN kept       INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE chat_threads ADD COLUMN retired_ms INTEGER;
     CREATE INDEX IF NOT EXISTS idx_chat_threads_peer_key ON chat_threads (peer, notification_key);",
    // v12: how a paired device is reached away from home: what it said in its
    // last `device.reach` (`reach`, `"<0|1>|<addr>,<addr>"`) and the address
    // the user typed for it (`manual_addr`). `''` is none.
    "ALTER TABLE peers ADD COLUMN reach       TEXT NOT NULL DEFAULT '';
     ALTER TABLE peers ADD COLUMN manual_addr TEXT NOT NULL DEFAULT '';",
    // v13: whose logo stands for the device: a phone's maker and a Linux PC's
    // distribution (`DeviceInfo.maker` / `.distro`), listed tokens or NULL.
    "ALTER TABLE peers ADD COLUMN maker  TEXT;
     ALTER TABLE peers ADD COLUMN distro TEXT;",
    // v14: the times a paired device was offline, and why (`crate::why`): a
    // cause code and two times, nothing about networks. They go with the device.
    "CREATE TABLE drops (
        id       INTEGER PRIMARY KEY,
        peer     BLOB NOT NULL REFERENCES peers(id) ON DELETE CASCADE,
        started  INTEGER NOT NULL,
        ended    INTEGER,
        cause    TEXT NOT NULL
     ) STRICT;
     CREATE INDEX idx_drops_peer_started ON drops (peer, started DESC);",
];

#[derive(Debug)]
pub(crate) struct Store {
    conn: Mutex<Connection>,
    data_dir: Option<PathBuf>,
    queue_seal: QueueSeal,
    /// Each device's toggles as stored, read once: they're checked on every
    /// message (each touch while mirroring), and change only when the user
    /// flips one. Filled and cleared while `conn` is held, so a write never
    /// leaves an old copy behind.
    toggles: Mutex<HashMap<DeviceId, Arc<HashMap<String, bool>>>>,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        Self::init_with_dir(Connection::open(dir.join(FILE_NAME))?, Some(dir.to_path_buf()))
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    #[cfg(test)]
    fn init(conn: Connection) -> Result<Self> {
        Self::init_with_dir(conn, None)
    }

    fn init_with_dir(conn: Connection, data_dir: Option<PathBuf>) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        // The write-ahead log shrinks back after a checkpoint. Without a limit it
        // keeps the size of its busiest moment (as big as the database itself, seen
        // on a real install), and what was deleted stays readable in it.
        conn.pragma_update(None, "journal_size_limit", 1_048_576)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // What's deleted is overwritten, not left in free pages.
        conn.pragma_update(None, "secure_delete", "ON")?;
        migrate(&conn)?;
        Ok(Store {
            conn: Mutex::new(conn),
            data_dir,
            queue_seal: QueueSeal::default(),
            toggles: Mutex::default(),
        })
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let conn = self.conn.lock().map_err(|_| Error::Internal("store lock poisoned".into()))?;
        f(&conn).map_err(Error::from)
    }

    fn toggle_cache(&self) -> MutexGuard<'_, HashMap<DeviceId, Arc<HashMap<String, bool>>>> {
        self.toggles.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn clear_all_history_and_cache(&self) -> Result<()> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("DELETE FROM timeline", [])?;
            tx.execute("DELETE FROM chat_messages", [])?;
            tx.execute("DELETE FROM chat_threads", [])?;
            tx.execute("DELETE FROM drops", [])?;
            tx.commit()?;
            let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            Ok(())
        })
    }
}

fn migrate(conn: &Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let current = usize::try_from(current).unwrap_or(usize::MAX);
    if current > MIGRATIONS.len() {
        return Err(Error::Storage(format!(
            "the database was created by a newer G7 Link (schema {current}); please update"
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let version = index + 1;
        let mut tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        if version == CHAT_IDENTITY_VERSION {
            migrate_chat_rows(&mut tx, crate::now_unix_ms())?;
        }
        tx.pragma_update(None, "user_version", version as i64)?;
        tx.commit()?;
        tracing::debug!(version, "applied storage migration");
    }
    cleanup_peers(conn, None, &[])?;
    Ok(())
}
