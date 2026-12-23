// SPDX-License-Identifier: MPL-2.0
//! A thread's folder as git sees it: the branch, the remotes and the files with
//! changes.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{
    AgentGitWorktree, git, is_branch_name, is_host, is_oid, is_one_line, is_remote_name, looks_like_a_place,
    safe_label,
};
use crate::messages::{clean_line, fits_word, is_lower_hex, is_relative_path, is_valid_agent_id, known_word};

/// Body of `agent.git.status` and `agent.git.fetch`: the thread whose folder it is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitThread {
    pub thread: String,
}

impl AgentGitThread {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
    }
}

/// A remote, by its name and a label of host and path (never a URL); no
/// label when it's a folder on the PC (`local`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitRemote {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A folder on the PC: "a folder on <PC>".
    #[serde(default, skip_serializing_if = "Not::not")]
    pub local: bool,
}

/// Never prints the label.
impl std::fmt::Debug for AgentGitRemote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitRemote").field("name", &self.name).field("local", &self.local).finish()
    }
}

impl AgentGitRemote {
    fn is_valid(&self) -> bool {
        is_remote_name(&self.name)
            && self.label.as_deref().is_none_or(|l| {
                !self.local
                    && l.len() <= git::MAX_REMOTE_LABEL_BYTES
                    && is_one_line(l)
                    && !looks_like_a_place(l)
            })
    }

    /// Within its limits, or `None` when its name isn't one. A label that
    /// could be a URL or a path, or a local remote's, is left out.
    fn sanitized(self) -> Option<Self> {
        if !is_remote_name(&self.name) {
            return None;
        }
        let label = if self.local {
            None
        } else {
            self.label.as_deref().and_then(|l| safe_label(l, git::MAX_REMOTE_LABEL_BYTES))
        };
        Some(Self { name: self.name, label, local: self.local })
    }
}

/// A changed file of a status, relative to the thread's folder; an untracked
/// folder's path ends in `/`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitFile {
    pub path: String,
    /// Its earlier path (`renamed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// One of [`git::file_status`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// One of [`git::staged`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<String>,
    /// An untracked folder: one row, committed whole.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub folder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dels: Option<u32>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub binary: bool,
}

/// Never prints a path.
impl std::fmt::Debug for AgentGitFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitFile")
            .field("status", &self.status)
            .field("staged", &self.staged)
            .field("folder", &self.folder)
            .field("adds", &self.adds)
            .field("dels", &self.dels)
            .finish_non_exhaustive()
    }
}

impl AgentGitFile {
    pub fn is_valid(&self) -> bool {
        is_relative_path(&self.path)
            && self.from.as_deref().is_none_or(is_relative_path)
            && fits_word(&self.status)
            && fits_word(&self.staged)
    }

    /// Within its limits, or `None` when its path isn't one that stays in
    /// the folder (never cut: a cut path would name another file).
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_relative_path(&self.path) {
            return None;
        }
        if !self.from.as_deref().is_none_or(is_relative_path) {
            self.from = None;
        }
        known_word(&mut self.status, git::file_status::ALL);
        known_word(&mut self.staged, git::staged::ALL);
        Some(self)
    }
}

/// The last commit (`last`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitLast {
    pub oid7: String,
    pub subject: String,
    /// Unix milliseconds.
    pub ms: u64,
}

/// Never prints the subject.
impl std::fmt::Debug for AgentGitLast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitLast").field("oid7", &self.oid7).field("ms", &self.ms).finish_non_exhaustive()
    }
}

/// A folder's repository on GitHub (`github`): `owner/name` and the host.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitHub {
    pub repo: String,
    pub host: String,
}

impl AgentGitHub {
    pub(super) fn is_valid(&self) -> bool {
        self.repo.len() <= git::MAX_REPO_BYTES
            && !self.repo.is_empty()
            && is_one_line(&self.repo)
            && !looks_like_a_place(&self.repo)
            && is_host(&self.host)
    }
}

/// Body of the `agent.git.status` answer (paged): the thread's folder's
/// status. `files` is split across the parts; the rest repeats.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGit {
    /// One of [`git::repo`].
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Not on a branch: the commit's short id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached: Option<String>,
    /// No commit yet.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub unborn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    /// Commits to push, and on the remote, as of the last fetch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    /// The remote a push goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remotes: Vec<AgentGitRemote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// On the remote's default branch: a push says so first.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub on_default: bool,
    /// One of [`git::doing`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    /// Git is busy in the folder (`index.lock`).
    #[serde(default, skip_serializing_if = "Not::not")]
    pub locked: bool,
    #[serde(default)]
    pub files: Vec<AgentGitFile>,
    /// More files changed than are listed: "%1 more files aren't listed."
    #[serde(default, skip_serializing_if = "Not::not")]
    pub more: bool,
    /// Files changed in all, and their lines.
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    #[serde(default)]
    pub conflicts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<AgentGitLast>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<AgentGitWorktree>,
    /// When the remote was last fetched, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_ms: Option<u64>,
    /// When this was read, Unix milliseconds.
    #[serde(default)]
    pub checked_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<AgentGitHub>,
    /// Changes when anything listed here changes: 16 hex digits; empty when
    /// the folder isn't a repository.
    #[serde(default)]
    pub fingerprint: String,
}

