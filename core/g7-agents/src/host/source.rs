// SPDX-License-Identifier: MPL-2.0
//! Source control in the host (phase 4, §SC5): who may ask for what
//! (§SC5.1), jobs (§SC5.2), what a job leaves in the thread (§SC5.3), "Ask
//! <agent> to write it" (§SC5.4), G7's worktree records (§SC3.8), the
//! summary each thread carries and `git.changed` (§SC3.2), and the daily
//! sweep of G7's own restore-point repositories (§SC1.2).
//!
//! Git and `gh` themselves are `scm`'s. Nothing here runs a command that
//! changes anything unless a person asked for it on a connection allowed
//! to: no timer, no turn's end, no agent, no bridge reaches an Act, except
//! the fetch of a folder whose "Keep in step with the remote" is on.

mod ask;
mod changes;
mod folder;
mod jobs;
mod pulls;
mod rounds;
mod rules;
mod wording;
mod worktrees;

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::api::*;
use crate::host::Host;
use crate::host::scm::{Lines, Method, NoRepo, Reason, Scm, ScmError, Show, Spot, Stop};
use crate::host::threads::err;
use worktrees::{load_records, save_records};

pub use ask::{ask_text, base_ref, review_text, wrote_text};
pub(crate) use rules::check_may;
pub use rules::{Ask, may};
pub use wording::{notice_text, pr_link, repo_key, repo_of, words};
pub use worktrees::Record;

/// The message of every row §SC5.1 refuses.
pub const DONE_ON_LINK: &str = "That is done from G7 Link on this PC.";
/// The host's own refusal words, beside `scm`'s.
pub const THREAD_BUSY: &str = "thread_busy";
pub const SHARED_BUSY: &str = "shared_busy";
pub const JOBS: &str = "jobs";
pub const LIMIT: &str = "limit";

/// How often the folders of the threads a client shows are looked at.
pub const POLL: Duration = Duration::from_secs(2);
const PROGRESS_EVERY: Duration = Duration::from_millis(1000 / JOB_EVENTS_PER_SECOND as u64);
const CHANGED_EVERY: Duration = Duration::from_millis(GIT_CHANGED_MS);
const JOB_KEPT: Duration = Duration::from_millis(JOB_KEPT_MS);
/// At shutdown, how long running jobs' kills may take to be reaped.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);
const SWEEP_EVERY: Duration = Duration::from_secs(86_400);
const SWEEP_BUDGET: Duration = Duration::from_secs(60);
const FOLLOW_FETCH: Duration = Duration::from_millis(FOLLOW_FETCH_MS);
const FOLLOW_CHECKS: Duration = Duration::from_millis(FOLLOW_CHECKS_MS);
const FOLLOW_CHECKS_FOR: Duration = Duration::from_millis(FOLLOW_CHECKS_FOR_MS);
const RECORDS_FILE: &str = "worktrees.json";
const RECORDS_VERSION: u32 = 1;
const SWEPT_FILE: &str = ".swept";

/// Pull requests `pr.list` returned, kept [`PR_LISTED_MS`] (§X6.1).
const MAX_LISTED: usize = 256;
const LISTED_FOR: Duration = Duration::from_millis(PR_LISTED_MS);

/// The methods of §SC7.2 and §X6.3 that are this module's.
pub const METHODS: [&str; 21] = [
    method::GIT_STATUS,
    method::GIT_PATCH,
    method::GIT_REVIEW,
    method::GIT_COMMIT,
    method::GIT_PUSH,
    method::GIT_FETCH,
    method::GIT_BRANCHES,
    method::GIT_SWITCH,
    method::GIT_JOB,
    method::GIT_STOP,
    method::WORKTREE_LIST,
    method::WORKTREE_REMOVE,
    method::GH_STATUS,
    method::PR_VIEW,
    method::PR_CREATE,
    method::PR_MERGE,
    method::PR_READY,
    method::PR_METHODS,
    method::PR_LIST,
    method::PR_DETAIL,
    method::PR_DIFF,
];

// ---- Refusals ----

/// A refusal before anything ran: `data.reason` is the word.
pub(crate) fn refusal(code: ErrorCode, reason: &str) -> RpcError {
    RpcError { data: Some(json!({ "reason": reason })), ..RpcError::new(code, words(reason)) }
}

