// SPDX-License-Identifier: MPL-2.0
//! Agents: tools, items and lists of items.

use serde::{Deserialize, Serialize};

use super::agent_asks::AgentAsk;
use super::agent_left_out::{self, AgentLeftOut};
use super::agent_text::{
    clean_item_ref, clean_line, clean_opt, clean_tool_path, fits_opt, fits_word, is_agent_item_id, known_word,
};
use super::agent_thread::AgentThread;
use super::{AgentImage, AgentItemQuestion, AgentQuestion, agent, history};

/// A tool step in an [`AgentItem`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTool {
    pub name: String,
    pub title: String,
    /// The command or a diff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// One of [`agent::tool`].
    pub status: String,
    /// The tail of what it printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// What kind of step it is: one of [`agent::tool_class`]. Absent from
    /// older PCs, and when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The file an edit or a read is about: relative to the thread's folder,
    /// or the file's name alone outside it. Never an absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The PC allowed it from the thread's "Always allow" rule, without
    /// asking anyone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_rule: bool,
    /// What the agent's own reviewer decided about it, without asking
    /// anyone (Codex's "Approve for me", Claude's Auto); absent when it
    /// didn't review it, and from older PCs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<AgentToolReview>,
}

/// Never prints the detail, output or path (protocol v1 §11).
impl std::fmt::Debug for AgentTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTool")
            .field("status", &self.status)
            .field("class", &self.class)
            .field("by_rule", &self.by_rule)
            .field("review", &self.review)
            .finish_non_exhaustive()
    }
}

/// A tool step's automatic review ([`AgentTool::review`], §2.4).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentToolReview {
    /// One of [`agent::review`].
    pub status: String,
    /// The reviewer's word for the risk (`low`, `medium`, `high`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    /// Why, in the reviewer's words: at most [`agent::MAX_REVIEW_RATIONALE_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

/// Never prints the rationale (protocol v1 §11).
impl std::fmt::Debug for AgentToolReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentToolReview").field("status", &self.status).finish_non_exhaustive()
    }
}

impl AgentToolReview {
    pub(super) fn is_valid(&self) -> bool {
        agent::review::ALL.contains(&self.status.as_str())
            && fits_word(&self.risk)
            && fits_opt(&self.rationale, agent::MAX_REVIEW_RATIONALE_BYTES)
    }

    /// The review within its limits, or `None` for a status this build
    /// doesn't know. A risk that isn't a short word is left out.
    pub(super) fn sanitized(mut self) -> Option<Self> {
        if !agent::review::ALL.contains(&self.status.as_str()) {
            return None;
        }
        if clean_opt(&mut self.risk, false, agent::MAX_WORD_BYTES)
            || self.risk.as_deref().is_some_and(str::is_empty)
        {
            self.risk = None;
        }
        clean_opt(&mut self.rationale, true, agent::MAX_REVIEW_RATIONALE_BYTES);
        Some(self)
    }
}

impl AgentTool {
    pub(super) fn is_valid(&self) -> bool {
        self.name.len() <= agent::MAX_LABEL_BYTES
            && self.title.len() <= agent::MAX_ASK_TITLE_BYTES
            && fits_opt(&self.detail, agent::MAX_TOOL_DETAIL_BYTES)
            && agent::tool::ALL.contains(&self.status.as_str())
            && fits_opt(&self.output, agent::MAX_TOOL_OUTPUT_BYTES)
            && fits_word(&self.class)
            && fits_opt(&self.path, agent::MAX_TOOL_PATH_BYTES)
            && self.review.as_ref().is_none_or(AgentToolReview::is_valid)
    }

    /// Cleans and cuts the text; whether anything was cut. A review with a
    /// status this build doesn't know is left out.
    pub(super) fn clean(&mut self) -> bool {
        clean_line(&mut self.name, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.title, agent::MAX_ASK_TITLE_BYTES);
        let detail = clean_opt(&mut self.detail, true, agent::MAX_TOOL_DETAIL_BYTES);
        let output = clean_opt(&mut self.output, true, agent::MAX_TOOL_OUTPUT_BYTES);
        known_word(&mut self.class, agent::tool_class::ALL);
        let path = clean_tool_path(&mut self.path);
        self.review = self.review.take().and_then(AgentToolReview::sanitized);
        detail || output || path
    }
}

