// SPDX-License-Identifier: MPL-2.0
//! Agents: threads, their plans, tools, items and questions.

use g7link_core as core;

use crate::agent_enums::{
    AgentAskKind, AgentItemKind, AgentItemPhase, AgentMode, AgentThreadState, AgentToolClass,
    AgentToolReview, AgentToolStatus,
};
use crate::agent_rows::AgentLeftOut;
use crate::{
    AgentContext, AgentForkedFrom, AgentGitWorktree, AgentImage, AgentItemQuestion, AgentMcp, AgentNotice,
    AgentPlanState, AgentPort, AgentQuestion, AgentQueued, AgentReadonly, AgentRunBrief, AgentUndo, AgentVia,
    AgentWrote, ms,
};

/// A thread on a PC. `folder` is the folder's label; `from_phone`: this
/// phone started it.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentThread {
    pub id: String,
    /// The agent's id (`claude`, `codex`): its name is in the catalog.
    pub agent: String,
    pub folder: String,
    pub title: String,
    pub state: AgentThreadState,
    pub mode: AgentMode,
    pub from_phone: bool,
    /// Unix milliseconds.
    pub updated_ms: i64,
    /// Requests waiting for an answer.
    pub asks: u32,
    pub summary: Option<String>,
    /// For a usage limit, ends in `|resets_ms=<Unix ms>` when the agent said when it resets.
    pub error: Option<String>,
    /// Why it failed: `usage_limit` (show "Paused"), `login` (signed out), or
    /// the agent's own code. Added after contract §6.3; defaults to null.
    #[uniffi(default = None)]
    pub error_code: Option<String>,
    /// What a running turn is doing ("Now: <step>"); null otherwise. 0.1.14.
    #[uniffi(default = None)]
    pub step: Option<String>,
    /// When `state` began, Unix milliseconds (for "Working for 4 min"). 0.1.14.
    #[uniffi(default = None)]
    pub since_ms: Option<i64>,
    /// The agent's own plan for the turn; null when it made none. 0.1.14.
    #[uniffi(default = None)]
    pub plan: Option<Vec<AgentPlanStep>>,
    /// The model chosen for its next turn; null: "Default". `agent.control`.
    #[uniffi(default = None)]
    pub model: Option<String>,
    /// The effort chosen for its next turn; null: the model's default.
    #[uniffi(default = None)]
    pub effort: Option<String>,
    /// The model that answered last, as the CLI said: show "Answered by %1"
    /// when it isn't `model`.
    #[uniffi(default = None)]
    pub answered_model: Option<String>,
    /// Messages waiting for the running turn to end, oldest first (at most 5).
    #[uniffi(default = [])]
    pub queued: Vec<AgentQueued>,
    /// The queue waits: "Waiting: the last turn didn't finish."
    #[uniffi(default = false)]
    pub queue_held: bool,
    /// How full its context is, once the CLI said.
    #[uniffi(default = None)]
    pub context: Option<AgentContext>,
    /// The PC user's MCP servers in it, counted.
    #[uniffi(default = None)]
    pub mcp: Option<AgentMcp>,
    /// Questions waiting for an answer (not counted in `asks`).
    #[uniffi(default = 0)]
    pub asking: u32,
    /// In the "Pinned" section.
    #[uniffi(default = false)]
    pub pinned: bool,
    /// On the "Archived" shelf.
    #[uniffi(default = false)]
    pub archived: bool,
    /// Its title in the primary weight.
    #[uniffi(default = false)]
    pub unread: bool,
    /// Out of the main list until then: "Snoozed until %1".
    #[uniffi(default = None)]
    pub snoozed_until_ms: Option<i64>,
    /// The newest turn's number; 0 when none.
    #[uniffi(default = 0)]
    pub turns: u32,
    /// "Fork of %1".
    #[uniffi(default = None)]
    pub forked_from: Option<AgentForkedFrom>,
    /// "Brought in".
    #[uniffi(default = false)]
    pub found: bool,
    /// It can be read but not continued: no composer.
    #[uniffi(default = None)]
    pub readonly: Option<AgentReadonly>,
    /// The last rewind can be undone until then.
    #[uniffi(default = None)]
    pub undo: Option<AgentUndo>,
    /// The branch its folder is on (the strip); null: not a repository, or
    /// not read yet.
    #[uniffi(default = None)]
    pub branch: Option<String>,
    /// It works in a worktree of its own: show the worktree glyph.
    #[uniffi(default = None)]
    pub worktree: Option<AgentGitWorktree>,
    /// Files with changes not committed ("%n changed").
    #[uniffi(default = None)]
    pub changed: Option<u32>,
    /// What its agent wrote when asked ("Ask %1 to write it").
    #[uniffi(default = None)]
    pub wrote: Option<AgentWrote>,
    /// Ports its agent listens on (dev servers), oldest first, at most 4:
    /// "A server is listening on port %1". A `lan` one opens here at
    /// `agent_port_url`.
    #[uniffi(default = [])]
    pub ports: Vec<AgentPort>,
    /// Its scripts' runs, running first, then ended ones the PC still keeps
    /// (at most 8): "%1 is running" under the status line while one runs.
    #[uniffi(default = [])]
    pub runs: Vec<AgentRunBrief>,
}

