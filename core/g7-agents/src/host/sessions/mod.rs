// SPDX-License-Identifier: MPL-2.0
//! Sessions started outside G7 (a terminal, the Claude or Codex app),
//! followed read-only from the agents' own files (0.1.14 contract §A2).
//!
//! The scan loop runs only while some connection subscribed with `sessions`
//! or watches a session, and only while the host setting "follow sessions"
//! is on. It reads processes and file tails every 5 s and a watched file
//! every 500 ms, with bounded reads, one scan at a time, off the async
//! threads. Nothing from a session file is written anywhere until
//! `session.continue` copies items into a thread of ours.
//!
//! Separately, the import screen (§U4) lists every session on this PC
//! ([`scan`]), shows one ([`import::preview`]) and brings sessions in as
//! threads ([`import::import`]). Those reach the thread store through
//! [`FoundStore`], which the host attaches with [`Sessions::attach_store`].

pub mod claude_files;
pub mod close;
pub mod codex_files;
mod continuing;
pub mod import;
mod listing;
pub mod paths;
pub mod place;
pub mod procs;
mod reader;
pub mod scan;
pub mod tail;
mod watching;
pub mod zst;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::api::*;
use crate::host::db::{FoundFile, FoundPage, FoundQuery, FoundRow};
use crate::host::store::now_ms;
use crate::host::{Config, Host};
use listing::{
    Cached, Ctx, Listed, OpenQuery, ScanJob, claude_source, codex_open, folder_of, last_component, open_now,
    same_but_progress, scan_blocking,
};
use paths::Roots;
use tail::Stamp;
use watching::{Watch, scan_loop};

pub(crate) use reader::{Tail, collect};

/// Tool steps waiting for a result, per session.
pub(crate) const MAX_OPEN_TOOLS: usize = 256;
/// Content blocks of one line that become items.
pub(crate) const MAX_BLOCKS: usize = 64;
/// A rollout written this recently is open.
const RECENT_WRITE_MS: u64 = 90_000;
/// `session.state` for a change of `updated_ms`, `last_seq` or `step` alone.
const STATE_EVERY: Duration = Duration::from_secs(2);
const MAX_PROJECT_FOLDERS: usize = 512;
const MAX_TRANSCRIPTS: usize = 4096;
const MAX_DAY_ENTRIES: usize = 512;
const MAX_LOCKS: usize = 512;
/// A Codex rollout's first line is read up to this.
const MAX_META_LINE: u64 = 1_048_576;
/// `session.read` and `session.continue` read back at most this much.
const MAX_COLLECT: u64 = 8 * 1024 * 1024;
/// Our own process may write the rollout this long after the turn's end.
const OWN_WRITE_SLACK_MS: u64 = 3000;
/// A session no live process holds, whose file says it works or may need
/// you, reads as idle once the file has been quiet this long.
const UNHELD_QUIET_MS: u64 = 10 * 60_000;

/// `seq` for block `index` of the line at `offset`: unique, growing with
/// the file, the same on every read.
pub(crate) fn block_seq(offset: u64, index: usize) -> u64 {
    (offset << 6) | (index.min(MAX_BLOCKS - 1) as u64)
}

/// A command or reminder wrapper (`<command-name>…`, `<environment_context>`).
pub(crate) fn is_wrapper(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with('<') && t.as_bytes().iter().take(64).any(|&b| b == b'>')
}

/// A Unix time a transcript gives in seconds (or already in ms), in ms.
pub(crate) fn epoch_ms(value: &serde_json::Value) -> Option<u64> {
    let t =
        value.as_u64().or_else(|| value.as_f64().filter(|f| *f >= 0.0 && f.is_finite()).map(|f| f as u64))?;
    Some(if t < 100_000_000_000 { t.saturating_mul(1000) } else { t })
}

/// The first non-empty line, trimmed.
pub(crate) fn first_line(text: &str) -> Option<String> {
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_owned)
}

