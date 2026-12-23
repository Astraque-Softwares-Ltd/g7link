// SPDX-License-Identifier: MPL-2.0
//! The thread registry: threads and their state machine, items and deltas,
//! approvals (single use, first answer wins), folders, and the agent
//! sessions behind each thread.
//!
//! Everything here runs under one lock with no awaits held, and every event
//! a thread produces is broadcast while that lock is held, so each thread's
//! events reach clients in order.

mod approvals;
mod bridge;
mod entry;
mod events;
mod folders;
mod listing;
mod questions;
mod start;
mod turns;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};

use crate::api::*;
use crate::host::agents::{self, Answer, Probe, QuestionReply, SessionCmd};
use crate::host::db::{Db, LoadedThread};
use crate::host::notify::Note;
use crate::host::store::{Store, now_ms};
use crate::host::{Answered, Host, env};

pub(crate) use entry::{title_of, tool_item};

const RESTART_NOTICE: &str = "Stopped: the agent host restarted.";
/// Reviews held for steps the agent hasn't reported yet, at most.
const MAX_HELD_REVIEWS: usize = 32;
/// A denial's words that couldn't go to Codex as the next turn.
pub const REPLY_NOT_SENT: &str = "Your reply wasn't sent.";
/// A tool step copied from a session that never finished.
pub const UNFINISHED_OUTPUT: &str = "Stopped before it finished.";
/// `thread.state` for a change of `step` alone is sent at most this often.
const STEP_EVERY: Duration = Duration::from_secs(1);
/// A steer the agent neither took in nor started a turn for this long
/// after its turn ended no longer holds the queue back.
const STEER_GRACE: Duration = Duration::from_secs(10);

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut out = String::with_capacity(bytes * 2);
    for _ in 0..bytes {
        out.push_str(&format!("{:02x}", rand::random::<u8>()));
    }
    out
}

pub(crate) struct Session {
    pub(crate) generation: u64,
    pub(crate) cmds: mpsc::UnboundedSender<SessionCmd>,
    pub(crate) bridge_token: Option<String>,
}

/// Assistant text, or thinking, being streamed.
struct Stream {
    item: Item,
    /// Bytes already sent as deltas.
    sent: usize,
    /// Text not yet sent.
    pending: String,
    /// Its item went out when it opened (thinking does, so clients without
    /// `items2` see its step at once): the next version is `rev + 1`.
    shown: bool,
}

impl Stream {
    fn new(item: Item, shown: bool) -> Self {
        Self { item, sent: 0, pending: String::new(), shown }
    }
}

/// A denial's words waiting to go to Codex as the next turn (§P8.3).
#[derive(Debug, Clone)]
struct FollowUp {
    text: String,
    by: Origin,
    deny_of: Option<String>,
}

#[derive(Default)]
pub(crate) struct Turn {
    interrupt_requested: bool,
    /// The turn proposed a plan: it ends with "Plan ready".
    plan_ready: bool,
    /// The agent's ids for items (stream keys, tool use ids) → our seq.
    keys: HashMap<String, u64>,
    streams: BTreeMap<u64, Stream>,
    /// Tool steps not yet ended.
    tools: HashMap<u64, Item>,
    /// Tool steps whose approval was denied, expired or cancelled.
    refused_tools: HashSet<u64>,
    /// How each running tool step is shown as the thread's `step`.
    tool_steps: HashMap<u64, String>,
    /// Reviews of steps the agent hasn't reported yet, by the step's key.
    reviews: HashMap<String, ToolReview>,
    /// Assistant messages done in this turn whose phase isn't known yet.
    unphased: BTreeMap<u64, Item>,
    flush_scheduled: bool,
    last_text: Option<String>,
    final_text: Option<String>,
}