/// One entry of a thread's transcript (`AgentItem`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentItem {
    /// 1-based, per thread, never reused.
    pub seq: u64,
    pub id: String,
    /// One of [`agent::item`].
    pub kind: String,
    /// Unix milliseconds.
    pub when: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<AgentTool>,
    /// The turn it belongs to, 1-based per thread; absent on items from
    /// before turns were kept, and from older PCs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// An assistant item's place in its turn: one of [`agent::phase`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// When it finished, Unix milliseconds: an answer done, a tool ended,
    /// thinking stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
    /// The id of the tool item it was produced inside (a sub-agent's work).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// A user item: the id of the tool step this message denied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny_of: Option<String>,
    /// A user item sent while a turn ran: one of [`agent::via`] (§5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// A user item's images, at most [`agent::MAX_IMAGES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
    /// A `plan` item's state: one of [`agent::plan_state`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_state: Option<String>,
    /// A `question` item: how many it asked, and how it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<AgentItemQuestion>,
    /// A `notice` item: which notice, for those a client acts on (§6): one
    /// of [`history::notice`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Never prints the text or the ids it names (protocol v1 §11).
impl std::fmt::Debug for AgentItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentItem")
            .field("seq", &self.seq)
            .field("kind", &self.kind)
            .field("bytes", &self.text.as_ref().map_or(0, String::len))
            .field("tool", &self.tool)
            .field("turn", &self.turn)
            .field("phase", &self.phase)
            .field("via", &self.via)
            .field("images", &self.images.len())
            .field("plan_state", &self.plan_state)
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

impl AgentItem {
    /// A thread's item: `seq` is 1-based.
    pub fn is_valid(&self) -> bool {
        self.seq >= 1 && self.is_valid_in_session()
    }

    /// A session's item (§3): its `seq` comes from the file and may be 0. A
    /// `phase` or a tool's `class` this build doesn't know is fine: it
    /// reads as absent.
    pub fn is_valid_in_session(&self) -> bool {
        is_agent_item_id(&self.id)
            && agent::item::ALL.contains(&self.kind.as_str())
            && fits_opt(&self.text, agent::MAX_ITEM_TEXT_BYTES)
            && self.tool.as_ref().is_none_or(AgentTool::is_valid)
            && fits_word(&self.phase)
            && self.group.as_deref().is_none_or(is_agent_item_id)
            && self.deny_of.as_deref().is_none_or(is_agent_item_id)
            && fits_word(&self.via)
            && self.images.len() <= agent::MAX_IMAGES
            && self.images.iter().all(AgentImage::is_valid)
            && fits_word(&self.plan_state)
            && self.question.as_ref().is_none_or(AgentItemQuestion::is_valid)
            && fits_word(&self.notice)
    }

    /// The item within its limits (text cut is flagged `truncated`), or
    /// `None` when its id, seq or kind is bad.
    pub fn sanitized(self) -> Option<Self> {
        if self.seq == 0 {
            return None;
        }
        self.sanitized_in_session()
    }

    /// [`sanitized`](Self::sanitized) for a session's item, whose `seq` may
    /// be 0. A `phase` other than an assistant's, a `deny_of` other than a
    /// user's, an unknown word, turn 0 and an id that isn't one are left out.
    pub fn sanitized_in_session(mut self) -> Option<Self> {
        if !is_agent_item_id(&self.id) || !agent::item::ALL.contains(&self.kind.as_str()) {
            return None;
        }
        let text_cut = clean_opt(&mut self.text, true, agent::MAX_ITEM_TEXT_BYTES);
        let mut tool_cut = false;
        if let Some(tool) = &mut self.tool {
            if !agent::tool::ALL.contains(&tool.status.as_str()) {
                return None;
            }
            tool_cut = tool.clean();
        }
        self.truncated |= text_cut || tool_cut;
        if self.turn == Some(0) {
            self.turn = None;
        }
        if self.kind == agent::item::ASSISTANT {
            known_word(&mut self.phase, agent::phase::ALL);
        } else {
            self.phase = None;
        }
        clean_item_ref(&mut self.group);
        if self.kind == agent::item::USER {
            clean_item_ref(&mut self.deny_of);
            known_word(&mut self.via, agent::via::ALL);
            self.images =
                std::mem::take(&mut self.images).into_iter().filter_map(AgentImage::sanitized).collect();
            self.images.truncate(agent::MAX_IMAGES);
        } else {
            self.deny_of = None;
            self.via = None;
            self.images = Vec::new();
        }
        if self.kind == agent::item::PLAN {
            known_word(&mut self.plan_state, agent::plan_state::ALL);
        } else {
            self.plan_state = None;
        }
        self.question = match self.question.take() {
            Some(question) if self.kind == agent::item::QUESTION => Some(question.sanitized()),
            _ => None,
        };
        if self.kind == agent::item::NOTICE {
            known_word(&mut self.notice, history::notice::ALL);
        } else {
            self.notice = None;
        }
        Some(self)
    }

