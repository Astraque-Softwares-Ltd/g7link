// SPDX-License-Identifier: MPL-2.0
//! The import scan (§U4.1, reconcile §6 and §7): every Claude and Codex
//! session on this PC, compressed rollouts included, into the store's
//! `found` table. Separate from live following: no time window, its own
//! bounds, and nothing but file names, stamps and the first 64 KiB of a
//! file (decompressed) is read.
//!
//! A session is read again only when one of its files changed (device,
//! inode, size or time) or a file came or went. A Codex thread is one row
//! however many rollout files hold it: its parts are grouped by the
//! thread's UUID, each checked against its own `session_meta.payload.id`.
//!
//! One scan at a time, on the blocking pool; rows are written in batches as
//! they are found and `sessions.scanned` tells the connections that asked.

mod rows;
mod walk;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use super::paths::{self, Roots};
use super::procs::{self, Comm};
use super::tail::{self, Stamp};
use super::{FoundStore, codex_open, folder_of, last_component};
use crate::api::*;
use crate::host::Host;
use crate::host::db::{FoundFile, FoundQuery, FoundRow};
use crate::host::store::now_ms;
use rows::{Budget, claude_row, codex_row};
use walk::{Candidate, Walk, codex_titles, same};

/// Transcripts per agent a scan looks at, newest first.
pub const MAX_PER_AGENT: usize = 20_000;
/// File heads (decompressed) one scan reads at most.
pub const MAX_META_BYTES: u64 = 64 << 20;
/// What a scan reads of a file: its first line and what follows, to here.
pub const HEAD_BYTES: u64 = 65_536;
/// `sessions.scan` doesn't start another scan this soon after one.
pub const RESCAN_AFTER: Duration = Duration::from_secs(30);
/// [`hourly`]: at most this often.
pub const SCAN_EVERY: Duration = Duration::from_secs(3600);
const MAX_PROJECT_FOLDERS: usize = 512;
const MAX_PROJECT_ENTRIES: usize = 4096;
const MAX_DAY_ENTRIES: usize = 512;
/// Year, month and day folders listed per level.
const MAX_DATE_ENTRIES: usize = 512;
/// Rows written per batch.
const BATCH: usize = 64;

/// How the import scan stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanStatus {
    /// A scan is running.
    pub scanning: bool,
    /// The last scan stopped at a bound before it saw everything.
    pub partial: bool,
    /// Sessions on disk the running (or last) scan has seen.
    pub seen: u32,
}

/// The scan [`scan`] started or found running.
#[derive(Debug, Clone)]
pub struct ScanHandle {
    rx: watch::Receiver<ScanStatus>,
}

impl ScanHandle {
    pub fn status(&self) -> ScanStatus {
        *self.rx.borrow()
    }

    /// Waits until no scan is running.
    pub async fn finished(mut self) -> ScanStatus {
        let done = self.rx.wait_for(|s| !s.scanning).await.map(|s| *s);
        done.unwrap_or_else(|_| *self.rx.borrow())
    }
}

/// The scan's state in [`super::Sessions`].
#[derive(Debug)]
pub(crate) struct ScanState {
    status: watch::Sender<ScanStatus>,
    inner: Mutex<ScanInner>,
}

#[derive(Debug, Default)]
struct ScanInner {
    last_done: Option<Instant>,
    stop: Arc<AtomicBool>,
    /// Files read and not taken (another thread's id, no `session_meta`),
    /// so they aren't read again while unchanged.
    refused: HashMap<PathBuf, Stamp>,
}

impl Default for ScanState {
    fn default() -> Self {
        Self { status: watch::Sender::new(ScanStatus::default()), inner: Mutex::new(ScanInner::default()) }
    }
}

impl ScanState {
    fn lock(&self) -> MutexGuard<'_, ScanInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends a running scan at its next file (shutdown).
    pub(crate) fn stop(&self) {
        self.lock().stop.store(true, Ordering::SeqCst);
    }
}

/// Starts the import scan unless one is running or one finished in the last
/// [`RESCAN_AFTER`]. `sessions.scan` calls it; it answers at once.
pub fn scan(host: &Arc<Host>) -> ScanHandle {
    start(host, RESCAN_AFTER)
}

