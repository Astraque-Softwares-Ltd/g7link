// SPDX-License-Identifier: MPL-2.0
//! Source control on a PC's agent threads (`docs/protocol/agents.md` §8):
//! the folder's status and uncommitted diff, reviewing and committing
//! files, push and fetch, branches, the branch's pull request and the lists
//! of them, and "Ask <agent> to write it"; and (§13) a pull request's
//! detail and diff, read-only, and "Ask <agent> to review it".
//!
//! Plain protocol v1: no capability. Everything follows the PC's `agents`
//! toggle (`Denied` when off); push and opening a pull request also its
//! `agent_push` toggle for this phone (`AgentCatalog.push`; `Denied` when
//! off). A commit goes only after `agent_git_review` and an
//! `agent_git_patch` with that review for every one of its files, read to
//! the end: the PC counts a file read when all of it was sent here. A phone
//! never merges, never switches taking changes along, and never touches a
//! worktree. No `Debug` here prints a path, a branch, a message or a line.

/// `Debug` for a record that prints only the fields named.
macro_rules! quiet_debug {
    ($ty:ident { $($field:ident),* }) => {
        impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($ty))$(.field(stringify!($field), &self.$field))*.finish_non_exhaustive()
            }
        }
    };
}

mod calls;
mod job;
mod pull_request;
mod status;
mod words;

use g7link_core as core;

use crate::{G7LinkError, ms};

pub use job::*;
pub use pull_request::*;
pub use status::*;
pub use words::*;

fn malformed(what: &str) -> G7LinkError {
    G7LinkError::Internal { reason: format!("invalid {what} reply") }
}

// ---- What a thread gains ----

/// The worktree a thread works in: its label and branch.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitWorktree {
    pub label: String,
    pub branch: String,
}

quiet_debug!(AgentGitWorktree {});

impl From<core::AgentGitWorktree> for AgentGitWorktree {
    fn from(w: core::AgentGitWorktree) -> Self {
        Self { label: w.label, branch: w.branch }
    }
}

/// What the agent wrote when asked: fill the open field with `text` if the
/// user hasn't typed in it since asking, else offer "Use %1's message".
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentWrote {
    pub purpose: AgentWritePurpose,
    /// The turn that answered.
    pub turn: u32,
    pub text: String,
    pub at_ms: i64,
}

quiet_debug!(AgentWrote { purpose, turn });

impl AgentWrote {
    pub(crate) fn from_core(w: core::AgentWrote) -> Option<Self> {
        Some(Self {
            purpose: AgentWritePurpose::from_wire(&w.purpose)?,
            turn: w.turn,
            text: w.text,
            at_ms: ms(w.at_ms),
        })
    }
}

// ---- The strip ----

/// A thread's strip: "feat/sync-retry · 4 changed · ↑2", the pull request.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGitStrip {
    pub branch: Option<String>,
    pub detached: bool,
    pub changed: u32,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub pr: Option<AgentPrBrief>,
}

quiet_debug!(AgentGitStrip { detached, changed, ahead, behind, pr });

impl From<core::AgentGitChanged> for AgentGitStrip {
    fn from(c: core::AgentGitChanged) -> Self {
        Self {
            branch: c.branch,
            detached: c.detached,
            changed: c.changed,
            ahead: c.ahead,
            behind: c.behind,
            pr: c.pr.and_then(AgentPrBrief::from_core),
        }
    }
}

/// A thread's strip as saved on this phone: "as of %1 ago".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentCachedGit {
    pub strip: Option<AgentGitStrip>,
    pub saved_ms: Option<i64>,
}

#[cfg(test)]
mod tests;
