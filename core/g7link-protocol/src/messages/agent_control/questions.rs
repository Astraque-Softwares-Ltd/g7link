// SPDX-License-Identifier: MPL-2.0
//! An agent's questions, and a phone's answers to them.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{is_clean_text, is_whole_line, line_or_none};
use crate::messages::{agent, clean_agent_text, clean_line, fits_opt, is_agent_item_id, is_valid_agent_id};

/// One option of an ask.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl std::fmt::Debug for AgentQuestionOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestionOption").finish_non_exhaustive()
    }
}

/// One ask of a question: the agent's words, and the options it offers.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQuestionAsk {
    pub id: String,
    /// A short tag ("Auth method").
    #[serde(default)]
    pub header: String,
    pub text: String,
    /// More than one option may be picked.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub multi: bool,
    /// The user may answer in their own words.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub other: bool,
    /// Answered on the PC only (never reaches a phone).
    #[serde(default, skip_serializing_if = "Not::not")]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<AgentQuestionOption>,
}

/// Never prints the agent's words or the options.
impl std::fmt::Debug for AgentQuestionAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestionAsk")
            .field("multi", &self.multi)
            .field("other", &self.other)
            .field("secret", &self.secret)
            .field("options", &self.options.len())
            .finish_non_exhaustive()
    }
}

impl AgentQuestionAsk {
    fn is_valid(&self) -> bool {
        is_whole_line(&self.id, agent::MAX_ASK_ID_BYTES)
            && self.header.len() <= agent::MAX_ASK_HEADER_BYTES
            && self.text.len() <= agent::MAX_ASK_TEXT_BYTES
            && self.options.len() <= agent::MAX_OPTIONS
            && self.options.iter().all(|o| {
                is_whole_line(&o.label, agent::MAX_OPTION_LABEL_BYTES)
                    && fits_opt(&o.note, agent::MAX_OPTION_NOTE_BYTES)
            })
    }

    /// The ask cleaned and cut; options whose label isn't a whole label
    /// left out (an answer names them); `None` when its id isn't one.
    fn sanitized(mut self) -> Option<Self> {
        if !is_whole_line(&self.id, agent::MAX_ASK_ID_BYTES) {
            return None;
        }
        clean_line(&mut self.header, agent::MAX_ASK_HEADER_BYTES);
        self.text = clean_agent_text(&self.text, true, agent::MAX_ASK_TEXT_BYTES).0;
        self.options.retain(|o| is_whole_line(&o.label, agent::MAX_OPTION_LABEL_BYTES));
        self.options.truncate(agent::MAX_OPTIONS);
        for option in &mut self.options {
            option.note = line_or_none(option.note.take(), agent::MAX_OPTION_NOTE_BYTES);
        }
        Some(self)
    }
}

/// Body of `agent.question`: PC to phone, an agent asks the user (§5.2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQuestion {
    /// Single use, like an ask's.
    pub token: String,
    pub thread: String,
    #[serde(default)]
    pub thread_title: String,
    /// The agent's id.
    pub agent: String,
    /// The `question` item it belongs to.
    pub item: String,
    /// Answered on the PC only: a phone gets no asks and may not answer it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub secret: bool,
    /// 1 to [`agent::MAX_QUESTION_ASKS`]; none for a secret question on a phone.
    #[serde(default)]
    pub asks: Vec<AgentQuestionAsk>,
    /// Unix ms.
    pub created: u64,
    /// Unix ms.
    pub expires: u64,
}

/// Never prints the token or the agent's words.
impl std::fmt::Debug for AgentQuestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestion")
            .field("thread", &self.thread)
            .field("agent", &self.agent)
            .field("secret", &self.secret)
            .field("asks", &self.asks)
            .finish_non_exhaustive()
    }
}

impl AgentQuestion {
    pub fn is_valid(&self) -> bool {
        let fewest = usize::from(!self.secret);
        is_valid_agent_id(&self.token)
            && is_valid_agent_id(&self.thread)
            && is_valid_agent_id(&self.agent)
            && self.thread_title.len() <= agent::MAX_TITLE_BYTES
            && is_agent_item_id(&self.item)
            && (fewest..=agent::MAX_QUESTION_ASKS).contains(&self.asks.len())
            && self.asks.iter().all(AgentQuestionAsk::is_valid)
            && (self.secret || !self.asks.iter().any(|a| a.secret))
    }

