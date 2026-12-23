// SPDX-License-Identifier: MPL-2.0
//! What a thread and its items gain: queued messages, the context's use, MCP
//! servers and an item's question.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{images::AgentImage, line_or_none};
use crate::messages::{agent, clean_agent_text, fits_opt, is_agent_queued_id};

/// A message waiting for the running turn to end (`AgentThread.queued`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQueued {
    /// 16 lowercase hex digits.
    pub id: String,
    pub text: String,
    /// The text was cut to fit this message: the whole of it is on the PC
    /// (in the thread's page and its events). Don't offer to edit it here.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub truncated: bool,
    /// The device it was sent from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
    /// Unix ms.
    pub created: u64,
}

/// Never prints the text or who sent it.
impl std::fmt::Debug for AgentQueued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQueued")
            .field("bytes", &self.text.len())
            .field("truncated", &self.truncated)
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl AgentQueued {
    pub fn is_valid(&self) -> bool {
        is_agent_queued_id(&self.id)
            && self.text.len() <= agent::MAX_QUEUED_TEXT_BYTES
            && fits_opt(&self.by_name, agent::MAX_LABEL_BYTES)
            && self.images.len() <= agent::MAX_IMAGES
            && self.images.iter().all(AgentImage::is_valid)
    }

    /// The message within its limits (text cut is flagged `truncated`);
    /// `None` when its id isn't one.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_agent_queued_id(&self.id) {
            return None;
        }
        let (text, cut) = clean_agent_text(&self.text, true, agent::MAX_QUEUED_TEXT_BYTES);
        self.text = text;
        self.truncated |= cut;
        self.by_name = line_or_none(self.by_name, agent::MAX_LABEL_BYTES);
        self.images = self.images.into_iter().filter_map(AgentImage::sanitized).collect();
        self.images.truncate(agent::MAX_IMAGES);
        Some(self)
    }
}

/// How full a thread's context is, as the agent's CLI last reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentContext {
    /// Tokens in use.
    pub used: u64,
    /// Tokens the model takes.
    pub max: u64,
}

/// The user's own MCP servers in a thread (`AgentThread.mcp`): counts only;
/// their names never reach a phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentMcp {
    /// The folder's switch: the thread loads them.
    pub on: bool,
    /// How many the agent reported.
    #[serde(default)]
    pub servers: u16,
    pub connected: u16,
    /// How many need the user to sign in, in a terminal on the PC.
    #[serde(default)]
    pub need_login: u16,
}

/// A `question` item's state (`AgentItem.question`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentItemQuestion {
    /// How many it asked, 1 to [`agent::MAX_QUESTION_ASKS`].
    pub count: u8,
    /// Some ask was secret: the item never has the answers.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub secret: bool,
    /// How it ended: one of [`agent::questioned`]; absent while it waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// The device that answered or dismissed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
}

impl std::fmt::Debug for AgentItemQuestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentItemQuestion")
            .field("count", &self.count)
            .field("secret", &self.secret)
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl AgentItemQuestion {
    pub fn is_valid(&self) -> bool {
        fits_opt(&self.outcome, agent::MAX_WORD_BYTES) && fits_opt(&self.by_name, agent::MAX_LABEL_BYTES)
    }

    /// Within its limits: `count` at most [`agent::MAX_QUESTION_ASKS`], an
    /// outcome this build doesn't know read as absent (waiting).
    pub fn sanitized(mut self) -> Self {
        self.count = self.count.min(agent::MAX_QUESTION_ASKS as u8);
        if !self.outcome.as_deref().is_some_and(|o| agent::questioned::ALL.contains(&o)) {
            self.outcome = None;
        }
        self.by_name = line_or_none(self.by_name, agent::MAX_LABEL_BYTES);
        self
    }
}
