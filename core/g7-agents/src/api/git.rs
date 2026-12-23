// SPDX-License-Identifier: MPL-2.0
//! Source control: the folder's status, patches, commits, branches, worktrees and jobs
//! (`cap::GIT`).

use serde::{Deserialize, Serialize};

use super::fields::{is_false, is_zero, lenient};
use super::{Origin, PrInfo};

// ---- Source control records (phase 4, §SC7.1): only from a host that offers `cap::GIT` ----

/// Whether the folder is a repository G7 works in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoState {
    #[default]
    Ok,
    /// Not a repository.
    None,
    /// Git says the folder isn't safe, or it lands outside the folders G7 works in.
    Refused,
    /// No `git` on this PC.
    NoGit,
}

/// What git is in the middle of in the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

/// A changed file's state, between `HEAD` and the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitChange {
    Added,
    Modified,
    Deleted,
    Renamed,
    Type,
    Untracked,
    Conflict,
}

/// How much of a file's change the user staged already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Staged {
    All,
    Part,
    None,
}

/// One changed file, relative to the thread's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFile {
    /// At most [`MAX_GIT_PATH`] bytes; an untracked folder ends in `/`.
    pub path: String,
    /// A rename's old path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub status: GitChange,
    pub staged: Staged,
    /// An untracked folder, one row; ticking it commits what is inside.
    #[serde(default)]
    pub folder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dels: Option<u32>,
    #[serde(default)]
    pub binary: bool,
}

/// A remote, named for people: host and path, never a URL, a user or a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    /// At most [`MAX_REMOTE_NAME`] bytes.
    pub name: String,
    /// At most 140 characters.
    pub label: String,
    /// A folder on this PC: a phone says "a folder on this PC" instead of the label.
    #[serde(default)]
    pub local: bool,
}

/// The last commit on the branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastCommit {
    pub oid7: String,
    /// At most 200 characters.
    pub subject: String,
    pub ms: u64,
}

/// A thread's G7 worktree, as its thread and status show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeTag {
    /// [`WORKTREE_ID_LEN`] lowercase hex digits.
    pub id: String,
    pub branch: String,
    /// At most 64 characters.
    pub label: String,
    /// Its folder is gone.
    #[serde(default)]
    pub missing: bool,
}

/// A folder on GitHub: `owner/name` and the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHub {
    pub repo: String,
    pub host: String,
}

/// The status of a thread's folder (§SC3.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatus {
    pub repo: RepoState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// `HEAD`'s first 7 hex digits when it is detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached: Option<String>,
    /// No commit yet.
    #[serde(default)]
    pub unborn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    /// From what was last fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    /// The remote a push goes to; absent: none, or the client must pick one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// At most [`MAX_REMOTES`].
    #[serde(default)]
    pub remotes: Vec<Remote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub on_default: bool,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub doing: Option<Doing>,
    /// `index.lock` is there: another git command is at work.
    #[serde(default)]
    pub locked: bool,
    /// At most [`MAX_GIT_FILES`].
    #[serde(default)]
    pub files: Vec<GitFile>,
    #[serde(default)]
    pub more: bool,
    /// Files with changes, listed or not.
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    #[serde(default)]
    pub conflicts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LastCommit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeTag>,
    /// When the remote was last fetched (`FETCH_HEAD`'s time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_ms: Option<u64>,
    #[serde(default)]
    pub checked_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<GitHub>,
    /// 16 hex digits; changes when anything a client was shown changes.
    #[serde(default)]
    pub fingerprint: String,
}

/// A branch, local or on a remote (§SC3.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    /// `main`, or `origin/feat` for one only on a remote.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(default)]
    pub current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    /// Checked out in another work tree: its folder's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default)]
    pub last_ms: u64,
}

/// A G7 worktree (§SC3.8), as `worktree.list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub id: String,
    /// The agent folder it was made from.
    pub folder_id: String,
    pub label: String,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    pub created_ms: u64,
    /// Its folder is gone: it can be forgotten.
    #[serde(default)]
    pub missing: bool,
    /// Its size on disk, counted up to a bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// The count stopped at its bound: "over" `bytes`.
    #[serde(default)]
    pub bytes_over: bool,
    /// Its commits on no remote, read when listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<u32>,
    /// Absolute; G7 Link and the launcher only.
    pub path: String,
}

/// What "Ask <agent> to write it" is for, or "Ask <agent> to review it".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Commit,
    Pr,
    /// Review a pull request (phase 6, §X6.4): [`ASK_REVIEW_TEXT`]; it sets
    /// no `ThreadInfo.wrote`. To a host that offers `cap::PR_DETAIL`.
    Review,
}

/// The agent's answer to "Ask <agent> to write it" (`ThreadInfo.wrote`):
/// cleared by the next commit or pull request, the next ask, or after
/// [`WROTE_MS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrote {
    pub purpose: Purpose,
    /// The turn that answered.
    pub turn: u32,
    /// At most [`MAX_WROTE`] bytes: the final answer, fences and a leading
    /// "Subject:" taken off.
    pub text: String,
    pub at_ms: u64,
}

/// What a source-control job does (§SC5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Commit,
    Push,
    Fetch,
    Switch,
    Worktree,
    PrCreate,
    PrMerge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobPhase {
    Running,
    Done,
    Failed,
    Stopped,
}

