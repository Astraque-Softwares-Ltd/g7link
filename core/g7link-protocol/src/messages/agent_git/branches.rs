// SPDX-License-Identifier: MPL-2.0
//! Push, fetch, the list of branches, and switching to one.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{git, is_branch_name, is_one_line, is_remote_name, looks_like_a_place, safe_label};
use crate::messages::is_valid_agent_id;

/// Body of `agent.git.push`: the current branch to its remote, or to
/// `remote` after a `pick_remote`. Needs `agent_push`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitPushRequest {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

impl AgentGitPushRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.remote.as_deref().is_none_or(is_remote_name)
    }
}

/// Body of `agent.git.branches`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitBranchesRequest {
    pub thread: String,
    /// A part of the name, at most [`git::MAX_QUERY_BYTES`], one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

/// Never prints the query.
impl std::fmt::Debug for AgentGitBranchesRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitBranchesRequest").field("thread", &self.thread).finish_non_exhaustive()
    }
}

impl AgentGitBranchesRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && self.query.as_deref().is_none_or(|q| q.len() <= git::MAX_QUERY_BYTES && is_one_line(q))
    }
}

/// A branch: local, or only on a remote (`remote`, named `origin/feat`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentBranch {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    /// Checked out in another worktree: its label ("Open in another worktree (%1)").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Its last commit, Unix milliseconds.
    #[serde(default)]
    pub last_ms: u64,
}

/// Never prints the name.
impl std::fmt::Debug for AgentBranch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentBranch")
            .field("current", &self.current)
            .field("remote", &self.remote.is_some())
            .finish_non_exhaustive()
    }
}

impl AgentBranch {
    fn is_valid(&self) -> bool {
        is_branch_name(&self.name)
            && self.remote.as_deref().is_none_or(is_remote_name)
            && self.upstream.as_deref().is_none_or(is_branch_name)
            && self.worktree.as_deref().is_none_or(|w| {
                w.len() <= git::MAX_WORKTREE_LABEL_BYTES && is_one_line(w) && !looks_like_a_place(w)
            })
    }

    fn sanitized(mut self) -> Option<Self> {
        if !is_branch_name(&self.name) {
            return None;
        }
        self.remote = self.remote.filter(|r| is_remote_name(r));
        self.upstream = self.upstream.filter(|u| is_branch_name(u));
        self.worktree = self.worktree.and_then(|w| safe_label(&w, git::MAX_WORKTREE_LABEL_BYTES));
        Some(self)
    }
}

/// Body of the `agent.git.branches` answer (paged): local branches first,
/// then those only on a remote, each newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentBranches {
    #[serde(default)]
    pub branches: Vec<AgentBranch>,
    #[serde(default)]
    pub more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

impl AgentBranches {
    pub fn is_valid(&self) -> bool {
        self.branches.len() <= git::MAX_BRANCHES
            && self.branches.iter().all(AgentBranch::is_valid)
            && self.current.as_deref().is_none_or(is_branch_name)
    }

    pub fn sanitized(mut self) -> Self {
        self.branches =
            std::mem::take(&mut self.branches).into_iter().filter_map(AgentBranch::sanitized).collect();
        if self.branches.len() > git::MAX_BRANCHES {
            self.branches.truncate(git::MAX_BRANCHES);
            self.more = true;
        }
        self.current = self.current.filter(|c| is_branch_name(c));
        self
    }
}

/// Body of `agent.git.switch`: to a branch `agent.git.branches` listed, one
/// only on a remote (`track`), or a new one (`create`). A phone switches
/// only while nothing is changed: `carry` (take the changes along) is
/// refused from a phone.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitSwitchRequest {
    pub thread: String,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub create: bool,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub track: bool,
    /// Never from a phone: the PC refuses it (`DENIED`).
    #[serde(default, skip_serializing_if = "Not::not")]
    pub carry: bool,
}

/// Never prints the branch.
impl std::fmt::Debug for AgentGitSwitchRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitSwitchRequest")
            .field("thread", &self.thread)
            .field("create", &self.create)
            .field("track", &self.track)
            .field("carry", &self.carry)
            .finish_non_exhaustive()
    }
}

impl AgentGitSwitchRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && is_branch_name(&self.branch) && !(self.create && self.track)
    }
}