/// A plan step's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentPlanStatus {
    Pending,
    InProgress,
    Completed,
}

impl AgentPlanStatus {
    pub(crate) fn from_wire(status: &str) -> Option<Self> {
        use core::agent::plan_status;
        Some(match status {
            plan_status::PENDING => Self::Pending,
            plan_status::IN_PROGRESS => Self::InProgress,
            plan_status::COMPLETED => Self::Completed,
            _ => return None,
        })
    }
}

/// One step of a thread's plan, in the agent's own words.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPlanStep {
    pub text: String,
    pub status: AgentPlanStatus,
}

impl std::fmt::Debug for AgentPlanStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPlanStep").field("status", &self.status).finish_non_exhaustive()
    }
}

impl std::fmt::Debug for AgentThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentThread")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("state", &self.state)
            .field("asks", &self.asks)
            .finish_non_exhaustive()
    }
}

impl AgentThread {
    pub(crate) fn from_core(t: core::AgentThread) -> Option<Self> {
        Some(AgentThread {
            state: AgentThreadState::from_wire(&t.state)?,
            mode: AgentMode::from_wire(&t.mode)?,
            id: t.id,
            agent: t.agent,
            folder: t.folder,
            title: t.title,
            from_phone: t.from_phone,
            updated_ms: ms(t.updated),
            asks: t.asks,
            summary: t.summary,
            error: t.error,
            error_code: t.error_code,
            step: t.step,
            since_ms: t.since.map(ms),
            plan: t.plan.map(|steps| {
                steps
                    .into_iter()
                    .filter_map(|s| {
                        Some(AgentPlanStep { status: AgentPlanStatus::from_wire(&s.status)?, text: s.text })
                    })
                    .collect()
            }),
            model: t.model,
            effort: t.effort,
            answered_model: t.answered_model,
            queued: t.queued.into_iter().map(Into::into).collect(),
            queue_held: t.queue_held,
            context: t.context.map(|c| AgentContext { used: c.used, max: c.max }),
            mcp: t.mcp.map(|m| AgentMcp {
                on: m.on,
                servers: m.servers,
                connected: m.connected,
                need_login: m.need_login,
            }),
            asking: t.asking,
            pinned: t.pinned,
            archived: t.archived,
            unread: t.unread,
            snoozed_until_ms: t.snoozed_until_ms.map(ms),
            turns: t.turns,
            forked_from: t.forked_from.map(Into::into),
            found: t.found,
            readonly: t.readonly.as_deref().and_then(AgentReadonly::from_wire),
            undo: t.undo.map(Into::into),
            branch: t.branch,
            worktree: t.worktree.map(Into::into),
            changed: t.changed,
            wrote: t.wrote.and_then(AgentWrote::from_core),
            ports: t.ports.into_iter().map(Into::into).collect(),
            runs: t.runs.into_iter().filter_map(AgentRunBrief::from_core).collect(),
        })
    }
}

