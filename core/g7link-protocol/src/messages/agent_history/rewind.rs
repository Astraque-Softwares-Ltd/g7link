// SPDX-License-Identifier: MPL-2.0
//! Forking a thread, and rewinding its conversation: the plan, the rewind and
//! its undo.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::history;
use crate::messages::{fits_word, is_valid_agent_id, known_word};

/// Body of `agent.fork`: a new thread continuing from a copy of this one,
/// up to `turn` (the latest without it). Files are never touched.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentForkRequest {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
}

impl AgentForkRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.turn != Some(0)
    }
}

/// Body of `agent.rewind.preview`: the conversation back to before `turn`.
/// A phone rewinds the conversation only: one that asks for the files too
/// is refused (`DENIED`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentRewindPreview {
    pub thread: String,
    pub turn: u32,
    /// Never from a phone.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub files: bool,
}

impl AgentRewindPreview {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.turn >= 1
    }
}

/// Body of the `agent.rewind.preview` answer: what a rewind of the
/// conversation would leave out. Nothing has changed yet.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentRewindPlan {
    /// Used once, by the phone that asked, before `expires_ms`.
    pub token: String,
    pub expires_ms: u64,
    /// Turns and messages that leave the thread.
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub messages: u32,
    /// One of [`history::rewind_blocked`]: why it can't be done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

/// Never prints the token.
impl std::fmt::Debug for AgentRewindPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentRewindPlan")
            .field("expires_ms", &self.expires_ms)
            .field("turns", &self.turns)
            .field("messages", &self.messages)
            .field("blocked", &self.blocked)
            .finish_non_exhaustive()
    }
}

impl AgentRewindPlan {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token) && fits_word(&self.blocked)
    }

    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token) {
            return None;
        }
        known_word(&mut self.blocked, history::rewind_blocked::ALL);
        Some(self)
    }
}

/// Body of `agent.rewind.apply`: do what the preview said. `refill` puts
/// the turn's message back as the thread's draft (edit from here).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentRewindApply {
    pub token: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub refill: bool,
    /// Never from a phone: files changed after the agent's turn.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub include_later: bool,
}

/// Never prints the token.
impl std::fmt::Debug for AgentRewindApply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentRewindApply")
            .field("refill", &self.refill)
            .field("include_later", &self.include_later)
            .finish_non_exhaustive()
    }
}

impl AgentRewindApply {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
    }
}

/// Body of `agent.rewind.undo`: bring back what the last rewind left out,
/// while the thread's `undo` is set.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentRewindUndo {
    pub thread: String,
}

impl AgentRewindUndo {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
    }
}
