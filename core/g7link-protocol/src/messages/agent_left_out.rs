// SPDX-License-Identifier: MPL-2.0
//! Agents: the steps a page leaves out, so that it holds whole exchanges.

use serde::{Deserialize, Serialize};

use super::agent;
use super::agent_text::clean_tool_path;

/// A file the steps left out changed.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentLeftFile {
    /// As [`AgentTool::path`](super::AgentTool::path): never an absolute path.
    pub path: String,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
}

/// Steps of one turn a page leaves out, in a row: what a client shows for
/// them until it reads them (`agent.read` with `before` one past `to`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentLeftOut {
    /// The `seq`s of the first and the last one.
    pub from: u64,
    pub to: u64,
    /// The turn they're in; absent where items have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    pub steps: u32,
    /// When the first one began and the last one ended, Unix ms.
    #[serde(default)]
    pub start: u64,
    #[serde(default)]
    pub end: u64,
    /// The files their edits changed, by path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AgentLeftFile>,
    /// How many files aren't named, and the lines added and removed in them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub adds: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dels: u32,
}

/// Never prints the path.
impl std::fmt::Debug for AgentLeftFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentLeftFile")
            .field("adds", &self.adds)
            .field("dels", &self.dels)
            .finish_non_exhaustive()
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Never prints a path.
impl std::fmt::Debug for AgentLeftOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentLeftOut")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("steps", &self.steps)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

impl AgentLeftOut {
    pub fn is_valid(&self) -> bool {
        self.from <= self.to
            && self.steps > 0
            && self.files.len() <= agent::MAX_LEFT_FILES
            && self.files.iter().all(|f| (1..=agent::MAX_TOOL_PATH_BYTES).contains(&f.path.len()))
    }

    /// Within its limits, its paths as a phone may see them; `room` is how
    /// many more files the page may name. `None` when it says nothing.
    fn sanitized(mut self, room: &mut usize) -> Option<Self> {
        if self.from > self.to || self.steps == 0 {
            return None;
        }
        let mut files = Vec::with_capacity(self.files.len().min(agent::MAX_LEFT_FILES));
        for file in std::mem::take(&mut self.files) {
            let mut path = Some(file.path);
            clean_tool_path(&mut path);
            match path {
                Some(path) if files.len() < agent::MAX_LEFT_FILES && *room > 0 => {
                    *room -= 1;
                    files.push(AgentLeftFile { path, ..file });
                }
                _ => {
                    self.more = self.more.saturating_add(1);
                    self.adds = self.adds.saturating_add(file.adds);
                    self.dels = self.dels.saturating_add(file.dels);
                }
            }
        }
        self.files = files;
        Some(self)
    }
}

/// Whether a page's runs of steps left out are within its limits, in order
/// and apart.
pub(super) fn are_valid(left: &[AgentLeftOut]) -> bool {
    left.len() <= agent::MAX_LEFT_OUT
        && left.iter().all(AgentLeftOut::is_valid)
        && left.windows(2).all(|w| w[0].to < w[1].from)
        && left.iter().map(|l| l.files.len()).sum::<usize>() <= agent::MAX_LEFT_FILES_IN_PAGE
}

/// A page's runs within its limits; `from` is where the page starts when its
/// oldest items were let go (those before it go too).
pub(super) fn sanitized(mut left: Vec<AgentLeftOut>, from: Option<u64>) -> Vec<AgentLeftOut> {
    left.retain(|l| from.is_none_or(|from| l.from >= from));
    left.sort_by_key(|l| l.from);
    left.drain(..left.len().saturating_sub(agent::MAX_LEFT_OUT));
    let mut room = agent::MAX_LEFT_FILES_IN_PAGE;
    let mut out: Vec<AgentLeftOut> = Vec::with_capacity(left.len());
    // The newest turns' files are the ones looked at: they come first.
    for run in left.into_iter().rev() {
        let Some(run) = run.sanitized(&mut room) else { continue };
        if out.last().is_none_or(|next| run.to < next.from) {
            out.push(run);
        }
    }
    out.reverse();
    out
}
