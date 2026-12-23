// SPDX-License-Identifier: MPL-2.0
//! Bodies of the agents' control messages (`docs/protocol/agents.md` §5,
//! capability `agent.control`): models and effort, plan mode, steering and
//! the queue, questions, images, files, slash commands and drafts.
//!
//! Every text an agent or a CLI produced is cleaned like an item's text:
//! no control characters (newline and tab only where the field is
//! multi-line), no bidirectional controls, cut to its limit. An id, a path
//! or a label that names something is never cut: one over its limit is
//! left out instead. A word this build doesn't know reads as absent (or as
//! the type's default word), never as a reason to drop the message.

mod catalog;
mod drafts;
mod files;
mod images;
mod questions;
mod thread;

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{
    agent, clean_opt, is_agent_item_id, is_agent_queued_id, is_agent_word, is_bidi_control, is_effort,
    is_model_id, is_valid_agent_id,
};

pub use catalog::*;
pub use drafts::*;
pub use files::*;
pub use images::*;
pub use questions::*;
pub use thread::*;

/// The `agent/image` and `agent/thumb` streams: one picture per stream (§5.3).
pub mod agent_image {
    pub const SERVICE: &str = "agent";
    /// Phone → PC: an image for a message.
    pub const OP_UPLOAD: &str = "image";
    /// PC → phone: a JPEG thumbnail of an image.
    pub const OP_THUMB: &str = "thumb";
    pub const VERSION: u32 = 1;
}

/// Whether `bytes` start like a JPEG.
pub fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// One line of `text`, cleaned, cut to `max`; `None` when nothing is left.
fn line_or_none(text: Option<String>, max: usize) -> Option<String> {
    let mut text = text;
    clean_opt(&mut text, false, max);
    text.filter(|t| !t.trim().is_empty())
}

/// Whether `text` is 1 to `max` bytes without control or bidi characters
/// (a label, an id or a name that must arrive whole).
fn is_whole_line(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len()) && !text.chars().any(|c| c.is_control() || is_bidi_control(c))
}

/// Whether `text` is at most `max` bytes without control characters other
/// than newline and tab, and without bidi controls.
fn is_clean_text(text: &str, max: usize) -> bool {
    text.len() <= max
        && !text.chars().any(|c| is_bidi_control(c) || (c.is_control() && !matches!(c, '\n' | '\t')))
}

// ---- Requests: configure, queue, implement ----

/// Body of `agent.configure`: phone to PC. Each field set changes it for
/// the thread's next turn; an empty `model` or `effort` goes back to the
/// CLI's default. Answered with `agent.thread`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentConfigure {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Any of the agent's catalog `modes` ([`agent::mode`]), from a phone too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// `model` was typed by the user rather than picked from the catalog.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub custom_model: bool,
}

impl std::fmt::Debug for AgentConfigure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentConfigure")
            .field("thread", &self.thread)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("mode", &self.mode)
            .field("custom_model", &self.custom_model)
            .finish()
    }
}

impl AgentConfigure {
    /// A thread id, at least one change, each well formed. Whether the
    /// agent offers the mode is the PC's call (`UNAVAILABLE`).
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && (self.model.is_some() || self.effort.is_some() || self.mode.is_some())
            && self.model.as_deref().is_none_or(|m| m.is_empty() || is_model_id(m))
            && self.effort.as_deref().is_none_or(|e| e.is_empty() || is_effort(e))
            && self.mode.as_deref().is_none_or(is_agent_word)
            && (!self.custom_model || self.model.as_deref().is_some_and(|m| !m.is_empty()))
    }
}

/// Body of `agent.queue`: phone to PC, a change to one queued message.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQueueChange {
    pub thread: String,
    /// The queued message's id.
    pub id: String,
    /// One of [`agent::queue_op`].
    pub op: String,
    /// [`agent::queue_op::EDIT`] only: the new text, 1 to [`agent::MAX_QUEUED_TEXT_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Never prints the text.
impl std::fmt::Debug for AgentQueueChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQueueChange")
            .field("thread", &self.thread)
            .field("op", &self.op)
            .field("bytes", &self.text.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

impl AgentQueueChange {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && is_agent_queued_id(&self.id)
            && agent::queue_op::ALL.contains(&self.op.as_str())
            && match &self.text {
                Some(text) => {
                    self.op == agent::queue_op::EDIT
                        && (1..=agent::MAX_QUEUED_TEXT_BYTES).contains(&text.len())
                }
                None => self.op != agent::queue_op::EDIT,
            }
    }
}

/// Body of `agent.implement`: phone to PC. Implements the thread's newest
/// proposed plan (`item`) in `mode`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImplement {
    pub thread: String,
    /// The `plan` item's id.
    pub item: String,
    /// Any of the agent's modes but `plan`; absent: the one the folder
    /// remembers for the agent, else `ask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

impl AgentImplement {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && is_agent_item_id(&self.item)
            && self.mode.as_deref().is_none_or(|m| is_agent_word(m) && m != agent::mode::PLAN)
    }
}

#[cfg(test)]
mod tests;
