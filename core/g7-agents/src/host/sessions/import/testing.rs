// SPDX-License-Identifier: MPL-2.0
//! A [`FoundStore`] over a database the caller owns, for tests: the store
//! side of what the host does, without its registry or events.

use super::BroughtIn;
use crate::api::*;
use crate::host::db::{Db, FoundFile, FoundPage, FoundQuery, FoundRow, ThreadCols};
use crate::host::sessions::FoundStore;
use crate::host::threads::random_hex;
use std::io;
use std::sync::Mutex;

#[derive(Debug)]
pub struct DbStore {
    pub db: Mutex<Db>,
}

impl DbStore {
    pub fn new(db: Db) -> Self {
        Self { db: Mutex::new(db) }
    }

    pub fn db(&self) -> std::sync::MutexGuard<'_, Db> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The thread a [`BroughtIn`] makes, as the host would show it.
pub fn thread_info(id: &str, b: &BroughtIn) -> ThreadInfo {
    let mut info: ThreadInfo = serde_json::from_value(serde_json::json!({
        "id": id, "agent": b.agent, "folder_id": b.folder.as_ref().map_or("", |f| f.0.as_str()),
        "folder_label": b.folder_label, "title": b.title, "state": "done", "mode": "supervised",
        "origin": b.origin, "created_ms": b.created_ms, "updated_ms": b.updated_ms,
        "last_seq": b.last_seq(), "pending": 0
    }))
    .unwrap_or_else(|e| panic!("a thread info: {e}"));
    info.native_id = Some(b.native_id.clone());
    info.subdir = b.folder.as_ref().and_then(|f| f.1.clone());
    info.found = true;
    info.readonly = b.folder.is_none().then_some(Readonly::OutsideFolders);
    info.turns = b.turns.last().map_or(0, |t| t.turn);
    info
}

impl FoundStore for DbStore {
    fn found_files(&self) -> io::Result<Vec<(String, FoundFile)>> {
        self.db().found_files()
    }

    fn found(&self, q: &FoundQuery) -> io::Result<FoundPage> {
        self.db().found(q)
    }

    fn found_row(&self, id: &str) -> io::Result<Option<FoundRow>> {
        let db = self.db();
        let mut before_ms = None;
        loop {
            let page = db.found(&FoundQuery { limit: MAX_SCAN_LIMIT, before_ms, ..FoundQuery::default() })?;
            if let Some(row) = page.rows.into_iter().find(|r| r.id == id) {
                return Ok(Some(row));
            }
            match page.next_ms {
                Some(next) => before_ms = Some(next),
                None => return Ok(None),
            }
        }
    }

    fn upsert_found(&self, rows: &[FoundRow]) -> io::Result<()> {
        self.db().upsert_found(rows)
    }

    fn forget_found_files(&self, files: &[(String, String)]) -> io::Result<()> {
        self.db().forget_found_files(files)
    }

    fn bring_in(&self, b: BroughtIn) -> Result<String, RpcError> {
        let failed = |_| RpcError::new(ErrorCode::Internal, "Couldn't save the thread.");
        let id = random_hex(16);
        let info = thread_info(&id, &b);
        let cols = ThreadCols {
            next_seq: b.next_seq(),
            next_turn: b.next_turn(),
            cwd: if b.folder.is_none() { b.cwd.clone() } else { None },
            read_seq: b.last_seq(),
            found_id: Some(b.found_id.clone()),
            ..ThreadCols::default()
        };
        let mut db = self.db();
        db.save_thread(&info, &cols).map_err(failed)?;
        for item in &b.items {
            db.append_item(&id, item).map_err(failed)?;
        }
        for turn in &b.turns {
            db.save_turn(&id, turn, None).map_err(failed)?;
        }
        db.flush().map_err(failed)?;
        db.set_found_thread(&b.found_id, Some(&id)).map_err(failed)?;
        Ok(id)
    }
}