pub(crate) fn text_item(seq: u64, id: &str, kind: ItemKind, text: &str, ts_ms: u64) -> Item {
    let (text, truncated) = clean_cut(text, MAX_ITEM_TEXT);
    Item { text: Some(text), truncated, ..Item::new(seq, cut(id, MAX_ITEM_ID), kind, ts_ms) }
}

/// Where a session is open, in words: "a terminal", "the Claude app".
pub(crate) fn place(agent: AgentId, source: SessionSource) -> &'static str {
    match (source, agent) {
        (SessionSource::Terminal, _) => "a terminal",
        (SessionSource::DesktopApp, AgentId::Claude) => "the Claude app",
        (SessionSource::DesktopApp, AgentId::Codex) => "the Codex app",
        (SessionSource::Other, _) => "another app",
    }
}

/// A session from the Codex app. Its managed daemon can keep a thread loaded
/// and write to it with no trace this host can read (no command line, no
/// lock), so continuing one here could make two writers: refused in 0.1.14.
fn codex_app(agent: AgentId, source: SessionSource) -> bool {
    agent == AgentId::Codex && source == SessionSource::DesktopApp
}

const CODEX_APP_MESSAGE: &str = "Sessions from the Codex app can't be continued here yet.";

/// `BUSY` for a session something else has open.
pub(crate) fn still_open_message(agent: AgentId, source: SessionSource) -> String {
    format!("Still open in {}. Close it there to continue here.", place(agent, source))
}

fn not_found() -> RpcError {
    RpcError::new(ErrorCode::NotFound, "No such session.")
}

/// What the import scan, the preview and the import need from the thread
/// store (`host/db`). The host implements it over its store and attaches it
/// with [`Sessions::attach_store`]; until then `sessions.scan`,
/// `sessions.import` and `session.preview` answer `UNAVAILABLE`.
///
/// Every method may block: they are called from the blocking pool, never
/// from the async threads.
pub trait FoundStore: Send + Sync {
    /// [`crate::host::db::Db::found_files`].
    fn found_files(&self) -> io::Result<Vec<(String, FoundFile)>>;
    /// [`crate::host::db::Db::found`]: a `sessions.scan` page.
    fn found(&self, q: &FoundQuery) -> io::Result<FoundPage>;
    /// One session found, with its files and its link to a thread; `None`
    /// when there is no such row.
    fn found_row(&self, id: &str) -> io::Result<Option<FoundRow>>;
    /// [`crate::host::db::Db::upsert_found`].
    fn upsert_found(&self, rows: &[FoundRow]) -> io::Result<()>;
    /// [`crate::host::db::Db::forget_found_files`].
    fn forget_found_files(&self, files: &[(String, String)]) -> io::Result<()>;
    /// Makes the thread a session becomes and links the session to it
    /// (`found.thread_id`), as one change: its row with
    /// `ThreadCols { found_id, cwd, next_seq, next_turn, read_seq }` from
    /// `thread`, its items and turns, then `thread.state` to clients.
    /// Returns the new thread's id.
    fn bring_in(&self, thread: import::BroughtIn) -> Result<String, RpcError>;
}

/// `UNAVAILABLE` while no store is attached (§U3.3: no file fallback).
fn no_store() -> RpcError {
    RpcError::new(ErrorCode::Unavailable, "G7 couldn't open its thread store.")
}

// ---- The registry ----

#[derive(Debug, Default)]
struct Inner {
    /// In the order `sessions.list` gives.
    list: Vec<Listed>,
    listed_at: Option<Instant>,
    cache: HashMap<String, Cached>,
    index: Option<(Stamp, HashMap<String, String>)>,
    /// What each subscriber last heard per session, and when.
    sent: HashMap<String, (Session, Instant)>,
    /// Each session's state and since when.
    since: HashMap<String, (SessionState, u64)>,
    watches: HashMap<String, Watch>,
    running: bool,
    task: Option<tokio::task::JoinHandle<()>>,
}