/// What a job that went through made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oid7: Option<String>,
    /// At most 200 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Files committed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    /// The branch pushed, or switched to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// A push the remote had already: "Already up to date".
    #[serde(default, skip_serializing_if = "is_false")]
    pub up_to_date: bool,
    /// A switch made the branch.
    #[serde(default, skip_serializing_if = "is_false")]
    pub created: bool,
    /// The pull request opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrInfo>,
    /// The pull request merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
}

/// Why a job didn't go through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobError {
    /// A word of §SC3 (`hook`, `behind`, `changed`, …), at most 24 bytes.
    pub reason: String,
    /// At most [`MAX_ERROR_MESSAGE`] bytes.
    pub message: String,
    /// `pick_remote`: the remotes to choose from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// A source-control job (§SC5.2): every commit, push, fetch, switch, new
/// worktree, pull request opened or merged. `git.job` gives every line kept;
/// a `git.progress` event only those new since the last one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    /// [`GIT_JOB_LEN`] lowercase hex digits.
    pub id: String,
    pub thread_id: String,
    pub kind: JobKind,
    pub phase: JobPhase,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// Who asked.
    pub by: Origin,
    /// Cleaned output, oldest first, each at most [`MAX_JOB_LINE`] characters.
    #[serde(default)]
    pub lines: Vec<String>,
    /// The number of `lines[0]`, counting every line the job printed from 0.
    #[serde(default)]
    pub from: u64,
    /// Lines dropped to stay within [`MAX_JOB_LINES`] and [`MAX_JOB_BYTES`].
    #[serde(default)]
    pub dropped: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<JobResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JobError>,
}

// ---- Source control (phase 4, §SC7.2): only to a host that offers `cap::GIT` ----
//
// A refusal is an error whose `data` is `{"reason": <word>}` (and `"names"`
// for `pick_remote`), the words of §SC3 plus the host's own: `thread_busy`,
// `shared_busy`, `jobs` (four run already), `limit` (worktrees). Who may ask
// is the host's: `DENIED` "That is done from G7 Link on this PC." A job that
// ran and failed ends with `Job.error` instead.

/// `git.status`: a thread's folder (its worktree for a worktree thread), or a folder's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusResult {
    pub status: GitStatus,
}

/// `git.patch`: one page of a changed file's uncommitted diff.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPatchParams {
    pub thread_id: String,
    /// A path of the thread's last status.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPatchResult {
    /// At most [`MAX_PATCH_PAGE`] bytes, cut at a line end.
    pub patch: String,
    /// Where the next page starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// Past [`MAX_PATCH_FILE`]: the rest isn't served.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub binary: bool,
    /// An untracked folder: no patch, the first names inside (at most 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// An untracked folder: names past `names`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_names: u32,
}

/// `git.review`: pins the picked files as they are now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitReviewParams {
    pub thread_id: String,
    /// 1 to [`MAX_COMMIT_PATHS`] paths of the last status; or `all`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedFile {
    pub path: String,
    pub bytes: u64,
    #[serde(default)]
    pub folder: bool,
    /// An untracked folder's entries.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub entries: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitReviewResult {
    /// 16 hex digits: pass it as `git.commit`'s `review`.
    pub review: String,
    /// The status the review was made against.
    pub fingerprint: String,
    pub files: Vec<ReviewedFile>,
    /// A folder past 2,000 entries: only the PC may commit this.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pc_only: bool,
}

/// `git.commit`: the picked files, whole, as they are on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommitParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Everything in the folder (offered when the list was cut).
    #[serde(default, skip_serializing_if = "is_false")]
    pub all: bool,
    /// 1 to [`MAX_COMMIT_MESSAGE`] bytes after trimming.
    pub message: String,
    /// A `git.review` id: refused with `changed` unless the files still are
    /// what was reviewed. Required when `by` is a phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// Who asked; absent: this PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// The reply of every method that starts or reads a job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitJobResult {
    pub job: Job,
}

/// `git.push`: the current branch to its remote, never forced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPushParams {
    pub thread_id: String,
    /// A remote the status listed (after `pick_remote`); absent: the branch's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `git.fetch`: the branch's remote; no prune, no tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFetchParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `git.branches`: of a thread's folder or a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitBranchesParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    /// A case-folded substring, at most [`MAX_BRANCH_QUERY`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitBranchesResult {
    /// At most [`MAX_BRANCHES`]: local first, then those only on a remote.
    pub branches: Vec<Branch>,
    #[serde(default)]
    pub more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

/// `git.switch`: to a local branch, a remote one (`track`), or a new one (`create`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitSwitchParams {
    pub thread_id: String,
    /// A name `git.branches` listed (`origin/feat` with `track`), or the new one's.
    pub branch: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub create: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub track: bool,
    /// The person agreed that changes go along (G7 Link on this PC only).
    #[serde(default, skip_serializing_if = "is_false")]
    pub carry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `git.job` and `git.stop`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitJobParams {
    pub job: String,
    /// `git.stop`: who asks (the job's device, or G7 Link on this PC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeListResult {
    /// At most [`MAX_WORKTREES`].
    pub worktrees: Vec<Worktree>,
}

/// `worktree.remove` (G7 Link on this PC only): deletes its folder; the
/// branch stays. `forget`: drops a `missing` record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRemoveParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub forget: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRemoveResult {
    /// Its branch's commits on no remote; they stay on the branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<u32>,
}
