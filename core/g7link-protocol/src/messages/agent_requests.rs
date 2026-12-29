// SPDX-License-Identifier: MPL-2.0
//! Agents: what a phone asks for.

use serde::{Deserialize, Serialize};

use super::agent_text::{is_agent_word, is_effort, is_model_id, is_valid_agent_id, is_valid_image_ids};
use super::{agent, is_send_key};

/// Body of `agent.start`: phone to PC.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentStart {
    pub agent: String,
    /// The folder's id.
    pub folder: String,
    pub prompt: String,
    pub mode: String,
    /// The model to start with; absent: the CLI's default (§5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort to start with; absent: the model's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Images the phone sent first (`agent.image.meta`), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// `model` was typed by the user rather than picked from the catalog.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom_model: bool,
    /// 16 lowercase hex digits: one the PC took in the last 24 h starts nothing (§6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Never prints the prompt (protocol v1 §11).
impl std::fmt::Debug for AgentStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentStart")
            .field("agent", &self.agent)
            .field("folder", &self.folder)
            .field("mode", &self.mode)
            .field("bytes", &self.prompt.len())
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("images", &self.images.len())
            .finish()
    }
}

impl AgentStart {
    /// Ids, a prompt of 1 to 8192 bytes, a well-formed mode, and §5's
    /// fields within their limits. Whether the mode may be used is the PC's
    /// call (`DENIED`), not a shape error.
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent)
            && is_valid_agent_id(&self.folder)
            && (1..=agent::MAX_PROMPT_BYTES).contains(&self.prompt.len())
            && is_agent_word(&self.mode)
            && self.model.as_deref().is_none_or(is_model_id)
            && self.effort.as_deref().is_none_or(is_effort)
            && is_valid_image_ids(&self.images)
            && (!self.custom_model || self.model.is_some())
            && self.key.as_deref().is_none_or(is_send_key)
    }

    /// Whether it uses anything of §5 (a PC answers it only with [`agent::CONTROL`]).
    pub fn uses_control(&self) -> bool {
        self.model.is_some()
            || self.effort.is_some()
            || !self.images.is_empty()
            || self.custom_model
            || agent::mode::canonical(&self.mode) != agent::mode::ASK
    }
}

/// Body of `agent.send`: phone to PC.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSend {
    pub thread: String,
    /// 1 to [`agent::MAX_PROMPT_BYTES`]; may be empty with `images`.
    pub text: String,
    /// One of [`agent::dispatch`]: what it does while a turn runs (§5).
    /// Absent: the turn must have ended (`BUSY` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<String>,
    /// Images the phone sent first (`agent.image.meta`), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// 16 lowercase hex digits: a message held on the phone carries one, and
    /// one the thread took in the last 24 h is answered `duplicate` and not
    /// sent again (§6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Never prints the text (protocol v1 §11).
impl std::fmt::Debug for AgentSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSend")
            .field("thread", &self.thread)
            .field("bytes", &self.text.len())
            .field("dispatch", &self.dispatch)
            .field("images", &self.images.len())
            .finish()
    }
}

impl AgentSend {
    pub fn is_valid(&self) -> bool {
        let least = usize::from(self.images.is_empty());
        is_valid_agent_id(&self.thread)
            && (least..=agent::MAX_PROMPT_BYTES).contains(&self.text.len())
            && self.dispatch.as_deref().is_none_or(|d| agent::dispatch::ALL.contains(&d))
            && is_valid_image_ids(&self.images)
            && self.key.as_deref().is_none_or(is_send_key)
    }

    /// Whether it uses anything of §5 (a PC answers it only with [`agent::CONTROL`]).
    pub fn uses_control(&self) -> bool {
        self.dispatch.is_some() || !self.images.is_empty()
    }
}

/// Body of `agent.cancel`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCancel {
    pub thread: String,
}

impl AgentCancel {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
    }
}

/// Body of `agent.read`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRead {
    pub thread: String,
    /// Items before this `seq`; the newest without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Default [`agent::MAX_ITEMS`], most [`agent::MAX_PAGE_ITEMS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Whole exchanges instead of `limit` items: your messages and the
    /// answers, the steps between them left out (`left_out`). A PC that
    /// doesn't know it sends `limit` items.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

impl AgentRead {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.limit != Some(0)
    }

    /// How many items to send: `limit`, at most [`agent::MAX_PAGE_ITEMS`].
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(agent::MAX_ITEMS as u32).clamp(1, agent::MAX_PAGE_ITEMS as u32)
    }
}

/// Body of `agent.watch`: the one thread whose text the phone shows; none without `thread`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentWatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

impl AgentWatch {
    pub fn is_valid(&self) -> bool {
        self.thread.as_deref().is_none_or(is_valid_agent_id)
    }
}
