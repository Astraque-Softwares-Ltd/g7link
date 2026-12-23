// SPDX-License-Identifier: MPL-2.0
//! Bodies of source control (`docs/protocol/agents.md` §8): a thread's
//! folder's git status and its uncommitted diff, a review of the files a
//! phone read before it commits them, commits, pushes, fetches, branches,
//! the branch's pull request and the lists of pull requests, and "Ask the
//! agent to write it". Plain protocol v1: no capability, governed by the
//! `agents` toggle; push and opening a pull request also by `agent_push`.
//!
//! A phone never receives a remote's URL, an absolute path, a worktree's
//! path, a remote that is a folder on the PC by its path, or an account
//! name: the PC's core makes every answer fit before it leaves. A phone can
//! never ask for a merge, a worktree, a switch that takes changes along, or
//! "keep in step with the remote": no message says it. A word this build
//! doesn't know reads as absent where a field may be absent.

mod branches;
mod changes;
mod job;
mod pull_request;
mod pull_request_detail;
mod status;

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{
    clean_agent_text, is_agent_word, is_bidi_control, is_lower_hex, is_relative_path, is_valid_agent_id,
};

pub use branches::*;
pub use changes::*;
pub use job::*;
pub use pull_request::*;
pub use pull_request_detail::*;
pub use status::*;

/// Limits and wire words of §8's git messages.
pub mod git {
    /// Files in a status a phone gets: the first.
    pub const MAX_FILES: usize = 500;
    /// The most of one file's patch a phone gets; the PC stops there and
    /// sets `truncated`.
    pub const MAX_PATCH_BYTES: usize = 1024 * 1024;
    /// Names an untracked folder's patch lists.
    pub const MAX_FOLDER_NAMES: usize = 50;
    /// Paths one review pins.
    pub const MAX_REVIEW_PATHS: usize = 200;
    /// A commit message, in bytes.
    pub const MAX_MESSAGE_BYTES: usize = 8192;
    /// A branch's name (`main`, `origin/feat`).
    pub const MAX_BRANCH_BYTES: usize = 255;
    /// Branches in a `agent.git.branches` answer.
    pub const MAX_BRANCHES: usize = 200;
    /// An `agent.git.branches` query.
    pub const MAX_QUERY_BYTES: usize = 100;
    /// Remotes in a status.
    pub const MAX_REMOTES: usize = 8;
    /// A remote's name (`origin`).
    pub const MAX_REMOTE_NAME_BYTES: usize = 64;
    /// A remote's label: host and path, never a URL.
    pub const MAX_REMOTE_LABEL_BYTES: usize = 140;
    /// The last commit's subject.
    pub const MAX_SUBJECT_BYTES: usize = 200;
    /// A worktree's label.
    pub const MAX_WORKTREE_LABEL_BYTES: usize = 64;
    /// `github.repo` (`owner/name`) and a pull request row's `repo`.
    pub const MAX_REPO_BYTES: usize = 140;
    /// A host's name (`github.com`).
    pub const MAX_HOST_BYTES: usize = 255;
    /// A status's `fingerprint`: lowercase hex digits.
    pub const FINGERPRINT_BYTES: usize = 16;
    /// A short commit id: 7 to 40 lowercase hex digits.
    pub const MIN_OID_BYTES: usize = 7;
    pub const MAX_OID_BYTES: usize = 40;
    /// A job's id, and a review's: lowercase hex digits.
    pub const JOB_ID_BYTES: usize = 16;
    pub const REVIEW_BYTES: usize = 16;
    /// A job's lines a phone gets: the newest, at most this many and
    /// [`MAX_JOB_TEXT_BYTES`] in all.
    pub const MAX_JOB_LINES: usize = 40;
    pub const MAX_JOB_TEXT_BYTES: usize = 8 * 1024;
    /// One line of a job's output, in characters.
    pub const MAX_LINE_CHARS: usize = 512;
    /// A job's or a refusal's `reason`: `[a-z0-9_]`.
    pub const MAX_REASON_BYTES: usize = 24;
    /// A job's error `message`.
    pub const MAX_ERROR_MESSAGE_BYTES: usize = 200;
    /// Remote names a `pick_remote` error offers.
    pub const MAX_PICK_NAMES: usize = 8;
    /// What the agent wrote when asked (`AgentThread.wrote`).
    pub const MAX_WROTE_BYTES: usize = 8192;
    /// Reviews the PC keeps for one phone, and how long each.
    pub const MAX_REVIEWS: usize = 4;
    pub const REVIEW_LIFE_MS: u64 = 10 * 60 * 1000;
    /// The per-device toggle on the PC that lets a phone push and open pull
    /// requests (off by default; counts only while `agents` is on).
    pub const PUSH_TOGGLE: &str = "agent_push";