    /// The item as a phone with these capabilities takes it: the plan
    /// file's edit as a bare step (never its path or content), then
    /// [`for_control_legacy`](Self::for_control_legacy) without
    /// [`agent::CONTROL`] and [`for_legacy`](Self::for_legacy) without
    /// [`agent::ITEMS2`]. Its `seq` always stays, so a phone sees no gap.
    pub fn for_phone(self, items2: bool, control: bool) -> Self {
        let item = self.without_plan_file(control);
        let item = if control { item } else { item.for_control_legacy() };
        if items2 { item } else { item.for_legacy() }
    }

    /// A tool step of class [`agent::tool_class::PLAN`] (Claude writing its
    /// plan to a file outside the folder) as a step named "plan", titled
    /// "Plan", with no detail, output, path or text. The class stays only
    /// for a phone with [`agent::CONTROL`] (it hides such steps).
    fn without_plan_file(mut self, control: bool) -> Self {
        let Some(tool) = &self.tool else { return self };
        if tool.class.as_deref() != Some(agent::tool_class::PLAN) {
            return self;
        }
        self.text = None;
        self.truncated = false;
        self.tool = Some(AgentTool {
            name: agent::PLAN_TOOL_NAME.to_owned(),
            title: agent::PLAN_TOOL_TITLE.to_owned(),
            status: tool.status.clone(),
            class: control.then(|| agent::tool_class::PLAN.to_owned()),
            by_rule: tool.by_rule,
            ..AgentTool::default()
        });
        self
    }

    /// The item as a phone without [`agent::CONTROL`] takes it (§5): a
    /// `plan` item is an `assistant` item with the plan's text; a `question`
    /// item is a tool step named `question`, titled "Question", running
    /// until it ends, with no text. The fields §5 added go.
    pub fn for_control_legacy(mut self) -> Self {
        match self.kind.as_str() {
            agent::item::PLAN => {
                self.kind = agent::item::ASSISTANT.to_owned();
            }
            agent::item::QUESTION => {
                let ended = self.end.is_some() || self.question.as_ref().is_some_and(|q| q.outcome.is_some());
                let status = if ended { agent::tool::OK } else { agent::tool::RUNNING };
                self.kind = agent::item::TOOL.to_owned();
                self.text = None;
                self.truncated = false;
                self.tool = Some(AgentTool {
                    name: agent::QUESTION_TOOL_NAME.to_owned(),
                    title: agent::QUESTION_TOOL_TITLE.to_owned(),
                    status: status.to_owned(),
                    ..AgentTool::default()
                });
            }
            _ => {}
        }
        if let Some(tool) = &mut self.tool
            && tool.class.as_deref() == Some(agent::tool_class::PLAN)
        {
            tool.class = None;
        }
        self.via = None;
        self.images = Vec::new();
        self.plan_state = None;
        self.question = None;
        self
    }