/// Starts the import scan when none ran in the last hour: for the host to
/// call while a client is connected (§U4.1).
pub fn hourly(host: &Arc<Host>) -> ScanHandle {
    start(host, SCAN_EVERY)
}

fn start(host: &Arc<Host>, fresh_for: Duration) -> ScanHandle {
    let state = &host.sessions.found_scan;
    let handle = ScanHandle { rx: state.status.subscribe() };
    let Ok(store) = host.sessions.found_store() else { return handle };
    if !host.sessions.enabled {
        return handle;
    }
    let mut inner = state.lock();
    if state.status.borrow().scanning || inner.last_done.is_some_and(|at| at.elapsed() < fresh_for) {
        return handle;
    }
    let stop = Arc::new(AtomicBool::new(false));
    inner.stop = stop.clone();
    let job = ScanJob {
        roots: host.sessions.roots.clone(),
        folders: host.session_folders(),
        titles: None,
        refused: std::mem::take(&mut inner.refused),
        stop,
    };
    drop(inner);
    state.status.send_modify(|s| {
        s.scanning = true;
        s.seen = 0;
    });
    let weak = Arc::downgrade(host);
    tokio::spawn(async move {
        let events = weak.clone();
        let ran = tokio::task::spawn_blocking(move || {
            let mut last: Option<Instant> = None;
            let mut progress = |seen: u32| {
                let Some(host) = events.upgrade() else { return };
                host.sessions.found_scan.status.send_modify(|s| s.seen = seen);
                if last.is_none_or(|at| at.elapsed() >= Duration::from_millis(SCAN_EVENT_MS)) {
                    last = Some(Instant::now());
                    let partial = host.sessions.found_scan.status.borrow().partial;
                    host.hub.broadcast(&Event::SessionsScanned(SessionsScannedEvent {
                        total: seen,
                        scanning: true,
                        partial,
                    }));
                }
            };
            run(job, &*store, &mut progress)
        })
        .await;
        let Some(host) = weak.upgrade() else { return };
        let state = &host.sessions.found_scan;
        let report = match ran {
            Ok(Ok(report)) => Some(report),
            Ok(Err(e)) => {
                tracing::warn!("the session scan couldn't save what it found: {}", e.kind());
                None
            }
            Err(_) => None,
        };
        {
            let mut inner = state.lock();
            inner.last_done = Some(Instant::now());
            if let Some(report) = &report {
                inner.refused = report.refused.clone();
            }
        }
        state.status.send_modify(|s| {
            s.scanning = false;
            if let Some(report) = &report {
                s.partial = report.partial;
                s.seen = report.seen;
            }
        });
        let status = *state.status.borrow();
        host.hub.broadcast(&Event::SessionsScanned(SessionsScannedEvent {
            total: status.seen,
            scanning: false,
            partial: status.partial,
        }));
    });
    handle
}

/// `sessions.scan`: starts or continues the scan and answers at once from
/// the store (§U7.2).
pub async fn answer(host: &Arc<Host>, p: SessionsScanParams) -> Result<SessionsScanResult, RpcError> {
    if p.query.as_ref().is_some_and(|q| q.len() > MAX_SCAN_QUERY) {
        return Err(RpcError::new(ErrorCode::BadRequest, "That search is too long."));
    }
    let store = host.sessions.found_store()?;
    let status = scan(host).status();
    let q = FoundQuery {
        query: p.query,
        agent: p.agent,
        show: p.show.unwrap_or_default(),
        before_ms: p.before_ms,
        limit: p.limit.unwrap_or(DEFAULT_SCAN_LIMIT).clamp(1, MAX_SCAN_LIMIT),
    };
    let roots = host.sessions.roots.clone();
    let folders = host.session_folders();
    let (found, next_ms, total) = tokio::task::spawn_blocking(move || {
        let page = store.found(&q)?;
        let open = open_flags(&roots, &page.rows, now_ms());
        let found: Vec<Found> =
            page.rows.iter().zip(open).map(|(row, open)| found_of(row, &folders, open)).collect();
        Ok::<_, io::Error>((found, page.next_ms, page.total))
    })
    .await
    .map_err(|_| RpcError::new(ErrorCode::Internal, "The read failed."))?
    .map_err(|e| {
        tracing::warn!("the sessions found couldn't be read: {}", e.kind());
        RpcError::new(ErrorCode::Unavailable, "G7 couldn't read its thread store.")
    })?;
    Ok(SessionsScanResult { found, next_ms, total, scanning: status.scanning, partial: status.partial })
}