    /// A status's `repo`.
    pub mod repo {
        pub const OK: &str = "ok";
        /// Not in a git repository.
        pub const NONE: &str = "none";
        /// Git says the folder isn't safe, or it lands outside the folders G7 works in.
        pub const REFUSED: &str = "refused";
        /// Git isn't installed on the PC.
        pub const NO_GIT: &str = "no_git";
        pub const ALL: &[&str] = &[OK, NONE, REFUSED, NO_GIT];
    }

    /// What git is in the middle of (`doing`).
    pub mod doing {
        pub const MERGE: &str = "merge";
        pub const REBASE: &str = "rebase";
        pub const CHERRY_PICK: &str = "cherry_pick";
        pub const REVERT: &str = "revert";
        pub const BISECT: &str = "bisect";
        pub const ALL: &[&str] = &[MERGE, REBASE, CHERRY_PICK, REVERT, BISECT];
    }

    /// A changed file's `status`.
    pub mod file_status {
        pub const ADDED: &str = "added";
        pub const MODIFIED: &str = "modified";
        pub const DELETED: &str = "deleted";
        pub const RENAMED: &str = "renamed";
        /// Its type changed (a file became a link).
        pub const TYPE: &str = "type";
        pub const UNTRACKED: &str = "untracked";
        pub const CONFLICT: &str = "conflict";
        pub const ALL: &[&str] = &[ADDED, MODIFIED, DELETED, RENAMED, TYPE, UNTRACKED, CONFLICT];
    }

    /// How much of a file's change the user staged already (`staged`).
    pub mod staged {
        pub const ALL_OF_IT: &str = "all";
        pub const PART: &str = "part";
        pub const NONE: &str = "none";
        pub const ALL: &[&str] = &[ALL_OF_IT, PART, NONE];
    }

    /// What a job does (`kind`).
    pub mod kind {
        pub const COMMIT: &str = "commit";
        pub const PUSH: &str = "push";
        pub const FETCH: &str = "fetch";
        pub const SWITCH: &str = "switch";
        pub const WORKTREE: &str = "worktree";
        pub const PR_CREATE: &str = "pr_create";
        pub const PR_MERGE: &str = "pr_merge";
        pub const ALL: &[&str] = &[COMMIT, PUSH, FETCH, SWITCH, WORKTREE, PR_CREATE, PR_MERGE];
    }

    /// Where a job stands (`phase`).
    pub mod phase {
        pub const RUNNING: &str = "running";
        pub const DONE: &str = "done";
        pub const FAILED: &str = "failed";
        pub const STOPPED: &str = "stopped";
        pub const ALL: &[&str] = &[RUNNING, DONE, FAILED, STOPPED];
    }

    /// Why a reviewed file can't be committed from a phone (`why`).
    pub mod unreadable {
        /// Its patch would pass [`super::MAX_PATCH_BYTES`].
        pub const LARGE: &str = "large";
        /// An untracked folder: a phone sees only the names inside it, never
        /// their bytes, so it's committed on the PC.
        pub const FOLDER: &str = "folder";
        pub const ALL: &[&str] = &[LARGE, FOLDER];
    }

    /// What "Ask <agent> to write it" is for (`purpose`), and "Ask <agent>
    /// to review it" (`review`, with the pull request's number).
    pub mod purpose {
        pub const COMMIT: &str = "commit";
        pub const PR: &str = "pr";
        /// "Ask <agent> to review it" (§13): needs `pr`; the thread's
        /// `wrote` never holds it.
        pub const REVIEW: &str = "review";
        /// What the agent writes when asked, and `AgentThread.wrote` holds.
        pub const ALL: &[&str] = &[COMMIT, PR];
        /// Every `agent.write`'s `purpose`.
        pub const ASK: &[&str] = &[COMMIT, PR, REVIEW];
    }