pub struct Entry {
    pub info: ThreadInfo,
    next_seq: u64,
    /// The folder's path when the thread was loaded or started.
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) session: Option<Session>,
    pub(crate) turn: Turn,
    /// The running or last turn's number, 1-based; 0 for a thread stored
    /// before turns were numbered, until its next turn.
    turn_no: u32,
    /// Such a thread's `user` items: its next turn is one more.
    users_before: u32,
    follow_up: Option<FollowUp>,
    allow_edits: bool,
    allow_commands: HashSet<String>,
    /// When this thread's last agent process exited (Unix ms).
    process_ended_ms: u64,
    /// The `step` clients last heard, and when.
    step_announced: Option<String>,
    step_sent: Option<Instant>,
    step_timer: bool,
    /// Messages steered into a turn the agent hasn't taken in yet, oldest first.
    pub(crate) steering: Vec<Item>,
    /// The newest plan while it is proposed.
    pub(crate) plan: Option<Item>,
    /// The folder's MCP switch when the running process started.
    mcp_on: bool,
    /// What its `unread` is made of.
    pub(crate) marks: crate::host::marks::Marks,
    /// The copy of the agent's session its next process continues
    /// (`fork::LaunchHint`, encoded), until that process reports its id.
    /// Never sent to a client.
    pub(crate) pending_fork: Option<String>,
    /// What the store keeps beside `info` that the host doesn't change here.
    pub(crate) kept: Kept,
    /// The row of the running or last turn, as stored.
    pub(crate) row: Option<crate::host::db::TurnRow>,
    /// Held while a restore point of this thread is being taken: the next
    /// turn's waits for the last one's.
    pub(crate) captures: Arc<tokio::sync::Mutex<()>>,
    /// A worktree thread's working directory root (its worktree, and the
    /// agent folder's sub-folder of the repository); `None` for the rest.
    pub(crate) worktree_dir: Option<PathBuf>,
    /// "Ask <agent> to write it" waits for this turn's answer (§SC5.4).
    pub(crate) asked: Option<(Purpose, u32)>,
}

/// A thread's stored columns the registry only carries.
#[derive(Debug, Clone, Default)]
pub(crate) struct Kept {
    /// A brought-in thread's working directory outside every folder.
    pub cwd: Option<String>,
    /// When it was archived.
    pub archived_ms: Option<u64>,
    /// The session it was brought in from.
    pub found_id: Option<String>,
    /// The native id before the last rewind, while it can be undone.
    pub prior_native_id: Option<String>,
}

/// A new worktree a `thread.start` works in (§SC3.8).
#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    /// The thread's id, chosen before the worktree was made.
    pub id: String,
    /// Its working directory.
    pub dir: PathBuf,
    pub worktree: WorktreeTag,
}

/// What `session.continue` hands the registry.
#[derive(Debug)]
pub(crate) struct Continued {
    pub agent: AgentId,
    pub folder_id: String,
    pub subdir: Option<String>,
    pub title: String,
    pub mode: Mode,
    pub origin: Origin,
    /// The session's UUID: Claude's session id, Codex's thread id.
    pub native_id: String,
    /// Oldest first.
    pub items: Vec<Item>,
    pub notice: String,
}

pub struct PendingApproval {
    approval: Approval,
    reply: Option<oneshot::Sender<Answer>>,
    raw_command: Option<String>,
    tool_seq: Option<u64>,
    bridge_tool_use_id: Option<String>,
    generation: u64,
    /// Asking order, for showing the oldest first.
    order: u64,
    /// Answered by the thread's "Always allow" rule.
    by_rule: bool,
}

/// A question waiting for the user (§Q4.4).
pub struct PendingQuestion {
    question: Question,
    reply: Option<oneshot::Sender<QuestionReply>>,
    item: Item,
    generation: u64,
    bridge_tool_use_id: Option<String>,
}

impl std::fmt::Debug for PendingQuestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingQuestion").field("thread_id", &self.question.thread_id).finish_non_exhaustive()
    }
}

pub struct Registry {
    pub folders: Vec<Folder>,
    folder_exists: HashMap<String, bool>,
    pub threads: HashMap<String, Entry>,
    approvals: HashMap<String, PendingApproval>,
    questions: HashMap<String, PendingQuestion>,
    answered: Answered,
    pub(crate) bridges: HashMap<String, (String, u64)>,
    next_generation: u64,
    next_order: u64,
    pub login_blocked: HashMap<AgentId, String>,
    /// `thread.start` keys taken, with the thread each started and when.
    start_keys: HashMap<String, (String, u64)>,
    /// Threads that were running when the host last stopped.
    pub(crate) recovered: Vec<String>,
    approval_lifetime_ms: u64,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.info.id)
            .field("state", &self.info.state)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PendingApproval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingApproval").field("thread_id", &self.approval.thread_id).finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("threads", &self.threads.len())
            .field("approvals", &self.approvals.len())
            .finish_non_exhaustive()
    }
}

pub(crate) fn emit_item(host: &Host, thread_id: &str, item: &Item) {
    host.store.append_item(thread_id, item);
    host.hub.broadcast(&Event::ThreadItem(ThreadItemEvent {
        thread_id: thread_id.to_owned(),
        item: item.clone(),
    }));
}