/// A tool step in a thread: `detail` is the command or a diff, `output` the
/// tail of what it printed.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentTool {
    pub name: String,
    pub title: String,
    pub detail: Option<String>,
    pub status: AgentToolStatus,
    pub output: Option<String>,
    /// What kind of step it is; null from an older PC or for a kind this
    /// build doesn't know: show it as `Other`.
    #[uniffi(default = None)]
    pub tool_class: Option<AgentToolClass>,
    /// The file an edit or read is about, relative to the thread's folder
    /// (or the file's name alone); never an absolute path.
    #[uniffi(default = None)]
    pub path: Option<String>,
    /// The PC allowed it from the thread's "Always allow" rule, without
    /// asking: "Allowed by your rule for this thread" (`AgentTimeline.rows`
    /// marks it so by itself).
    #[uniffi(default = false)]
    pub by_rule: bool,
    /// What the agent's own reviewer decided about it; null when it didn't
    /// review it, or from an older PC.
    #[uniffi(default = None)]
    pub review: Option<AgentToolReview>,
}

impl std::fmt::Debug for AgentTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTool").field("status", &self.status).finish_non_exhaustive()
    }
}

/// One entry of a thread, in `seq` order.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentItem {
    pub seq: u64,
    pub id: String,
    pub kind: AgentItemKind,
    pub when_ms: i64,
    pub text: Option<String>,
    pub truncated: bool,
    pub tool: Option<AgentTool>,
    /// The turn it belongs to, from 1; 0 for an item from before turns were
    /// kept (an older PC, or an older thread): count turns from the user's
    /// messages then.
    #[uniffi(default = 0)]
    pub turn: u32,
    /// An assistant item: whether it's the turn's answer; null when not known.
    #[uniffi(default = None)]
    pub phase: Option<AgentItemPhase>,
    /// When it finished, Unix milliseconds (an answer done, a tool ended,
    /// thinking stopped); null while it runs or when not known.
    #[uniffi(default = None)]
    pub end_ms: Option<i64>,
    /// The id of the tool item it was produced inside (a sub-agent's work).
    #[uniffi(default = None)]
    pub group: Option<String>,
    /// A user item: the id of the tool step this message denied.
    #[uniffi(default = None)]
    pub deny_of: Option<String>,
    /// A user item sent while a turn ran ("Sent while it worked").
    #[uniffi(default = None)]
    pub via: Option<AgentVia>,
    /// A user item's images.
    #[uniffi(default = [])]
    pub images: Vec<AgentImage>,
    /// A `Plan` item: where it stands; null reads as proposed.
    #[uniffi(default = None)]
    pub plan_state: Option<AgentPlanState>,
    /// A `Question` item: how many it asked and how it ended.
    #[uniffi(default = None)]
    pub question: Option<AgentItemQuestion>,
    /// A `Notice` item: which notice, for those the app acts on (Undo on
    /// "Rewound to here" while the thread's `undo` is set); null for the rest.
    #[uniffi(default = None)]
    pub notice: Option<AgentNotice>,
}

/// Never prints the text or the ids it names (protocol v1 §11).
impl std::fmt::Debug for AgentItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentItem")
            .field("seq", &self.seq)
            .field("kind", &self.kind)
            .field("tool", &self.tool)
            .field("turn", &self.turn)
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