    /// The reasons a job fails or a request is refused with that a phone
    /// words itself. A receiver shows a word it doesn't know as `failed`.
    pub mod reason {
        pub const GIT_BUSY: &str = "git_busy";
        pub const DOING: &str = "doing";
        pub const DETACHED: &str = "detached";
        pub const CONFLICTS: &str = "conflicts";
        pub const NOTHING: &str = "nothing";
        pub const IDENTITY: &str = "identity";
        pub const THREAD_BUSY: &str = "thread_busy";
        pub const SHARED_BUSY: &str = "shared_busy";
        pub const CHANGED: &str = "changed";
        pub const HOOK: &str = "hook";
        pub const FAILED: &str = "failed";
        pub const STOPPED: &str = "stopped";
        pub const BEHIND: &str = "behind";
        pub const REMOTE_REFUSED: &str = "remote_refused";
        pub const SIGN_IN: &str = "sign_in";
        pub const NETWORK: &str = "network";
        pub const PICK_REMOTE: &str = "pick_remote";
        pub const NO_REMOTE: &str = "no_remote";
        pub const NO_COMMITS: &str = "no_commits";
        pub const DIRTY: &str = "dirty";
        pub const WOULD_OVERWRITE: &str = "would_overwrite";
        pub const IN_WORKTREE: &str = "in_worktree";
        pub const EXISTS: &str = "exists";
        pub const BAD_NAME: &str = "bad_name";
        pub const NOT_PUSHED: &str = "not_pushed";
        pub const NOT_GITHUB: &str = "not_github";
        pub const NO_GH: &str = "no_gh";
        pub const SIGNED_OUT: &str = "signed_out";
        pub const OLD_GH: &str = "old_gh";
        pub const PR_EXISTS: &str = "pr_exists";
    }
}

/// Limits and wire words of §8's pull-request messages.
pub mod pr {
    /// A pull request's title, and `agent.pr.create`'s.
    pub const MAX_TITLE_BYTES: usize = 256;
    /// `agent.pr.create`'s body (Markdown).
    pub const MAX_BODY_BYTES: usize = 32 * 1024;
    /// Checks of one pull request.
    pub const MAX_CHECKS: usize = 100;
    /// A check's name.
    pub const MAX_CHECK_NAME_BYTES: usize = 120;
    /// A pull request's or a check's `url`: `https` only.
    pub const MAX_URL_BYTES: usize = 512;
    /// Rows in an `agent.pr.list` answer.
    pub const MAX_ROWS: usize = 50;
    /// Hosts the GitHub CLI is signed in to.
    pub const MAX_HOSTS: usize = 8;
    /// The GitHub CLI's version.
    pub const MAX_VERSION_BYTES: usize = 32;

    pub mod state {
        pub const OPEN: &str = "open";
        pub const MERGED: &str = "merged";
        pub const CLOSED: &str = "closed";
        pub const ALL: &[&str] = &[OPEN, MERGED, CLOSED];
    }

    /// The review decision (`review`).
    pub mod review {
        pub const APPROVED: &str = "approved";
        pub const CHANGES_REQUESTED: &str = "changes_requested";
        pub const REVIEW_REQUIRED: &str = "review_required";
        pub const ALL: &[&str] = &[APPROVED, CHANGES_REQUESTED, REVIEW_REQUIRED];
    }

    pub mod mergeable {
        pub const YES: &str = "yes";
        pub const CONFLICTS: &str = "conflicts";
        pub const UNKNOWN: &str = "unknown";
        pub const ALL: &[&str] = &[YES, CONFLICTS, UNKNOWN];
    }

    /// A check's `state`. One this build doesn't know reads as `pending`,
    /// never `pass`.
    pub mod check {
        pub const PASS: &str = "pass";
        pub const FAIL: &str = "fail";
        pub const PENDING: &str = "pending";
        pub const SKIPPED: &str = "skipped";
        pub const CANCELLED: &str = "cancelled";
        pub const ALL: &[&str] = &[PASS, FAIL, PENDING, SKIPPED, CANCELLED];
    }

