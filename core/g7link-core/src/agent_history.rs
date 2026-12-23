// SPDX-License-Identifier: MPL-2.0
//! History and undo on a PC's agent threads, from a phone
//! (`docs/protocol/agents.md` §6): turns and what each changed, search,
//! marks and renames, forks, rewinding the conversation and its undo, and
//! sessions found on the PC brought in as threads.
//!
//! PC side: the core checks the toggles and every limit before anything
//! reaches the platform, refuses a phone's rewind that names files, follows
//! the host's pages of a patch up to 1 MiB, and makes every answer fit the
//! phone (no path, no restore plan's file list). Phone side: it sends the
//! requests, keeps what passes in the saved threads (`agent_cache`), holds
//! messages written while the PC can't be reached and sends them, once and
//! in order, when it's back.

mod arrived;
mod outbox;
mod requests;
mod serve;

pub use g7link_protocol::messages::{
    AgentCut, AgentDiffRequest, AgentForkRequest, AgentForkedFrom, AgentFound, AgentFoundItems,
    AgentFoundList, AgentFoundPreview, AgentFoundRequest, AgentHit, AgentHits, AgentImportJob,
    AgentImportProgress, AgentImportRequest, AgentMark, AgentPatch, AgentPatchRequest, AgentRename,
    AgentRewindApply, AgentRewindPlan, AgentRewindPreview, AgentRewindUndo, AgentSearchRequest,
    AgentThreadsRequest, AgentTurn, AgentTurnEvent, AgentTurnFile, AgentTurnFiles, AgentTurns,
    AgentTurnsRequest, AgentUndo, history, is_send_key,
};

pub use crate::agent_cache::{AgentHeld, Cached, CachedItems, HeldState, HeldWhy, MAX_HELD};

pub(crate) use arrived::{
    cache_call, catalog_arrived, event_arrived, handle_event, page_arrived, thread_arrived, threads_arrived,
    with_cache,
};
pub(crate) use serve::{handle_request, is_event, is_request};

/// A turn, or a range of turns from `from` to `to` (`agent.diff.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnRange {
    Turn(u32),
    Span { from: u32, to: u32 },
}

impl TurnRange {
    /// The range a request names, if it names one well.
    pub fn of(turn: Option<u32>, from: Option<u32>, to: Option<u32>) -> Option<Self> {
        match (turn, from, to) {
            (Some(turn), None, None) if turn >= 1 => Some(Self::Turn(turn)),
            (None, Some(from), Some(to)) if from >= 1 && from <= to => Some(Self::Span { from, to }),
            _ => None,
        }
    }

    /// As the wire carries it: `turn`, `from`, `to`.
    pub fn wire(self) -> (Option<u32>, Option<u32>, Option<u32>) {
        match self {
            Self::Turn(turn) => (Some(turn), None, None),
            Self::Span { from, to } => (None, Some(from), Some(to)),
        }
    }
}

/// One page of a file's patch as the host gives it (`turn.patch`): ask
/// again from `next` for the rest.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct AgentPatchPage {
    pub patch: String,
    pub next: Option<u64>,
    pub truncated: bool,
    pub binary: bool,
}

/// Never prints the patch.
impl std::fmt::Debug for AgentPatchPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPatchPage")
            .field("bytes", &self.patch.len())
            .field("next", &self.next)
            .field("truncated", &self.truncated)
            .field("binary", &self.binary)
            .finish()
    }
}

fn now_ms() -> u64 {
    u64::try_from(crate::now_unix_ms()).unwrap_or(0)
}

#[cfg(test)]
mod tests;