    /// The item as a phone without [`agent::ITEMS2`] takes it (§2.4): a
    /// `reasoning` item becomes a tool step named `reasoning`, titled
    /// "Thinking", running until it ends, with no text, so its `seq` still
    /// counts. Any other item is unchanged; such a phone ignores the fields
    /// it doesn't know.
    pub fn for_legacy(mut self) -> Self {
        if self.kind != agent::item::REASONING {
            return self;
        }
        let status = if self.end.is_some() { agent::tool::OK } else { agent::tool::RUNNING };
        self.kind = agent::item::TOOL.to_owned();
        self.text = None;
        self.truncated = false;
        self.phase = None;
        self.deny_of = None;
        self.tool = Some(AgentTool {
            name: agent::REASONING_TOOL_NAME.to_owned(),
            title: agent::REASONING_TOOL_TITLE.to_owned(),
            status: status.to_owned(),
            ..AgentTool::default()
        });
        self
    }

    /// Whether it's the agent thinking (`reasoning`).
    pub fn is_reasoning(&self) -> bool {
        self.kind == agent::item::REASONING
    }
}

/// Sorts `items` by `seq` and keeps the newest `most`; whether any went. Their size is no limit: a page larger than a frame comes in
/// parts (`docs/protocol/v1.md` §4.4).
pub(super) fn keep_newest_items(items: &mut Vec<AgentItem>, most: usize) -> bool {
    items.sort_by_key(|i| i.seq);
    let drop = items.len().saturating_sub(most);
    items.drain(..drop);
    drop > 0
}

/// The answer to `agent.read` (paged): a page of a thread's transcript and its asks.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentItems {
    pub thread: AgentThread,
    #[serde(default)]
    pub items: Vec<AgentItem>,
    #[serde(default)]
    pub more_before: bool,
    #[serde(default)]
    pub asks: Vec<AgentAsk>,
    /// Questions waiting in the thread (§5); a secret one without its asks.
    /// [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<AgentQuestion>,
    /// Steps this page leaves out, by `seq` and apart, in the first part
    /// only; none is among `items`. Empty unless it was asked for whole
    /// exchanges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<AgentLeftOut>,
}

impl std::fmt::Debug for AgentItems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentItems")
            .field("thread", &self.thread)
            .field("items", &self.items.len())
            .field("more_before", &self.more_before)
            .field("asks", &self.asks.len())
            .field("questions", &self.questions.len())
            .field("left_out", &self.left_out.len())
            .finish()
    }
}

impl AgentItems {
    pub fn is_valid(&self) -> bool {
        self.thread.is_valid()
            && self.items.len() <= agent::MAX_PAGE_ITEMS
            && self.items.iter().all(AgentItem::is_valid)
            && self.asks.len() <= agent::MAX_ASKS
            && self.asks.iter().all(AgentAsk::is_valid)
            && self.questions.len() <= agent::MAX_PAGE_QUESTIONS
            && self.questions.iter().all(AgentQuestion::is_valid)
            && agent_left_out::are_valid(&self.left_out)
    }

    /// The page within its limits: bad items and asks left out, then the
    /// oldest items past [`agent::MAX_PAGE_ITEMS`] (`more_before` is then set).
    /// `None` when the thread is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        self.thread = self.thread.sanitized()?;
        self.items = self.items.into_iter().filter_map(AgentItem::sanitized).collect();
        let cut = keep_newest_items(&mut self.items, agent::MAX_PAGE_ITEMS);
        self.more_before |= cut;
        let from = self.items.first().filter(|_| cut).map(|i| i.seq);
        self.left_out = agent_left_out::sanitized(self.left_out, from);
        self.asks = self.asks.into_iter().filter_map(AgentAsk::sanitized).collect();
        self.asks.truncate(agent::MAX_ASKS);
        self.questions = self.questions.into_iter().filter_map(AgentQuestion::sanitized).collect();
        self.questions.truncate(agent::MAX_PAGE_QUESTIONS);
        Some(self)
    }

    /// The page as a phone with these capabilities takes it: each item as
    /// [`AgentItem::for_phone`] makes it; without [`agent::CONTROL`] the
    /// thread's legacy form and no questions; a secret question's asks never.
    pub fn for_phone(mut self, items2: bool, control: bool) -> Self {
        self.items = self.items.into_iter().map(|item| item.for_phone(items2, control)).collect();
        if control {
            self.questions = self.questions.into_iter().map(AgentQuestion::for_phone).collect();
        } else {
            self.thread = self.thread.for_legacy();
            self.questions = Vec::new();
        }
        self
    }
}