    /// The GitHub CLI on the PC (`gh`).
    pub mod gh {
        pub const OK: &str = "ok";
        pub const MISSING: &str = "missing";
        pub const SIGNED_OUT: &str = "signed_out";
        pub const OLD: &str = "old";
        pub const ALL: &[&str] = &[OK, MISSING, SIGNED_OUT, OLD];
    }

    /// Which list `agent.pr.list` gives (`show`).
    pub mod show {
        pub const MINE: &str = "mine";
        pub const REVIEW: &str = "review";
        /// The open ones of one folder's repository (`folder`).
        pub const FOLDER: &str = "folder";
        pub const ALL: &[&str] = &[MINE, REVIEW, FOLDER];
    }

    /// Why `agent.pr.view` or `agent.pr.detail` has no pull request to
    /// show, or an old one (`why`).
    pub mod why {
        pub const NOT_GITHUB: &str = "not_github";
        pub const NO_UPSTREAM: &str = "no_upstream";
        pub const DETACHED: &str = "detached";
        /// GitHub couldn't be reached: `pr` is the last one read, if any.
        pub const NETWORK: &str = "network";
        /// The folder isn't a git repository.
        pub const NOT_REPO: &str = "not_repo";
        /// The pull request is too large to show here (§13).
        pub const TOO_LARGE: &str = "too_large";
        /// The thread's branch has no pull request (§13).
        pub const NO_PR: &str = "no_pr";
        pub const ALL: &[&str] = &[NOT_GITHUB, NO_UPSTREAM, DETACHED, NETWORK, NOT_REPO, TOO_LARGE, NO_PR];
    }

    // ---- Pull request detail (§13) ----

    /// Changed files of a pull request a phone gets: the first.
    pub const MAX_FILES: usize = 300;
    /// Comments and reviews a phone gets: the newest.
    pub const MAX_COMMENTS: usize = 50;
    /// One comment's or review's body, in bytes.
    pub const MAX_COMMENT_BYTES: usize = 4096;
    /// An author's login, in bytes.
    pub const MAX_AUTHOR_BYTES: usize = 64;
    /// One repository part (`owner`, `name`, a host), in bytes.
    pub const MAX_REPO_PART_BYTES: usize = 100;

    /// How a pull request changed a file (`change`). One this build doesn't
    /// know reads as `changed`.
    pub mod change {
        pub const ADDED: &str = "added";
        pub const DELETED: &str = "deleted";
        pub const RENAMED: &str = "renamed";
        pub const COPIED: &str = "copied";
        pub const MODIFIED: &str = "modified";
        pub const CHANGED: &str = "changed";
        pub const ALL: &[&str] = &[ADDED, DELETED, RENAMED, COPIED, MODIFIED, CHANGED];
    }

    /// A review's verdict on a comment (`review`); absent: a comment, or a
    /// word this build doesn't know.
    pub mod verdict {
        pub const APPROVED: &str = "approved";
        pub const CHANGES_REQUESTED: &str = "changes_requested";
        pub const COMMENTED: &str = "commented";
        pub const DISMISSED: &str = "dismissed";
        pub const ALL: &[&str] = &[APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED];
    }
}

// ---- Shared checks ----

/// Whether `text` has no control or bidi characters.
fn is_one_line(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || is_bidi_control(c))
}

/// Whether `name` can be a branch's name as git lists it (`main`,
/// `origin/feat`): 1 to 255 bytes, one line, no white space, no `:` or `\`
/// (git refuses both), never an option or an absolute path.
pub fn is_branch_name(name: &str) -> bool {
    (1..=git::MAX_BRANCH_BYTES).contains(&name.len())
        && !name.starts_with(['-', '/'])
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || is_bidi_control(c) || c == ':' || c == '\\')
}

/// Whether `name` can be a remote's name (`origin`): 1 to 64 bytes, one
/// line, no white space, never an option, a path or a URL.
pub fn is_remote_name(name: &str) -> bool {
    (1..=git::MAX_REMOTE_NAME_BYTES).contains(&name.len())
        && !name.starts_with(['-', '/', '.', '~'])
        && !name.chars().any(|c| {
            c.is_control() || c.is_whitespace() || is_bidi_control(c) || matches!(c, ':' | '\\' | '@')
        })
}