/// A row as a client sees it. The folder is looked up again, so adding an
/// agent folder frees its sessions at once.
pub fn found_of(row: &FoundRow, folders: &[(String, String, PathBuf)], open: bool) -> Found {
    let cwd = row.cwd.clone().unwrap_or_default();
    let folder = row.cwd.as_deref().and_then(|c| folder_of(c, folders).1);
    let title = Some(row.title.trim())
        .filter(|t| !t.is_empty())
        .map(|t| clean_cut(t, MAX_TITLE).0)
        .unwrap_or_else(|| row.agent.display_name().to_owned());
    Found {
        id: row.id.clone(),
        agent: row.agent,
        title,
        folder_label: folder.map_or_else(
            || if cwd.is_empty() { String::new() } else { last_component(&cwd) },
            |f| f.1.clone(),
        ),
        folder_id: folder.map(|f| f.0.clone()),
        cwd: cut(&cwd, MAX_PATH).to_owned(),
        first_ms: row.first_ms,
        updated_ms: row.updated_ms,
        bytes: row.bytes,
        packed: row.packed(),
        source: row.source.unwrap_or(SessionSource::Other),
        open,
        thread_id: row.thread_id.clone(),
        damaged: row.damaged,
    }
}

/// Which of `rows` something has open now, from one process scan.
pub fn open_flags(roots: &Roots, rows: &[FoundRow], now: u64) -> Vec<bool> {
    if rows.is_empty() {
        return Vec::new();
    }
    let scan = procs::scan(&roots.proc_root, crate::client::euid(), std::process::id());
    let statuses = procs::statuses(roots, &scan);
    let locks: Vec<String> = if rows.iter().any(|r| r.agent == AgentId::Codex) {
        tail::list_dir(&roots.codex_locks(), super::MAX_LOCKS).into_iter().map(|(name, _)| name).collect()
    } else {
        Vec::new()
    };
    rows.iter()
        .map(|row| match row.agent {
            AgentId::Claude => {
                statuses.get(&row.native_id).is_some_and(|s| s.live)
                    || scan
                        .procs
                        .values()
                        .any(|p| p.comm == Comm::Claude && p.names_claude_session(&row.native_id))
            }
            AgentId::Codex => {
                codex_open(&scan, &row.native_id, &locks, now, row.updated_ms, row.cwd.as_deref(), None)
            }
        })
        .collect()
}

// ---- One scan ----

/// What one scan needs, owned, for the blocking pool.
#[derive(Debug, Clone)]
pub struct ScanJob {
    pub roots: Roots,
    /// `(id, label, canonical path)` of the agent folders.
    pub folders: Vec<(String, String, PathBuf)>,
    /// Thread names from Codex's index; `None`: read them.
    pub titles: Option<HashMap<String, String>>,
    /// Files refused before and unchanged since.
    pub refused: HashMap<PathBuf, Stamp>,
    pub stop: Arc<AtomicBool>,
}

/// What a scan did.
#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    /// Sessions on disk it saw.
    pub seen: u32,
    /// Rows written (new or changed).
    pub written: u32,
    /// Files dropped because they are gone.
    pub forgotten: u32,
    /// It stopped at a bound before it saw everything.
    pub partial: bool,
    /// Names in `archived_sessions` that aren't rollouts where one may be.
    pub ignored: u32,
    pub refused: HashMap<PathBuf, Stamp>,
}