impl AgentItem {
    pub(crate) fn from_core(i: core::AgentItem) -> Option<Self> {
        let tool = match i.tool {
            Some(t) => Some(AgentTool {
                status: AgentToolStatus::from_wire(&t.status)?,
                tool_class: t.class.as_deref().and_then(AgentToolClass::from_wire),
                name: t.name,
                title: t.title,
                detail: t.detail,
                output: t.output,
                path: t.path,
                by_rule: t.by_rule,
                review: t.review.and_then(AgentToolReview::from_core),
            }),
            None => None,
        };
        Some(AgentItem {
            kind: AgentItemKind::from_wire(&i.kind)?,
            seq: i.seq,
            id: i.id,
            when_ms: ms(i.when),
            text: i.text,
            truncated: i.truncated,
            tool,
            turn: i.turn.unwrap_or(0),
            phase: i.phase.as_deref().and_then(AgentItemPhase::from_wire),
            end_ms: i.end.map(ms),
            group: i.group,
            deny_of: i.deny_of,
            via: i.via.as_deref().and_then(AgentVia::from_wire),
            images: i.images.into_iter().map(Into::into).collect(),
            plan_state: i.plan_state.as_deref().and_then(AgentPlanState::from_wire),
            question: i.question.map(Into::into),
            notice: i.notice.as_deref().and_then(AgentNotice::from_wire),
        })
    }
}

/// A request from an agent waiting for an answer: `command` or `diff` is
/// what it wants to do; `reason` is the agent's own words.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentAsk {
    pub token: String,
    pub thread: String,
    pub thread_title: String,
    /// The agent's id: its name is in the catalog.
    pub agent: String,
    pub kind: AgentAskKind,
    pub title: String,
    pub command: Option<String>,
    pub diff: Option<String>,
    pub path: Option<String>,
    pub reason: Option<String>,
    /// The PC cut the command or diff: the rest is on the PC.
    pub truncated: bool,
    pub expires_ms: i64,
    /// The id of the tool item the request belongs to; null from an older PC.
    #[uniffi(default = None)]
    pub item: Option<String>,
    /// Denying it stops the agent's turn (Codex can't refuse just this
    /// step): Deny says so ("Deny stops this turn").
    #[uniffi(default = false)]
    pub deny_stops: bool,
}

impl std::fmt::Debug for AgentAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAsk")
            .field("thread", &self.thread)
            .field("kind", &self.kind)
            .field("truncated", &self.truncated)
            .finish_non_exhaustive()
    }
}

impl AgentAsk {
    pub(crate) fn from_core(a: core::AgentAsk) -> Option<Self> {
        Some(AgentAsk {
            kind: AgentAskKind::from_wire(&a.kind)?,
            token: a.token,
            thread: a.thread,
            thread_title: a.thread_title,
            agent: a.agent,
            title: a.title,
            command: a.command,
            diff: a.diff,
            path: a.path,
            reason: a.reason,
            truncated: a.truncated,
            expires_ms: ms(a.expires),
            item: a.item,
            deny_stops: a.deny_stops,
        })
    }
}

/// A page of a thread (`agent_read`): its items in `seq` order and the asks
/// waiting in it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPage {
    pub thread: AgentThread,
    pub items: Vec<AgentItem>,
    pub more_before: bool,
    pub asks: Vec<AgentAsk>,
    /// Questions waiting in the thread (a secret one without its asks).
    /// Added with `agent.control`.
    #[uniffi(default = [])]
    pub questions: Vec<AgentQuestion>,
    /// The steps this page leaves out (`agent_read_whole`), in order; none
    /// is among `items`.
    #[uniffi(default = [])]
    pub left_out: Vec<AgentLeftOut>,
}

impl AgentPage {
    pub(crate) fn from_core(p: core::AgentItems) -> Option<Self> {
        Some(AgentPage {
            thread: AgentThread::from_core(p.thread)?,
            items: p.items.into_iter().filter_map(AgentItem::from_core).collect(),
            more_before: p.more_before,
            asks: p.asks.into_iter().filter_map(AgentAsk::from_core).collect(),
            questions: p.questions.into_iter().map(Into::into).collect(),
            left_out: p.left_out.into_iter().map(Into::into).collect(),
        })
    }
}
