// SPDX-License-Identifier: MPL-2.0
//! A thread's items and the tool steps in them.

use serde::{Deserialize, Serialize};

use super::fields::{is_false, lenient};
use super::{
    ImageRef, ItemKind, NoticeKind, Origin, Phase, PlanState, QuestionOutcome, ToolClass, ToolStatus, Via,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// 1-based, per thread, never reused.
    pub seq: u64,
    pub id: String,
    pub kind: ItemKind,
    pub ts_ms: u64,
    /// 0 when created, +1 on each update of the same `seq`.
    pub rev: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub truncated: bool,
    /// Kind `user`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Kind `tool`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
    /// The turn it belongs to, 1-based per thread; absent on items stored
    /// before turns were numbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// Kind `assistant`: whether this is the turn's answer, once known.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// When it finished (an answer done, a tool ended, thinking ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
    /// The id of the tool item this was produced inside (a sub-agent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Kind `user`: the tool item this message was a denial of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny_of: Option<String>,
    /// Kind `user`: sent while the agent worked (`steer`) or from the queue.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    /// Kind `user`: the images sent with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRef>,
    /// Kind `plan`.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub plan_state: Option<PlanState>,
    /// Kind `question`: how many asks, and how it ended; `origin` is who answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionInfo>,
    /// Kind `notice`: which notice, for those clients act on; absent for the rest.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub notice: Option<NoticeKind>,
}

/// A `question` item's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionInfo {
    /// Its asks, 1 to [`MAX_ASKS`].
    pub count: u8,
    /// Some ask is secret: the item never has the answers.
    #[serde(default, skip_serializing_if = "is_false")]
    pub secret: bool,
    /// Absent while it waits.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub outcome: Option<QuestionOutcome>,
}

impl Item {
    /// An item with only the fields every kind has.
    pub fn new(seq: u64, id: impl Into<String>, kind: ItemKind, ts_ms: u64) -> Self {
        Self {
            seq,
            id: id.into(),
            kind,
            ts_ms,
            rev: 0,
            text: None,
            truncated: false,
            origin: None,
            tool: None,
            turn: None,
            phase: None,
            end_ms: None,
            group: None,
            deny_of: None,
            via: None,
            images: Vec::new(),
            plan_state: None,
            question: None,
            notice: None,
        }
    }

    /// A tool step of this item's seq, id, time and revision.
    fn as_tool(&self, name: &str, title: &str, status: ToolStatus) -> Item {
        Item {
            tool: Some(Tool {
                name: name.into(),
                title: title.into(),
                detail: None,
                status,
                output: None,
                class: None,
                path: None,
                by_rule: false,
                review: None,
            }),
            rev: self.rev,
            turn: self.turn,
            end_ms: self.end_ms,
            ..Item::new(self.seq, self.id.clone(), ItemKind::Tool, self.ts_ms)
        }
    }

    /// The item as a client that didn't say `items2` gets it: thinking
    /// becomes a tool step titled "Thinking" (running until it ends), with
    /// no text, so that client's item numbers stay unbroken. Other kinds are
    /// unchanged.
    pub fn legacy(&self) -> Item {
        if self.kind != ItemKind::Reasoning {
            return self.clone();
        }
        let status = if self.end_ms.is_some() { ToolStatus::Ok } else { ToolStatus::Running };
        Item { turn: None, end_ms: None, ..self.as_tool("reasoning", "Thinking", status) }
    }

    /// The item as a client that didn't say `items3` gets it: a plan is an
    /// assistant message with the plan's text (the turn's answer); a
    /// question is a tool step "Question", running until it is resolved,
    /// with no text. Other kinds are unchanged.
    pub fn legacy3(&self) -> Item {
        match self.kind {
            ItemKind::Plan => Item {
                kind: ItemKind::Assistant,
                phase: Some(Phase::Final),
                plan_state: None,
                question: None,
                ..self.clone()
            },
            ItemKind::Question => {
                let status = if self.end_ms.is_some() { ToolStatus::Ok } else { ToolStatus::Running };
                self.as_tool("question", "Question", status)
            }
            _ => self.clone(),
        }
    }

    /// The item as a client gets it: `None` for a kind no client may see,
    /// the [`Item::legacy`] form for one without `items2`.
    pub fn for_client(&self, items2: bool) -> Option<Item> {
        self.for_caps(items2, true)
    }

    /// [`Item::for_client`], and the [`Item::legacy3`] form for a client without `items3`.
    pub fn for_caps(&self, items2: bool, items3: bool) -> Option<Item> {
        match self.kind {
            ItemKind::Unknown => None,
            ItemKind::Reasoning if !items2 => Some(self.legacy()),
            ItemKind::Plan | ItemKind::Question if !items3 => Some(self.legacy3()),
            _ => Some(self.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub title: String,
    /// The command, or a diff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub status: ToolStatus,
    /// The tail of the output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// What kind of step it is; absent on steps stored before classes.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub class: Option<ToolClass>,
    /// The file an edit or read is about: relative to the thread's folder
    /// when inside it, else absolute and cut from the left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The host allowed it from the thread's "Always allow" rule, without
    /// asking ("Allowed by your rule for this thread").
    #[serde(default, skip_serializing_if = "is_false")]
    pub by_rule: bool,
    /// What the agent's own reviewer decided about it in mode `auto`
    /// (Codex's "Approve for me" reviewer; Claude's Auto classifier, which
    /// says only that it allowed it), when it reviewed it.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub review: Option<ToolReview>,
}

/// An automatic review of a step (Codex `item/autoApprovalReview/completed`,
/// Claude's `permission_decision.reason_type: "classifier"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolReview {
    pub status: ReviewStatus,
    /// The reviewer's word for the risk ("low", "medium", "high"), at most
    /// [`MAX_REVIEW_WORD`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    /// Why, in the reviewer's words: cleaned, at most [`MAX_REVIEW_RATIONALE`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Approved,
    Denied,
    TimedOut,
    Aborted,
}