pub(crate) fn emit_state(host: &Host, entry: &mut Entry) {
    crate::host::marks::settle(host, entry);
    host.awake.working(&entry.info.id, entry.info.state == State::Working);
    entry.info.step = entry.current_step();
    entry.step_announced = entry.info.step.clone();
    entry.step_sent = Some(Instant::now());
    host.store.save_thread(&entry.info, entry.cols());
    host.hub.broadcast(&Event::ThreadState(ThreadResult { thread: entry.info.clone() }));
}

/// The working directory of a thread in `folder`: the folder itself, or
/// `subdir` inside it, which must still be inside it once links are resolved.
pub(crate) fn thread_dir(folder: &Path, subdir: Option<&str>) -> Option<PathBuf> {
    let Some(subdir) = subdir.filter(|s| !s.is_empty()) else { return Some(folder.to_owned()) };
    let rel = Path::new(subdir);
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let base = std::fs::canonicalize(folder).ok()?;
    let dir = std::fs::canonicalize(base.join(rel)).ok()?;
    (dir.starts_with(&base) && dir.is_dir()).then_some(dir)
}

/// `subdir` for a working directory inside a folder: `None` when they are
/// the same, an error for anything but plain components.
pub(crate) fn subdir_of(dir: &Path, folder: &Path) -> Result<Option<String>, ()> {
    let rel = dir.strip_prefix(folder).map_err(|_| ())?;
    if rel.as_os_str().is_empty() {
        return Ok(None);
    }
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(());
    }
    rel.to_str().map(|s| Some(s.to_owned())).ok_or(())
}

pub(crate) fn notify(host: &Host, note: Note) {
    if let Some(notifier) = &host.notifier {
        notifier.send(note);
    }
}

/// Posts a "needs you" or "finished" notification, unless a launcher or G7
/// Link shows that thread to the user right now, or a phone does (G7 Link's
/// `ui.presence`): then the thread's notification, if one is up, is taken
/// down instead. Clients still get every event, so lists, badges and phones
/// change as usual.
pub(crate) fn notify_unless_viewed(host: &Host, thread_id: &str, note: Note) {
    if host.hub.viewed(thread_id) {
        notify(host, Note::Removed { thread_id: thread_id.to_owned() });
    } else {
        notify(host, note);
    }
}

pub(crate) fn err(code: ErrorCode, message: impl AsRef<str>) -> RpcError {
    RpcError::new(code, message)
}

impl Registry {
    /// Reads the folders and the thread database (none: no threads). Threads
    /// that were running become `interrupted`, and the oldest threads past
    /// [`MAX_THREADS_STORED`] are pruned.
    pub fn load(store: &Store, mut db: Option<&mut Db>, approval_lifetime_ms: u64) -> Registry {
        let folders = store.load_folders();
        let stored = match db.as_deref() {
            Some(db) => db.load_threads().unwrap_or_else(|e| {
                tracing::warn!("couldn't read the threads: {e}");
                Vec::new()
            }),
            None => Vec::new(),
        };
        let mut threads = HashMap::new();
        let mut recovered = Vec::new();
        for loaded in stored {
            let mut entry = Self::entry_from(loaded, &folders);
            if entry.info.state.is_running() {
                recovered.push(entry.info.id.clone());
                entry.set_state(State::Interrupted);
                let item = entry.notice(RESTART_NOTICE);
                if let Some(db) = db.as_deref_mut() {
                    let saved = db
                        .append_item(&entry.info.id, &item)
                        .and_then(|()| db.save_thread(&entry.info, &entry.cols()));
                    if let Err(e) = saved {
                        tracing::warn!("couldn't save a thread: {e}");
                    }
                }
            }
            threads.insert(entry.info.id.clone(), entry);
        }
        let mut registry = Registry {
            folder_exists: folders.iter().map(|f| (f.id.clone(), Path::new(&f.path).is_dir())).collect(),
            folders,
            threads,
            approvals: HashMap::new(),
            questions: HashMap::new(),
            answered: Answered::default(),
            bridges: HashMap::new(),
            next_generation: 1,
            next_order: 0,
            login_blocked: HashMap::new(),
            start_keys: HashMap::new(),
            recovered,
            approval_lifetime_ms,
        };
        for id in registry.prunable() {
            registry.threads.remove(&id);
            if let Some(Err(e)) = db.as_deref_mut().map(|db| db.delete_thread(&id)) {
                tracing::warn!("couldn't delete a thread: {e}");
            }
        }
        registry
    }

