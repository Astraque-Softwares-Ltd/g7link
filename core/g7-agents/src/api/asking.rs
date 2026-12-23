// SPDX-License-Identifier: MPL-2.0
//! What an agent asks the user: approvals, questions, and the bridge that carries them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::fields::{is_false, lenient};
use super::{
    ApprovalKind, BridgeBehavior, By, Decision, MAX_ASK_HEADER, MAX_ASK_ID, MAX_ASK_OPTIONS, MAX_ASK_TEXT,
    MAX_OPTION_LABEL, MAX_OPTION_NOTE, PhoneTarget, clean_cut,
};

/// One option of an [`Ask`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One question of a [`Question`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    pub header: String,
    pub text: String,
    /// Several options may be picked.
    #[serde(default)]
    pub multi: bool,
    /// The user may answer in their own words.
    #[serde(default)]
    pub other: bool,
    /// Answered on the PC only; the answer is never stored or sent on.
    #[serde(default)]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<AskOption>,
}

impl Ask {
    /// Cleaned and cut to the limits; `None` without an id or text.
    pub fn sanitized(&self) -> Option<Ask> {
        let id = clean_cut(&self.id, MAX_ASK_ID).0;
        let text = clean_cut(self.text.trim(), MAX_ASK_TEXT).0;
        if id.is_empty() || text.is_empty() {
            return None;
        }
        let options: Vec<AskOption> = self
            .options
            .iter()
            .map(|o| AskOption {
                label: clean_cut(o.label.trim(), MAX_OPTION_LABEL).0,
                note: o
                    .note
                    .as_ref()
                    .map(|n| clean_cut(n.trim(), MAX_OPTION_NOTE).0)
                    .filter(|n| !n.is_empty()),
            })
            .filter(|o| !o.label.is_empty())
            .take(MAX_ASK_OPTIONS)
            .collect();
        Some(Ask {
            id,
            header: clean_cut(self.header.trim(), MAX_ASK_HEADER).0,
            text,
            multi: self.multi && !options.is_empty(),
            // Without options, only the user's own words can answer it.
            other: self.other || options.is_empty(),
            secret: self.secret,
            options,
        })
    }
}

/// The agent asks the user (§Q4.4). Single use, first answer wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// 32 lowercase hex digits, random.
    pub token: String,
    pub thread_id: String,
    /// Its `question` item.
    pub item_id: String,
    /// Some ask is secret.
    pub secret: bool,
    /// Empty when sent to a client that may not see a secret question.
    pub asks: Vec<Ask>,
    pub created_ms: u64,
    pub expires_ms: u64,
}

impl Question {
    /// As a client that isn't on this PC gets it: a secret question without its asks.
    pub fn redacted(&self) -> Question {
        if self.secret { Question { asks: Vec::new(), ..self.clone() } } else { self.clone() }
    }
}

/// The user's answer to one [`Ask`]. Its `Debug` shows only the id: a
/// secret ask's answer never reaches a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub id: String,
    /// The options picked, by label.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// The user's own words ("Something else").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answer").field("id", &self.id).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    /// 32 lowercase hex digits, random, single use.
    pub token: String,
    pub thread_id: String,
    pub kind: ApprovalKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub can_allow_thread: bool,
    pub created_ms: u64,
    pub expires_ms: u64,
    /// The tool item the request belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// Denying it stops the agent's turn (Codex offered no way to refuse
    /// just this step, as with an escalation in "Ask for approval"): Deny
    /// says so.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deny_stops: bool,
    /// The agent wants to use this app on this phone, until its thread ends.
    /// Named by the phone, never by the agent.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub phone: Option<PhoneTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionAnswerParams {
    pub token: String,
    pub answers: Vec<Answer>,
    pub by: By,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionDismissParams {
    pub token: String,
    pub by: By,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalAnswerParams {
    pub token: String,
    pub decision: Decision,
    pub by: By,
    /// With `deny` only: what the user wants instead, 1 to
    /// [`MAX_DENY_MESSAGE`] bytes. Only to a host that offers
    /// [`cap::DENY_MESSAGE`]; an older one drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeAskParams {
    pub tool_name: String,
    pub input: Value,
    #[serde(default)]
    pub tool_use_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeAskResult {
    pub behavior: BridgeBehavior,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// With `allow`: the tool's input as it should run (a question's answers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_input: Option<Value>,
}

impl BridgeAskResult {
    pub fn allow() -> Self {
        Self { behavior: BridgeBehavior::Allow, message: None, updated_input: None }
    }

    pub fn deny(message: impl Into<String>) -> Self {
        Self { behavior: BridgeBehavior::Deny, message: Some(message.into()), updated_input: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeCancelParams {
    pub tool_use_id: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeToolsResult {
    /// The agent gets the phone tools.
    #[serde(default)]
    pub phone: bool,
}
