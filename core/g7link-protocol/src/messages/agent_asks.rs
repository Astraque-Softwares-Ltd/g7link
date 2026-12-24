// SPDX-License-Identifier: MPL-2.0
//! Agents: questions to the user and their answers.

use serde::{Deserialize, Serialize};

use super::agent;
use super::agent_text::{
    clean_agent_text, clean_item_ref, clean_line, clean_opt, clean_tool_path, fits_opt, is_agent_item_id,
    is_agent_word, is_valid_agent_id,
};

/// A request waiting for an answer (`AgentAsk`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentAsk {
    /// Single use.
    pub token: String,
    pub thread: String,
    pub thread_title: String,
    pub agent: String,
    /// One of [`agent::ask`].
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The agent's own words about why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    /// Unix milliseconds.
    pub expires: u64,
    /// The id of the tool item the request belongs to; absent from older PCs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Denying it stops the agent's turn (Codex offered no way to refuse
    /// just this step): Deny says so. Absent from older PCs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deny_stops: bool,
}

/// Never prints the token, command, diff, path or reason (protocol v1 §11).
impl std::fmt::Debug for AgentAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAsk")
            .field("thread", &self.thread)
            .field("agent", &self.agent)
            .field("kind", &self.kind)
            .field("truncated", &self.truncated)
            .field("deny_stops", &self.deny_stops)
            .finish_non_exhaustive()
    }
}

impl AgentAsk {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && is_valid_agent_id(&self.thread)
            && is_valid_agent_id(&self.agent)
            && self.thread_title.len() <= agent::MAX_TITLE_BYTES
            && agent::ask::ALL.contains(&self.kind.as_str())
            && self.title.len() <= agent::MAX_ASK_TITLE_BYTES
            && fits_opt(&self.command, agent::MAX_COMMAND_BYTES)
            && fits_opt(&self.diff, agent::MAX_DIFF_BYTES)
            && fits_opt(&self.path, agent::MAX_PATH_BYTES)
            && fits_opt(&self.reason, agent::MAX_REASON_BYTES)
            && self.item.as_deref().is_none_or(is_agent_item_id)
    }

    /// The ask within its limits (a command or diff cut is flagged
    /// `truncated`), or `None` when an id or its kind is bad. An `item`
    /// that isn't an item id is left out; a `path` is never absolute (§2.4).
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token)
            || !is_valid_agent_id(&self.thread)
            || !is_valid_agent_id(&self.agent)
            || !agent::ask::ALL.contains(&self.kind.as_str())
        {
            return None;
        }
        clean_line(&mut self.thread_title, agent::MAX_TITLE_BYTES);
        clean_line(&mut self.title, agent::MAX_ASK_TITLE_BYTES);
        let command = clean_opt(&mut self.command, true, agent::MAX_COMMAND_BYTES);
        let diff = clean_opt(&mut self.diff, true, agent::MAX_DIFF_BYTES);
        let path = clean_tool_path(&mut self.path);
        clean_opt(&mut self.reason, true, agent::MAX_REASON_BYTES);
        clean_item_ref(&mut self.item);
        self.truncated |= command || diff || path;
        Some(self)
    }
}

/// What the user said when denying (`agent.answer`, `agent.asked`): one or
/// more lines without control characters other than newline and tab and
/// without bidi controls, at most [`agent::MAX_DENY_MESSAGE_BYTES`]; `None`
/// when nothing but space is left.
pub fn clean_deny_message(message: &str) -> Option<String> {
    let clean = clean_agent_text(message, true, agent::MAX_DENY_MESSAGE_BYTES).0;
    (!clean.trim().is_empty()).then_some(clean)
}

/// Body of `agent.answer`: phone to PC.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAnswer {
    pub token: String,
    /// One of [`agent::decision`].
    pub decision: String,
    /// Reserved: only [`agent::scope::ONCE`] is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// With `deny` only, to a PC that offers [`agent::SAY_WHY`]: what the
    /// user wants instead, 1 to [`agent::MAX_DENY_MESSAGE_BYTES`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Never prints the token or the message (protocol v1 §11).
impl std::fmt::Debug for AgentAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAnswer")
            .field("decision", &self.decision)
            .field("scope", &self.scope)
            .field("message_bytes", &self.message.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

impl AgentAnswer {
    /// A known decision, and a `message` only with `deny` and within its limit.
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && agent::decision::ALL.contains(&self.decision.as_str())
            && self.scope.as_deref().is_none_or(is_agent_word)
            && self.message.as_ref().is_none_or(|m| {
                self.decision == agent::decision::DENY
                    && (1..=agent::MAX_DENY_MESSAGE_BYTES).contains(&m.len())
            })
    }

    pub fn allow(&self) -> bool {
        self.decision == agent::decision::ALLOW
    }
}

/// Body of `agent.asked`: an ask ended (first answer from any device, expiry, or the turn ended).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentAsked {
    pub token: String,
    pub thread: String,
    /// One of [`agent::asked`].
    pub outcome: String,
    /// The name of the device that answered (`allowed`, `denied`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
    /// `denied`: what the user said when denying it, if they did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Never prints the token or the message (protocol v1 §11).
impl std::fmt::Debug for AgentAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAsked")
            .field("thread", &self.thread)
            .field("outcome", &self.outcome)
            .field("message_bytes", &self.message.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

impl AgentAsked {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && is_valid_agent_id(&self.thread)
            && agent::asked::ALL.contains(&self.outcome.as_str())
            && fits_opt(&self.by_name, agent::MAX_LABEL_BYTES)
            && fits_opt(&self.message, agent::MAX_DENY_MESSAGE_BYTES)
    }

    /// The resolution with its device name and message cleaned and cut, or
    /// `None` when it isn't valid otherwise. A message goes with `denied` only.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token)
            || !is_valid_agent_id(&self.thread)
            || !agent::asked::ALL.contains(&self.outcome.as_str())
        {
            return None;
        }
        clean_opt(&mut self.by_name, false, agent::MAX_LABEL_BYTES);
        if self.by_name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            self.by_name = None;
        }
        self.message = match self.message.as_deref() {
            Some(m) if self.outcome == agent::asked::DENIED => clean_deny_message(m),
            _ => None,
        };
        Some(self)
    }
}