/// Whether `text` could be a URL, an account or an absolute path: what a
/// label shown on a phone may never be.
fn looks_like_a_place(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.contains("://")
        || text.contains('@')
        || text.starts_with(['/', '\\', '~'])
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// A label (a remote's, a worktree's), one line, cut to `max`; `None` when
/// it could be a URL, an account or an absolute path, or is empty.
fn safe_label(label: &str, max: usize) -> Option<String> {
    let clean = clean_agent_text(label, false, max).0;
    (!clean.trim().is_empty() && !looks_like_a_place(&clean)).then_some(clean)
}

fn is_oid(oid: &str) -> bool {
    (git::MIN_OID_BYTES..=git::MAX_OID_BYTES).contains(&oid.len())
        && oid.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `host` is a host's name: 1 to 255 of `[A-Za-z0-9.-]`, and a port.
fn is_host(host: &str) -> bool {
    (1..=git::MAX_HOST_BYTES).contains(&host.len())
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

/// Whether `url` is one a phone may open: `https`, a host, at most 512
/// bytes, one line without spaces.
pub fn is_https_url(url: &str) -> bool {
    url.len() <= pr::MAX_URL_BYTES
        && url.strip_prefix("https://").is_some_and(|rest| {
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            is_host(host) && !host.contains('@')
        })
        && !url.chars().any(|c| c.is_control() || c.is_whitespace() || is_bidi_control(c))
}

/// Whether `word` is a reason: `[a-z0-9_]`, at most 24 bytes.
fn is_reason(word: &str) -> bool {
    word.len() <= git::MAX_REASON_BYTES && is_agent_word(word)
}

/// A multi-line text a person typed (a commit message, a pull request's
/// description): control and bidi characters other than newline and tab
/// taken out, `\r\n` as `\n`.
pub fn clean_typed_text(text: &str) -> String {
    clean_agent_text(&text.replace("\r\n", "\n"), true, usize::MAX).0
}

/// Paths, each relative to the folder and none twice.
fn are_distinct_paths(paths: &[String]) -> bool {
    paths.iter().all(|p| is_relative_path(p))
        && paths.iter().enumerate().all(|(i, p)| !paths[..i].contains(p))
}

/// Whether `id` is a job's id: 16 lowercase hex digits.
pub fn is_git_job_id(id: &str) -> bool {
    is_lower_hex(id, git::JOB_ID_BYTES)
}

/// Whether `token` is a review's token: 16 lowercase hex digits.
pub fn is_review_token(token: &str) -> bool {
    is_lower_hex(token, git::REVIEW_BYTES)
}

// ---- What a thread and the catalog gain ----

/// The worktree a thread works in: its label and branch, never its path.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitWorktree {
    pub label: String,
    pub branch: String,
}

impl AgentGitWorktree {
    pub fn is_valid(&self) -> bool {
        self.label.len() <= git::MAX_WORKTREE_LABEL_BYTES
            && !looks_like_a_place(&self.label)
            && is_one_line(&self.label)
            && is_branch_name(&self.branch)
    }

    /// Within its limits, or `None` when its label could be a path or a URL
    /// or its branch isn't a branch's name.
    pub fn sanitized(self) -> Option<Self> {
        let label = safe_label(&self.label, git::MAX_WORKTREE_LABEL_BYTES)?;
        is_branch_name(&self.branch).then_some(Self { label, branch: self.branch })
    }
}

/// What the agent wrote when asked for a commit message or a pull request
/// (`AgentThread.wrote`), until the next commit or pull request, the next
/// ask, or a day.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentWrote {
    /// One of [`git::purpose`].
    pub purpose: String,
    /// The turn that answered.
    pub turn: u32,
    /// Its answer, at most [`git::MAX_WROTE_BYTES`].
    pub text: String,
    /// Unix milliseconds.
    pub at_ms: u64,
}

/// Never prints the text.
impl std::fmt::Debug for AgentWrote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentWrote")
            .field("purpose", &self.purpose)
            .field("turn", &self.turn)
            .field("bytes", &self.text.len())
            .finish_non_exhaustive()
    }
}