/// The sessions-started-elsewhere part of the host.
pub struct Sessions {
    /// Not turned off for this host (`G7_AGENTS_NO_SESSIONS`, or no home).
    enabled: bool,
    /// The user's "Follow sessions started outside G7".
    following: AtomicBool,
    roots: Roots,
    /// One scan or watch tick at a time.
    scan_lock: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
    /// The thread store, for the import screen.
    store: OnceLock<Arc<dyn FoundStore>>,
    /// The import scan: one at a time.
    found_scan: scan::ScanState,
    /// The import job: one at a time.
    job: Mutex<Option<import::JobSlot>>,
    /// Processes `session.close` sent SIGTERM: none gets a second.
    signalled: close::Signalled,
}

impl Sessions {
    pub fn new(config: &Config) -> Sessions {
        Sessions {
            enabled: config.sessions,
            following: AtomicBool::new(true),
            roots: config.session_roots(),
            scan_lock: tokio::sync::Mutex::new(()),
            inner: Mutex::new(Inner::default()),
            store: OnceLock::new(),
            found_scan: scan::ScanState::default(),
            job: Mutex::new(None),
            signalled: close::Signalled::default(),
        }
    }

    /// Gives the import screen its store. Only the first call counts.
    pub fn attach_store(&self, store: Arc<dyn FoundStore>) {
        let _ = self.store.set(store);
    }

    fn found_store(&self) -> Result<Arc<dyn FoundStore>, RpcError> {
        self.store.get().cloned().ok_or_else(no_store)
    }

    /// Where the session reader and the import scan look.
    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn following(&self) -> bool {
        self.following.load(Ordering::SeqCst)
    }

    pub(crate) fn set_following_loaded(&self, on: bool) {
        self.following.store(on, Ordering::SeqCst);
    }

    /// Sessions are followed: allowed for this host and on.
    pub fn active(&self) -> bool {
        self.enabled && self.following()
    }

    /// Stops the scan loop (shutdown).
    pub fn stop(&self) {
        let mut inner = self.lock();
        if let Some(task) = inner.task.take() {
            task.abort();
        }
        inner.running = false;
        inner.watches.clear();
        drop(inner);
        self.found_scan.stop();
        if let Some(job) = self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            job.cancel();
        }
    }
}

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions")
            .field("enabled", &self.enabled)
            .field("following", &self.following)
            .field("roots", &self.roots)
            .field("store", &self.store.get().is_some())
            .finish_non_exhaustive()
    }
}

impl Host {
    fn session_folders(&self) -> Vec<(String, String, PathBuf)> {
        self.folders_list()
            .into_iter()
            .map(|f| {
                let path = std::fs::canonicalize(&f.path).unwrap_or_else(|_| PathBuf::from(&f.path));
                (f.id, f.label, path)
            })
            .collect()
    }

    fn agents_ready(&self) -> [Option<bool>; 2] {
        let Ok(cache) = self.probes.try_lock() else { return [None, None] };
        let blocked = self.lock_reg().login_blocked.clone();
        let ready = |probe: &Option<crate::host::agents::Probe>, agent: AgentId| {
            probe.as_ref().map(|p| p.info.ready() && p.bin.is_some() && !blocked.contains_key(&agent))
        };
        [ready(&cache.claude, AgentId::Claude), ready(&cache.codex, AgentId::Codex)]
    }

    /// Starts the scan loop if something wants sessions and it isn't running.
    pub fn sessions_wake(self: &Arc<Self>) {
        if !self.sessions.active() {
            return;
        }
        let mut inner = self.sessions.lock();
        if inner.running {
            return;
        }
        inner.running = true;
        inner.task = Some(tokio::spawn(scan_loop(Arc::downgrade(self))));
    }

