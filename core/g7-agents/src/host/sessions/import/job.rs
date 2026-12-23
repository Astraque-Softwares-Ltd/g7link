// SPDX-License-Identifier: MPL-2.0
//! The import job: one at a time, session by session.

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use super::brought_in;
use super::reading::{Keep, Segments, read_session};
use crate::api::*;
use crate::host::Host;
use crate::host::sessions::paths::Roots;
use crate::host::sessions::{FoundStore, OpenQuery, open_now};
use crate::host::store::now_ms;
use crate::host::threads::random_hex;

// ---- The job ----

/// A `sessions.import` job started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportJob {
    /// [`IMPORT_JOB_LEN`] lowercase hex digits.
    pub job: String,
    pub total: u32,
}

/// The running job, in [`super::Sessions`].
#[derive(Debug)]
pub(crate) struct JobSlot {
    pub(super) id: String,
    pub(super) cancel: Arc<AtomicBool>,
}

impl JobSlot {
    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn bad(message: &str) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

/// `sessions.import` (§U4.2): checks the request, starts the job and
/// answers at once; `import.progress` follows. One job at a time.
pub async fn import(host: &Arc<Host>, ids: Vec<String>, by: Origin) -> Result<ImportJob, RpcError> {
    if ids.is_empty() || ids.len() > MAX_IMPORT_IDS {
        return Err(bad("Choose between 1 and 50 sessions."));
    }
    if !ids.iter().all(|id| is_valid_session_id(id)) {
        return Err(bad("Bad session id."));
    }
    if !by.is_valid() {
        return Err(bad("Bad origin."));
    }
    let mut seen = HashSet::new();
    let ids: Vec<String> = ids.into_iter().filter(|id| seen.insert(id.clone())).collect();
    let store = host.sessions.found_store()?;
    let cancel = Arc::new(AtomicBool::new(false));
    let job = random_hex(IMPORT_JOB_LEN / 2);
    {
        let mut slot = host.sessions.job.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "Sessions are being brought in. Wait until that finishes.",
            ));
        }
        *slot = Some(JobSlot { id: job.clone(), cancel: cancel.clone() });
    }
    let total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    let run = Run {
        host: Arc::downgrade(host),
        store,
        job: job.clone(),
        roots: host.sessions.roots.clone(),
        folders: host.session_folders(),
        by,
        cancel,
    };
    tokio::spawn(async move {
        let host = run.host.clone();
        let id = run.job.clone();
        let _ = tokio::task::spawn_blocking(move || run.go(ids)).await;
        if let Some(host) = host.upgrade() {
            let mut slot = host.sessions.job.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|s| s.id == id) {
                *slot = None;
            }
        }
    });
    Ok(ImportJob { job, total })
}

/// `import.cancel`: the job stops after the session it is on; what was
/// brought in stays. Its last `import.progress` has `total = done + failed`.
pub fn cancel(host: &Host, job: &str) -> Result<(), RpcError> {
    let slot = host.sessions.job.lock().unwrap_or_else(|e| e.into_inner());
    match slot.as_ref() {
        Some(running) if running.id == job => {
            running.cancel();
            Ok(())
        }
        _ => Err(RpcError::new(ErrorCode::NotFound, "No such import.")),
    }
}

/// One job, on the blocking pool.
pub(super) struct Run {
    pub(super) host: Weak<Host>,
    pub(super) store: Arc<dyn FoundStore>,
    pub(super) job: String,
    pub(super) roots: Roots,
    pub(super) folders: Vec<(String, String, PathBuf)>,
    pub(super) by: Origin,
    pub(super) cancel: Arc<AtomicBool>,
}

/// How one session went.
enum Outcome {
    /// Brought in now, or before: its thread.
    Thread(String),
    Failed,
    /// The job was cancelled while it was read: not counted.
    Stopped,
}

impl Run {
    pub(super) fn go(self, ids: Vec<String>) {
        let mut segments = Segments::new(self.store.clone());
        let (mut done, mut failed) = (0u32, 0u32);
        let mut total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        let mut thread_id = None;
        let mut last: Option<Instant> = None;
        for (n, id) in ids.iter().enumerate() {
            if self.cancel.load(Ordering::SeqCst) {
                total = done + failed;
                break;
            }
            match self.one(id, &mut segments) {
                Outcome::Thread(thread) => {
                    done += 1;
                    thread_id = Some(thread);
                }
                Outcome::Failed => failed += 1,
                Outcome::Stopped => break,
            }
            let finished = n + 1 == ids.len();
            if !finished && last.is_some_and(|at| at.elapsed() < Duration::from_millis(IMPORT_EVENT_MS)) {
                continue;
            }
            if !finished {
                last = Some(Instant::now());
                self.progress(done, failed, total, thread_id.clone());
            }
        }
        if self.cancel.load(Ordering::SeqCst) {
            total = done + failed;
        }
        self.progress(done, failed, total, thread_id);
    }

    fn progress(&self, done: u32, failed: u32, total: u32, thread_id: Option<String>) {
        if let Some(host) = self.host.upgrade() {
            host.hub.broadcast(&Event::ImportProgress(ImportProgressEvent {
                job: self.job.clone(),
                done,
                failed,
                total,
                thread_id,
            }));
        }
    }

    fn one(&self, id: &str, segments: &mut Segments) -> Outcome {
        let row = match self.store.found_row(id) {
            Ok(Some(row)) => row,
            Ok(None) => return Outcome::Failed,
            Err(e) => {
                tracing::warn!("a session found couldn't be read from the store: {}", e.kind());
                return Outcome::Failed;
            }
        };
        if let Some(thread) = row.thread_id {
            return Outcome::Thread(thread);
        }
        if row.damaged {
            return Outcome::Failed;
        }
        let reading = match read_session(&row, segments, Keep::import(), &self.cancel) {
            Ok(reading) => reading,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Outcome::Stopped,
            Err(e) => {
                tracing::info!("a session couldn't be brought in: {}", e.kind());
                return Outcome::Failed;
            }
        };
        let open = open_now(
            &self.roots,
            crate::client::euid(),
            std::process::id(),
            OpenQuery {
                agent: row.agent,
                uuid: &row.native_id,
                path: row.files.iter().max_by_key(|f| f.mtime_ms).map(|f| PathBuf::from(&f.path)),
                cwd: row.cwd.as_deref(),
                ours_until: None,
            },
            now_ms(),
        );
        let thread =
            brought_in(&row, reading, &self.folders, self.by.clone(), open == Some(SessionSource::Terminal));
        match self.store.bring_in(thread) {
            Ok(thread) => Outcome::Thread(thread),
            Err(e) => {
                tracing::info!("a session couldn't be saved as a thread: {}", e.code.as_str());
                Outcome::Failed
            }
        }
    }
}
