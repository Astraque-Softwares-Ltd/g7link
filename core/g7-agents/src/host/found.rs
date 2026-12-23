// SPDX-License-Identifier: MPL-2.0
//! Sessions found on this PC (§U4), served by `sessions`.

use std::io;
use std::sync::Arc;

use super::{Host, db, sessions, threads};
use crate::api::*;
use crate::host::store::StoreHandle;

impl Host {
    // ---- Sessions found on this PC (§U4), served by `sessions` ----

    /// `sessions.scan`: starts or continues the scan, answers at once.
    pub(super) async fn sessions_scan(
        self: &Arc<Self>,
        p: SessionsScanParams,
    ) -> Result<SessionsScanResult, RpcError> {
        sessions::scan::answer(self, p).await
    }

    /// `sessions.import`: one job at a time.
    pub(super) async fn sessions_import(
        self: &Arc<Self>,
        p: SessionsImportParams,
    ) -> Result<SessionsImportResult, RpcError> {
        let job = sessions::import::import(self, p.ids, p.by).await?;
        Ok(SessionsImportResult { job: job.job, total: job.total })
    }

    pub(super) async fn import_cancel(&self, job: &str) -> Result<(), RpcError> {
        sessions::import::cancel(self, job)
    }

    /// `session.preview`: read on demand, nothing stored.
    pub(super) async fn session_preview(&self, p: SessionPreviewParams) -> Result<Vec<Item>, RpcError> {
        let limit = p.limit.unwrap_or(DEFAULT_PREVIEW_LIMIT).clamp(1, MAX_PREVIEW_LIMIT);
        sessions::import::preview(self, &p.id, limit).await
    }

    /// A session brought in becomes a thread (`sessions::FoundStore::bring_in`):
    /// saved with its items and turns and linked to its session in one go,
    /// then listed. It is not unread and raises no notification.
    pub(super) fn bring_in(&self, b: sessions::import::BroughtIn) -> Result<String, RpcError> {
        let failed = |_| RpcError::new(ErrorCode::Internal, "Couldn't save the thread.");
        let id = {
            let reg = self.lock_reg();
            let mut id = threads::random_hex(16);
            while reg.threads.contains_key(&id) {
                id = threads::random_hex(16);
            }
            id
        };
        let info = brought_in_info(&id, &b);
        let cols = db::ThreadCols {
            next_seq: b.next_seq(),
            next_turn: b.next_turn(),
            cwd: if b.folder.is_none() { b.cwd.clone() } else { None },
            read_seq: b.last_seq(),
            found_id: Some(b.found_id.clone()),
            ..db::ThreadCols::default()
        };
        let thread = id.clone();
        let loaded = self
            .store
            .db_blocking(move |db| {
                db.save_thread(&info, &cols)?;
                for item in &b.items {
                    db.append_item(&thread, item)?;
                }
                for turn in &b.turns {
                    db.save_turn(&thread, turn, None)?;
                }
                db.flush()?;
                db.set_found_thread(&b.found_id, Some(&thread))?;
                db.load_thread(&thread)
            })
            .map_err(failed)?
            .ok_or_else(|| RpcError::new(ErrorCode::Internal, "Couldn't save the thread."))?;
        let mut reg = self.lock_reg();
        let folders = reg.folders.clone();
        let mut entry = threads::Registry::entry_from(loaded, &folders);
        threads::emit_state(self, &mut entry);
        reg.threads.insert(id.clone(), entry);
        Ok(id)
    }
}

/// The thread a session brought in becomes: done, read, `found`, and
/// read-only while no agent folder holds its working directory.
fn brought_in_info(id: &str, b: &sessions::import::BroughtIn) -> ThreadInfo {
    ThreadInfo {
        id: id.to_owned(),
        agent: b.agent,
        folder_id: b.folder.as_ref().map(|f| f.0.clone()).unwrap_or_default(),
        folder_label: b.folder_label.clone(),
        title: b.title.clone(),
        state: State::Done,
        mode: Mode::Ask,
        origin: b.origin.clone(),
        created_ms: b.created_ms,
        updated_ms: b.updated_ms,
        last_seq: b.last_seq(),
        pending: 0,
        summary: None,
        error: None,
        native_id: Some(b.native_id.clone()),
        step: None,
        plan: None,
        state_since_ms: b.updated_ms,
        subdir: b.folder.as_ref().and_then(|f| f.1.clone()),
        continued: false,
        model: None,
        effort: None,
        answered_model: None,
        queued: Vec::new(),
        queue_held: false,
        context: None,
        mcp: None,
        asking: 0,
        pinned: false,
        archived: false,
        unread: false,
        snoozed_until_ms: None,
        turns: b.turns.last().map_or(0, |t| t.turn),
        forked_from: None,
        found: true,
        readonly: b.folder.is_none().then_some(Readonly::OutsideFolders),
        undo: None,
        branch: None,
        worktree: None,
        changed: None,
        wrote: None,
        ports: Vec::new(),
        runs: Vec::new(),
    }
}

/// The thread database as the session reader uses it (`sessions::FoundStore`),
/// from its blocking worker.
pub(super) struct FoundStoreOf {
    pub(super) host: std::sync::Weak<Host>,
}

impl std::fmt::Debug for FoundStoreOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FoundStoreOf")
    }
}

impl FoundStoreOf {
    pub(super) fn store(&self) -> io::Result<(Arc<Host>, StoreHandle)> {
        let host = self.host.upgrade().ok_or_else(|| io::Error::other("the host stopped"))?;
        let store = host.store.clone();
        Ok((host, store))
    }
}

impl sessions::FoundStore for FoundStoreOf {
    fn found_files(&self) -> io::Result<Vec<(String, db::FoundFile)>> {
        self.store()?.1.db_blocking(|db| db.found_files())
    }

    fn found(&self, q: &db::FoundQuery) -> io::Result<db::FoundPage> {
        let q = q.clone();
        self.store()?.1.db_blocking(move |db| db.found(&q))
    }

    fn found_row(&self, id: &str) -> io::Result<Option<db::FoundRow>> {
        let id = id.to_owned();
        self.store()?.1.db_blocking(move |db| db.found_row(&id))
    }

    fn upsert_found(&self, rows: &[db::FoundRow]) -> io::Result<()> {
        let rows = rows.to_vec();
        self.store()?.1.db_blocking(move |db| db.upsert_found(&rows))
    }

    fn forget_found_files(&self, files: &[(String, String)]) -> io::Result<()> {
        let files = files.to_vec();
        self.store()?.1.db_blocking(move |db| db.forget_found_files(&files))
    }

    fn bring_in(&self, thread: sessions::import::BroughtIn) -> Result<String, RpcError> {
        let (host, _) =
            self.store().map_err(|_| RpcError::new(ErrorCode::Unavailable, "The host stopped."))?;
        host.bring_in(thread)
    }
}
