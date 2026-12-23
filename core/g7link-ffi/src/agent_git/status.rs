// SPDX-License-Identifier: MPL-2.0
//! The folder's status, a file's patch, a review of the files, and the
//! branches.

use g7link_core as core;

use super::{
    AgentGitWorktree,
    words::{AgentGitDoing, AgentGitFileStatus, AgentGitStaged, AgentRepo, AgentUnreadable},
};
use crate::ms;

/// A remote by its name and label (host and path); no label for a folder
/// on the PC (`local`: "a folder on %1").
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitRemote {
    pub name: String,
    pub label: Option<String>,
    pub local: bool,
}

quiet_debug!(AgentGitRemote { name, local });

/// A changed file, relative to the thread's folder; an untracked folder's
/// path ends in `/` (`folder`).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitFile {
    pub path: String,
    /// Its earlier path (`Renamed`).
    pub from: Option<String>,
    /// Null for a word this build doesn't know: show it as changed.
    pub status: Option<AgentGitFileStatus>,
    pub staged: Option<AgentGitStaged>,
    pub folder: bool,
    pub adds: Option<u32>,
    pub dels: Option<u32>,
    pub binary: bool,
}

quiet_debug!(AgentGitFile { status, staged, folder, adds, dels, binary });

impl From<core::AgentGitFile> for AgentGitFile {
    fn from(f: core::AgentGitFile) -> Self {
        Self {
            status: f.status.as_deref().and_then(AgentGitFileStatus::from_wire),
            staged: f.staged.as_deref().and_then(AgentGitStaged::from_wire),
            path: f.path,
            from: f.from,
            folder: f.folder,
            adds: f.adds,
            dels: f.dels,
            binary: f.binary,
        }
    }
}

/// The last commit: "Last commit: %1".
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitLast {
    pub oid7: String,
    pub subject: String,
    pub ms: i64,
}

quiet_debug!(AgentGitLast { oid7, ms });

/// The folder's repository on GitHub: `owner/name` and its host.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitHub {
    pub repo: String,
    pub host: String,
}

/// A thread's folder's git status: at most 500 files (`more` past that;
/// `total` counts them all).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGit {
    pub repo: AgentRepo,
    pub branch: Option<String>,
    /// Not on a branch: "Detached at %1".
    pub detached: Option<String>,
    /// "No commits yet."
    pub unborn: bool,
    pub upstream: Option<String>,
    /// Commits to push ("↑2"), and on the remote as of the last fetch ("↓1").
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub remote: Option<String>,
    pub remotes: Vec<AgentGitRemote>,
    pub default_branch: Option<String>,
    /// On the remote's default branch: "This pushes to %1, the default branch."
    pub on_default: bool,
    pub doing: Option<AgentGitDoing>,
    /// "Git is busy in this folder. Try again in a moment."
    pub locked: bool,
    pub files: Vec<AgentGitFile>,
    pub more: bool,
    pub total: u32,
    pub adds: u32,
    pub dels: u32,
    pub conflicts: u32,
    pub last: Option<AgentGitLast>,
    pub worktree: Option<AgentGitWorktree>,
    pub fetched_ms: Option<i64>,
    /// "Checked %1".
    pub checked_ms: i64,
    pub github: Option<AgentGitHub>,
    /// Changes when anything listed changes; empty when not a repository.
    pub fingerprint: String,
}

quiet_debug!(AgentGit { repo, total, more, ahead, behind, doing, locked, fingerprint });

impl AgentGit {
    pub(super) fn from_core(g: core::AgentGit) -> Option<Self> {
        Some(Self {
            repo: AgentRepo::from_wire(&g.repo)?,
            branch: g.branch,
            detached: g.detached,
            unborn: g.unborn,
            upstream: g.upstream,
            ahead: g.ahead,
            behind: g.behind,
            remote: g.remote,
            remotes: g
                .remotes
                .into_iter()
                .map(|r| AgentGitRemote { name: r.name, label: r.label, local: r.local })
                .collect(),
            default_branch: g.default_branch,
            on_default: g.on_default,
            doing: g.doing.as_deref().and_then(AgentGitDoing::from_wire),
            locked: g.locked,
            files: g.files.into_iter().map(Into::into).collect(),
            more: g.more,
            total: g.total,
            adds: g.adds,
            dels: g.dels,
            conflicts: g.conflicts,
            last: g.last.map(|l| AgentGitLast { oid7: l.oid7, subject: l.subject, ms: ms(l.ms) }),
            worktree: g.worktree.map(Into::into),
            fetched_ms: g.fetched_ms.map(ms),
            checked_ms: ms(g.checked_ms),
            github: g.github.map(|h| AgentGitHub { repo: h.repo, host: h.host }),
            fingerprint: g.fingerprint,
        })
    }
}

/// One file's uncommitted patch, at most 1 MiB (`truncated` past that:
/// it can't be committed from here); an untracked folder's first 50 names
/// instead (`more_names` past them).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitPatch {
    pub patch: String,
    pub truncated: bool,
    pub binary: bool,
    pub names: Vec<String>,
    pub more_names: u32,
}

quiet_debug!(AgentGitPatch { truncated, binary, more_names });

/// One file of a review.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitReviewFile {
    pub path: String,
    /// False: unticked and disabled, `why` says why.
    pub readable: bool,
    pub why: Option<AgentUnreadable>,
}

quiet_debug!(AgentGitReviewFile { readable, why });

/// A review: pass `review` to `agent_git_patch` for each file, then to
/// `agent_git_commit`. The PC keeps 4 a phone, 10 minutes each; it commits once.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitReview {
    pub review: String,
    pub files: Vec<AgentGitReviewFile>,
}

impl From<core::AgentGitReview> for AgentGitReview {
    fn from(r: core::AgentGitReview) -> Self {
        Self {
            review: r.review,
            files: r
                .files
                .into_iter()
                .map(|f| AgentGitReviewFile {
                    readable: f.readable,
                    why: (!f.readable).then_some(match f.why.as_deref() {
                        Some(core::git::unreadable::FOLDER) => AgentUnreadable::Folder,
                        _ => AgentUnreadable::Large,
                    }),
                    path: f.path,
                })
                .collect(),
        }
    }
}

// ---- Branches ----

/// A branch: local, or only on a remote (`remote`; "On %1").
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentBranch {
    pub name: String,
    pub remote: Option<String>,
    pub current: bool,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    /// Checked out in another worktree: "Open in another worktree (%1)".
    pub worktree: Option<String>,
    pub last_ms: i64,
}

quiet_debug!(AgentBranch { current, ahead, behind });

/// The branches: local first, then those only on a remote, each newest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentBranches {
    pub branches: Vec<AgentBranch>,
    pub more: bool,
    pub current: Option<String>,
}

impl From<core::AgentBranches> for AgentBranches {
    fn from(b: core::AgentBranches) -> Self {
        Self {
            branches: b
                .branches
                .into_iter()
                .map(|b| AgentBranch {
                    name: b.name,
                    remote: b.remote,
                    current: b.current,
                    upstream: b.upstream,
                    ahead: b.ahead,
                    behind: b.behind,
                    worktree: b.worktree,
                    last_ms: ms(b.last_ms),
                })
                .collect(),
            more: b.more,
            current: b.current,
        }
    }
}