/// Never prints a path, a branch or a subject.
impl std::fmt::Debug for AgentGit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGit")
            .field("repo", &self.repo)
            .field("files", &self.files.len())
            .field("more", &self.more)
            .field("total", &self.total)
            .field("ahead", &self.ahead)
            .field("behind", &self.behind)
            .field("doing", &self.doing)
            .field("locked", &self.locked)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl AgentGit {
    pub fn is_valid(&self) -> bool {
        git::repo::ALL.contains(&self.repo.as_str())
            && self.branch.as_deref().is_none_or(is_branch_name)
            && self.detached.as_deref().is_none_or(is_oid)
            && self.upstream.as_deref().is_none_or(is_branch_name)
            && self.remote.as_deref().is_none_or(is_remote_name)
            && self.remotes.len() <= git::MAX_REMOTES
            && self.remotes.iter().all(AgentGitRemote::is_valid)
            && self.default_branch.as_deref().is_none_or(is_branch_name)
            && fits_word(&self.doing)
            && self.files.len() <= git::MAX_FILES
            && self.files.iter().all(AgentGitFile::is_valid)
            && self.last.as_ref().is_none_or(|l| is_oid(&l.oid7) && l.subject.len() <= git::MAX_SUBJECT_BYTES)
            && self.worktree.as_ref().is_none_or(AgentGitWorktree::is_valid)
            && self.github.as_ref().is_none_or(AgentGitHub::is_valid)
            && (self.fingerprint.is_empty() || is_lower_hex(&self.fingerprint, git::FINGERPRINT_BYTES))
    }

    /// The status a phone may have: names that aren't names, labels that
    /// could be a URL or a path, files out of the folder and words this
    /// build doesn't know left out, at most [`git::MAX_FILES`] files
    /// (`more` set past that); `None` for a `repo` this build doesn't know.
    pub fn sanitized(mut self) -> Option<Self> {
        if !git::repo::ALL.contains(&self.repo.as_str()) {
            return None;
        }
        let name = |n: Option<String>| n.filter(|n| is_branch_name(n));
        self.branch = name(self.branch);
        self.upstream = name(self.upstream);
        self.default_branch = name(self.default_branch);
        self.detached = self.detached.filter(|oid| is_oid(oid));
        self.remote = self.remote.filter(|r| is_remote_name(r));
        self.remotes =
            std::mem::take(&mut self.remotes).into_iter().filter_map(AgentGitRemote::sanitized).collect();
        self.remotes.truncate(git::MAX_REMOTES);
        known_word(&mut self.doing, git::doing::ALL);
        let listed = self.files.len();
        self.files =
            std::mem::take(&mut self.files).into_iter().filter_map(AgentGitFile::sanitized).collect();
        if self.files.len() > git::MAX_FILES {
            self.files.truncate(git::MAX_FILES);
            self.more = true;
        }
        self.total = self.total.max(u32::try_from(listed).unwrap_or(u32::MAX));
        self.last = self.last.filter(|l| is_oid(&l.oid7)).map(|mut l| {
            clean_line(&mut l.subject, git::MAX_SUBJECT_BYTES);
            l
        });
        self.worktree = self.worktree.and_then(AgentGitWorktree::sanitized);
        self.github = self.github.filter(AgentGitHub::is_valid);
        if !is_lower_hex(&self.fingerprint, git::FINGERPRINT_BYTES) {
            self.fingerprint = String::new();
        }
        Some(self)
    }

    /// Files with changes, as a thread's strip counts them.
    pub fn changed(&self) -> u32 {
        self.total.max(u32::try_from(self.files.len()).unwrap_or(u32::MAX))
    }
}

impl crate::lanes::Paged for AgentGit {
    type Item = AgentGitFile;

    fn take_items(&mut self) -> Vec<AgentGitFile> {
        std::mem::take(&mut self.files)
    }

    fn set_items(&mut self, items: Vec<AgentGitFile>) {
        self.files = items;
    }

    fn continued(&self, items: Vec<AgentGitFile>) -> Self {
        Self { files: items, ..self.clone_without_files() }
    }

    fn append(&mut self, more: Self) {
        self.files.extend(more.files);
        self.more |= more.more;
    }
}

impl AgentGit {
    fn clone_without_files(&self) -> Self {
        Self {
            repo: self.repo.clone(),
            branch: self.branch.clone(),
            detached: self.detached.clone(),
            unborn: self.unborn,
            upstream: self.upstream.clone(),
            ahead: self.ahead,
            behind: self.behind,
            remote: self.remote.clone(),
            remotes: self.remotes.clone(),
            default_branch: self.default_branch.clone(),
            on_default: self.on_default,
            doing: self.doing.clone(),
            locked: self.locked,
            files: Vec::new(),
            more: self.more,
            total: self.total,
            adds: self.adds,
            dels: self.dels,
            conflicts: self.conflicts,
            last: self.last.clone(),
            worktree: self.worktree.clone(),
            fetched_ms: self.fetched_ms,
            checked_ms: self.checked_ms,
            github: self.github.clone(),
            fingerprint: self.fingerprint.clone(),
        }
    }
}