fn scm_refusal(e: ScmError) -> RpcError {
    let mut refused = refusal(e.reason.code(), e.reason.as_str());
    if e.reason == Reason::PickRemote {
        refused.data = Some(json!({ "reason": e.reason.as_str(), "names": e.lines }));
    }
    refused
}

fn repo_refusal(no: NoRepo) -> RpcError {
    scm_refusal(ScmError::new(no_repo_reason(no)))
}

fn no_repo_reason(no: NoRepo) -> Reason {
    match no {
        NoRepo::None => Reason::NotRepo,
        NoRepo::Refused => Reason::Refused,
        NoRepo::NoGit => Reason::NoGit,
    }
}

/// The reason word of a refusal, if it is one.
pub(crate) fn reason_of(e: &RpcError) -> Option<&str> {
    e.data.as_ref()?.get("reason")?.as_str()
}

// ---- State ----

/// What the host last read of a thread's folder.
#[derive(Debug, Clone, Default)]
struct Known {
    spot: Option<Spot>,
    status: GitStatus,
    /// `git.changed` as last sent, and when.
    shown: Option<GitChangedEvent>,
    shown_at: Option<Instant>,
    /// A `git.changed` waits for the second to pass.
    waiting: bool,
    marks: Marks,
    pr: Option<PrBrief>,
    /// "Keep in step": the last fetch and check read.
    fetched: Option<Instant>,
    checks_read: Option<Instant>,
    pending_since: Option<Instant>,
}

/// `HEAD`'s and the index's modification times.
type Marks = (Option<SystemTime>, Option<SystemTime>);

fn marks_of(spot: &Spot) -> Marks {
    let at = |name: &str| spot.git_dir().join(name).metadata().and_then(|m| m.modified()).ok();
    (at("HEAD"), at("index"))
}

struct Slot {
    /// Without its lines: those are in `lines`.
    job: Job,
    lines: Lines,
    stop: Stop,
    /// The work tree's top level: one job each.
    tree: PathBuf,
    ended: Option<Instant>,
}

impl Slot {
    fn running(&self) -> bool {
        self.job.phase == JobPhase::Running
    }

    /// The job with its lines numbered `from` and later.
    fn snapshot(&self, from: u64) -> Job {
        let (lines, next) = self.lines.since(from);
        let first = next.saturating_sub(lines.len() as u64);
        Job { lines, from: first, dropped: self.lines.dropped(), ..self.job.clone() }
    }
}

/// Source control's state in the host.
#[derive(Default)]
pub struct Source {
    data_dir: PathBuf,
    jobs: Mutex<HashMap<String, Slot>>,
    known: Mutex<HashMap<String, Known>>,
    records: Arc<Mutex<Vec<Record>>>,
    /// Serializes writes of `worktrees.json`; each writes the list as it is then.
    records_write: Arc<Mutex<()>>,
    /// The poll runs one at a time.
    polling: tokio::sync::Mutex<()>,
    sweeping: std::sync::atomic::AtomicBool,
    /// The pull requests `pr.list` returned, newest last, and when (§X6.1).
    listed: Mutex<std::collections::VecDeque<(String, u32, Instant)>>,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source").field("jobs", &self.lock_jobs().len()).finish_non_exhaustive()
    }
}

impl Source {
    /// The worktree records under `data_dir`.
    pub fn load(data_dir: &Path) -> Source {
        Source {
            data_dir: data_dir.to_owned(),
            records: Arc::new(Mutex::new(load_records(data_dir))),
            ..Source::default()
        }
    }

    /// G7's worktrees folder (`$XDG_DATA_HOME/g7-agents/worktrees`).
    pub fn root(&self) -> PathBuf {
        self.data_dir.join("worktrees")
    }

