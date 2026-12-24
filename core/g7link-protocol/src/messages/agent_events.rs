// SPDX-License-Identifier: MPL-2.0
//! Agents: what a PC sends as things change.

use serde::{Deserialize, Serialize};

use super::agent;
use super::agent_items::AgentItem;
use super::agent_text::{clean_opt, fits_opt, is_agent_item_id, is_valid_agent_id};
use super::agent_thread::AgentThread;

/// Body of an `agent.event` (`AgentEvent`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentEvent {
    pub thread: String,
    /// One of [`agent::event`].
    pub kind: String,
    /// `state`, `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<AgentThread>,
    /// `delta`: the item's `seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// `delta`: the byte offset of `text` in the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `item`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<AgentItem>,
    /// `done`: one of [`agent::outcome`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Never prints text or the summary (protocol v1 §11).
impl std::fmt::Debug for AgentEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentEvent")
            .field("thread", &self.thread)
            .field("kind", &self.kind)
            .field("seq", &self.seq)
            .field("offset", &self.offset)
            .field("bytes", &self.text.as_ref().map_or(0, String::len))
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl AgentEvent {
    /// A thread changed (`state`).
    pub fn state(thread: AgentThread) -> Self {
        Self {
            thread: thread.id.clone(),
            kind: agent::event::STATE.into(),
            state: Some(thread),
            ..Self::default()
        }
    }

    /// Assistant text streamed into item `seq`/`item_id` at byte `offset` (`delta`).
    pub fn delta(thread: String, seq: u64, item_id: String, offset: u32, text: String) -> Self {
        Self {
            thread,
            kind: agent::event::DELTA.into(),
            seq: Some(seq),
            item_id: Some(item_id),
            offset: Some(offset),
            text: Some(text),
            ..Self::default()
        }
    }

    /// An item was added or updated (`item`).
    pub fn item(thread: String, item: AgentItem) -> Self {
        Self { thread, kind: agent::event::ITEM.into(), item: Some(item), ..Self::default() }
    }

    /// A turn ended (`done`).
    pub fn done(thread: AgentThread, outcome: &str, summary: String) -> Self {
        Self {
            thread: thread.id.clone(),
            kind: agent::event::DONE.into(),
            state: Some(thread),
            outcome: Some(outcome.into()),
            summary: Some(summary),
            ..Self::default()
        }
    }

    /// A thread was deleted (`removed`).
    pub fn removed(thread: String) -> Self {
        Self { thread, kind: agent::event::REMOVED.into(), ..Self::default() }
    }

    pub fn is_valid(&self) -> bool {
        if !is_valid_agent_id(&self.thread) {
            return false;
        }
        let state_ok =
            |s: &Option<AgentThread>| s.as_ref().is_some_and(|t| t.is_valid() && t.id == self.thread);
        match self.kind.as_str() {
            agent::event::STATE => state_ok(&self.state),
            agent::event::DELTA => {
                self.seq.is_some_and(|s| s >= 1)
                    && self.item_id.as_deref().is_some_and(is_agent_item_id)
                    && self.offset.is_some()
                    && self.text.as_ref().is_some_and(|t| t.len() <= agent::MAX_DELTA_BYTES)
            }
            agent::event::ITEM => self.item.as_ref().is_some_and(AgentItem::is_valid),
            agent::event::DONE => {
                state_ok(&self.state)
                    && self.outcome.as_deref().is_some_and(|o| agent::outcome::ALL.contains(&o))
                    && fits_opt(&self.summary, agent::MAX_SUMMARY_BYTES)
            }
            agent::event::REMOVED => true,
            _ => false,
        }
    }

    /// The event within its limits, or `None` when it can't be made valid.
    /// A delta's text is never cut (its offsets would be wrong): one over the
    /// limit is `None`.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.thread) {
            return None;
        }
        match self.kind.as_str() {
            agent::event::STATE | agent::event::DONE => {
                let state = self.state.take()?.sanitized()?;
                if state.id != self.thread {
                    return None;
                }
                self.state = Some(state);
                if self.kind == agent::event::DONE {
                    if !self.outcome.as_deref().is_some_and(|o| agent::outcome::ALL.contains(&o)) {
                        return None;
                    }
                    clean_opt(&mut self.summary, false, agent::MAX_SUMMARY_BYTES);
                }
            }
            agent::event::DELTA => {
                if !self.is_valid() {
                    return None;
                }
            }
            agent::event::ITEM => self.item = Some(self.item.take()?.sanitized()?),
            agent::event::REMOVED => {}
            _ => return None,
        }
        Some(self)
    }
}

/// Body of `agent.threads` (the reply): newest first, at most [`agent::MAX_THREADS`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentThreads {
    #[serde(default)]
    pub threads: Vec<AgentThread>,
}

impl std::fmt::Debug for AgentThreads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentThreads").field("threads", &self.threads.len()).finish()
    }
}

impl AgentThreads {
    pub fn is_valid(&self) -> bool {
        self.threads.len() <= agent::MAX_THREADS && self.threads.iter().all(AgentThread::is_valid)
    }

    /// The list within its limits: bad threads left out, then those past
    /// [`agent::MAX_THREADS`]. Queued messages stay whole: a list larger
    /// than a frame comes in parts (`docs/protocol/v1.md` §4.4).
    pub fn sanitized(mut self) -> Self {
        self.threads = self.threads.into_iter().filter_map(AgentThread::sanitized).collect();
        self.threads.truncate(agent::MAX_THREADS);
        self
    }
}