    /// A stored thread as the registry holds it: nothing pending, a queue
    /// held, an ended snooze over.
    pub(crate) fn entry_from(loaded: LoadedThread, folders: &[Folder]) -> Entry {
        let LoadedThread { mut info, cols, prior_native_id, max_turn, users, plan } = loaded;
        info.pending = 0;
        info.asking = 0;
        info.step = None;
        // Its agent's process is gone, and what it listened on with it; no run outlives a host.
        info.ports.clear();
        info.runs.clear();
        // A queue that outlived its host waits for the user.
        info.queue_held = !info.queued.is_empty();
        if info.state_since_ms == 0 {
            info.state_since_ms = info.updated_ms;
        }
        if info.snoozed_until_ms.is_some_and(|until| until <= now_ms()) {
            info.snoozed_until_ms = None;
        }
        // A worktree thread's comes from its record (`Host::attach_worktrees`).
        let cwd = folders
            .iter()
            .find(|f| f.id == info.folder_id)
            .filter(|_| info.worktree.is_none())
            .and_then(|f| thread_dir(Path::new(&f.path), info.subdir.as_deref()));
        let mut entry = Entry::new(info, cols.next_seq, cwd);
        // Turns go on from the next number, which counts rewound ones too.
        entry.turn_no = cols.next_turn.saturating_sub(1).max(max_turn);
        entry.users_before = if cols.next_turn > 1 { 0 } else { users };
        entry.plan = plan;
        entry.info.turns = max_turn;
        entry.marks.read_seq = cols.read_seq;
        entry.marks.unread_mark = cols.unread_mark;
        entry.info.unread = entry.marks.unread(&entry.info);
        entry.pending_fork = cols.pending_fork;
        entry.kept =
            Kept { cwd: cols.cwd, archived_ms: cols.archived_ms, found_id: cols.found_id, prior_native_id };
        entry
    }

    /// Where the thread's files are: its worktree for a worktree thread
    /// (none when that is gone), else its folder and sub-folder.
    pub(crate) fn work_dir(&self, entry: &Entry) -> Option<PathBuf> {
        if entry.info.worktree.is_some() {
            let dir = entry.worktree_dir.as_deref()?;
            return thread_dir(dir, entry.info.subdir.as_deref());
        }
        self.folders
            .iter()
            .find(|f| f.id == entry.info.folder_id)
            .and_then(|f| thread_dir(Path::new(&f.path), entry.info.subdir.as_deref()))
    }

    /// The thread a `thread.start` with `key` started within [`SEND_KEY_MS`].
    pub(crate) fn started_by_key(&mut self, key: &str, now_ms: u64) -> Option<ThreadInfo> {
        self.start_keys.retain(|_, (_, at)| now_ms.saturating_sub(*at) < SEND_KEY_MS);
        let (thread, _) = self.start_keys.get(key)?;
        self.threads.get(thread).map(|e| e.info.clone())
    }

    pub(crate) fn keep_start_key(&mut self, key: String, thread_id: &str, now_ms: u64) {
        self.start_keys.insert(key, (thread_id.to_owned(), now_ms));
    }

    /// Threads past the limit, oldest not running first.
    fn prunable(&self) -> Vec<String> {
        let excess = self.threads.len().saturating_sub(MAX_THREADS_STORED);
        if excess == 0 {
            return Vec::new();
        }
        let mut idle: Vec<(&String, (bool, u64))> = self
            .threads
            .iter()
            .filter(|(_, e)| !e.info.state.is_running() && !e.info.pinned)
            .map(|(id, e)| (id, (!e.info.archived, e.info.updated_ms)))
            .collect();
        idle.sort_by_key(|(_, key)| *key);
        idle.into_iter().take(excess).map(|(id, _)| id.clone()).collect()
    }

    pub(crate) fn running(&self) -> (usize, HashMap<AgentId, usize>) {
        let mut total = 0;
        let mut per = HashMap::new();
        for entry in self.threads.values().filter(|e| e.info.state.is_running()) {
            total += 1;
            *per.entry(entry.info.agent).or_insert(0) += 1;
        }
        (total, per)
    }

    fn pending_for(&self, thread_id: &str) -> usize {
        self.approvals.values().filter(|p| p.approval.thread_id == thread_id).count()
    }

    /// The thread's waiting approvals, oldest first.
    fn pending_list(&self, thread_id: &str) -> Vec<Approval> {
        let mut list: Vec<&PendingApproval> =
            self.approvals.values().filter(|p| p.approval.thread_id == thread_id).collect();
        list.sort_by_key(|p| p.order);
        list.into_iter().map(|p| p.approval.clone()).collect()
    }
}