    fn lock_jobs(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_known(&self) -> MutexGuard<'_, HashMap<String, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lock_records(&self) -> MutexGuard<'_, Vec<Record>> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn record(&self, id: &str) -> Option<Record> {
        self.lock_records().iter().find(|r| r.id == id).cloned()
    }

    /// A thread is gone: what was read of it goes, and its worktree is no
    /// longer anyone's (the worktree itself stays).
    pub(crate) fn forget_thread(&self, thread_id: &str) -> bool {
        self.lock_known().remove(thread_id);
        let mut records = self.lock_records();
        let mut changed = false;
        for record in records.iter_mut().filter(|r| r.thread_id.as_deref() == Some(thread_id)) {
            record.thread_id = None;
            changed = true;
        }
        changed
    }

    /// Writes `worktrees.json` as the list is when the write runs (off the async threads).
    fn save(&self) -> tokio::task::JoinHandle<std::io::Result<()>> {
        let (records, serial, data_dir) =
            (self.records.clone(), self.records_write.clone(), self.data_dir.clone());
        tokio::task::spawn_blocking(move || {
            let _serial = serial.lock().unwrap_or_else(PoisonError::into_inner);
            let list = records.lock().unwrap_or_else(PoisonError::into_inner).clone();
            save_records(&data_dir, &list)
        })
    }

    /// [`Source::save`], not waited for.
    pub(crate) fn save_later(&self) {
        let saving = self.save();
        tokio::spawn(async move {
            if !matches!(saving.await, Ok(Ok(()))) {
                tracing::warn!("couldn't save the worktree list");
            }
        });
    }

    /// Jobs ended more than [`JOB_KEPT_MS`] ago are forgotten.
    fn sweep_jobs(jobs: &mut HashMap<String, Slot>) {
        jobs.retain(|_, s| s.ended.is_none_or(|at| at.elapsed() < JOB_KEPT));
    }

    pub(crate) fn running_jobs(&self) -> usize {
        self.lock_jobs().values().filter(|s| s.running()).count()
    }

    /// `pr.list` returned these pull requests at `now`: each may be read
    /// for [`PR_LISTED_MS`]; the newest [`MAX_LISTED`] are kept.
    pub(crate) fn list(&self, rows: impl IntoIterator<Item = (String, u32)>, now: Instant) {
        let mut listed = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        for (repo, number) in rows {
            let key = repo_key(&repo);
            listed.retain(|(r, n, _)| !(*n == number && *r == key));
            listed.push_back((key, number, now));
        }
        let excess = listed.len().saturating_sub(MAX_LISTED);
        listed.drain(..excess);
    }

    /// Whether `pr.list` returned `(repo, number)` less than [`PR_LISTED_MS`] before `now`.
    pub(crate) fn listed(&self, repo: &str, number: u32, now: Instant) -> bool {
        let key = repo_key(repo);
        self.listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|(r, n, at)| *n == number && *r == key && now.saturating_duration_since(*at) < LISTED_FOR)
    }
}

/// A thread as source control sees it.
#[derive(Debug, Clone)]
struct Where {
    cwd: Option<PathBuf>,
    agent_folder: Option<PathBuf>,
    worktree: Option<WorktreeTag>,
    readonly: bool,
    running: bool,
    queued: bool,
    branch: Option<String>,
}

type Work = Pin<Box<dyn Future<Output = Result<JobResult, ScmError>> + Send>>;

/// A worktree's size (bytes, and whether the count stopped at its bound)
/// and its commits on no remote, as `worktree.list` reads them.
type Measured = (Option<(u64, bool)>, Option<u32>);

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params).map_err(|e| err(ErrorCode::BadRequest, e.to_string()))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| err(ErrorCode::Internal, e.to_string()))
}

fn no_thread() -> RpcError {
    err(ErrorCode::NotFound, "No such thread.")
}

fn read_only() -> RpcError {
    err(ErrorCode::Denied, "This thread can be read, not continued.")
}

/// A name a client sends for a branch or remote: one line, no control
/// character, within `max` bytes. `scm` looks it up before it is used.
fn name_ok(name: &str, max: usize) -> bool {
    !name.is_empty() && name.len() <= max && !name.chars().any(|c| c.is_control() || is_stripped_char(c))
}

fn merge_method(m: MergeMethod) -> Method {
    match m {
        MergeMethod::Squash => Method::Squash,
        MergeMethod::Merge => Method::Merge,
        MergeMethod::Rebase => Method::Rebase,
    }
}

fn show_of(s: PrShow) -> Show {
    match s {
        PrShow::Mine => Show::Mine,
        PrShow::Review => Show::Review,
        PrShow::Folder => Show::Folder,
    }
}

fn changed_event(thread_id: &str, status: &GitStatus, pr: Option<PrBrief>) -> GitChangedEvent {
    let ok = status.repo == RepoState::Ok;
    GitChangedEvent {
        thread_id: thread_id.to_owned(),
        branch: status.branch.clone().filter(|_| ok),
        detached: ok && status.detached.is_some(),
        changed: if ok { status.total } else { 0 },
        ahead: status.ahead.filter(|_| ok),
        behind: status.behind.filter(|_| ok),
        pr: pr.filter(|_| ok),
    }
}