    /// The question within its limits, secret when any ask is; `None` when
    /// an id is bad or no ask is left of one that isn't secret.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token)
            || !is_valid_agent_id(&self.thread)
            || !is_valid_agent_id(&self.agent)
            || !is_agent_item_id(&self.item)
        {
            return None;
        }
        clean_line(&mut self.thread_title, agent::MAX_TITLE_BYTES);
        self.secret |= self.asks.iter().any(|a| a.secret);
        self.asks = self.asks.into_iter().filter_map(AgentQuestionAsk::sanitized).collect();
        self.asks.truncate(agent::MAX_QUESTION_ASKS);
        if self.asks.is_empty() && !self.secret {
            return None;
        }
        Some(self)
    }

    /// The question as a phone gets it: a secret one without its asks.
    pub fn for_phone(mut self) -> Self {
        if self.secret {
            self.asks = Vec::new();
        }
        self
    }
}

/// Body of `agent.questioned`: PC to phone, a question ended.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQuestioned {
    pub token: String,
    pub thread: String,
    /// One of [`agent::questioned`].
    pub outcome: String,
    /// The device that answered or dismissed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
}

impl std::fmt::Debug for AgentQuestioned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestioned")
            .field("thread", &self.thread)
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl AgentQuestioned {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && is_valid_agent_id(&self.thread)
            && agent::questioned::ALL.contains(&self.outcome.as_str())
            && fits_opt(&self.by_name, agent::MAX_LABEL_BYTES)
    }

    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token)
            || !is_valid_agent_id(&self.thread)
            || !agent::questioned::ALL.contains(&self.outcome.as_str())
        {
            return None;
        }
        self.by_name = line_or_none(self.by_name, agent::MAX_LABEL_BYTES);
        Some(self)
    }
}

/// The answer to one ask: the options picked (by their labels) and/or the
/// user's own words.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQuestionAnswer {
    /// The ask's id.
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

/// Never prints the answer.
impl std::fmt::Debug for AgentQuestionAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestionAnswer")
            .field("labels", &self.labels.len())
            .field("other", &self.other.is_some())
            .finish_non_exhaustive()
    }
}

impl AgentQuestionAnswer {
    fn is_valid(&self) -> bool {
        is_whole_line(&self.id, agent::MAX_ASK_ID_BYTES)
            && self.labels.len() <= agent::MAX_OPTIONS
            && self.labels.iter().all(|l| is_whole_line(l, agent::MAX_OPTION_LABEL_BYTES))
            && self
                .other
                .as_deref()
                .is_none_or(|o| !o.trim().is_empty() && is_clean_text(o, agent::MAX_OTHER_BYTES))
            && (!self.labels.is_empty() || self.other.is_some())
    }
}

/// Body of `agent.reply`: phone to PC, the answers to a question (one per
/// ask), or `dismiss`. A secret question is answered on the PC only.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentQuestionReply {
    pub token: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<AgentQuestionAnswer>,
    /// The user won't answer: the agent is told so.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub dismiss: bool,
}

/// Never prints the token or the answers.
impl std::fmt::Debug for AgentQuestionReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestionReply")
            .field("answers", &self.answers)
            .field("dismiss", &self.dismiss)
            .finish_non_exhaustive()
    }
}

impl AgentQuestionReply {
    /// A token, and either `dismiss` or 1 to 4 answers to distinct asks.
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && if self.dismiss {
                self.answers.is_empty()
            } else {
                (1..=agent::MAX_QUESTION_ASKS).contains(&self.answers.len())
                    && self.answers.iter().all(AgentQuestionAnswer::is_valid)
                    && self
                        .answers
                        .iter()
                        .enumerate()
                        .all(|(i, a)| !self.answers[..i].iter().any(|b| b.id == a.id))
            }
    }
}