impl Host {
    pub fn any_running(&self) -> bool {
        self.lock_reg().threads.values().any(|e| e.info.state.is_running())
    }

    pub(crate) fn busy_message(
        &self,
        agent: AgentId,
        total: usize,
        per: &HashMap<AgentId, usize>,
    ) -> Option<String> {
        if total >= MAX_RUNNING {
            return Some(format!(
                "{} is already running {MAX_RUNNING} threads. Stop one to start another.",
                self.hostname
            ));
        }
        if per.get(&agent).copied().unwrap_or(0) >= MAX_RUNNING_PER_AGENT {
            return Some(format!(
                "{} is already running {MAX_RUNNING_PER_AGENT} {} threads. Stop one to start another.",
                self.hostname,
                agent.display_name()
            ));
        }
        None
    }

    // ---- Agents ----

    /// Both probes, from the cache unless stale or `refresh`.
    pub async fn probe(&self, refresh: bool) -> [Probe; 2] {
        let mut cache = self.probes.lock().await;
        let stale = cache.at.is_none_or(|at| at.elapsed() >= Duration::from_millis(PROBE_CACHE_MS));
        if refresh || stale || cache.claude.is_none() || cache.codex.is_none() {
            let (mut claude, (mut codex, codex_limits)) = tokio::join!(
                agents::probe_claude(self.config.claude_bin.as_deref(), &self.config.env),
                agents::probe_codex(self.config.codex_bin.as_deref(), &self.config.env),
            );
            // Claude's models and commands: asked once per CLI version (§Q4.1).
            if claude.info.installed
                && claude.info.problem.is_none()
                && let Some(bin) = claude.bin.clone()
            {
                let known = cache.claude_catalog.as_ref().is_some_and(|(v, _)| *v == claude.info.version);
                if refresh || !known {
                    let child_env = env::child_env(AgentId::Claude, self.config.env.iter().cloned());
                    let catalog =
                        crate::host::catalog::probe_claude(&bin, &child_env, &self.config.data_dir).await;
                    let catalog = catalog.unwrap_or_default();
                    self.lock_commands().set_claude_probe(&catalog.commands);
                    cache.claude_catalog = Some((claude.info.version.clone(), catalog));
                }
                if let Some((_, catalog)) = &cache.claude_catalog {
                    claude.info.models = catalog.models.clone();
                    claude.commands = catalog.commands.clone();
                }
            }
            // The modes follow the models (Claude's Auto) and abilities (Plan).
            claude.info.modes = crate::host::catalog::modes(&claude.info);
            codex.info.modes = crate::host::catalog::modes(&codex.info);
            if let Some(limits) = codex_limits {
                self.keep_limits(AgentId::Codex, limits);
            }
            if refresh {
                let mut reg = self.lock_reg();
                for probe in [&claude, &codex] {
                    if probe.info.ready() {
                        reg.login_blocked.remove(&probe.info.id);
                    }
                }
            }
            cache.claude = Some(claude);
            cache.codex = Some(codex);
            cache.at = Some(std::time::Instant::now());
        }
        let mut probes = [
            cache.claude.clone().unwrap_or_else(|| Probe::missing(AgentId::Claude)),
            cache.codex.clone().unwrap_or_else(|| Probe::missing(AgentId::Codex)),
        ];
        {
            let reg = self.lock_reg();
            for probe in &mut probes {
                if let Some(message) = reg.login_blocked.get(&probe.info.id) {
                    probe.info.signed_in = false;
                    probe.info.problem = Some(clean_cut(message, MAX_PROBLEM).0);
                }
            }
        }
        for probe in &mut probes {
            probe.info.limits = self.limits_of(probe.info.id);
        }
        let shown: Vec<AgentInfo> = probes.iter().map(|p| p.info.clone()).collect();
        if cache.shown.as_ref() != Some(&shown) {
            if cache.shown.is_some() {
                self.hub.broadcast(&Event::AgentsChanged(AgentsListResult { agents: shown.clone() }));
            }
            cache.shown = Some(shown);
        }
        probes
    }

    pub async fn agents(&self, refresh: bool) -> Vec<AgentInfo> {
        self.probe(refresh).await.into_iter().map(|p| p.info).collect()
    }
}

#[cfg(test)]
pub(crate) use testing::{test_entry, test_info};
#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests;