    /// Runs a list scan now; the scan lock must be held.
    async fn scan_locked(self: &Arc<Self>) {
        let job = {
            let ours = self.native_ids();
            let folders = self.session_folders();
            let ready = self.agents_ready();
            let mut inner = self.sessions.lock();
            ScanJob {
                roots: self.sessions.roots.clone(),
                euid: crate::client::euid(),
                host_pid: std::process::id(),
                now: now_ms(),
                ours,
                folders,
                ready,
                cache: std::mem::take(&mut inner.cache),
                index: inner.index.take(),
            }
        };
        let done = tokio::task::spawn_blocking(move || scan_blocking(job)).await;
        let Ok(done) = done else { return };
        if !self.sessions.active() {
            return;
        }
        let mut inner = self.sessions.lock();
        inner.cache = done.cache;
        inner.index = done.index;
        inner.listed_at = Some(Instant::now());
        let mut list = done.list;
        // Where a session ran is known while it runs; keep it once it ends.
        for listed in list.iter_mut().filter(|l| l.ctx.source == SessionSource::Other) {
            if let Some(old) = inner.list.iter().find(|o| o.session.id == listed.session.id)
                && old.ctx.source != SessionSource::Other
            {
                listed.ctx.source = old.ctx.source;
                listed.session.source = old.ctx.source;
            }
        }
        self.publish(&mut inner, list);
    }