impl AgentWrote {
    pub fn is_valid(&self) -> bool {
        git::purpose::ALL.contains(&self.purpose.as_str()) && self.text.len() <= git::MAX_WROTE_BYTES
    }

    /// Within its limits, or `None` for a purpose this build doesn't know.
    pub fn sanitized(mut self) -> Option<Self> {
        if !git::purpose::ALL.contains(&self.purpose.as_str()) {
            return None;
        }
        self.text = clean_agent_text(&self.text, true, git::MAX_WROTE_BYTES).0;
        Some(self)
    }
}

/// Whether the fields §8 added to `thread` are within their limits.
pub(super) fn is_valid_thread_git(thread: &super::AgentThread) -> bool {
    thread.branch.as_deref().is_none_or(is_branch_name)
        && thread.worktree.as_ref().is_none_or(AgentGitWorktree::is_valid)
        && thread.wrote.as_ref().is_none_or(AgentWrote::is_valid)
}

/// The fields §8 added to `thread`, within their limits: what doesn't fit
/// reads as absent.
pub(super) fn clean_thread_git(thread: &mut super::AgentThread) {
    if !thread.branch.as_deref().is_none_or(is_branch_name) {
        thread.branch = None;
    }
    thread.worktree = thread.worktree.take().and_then(AgentGitWorktree::sanitized);
    thread.wrote = thread.wrote.take().and_then(AgentWrote::sanitized);
}

// ---- Ask the agent to write it, or to review a pull request ----

/// Body of `agent.write`: asks the thread's agent, in the thread, to write
/// a commit message or a pull request's title and description, or (§13,
/// `review` with `pr`) to review pull request `pr`. The PC sends a fixed
/// message of its own; what the agent writes comes back as the thread's
/// `wrote` (never for a review).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentWriteRequest {
    pub thread: String,
    /// One of [`git::purpose::ASK`].
    pub purpose: String,
    /// The pull request to review: with `review` only, and then needed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u32>,
}

impl AgentWriteRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && git::purpose::ASK.contains(&self.purpose.as_str())
            && match self.pr {
                Some(number) => self.purpose == git::purpose::REVIEW && number >= 1,
                None => self.purpose != git::purpose::REVIEW,
            }
    }
}

// ---- Events ----

/// Body of `agent.git` (PC → phone): a thread's folder changed, as its
/// strip shows it. Read `agent.git.status` again for the rest.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitChanged {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Not on a branch.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub detached: bool,
    /// Files with changes.
    #[serde(default)]
    pub changed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<AgentPrBrief>,
}

/// Never prints the branch.
impl std::fmt::Debug for AgentGitChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitChanged")
            .field("thread", &self.thread)
            .field("detached", &self.detached)
            .field("changed", &self.changed)
            .field("ahead", &self.ahead)
            .field("behind", &self.behind)
            .field("pr", &self.pr)
            .finish_non_exhaustive()
    }
}

impl AgentGitChanged {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && self.branch.as_deref().is_none_or(is_branch_name)
            && self.pr.as_ref().is_none_or(AgentPrBrief::is_valid)
    }

    /// Within its limits, or `None` when its thread isn't an id.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.thread) {
            return None;
        }
        self.branch = self.branch.filter(|b| is_branch_name(b));
        self.pr = self.pr.filter(AgentPrBrief::is_valid);
        Some(self)
    }

    /// A status in brief, as `agent.git` would say it.
    pub fn of(thread: String, status: &AgentGit) -> Self {
        Self {
            thread,
            branch: status.branch.clone(),
            detached: status.detached.is_some(),
            changed: status.changed(),
            ahead: status.ahead,
            behind: status.behind,
            pr: None,
        }
    }
}

/// Body of `agent.git.progress` (PC → phone): a job's new lines and where
/// it stands; the last has its final `phase`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitProgress {
    pub job: AgentJob,
}

impl AgentGitProgress {
    pub fn is_valid(&self) -> bool {
        self.job.is_valid()
    }
}

#[cfg(test)]
mod tests;