impl Host {
    fn scm(&self) -> Result<&Arc<Scm>, RpcError> {
        self.scm.as_ref().ok_or_else(|| refusal(ErrorCode::Unavailable, "no_git"))
    }

    // ---- The methods (§SC7.2) ----

    /// One of [`METHODS`], for a connection of `kind`.
    pub(crate) async fn git_call(
        self: &Arc<Self>,
        kind: ClientKind,
        method_name: &str,
        params: Value,
    ) -> Result<Value, RpcError> {
        match method_name {
            method::GIT_STATUS => {
                check_may(kind, None, Ask::Read)?;
                let p: GitStatusParams = parse(params)?;
                let status = match (p.thread_id, p.folder_id) {
                    (Some(thread), None) => self.git_refresh(&thread).await?.1,
                    (None, Some(folder)) => self.folder_status(&folder).await?,
                    _ => return Err(err(ErrorCode::BadRequest, "Name a thread or a folder.")),
                };
                to_value(&GitStatusResult { status })
            }
            method::GIT_PATCH => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.git_patch(parse(params)?).await?)
            }
            method::GIT_REVIEW => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.git_review(parse(params)?).await?)
            }
            method::GIT_COMMIT => {
                to_value(&GitJobResult { job: self.git_commit(kind, parse(params)?).await? })
            }
            method::GIT_PUSH => to_value(&GitJobResult { job: self.git_push(kind, parse(params)?).await? }),
            method::GIT_FETCH => to_value(&GitJobResult { job: self.git_fetch(kind, parse(params)?).await? }),
            method::GIT_BRANCHES => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.git_branches(parse(params)?).await?)
            }
            method::GIT_SWITCH => {
                to_value(&GitJobResult { job: self.git_switch(kind, parse(params)?).await? })
            }
            method::GIT_JOB => {
                check_may(kind, None, Ask::Read)?;
                let p: GitJobParams = parse(params)?;
                to_value(&GitJobResult { job: self.job_of(&p.job)? })
            }
            method::GIT_STOP => {
                let p: GitJobParams = parse(params)?;
                to_value(&GitJobResult { job: self.job_stop(kind, p)? })
            }
            method::WORKTREE_LIST => {
                check_may(kind, None, Ask::ListWorktrees)?;
                let p: WorktreeListParams = parse(params)?;
                to_value(&WorktreeListResult { worktrees: self.worktree_list(p.folder_id.as_deref()).await? })
            }
            method::WORKTREE_REMOVE => {
                let p: WorktreeRemoveParams = parse(params)?;
                check_may(kind, p.by.as_ref(), Ask::RemoveWorktree)?;
                to_value(&self.worktree_remove(&p.id, p.forget).await?)
            }
            method::GH_STATUS => {
                check_may(kind, None, Ask::Read)?;
                let p: GhStatusParams = parse(params)?;
                to_value(&self.gh_status(p.refresh).await)
            }
            method::PR_VIEW => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.pr_view(parse(params)?).await?)
            }
            method::PR_CREATE => to_value(&GitJobResult { job: self.pr_create(kind, parse(params)?).await? }),
            method::PR_MERGE => to_value(&GitJobResult { job: self.pr_merge(kind, parse(params)?).await? }),
            method::PR_READY => to_value(&self.pr_ready(kind, parse(params)?).await?),
            method::PR_METHODS => {
                check_may(kind, None, Ask::Merge)?;
                let p: ThreadIdParams = parse(params)?;
                let (spot, _) = self.git_known(&p.thread_id).await?;
                let methods = self.scm()?.pr_methods(&spot).await.map_err(scm_refusal)?;
                to_value(&PrMethodsResult {
                    squash: methods.squash,
                    merge: methods.merge,
                    rebase: methods.rebase,
                })
            }
            method::PR_LIST => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.pr_list(parse(params)?).await?)
            }
            method::PR_DETAIL => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.pr_detail(parse(params)?).await?)
            }
            method::PR_DIFF => {
                check_may(kind, None, Ask::Read)?;
                to_value(&self.pr_diff(parse(params)?).await?)
            }
            _ => Err(err(ErrorCode::BadRequest, UNKNOWN_METHOD)),
        }
    }
}

#[cfg(test)]
mod tests;