    /// A list scan, unless a recent one is good enough.
    async fn scan_if_stale(self: &Arc<Self>) {
        let fresh = |s: &Self| {
            s.sessions
                .lock()
                .listed_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(SESSION_LIST_POLL_MS))
        };
        if fresh(self) {
            return;
        }
        let _scan = self.sessions.scan_lock.lock().await;
        if !fresh(self) {
            self.scan_locked().await;
        }
    }

    /// Sends what changed between the list clients have and `list`, and keeps `list`.
    fn publish(&self, inner: &mut Inner, mut list: Vec<Listed>) {
        let now = now_ms();
        for listed in &mut list {
            let id = listed.session.id.clone();
            let hint = match (&listed.ctx.live, listed.session.open) {
                (Some((_, _, at)), true) if !listed.session.state_guess => *at,
                _ => listed.session.updated_ms,
            };
            let since = match inner.since.get(&id) {
                Some((state, since)) if *state == listed.session.state => *since,
                Some(_) => now,
                None => hint,
            };
            inner.since.insert(id, (listed.session.state, since));
            listed.session.state_since_ms = since;
        }
        list.sort_by(|a, b| {
            a.session
                .rank()
                .cmp(&b.session.rank())
                .then_with(|| b.session.updated_ms.cmp(&a.session.updated_ms))
                .then_with(|| a.session.id.cmp(&b.session.id))
        });
        let ids: HashSet<&str> = list.iter().map(|l| l.session.id.as_str()).collect();
        for old in &inner.list {
            if !ids.contains(old.session.id.as_str()) {
                self.hub.broadcast(&Event::SessionRemoved(SessionRemovedEvent {
                    session_id: old.session.id.clone(),
                }));
            }
        }
        inner.sent.retain(|id, _| ids.contains(id.as_str()));
        inner.since.retain(|id, _| ids.contains(id.as_str()));
        for listed in &list {
            Self::announce(self, inner, &listed.session);
        }
        inner.list = list;
    }

    /// `session.state` for one session when it changed enough to tell.
    fn announce(&self, inner: &mut Inner, session: &Session) {
        let send = match inner.sent.get(&session.id) {
            None => true,
            Some((prev, at)) => {
                prev != session && (!same_but_progress(prev, session) || at.elapsed() >= STATE_EVERY)
            }
        };
        if send {
            inner.sent.insert(session.id.clone(), (session.clone(), Instant::now()));
            self.hub.broadcast(&Event::SessionState(SessionResult { session: session.clone() }));
        }
    }

    /// The listed session `id`, scanning first when the list is stale or
    /// doesn't have it.
    async fn listed(self: &Arc<Self>, id: &str) -> Option<Listed> {
        if !self.sessions.active() || !is_valid_session_id(id) {
            return None;
        }
        let find = |s: &Self| s.sessions.lock().list.iter().find(|l| l.session.id == id).cloned();
        self.scan_if_stale().await;
        if let Some(found) = find(self) {
            return Some(found);
        }
        let _scan = self.sessions.scan_lock.lock().await;
        self.scan_locked().await;
        find(self)
    }

    /// `sessions.list`.
    pub async fn sessions_list(self: &Arc<Self>, limit: usize) -> Vec<Session> {
        if !self.sessions.active() {
            return Vec::new();
        }
        self.scan_if_stale().await;
        self.sessions.lock().list.iter().take(limit).map(|l| l.session.clone()).collect()
    }

    /// `session.read`.
    pub async fn session_read(self: &Arc<Self>, p: SessionReadParams) -> Result<SessionReadResult, RpcError> {
        let listed = self.listed(&p.session_id).await.ok_or_else(not_found)?;
        let limit = p.limit.unwrap_or(DEFAULT_READ_LIMIT).clamp(1, MAX_READ_LIMIT) as usize;
        let ctx = listed.ctx.clone();
        let read = tokio::task::spawn_blocking(move || {
            collect(ctx.agent, &ctx.path, Some(PathBuf::from(&ctx.cwd)), p.before_seq, limit)
        })
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "The read failed."))?;
        let (mut items, mut more_before) = read.map_err(|_| not_found())?;
        let base = serde_json::to_vec(&SessionReadResult {
            session: listed.session.clone(),
            items: Vec::new(),
            more_before: true,
        })
        .map_or(0, |v| v.len());
        let mut budget = MAX_READ_RESULT.saturating_sub(base + 16);
        let mut keep = items.len();
        for (i, item) in items.iter().enumerate().rev() {
            let size = serde_json::to_vec(item).map_or(0, |v| v.len() + 1);
            if size > budget {
                break;
            }
            budget -= size;
            keep = i;
        }
        if keep > 0 {
            items.drain(..keep);
            more_before = true;
        }
        Ok(SessionReadResult { session: listed.session, items, more_before })
    }

    /// A listed session and its newest items (at most [`MAX_ITEMS_KEPT`]), for an export.
    pub(crate) async fn session_items_for_export(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<(Session, Vec<Item>), RpcError> {
        let listed = self.listed(id).await.ok_or_else(not_found)?;
        let ctx = listed.ctx;
        let items = tokio::task::spawn_blocking(move || {
            collect(ctx.agent, &ctx.path, Some(PathBuf::from(&ctx.cwd)), None, MAX_ITEMS_KEPT)
        })
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "The read failed."))?
        .map_err(|_| not_found())?
        .0;
        Ok((listed.session, items))
    }

    /// `settings.get`.
    pub fn settings(&self) -> HostSettings {
        HostSettings {
            follow_sessions: self.sessions.following(),
            keep_awake: self.keep_awake_on(),
            limit_alarm: self.limit_alarm_on(),
        }
    }

    /// `sessions.set_following`: stored, announced, and the scanner stops or starts.
    pub async fn sessions_set_following(self: &Arc<Self>, on: bool) -> Result<HostSettings, RpcError> {
        let _serial = self.folders_lock.lock().await;
        if self.sessions.following() == on {
            return Ok(self.settings());
        }
        let settings = HostSettings { follow_sessions: on, ..self.settings() };
        self.store
            .save_settings(settings)
            .await
            .map_err(|_| RpcError::new(ErrorCode::Internal, "Couldn't save the setting."))?;
        self.sessions.set_following_loaded(on);
        self.hub.broadcast(&Event::SettingsChanged(settings));
        if on {
            self.sessions_wake();
        } else {
            let _scan = self.sessions.scan_lock.lock().await;
            self.hub.clear_watches();
            let mut inner = self.sessions.lock();
            for listed in std::mem::take(&mut inner.list) {
                self.hub
                    .broadcast(&Event::SessionRemoved(SessionRemovedEvent { session_id: listed.session.id }));
            }
            let task = inner.task.take();
            *inner = Inner::default();
            if let Some(task) = task {
                task.abort();
            }
        }
        Ok(settings)
    }
}

#[cfg(test)]
pub(crate) mod tests;