/// One scan: walks the roots, reads what changed, writes the rows and
/// forgets files that are gone. `progress` gets the sessions seen so far.
pub fn run(
    mut job: ScanJob,
    store: &dyn FoundStore,
    progress: &mut dyn FnMut(u32),
) -> io::Result<ScanReport> {
    let roots = &job.roots;
    let mut walk = Walk::default();
    walk.claude(roots);
    walk.days(&roots.codex_sessions(), false);
    walk.archived(&roots.codex_archived());
    if walk.ignored > 0 {
        tracing::info!(
            count = walk.ignored,
            "names in archived_sessions that aren't rollouts were left alone"
        );
    }
    let mut partial = walk.partial;
    // Per agent, the newest first, at most MAX_PER_AGENT files.
    walk.files.sort_by(|a, b| b.meta.mtime_ns.cmp(&a.meta.mtime_ns).then_with(|| a.path.cmp(&b.path)));
    let mut per_agent = [0usize; 2];
    let mut groups: Vec<(String, Vec<Candidate>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut present: HashSet<String> = HashSet::new();
    for c in walk.files {
        present.insert(c.path.to_string_lossy().into_owned());
        let count = &mut per_agent[c.agent as usize];
        if *count >= MAX_PER_AGENT {
            partial = true;
            continue;
        }
        *count += 1;
        let Some(id) = paths::session_id(c.agent, &c.uuid) else { continue };
        match index.get(&id) {
            Some(&at) => groups[at].1.push(c),
            None => {
                index.insert(id.clone(), groups.len());
                groups.push((id, vec![c]));
            }
        }
    }
    let known_files = store.found_files()?;
    let mut known: HashMap<&str, Vec<&FoundFile>> = HashMap::new();
    for (id, file) in &known_files {
        known.entry(id.as_str()).or_default().push(file);
    }
    let titles = match job.titles.take() {
        Some(titles) => titles,
        None if per_agent[AgentId::Codex as usize] > 0 => codex_titles(roots),
        None => HashMap::new(),
    };
    let mut budget = Budget { left: MAX_META_BYTES, out: false };
    let mut report = ScanReport::default();
    let mut batch: Vec<FoundRow> = Vec::with_capacity(BATCH);
    for (id, candidates) in &groups {
        if job.stop.load(Ordering::SeqCst) {
            partial = true;
            break;
        }
        let taken: Vec<&Candidate> =
            candidates.iter().filter(|c| job.refused.get(&c.path).is_none_or(|s| *s != c.meta)).collect();
        if taken.is_empty() {
            continue;
        }
        let unchanged = known.get(id.as_str()).is_some_and(|files| {
            files.len() == taken.len() && taken.iter().all(|c| files.iter().any(|f| same(f, c)))
        });
        if unchanged {
            report.seen += 1;
            continue;
        }
        let row = match candidates[0].agent {
            AgentId::Claude => claude_row(id.clone(), &candidates[0], &job.folders, &mut budget),
            AgentId::Codex => codex_row(
                id.clone(),
                &candidates[0].uuid,
                candidates,
                &titles,
                &job.folders,
                &mut budget,
                &mut job.refused,
            ),
        };
        if let Some(row) = row {
            report.seen += 1;
            batch.push(row);
        } else if budget.out {
            report.seen += 1;
        }
        if batch.len() >= BATCH {
            store.upsert_found(&batch)?;
            report.written += batch.len() as u32;
            batch.clear();
            progress(report.seen);
        }
    }
    if !batch.is_empty() {
        store.upsert_found(&batch)?;
        report.written += batch.len() as u32;
    }
    // Files that are gone; a session keeps its row and its link to a thread.
    let gone: Vec<(String, String)> = known_files
        .iter()
        .filter(|(_, f)| !present.contains(&f.path) && tail::stamp(Path::new(&f.path)).is_none())
        .map(|(id, f)| (id.clone(), f.path.clone()))
        .collect();
    if !gone.is_empty() {
        store.forget_found_files(&gone)?;
    }
    job.refused.retain(|path, _| present.contains(path.to_string_lossy().as_ref()));
    report.forgotten = gone.len() as u32;
    report.partial = partial || budget.out;
    report.ignored = walk.ignored;
    report.refused = job.refused;
    progress(report.seen);
    Ok(report)
}

#[cfg(test)]
mod tests;
