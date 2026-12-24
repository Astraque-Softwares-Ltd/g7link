// SPDX-License-Identifier: MPL-2.0
//! Agents: the words of the protocol as enums.

use g7link_core as core;

// ---- Agents (docs/protocol/agents.md) ----

/// A thread's state on a PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentThreadState {
    /// A turn is running.
    Working,
    /// A turn is running and waits for an answer.
    Waiting,
    /// The last turn finished; the thread takes a follow-up.
    Done,
    Failed,
    Interrupted,
}

impl AgentThreadState {
    pub(crate) fn from_wire(state: &str) -> Option<Self> {
        use core::agent::state;
        Some(match state {
            state::WORKING => Self::Working,
            state::WAITING => Self::Waiting,
            state::DONE => Self::Done,
            state::FAILED => Self::Failed,
            state::INTERRUPTED => Self::Interrupted,
            _ => return None,
        })
    }
}

/// How a thread asks before acting. A phone may start, set and implement
/// with any mode its agent offers (`AgentInfo.modes`); each is named the
/// agent's own way (Claude's "Manual", Codex's "Ask for approval", …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentMode {
    /// Asks before what the CLI asks about: Claude's "Manual", Codex's "Ask
    /// for approval".
    Ask,
    /// Edits without asking, still asks before commands: Claude's "Accept edits".
    AcceptEdits,
    /// The CLI decides each action: Claude's "Auto", Codex's "Approve for me".
    Auto,
    /// Changes nothing: it writes a plan to implement ("Plan: it changes
    /// nothing until you say so").
    Plan,
    /// Nothing is asked: Claude's "Bypass permissions", Codex's "Full access".
    Full,
}

impl AgentMode {
    /// A wire word, the old ones (`supervised`, `auto_edit`) too; `None` for
    /// a word this build doesn't know.
    pub(crate) fn from_wire(mode: &str) -> Option<Self> {
        match core::agent::mode::canonical(mode) {
            core::agent::mode::ASK => Some(Self::Ask),
            core::agent::mode::ACCEPT_EDITS => Some(Self::AcceptEdits),
            core::agent::mode::AUTO => Some(Self::Auto),
            core::agent::mode::PLAN => Some(Self::Plan),
            core::agent::mode::FULL => Some(Self::Full),
            _ => None,
        }
    }

    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Ask => core::agent::mode::ASK,
            Self::AcceptEdits => core::agent::mode::ACCEPT_EDITS,
            Self::Auto => core::agent::mode::AUTO,
            Self::Plan => core::agent::mode::PLAN,
            Self::Full => core::agent::mode::FULL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentItemKind {
    User,
    Assistant,
    Tool,
    Notice,
    /// The agent thinking: its `text` is what it showed of its thought,
    /// often empty; `end_ms` is set when it stopped. Added with `agent.items2`.
    Reasoning,
    /// A plan the agent wrote in plan mode: its `text` is the plan,
    /// `plan_state` where it stands. Added with `agent.control`.
    Plan,
    /// Questions the agent asked: its `text`, when any, lists the answers
    /// (never for a secret one). Added with `agent.control`.
    Question,
}

impl AgentItemKind {
    pub(crate) fn from_wire(kind: &str) -> Option<Self> {
        use core::agent::item;
        Some(match kind {
            item::USER => Self::User,
            item::ASSISTANT => Self::Assistant,
            item::TOOL => Self::Tool,
            item::NOTICE => Self::Notice,
            item::REASONING => Self::Reasoning,
            item::PLAN => Self::Plan,
            item::QUESTION => Self::Question,
            _ => return None,
        })
    }
}

/// An assistant item's place in its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentItemPhase {
    /// Said on the way: more work followed.
    Interim,
    /// The turn's answer.
    Final,
}

impl AgentItemPhase {
    pub(crate) fn from_wire(phase: &str) -> Option<Self> {
        use core::agent::phase;
        match phase {
            phase::INTERIM => Some(Self::Interim),
            phase::FINAL => Some(Self::Final),
            _ => None,
        }
    }
}

/// What kind of step a tool item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentToolClass {
    Command,
    Edit,
    Read,
    Search,
    Web,
    Mcp,
    Agent,
    Tasks,
    Other,
    /// Writing a plan-mode plan to its file: no row (the `Plan` item shows
    /// it). It comes without its path or content. Added with `agent.control`.
    Plan,
}

impl AgentToolClass {
    pub(crate) fn from_wire(class: &str) -> Option<Self> {
        use core::agent::tool_class;
        Some(match class {
            tool_class::COMMAND => Self::Command,
            tool_class::EDIT => Self::Edit,
            tool_class::READ => Self::Read,
            tool_class::SEARCH => Self::Search,
            tool_class::WEB => Self::Web,
            tool_class::MCP => Self::Mcp,
            tool_class::AGENT => Self::Agent,
            tool_class::TASKS => Self::Tasks,
            tool_class::OTHER => Self::Other,
            tool_class::PLAN => Self::Plan,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentToolStatus {
    Running,
    Ok,
    Error,
    Denied,
}

impl AgentToolStatus {
    pub(crate) fn from_wire(status: &str) -> Option<Self> {
        use core::agent::tool;
        Some(match status {
            tool::RUNNING => Self::Running,
            tool::OK => Self::Ok,
            tool::ERROR => Self::Error,
            tool::DENIED => Self::Denied,
            _ => return None,
        })
    }
}

/// What the agent's own reviewer decided about a step ([`AgentToolReview`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentReviewStatus {
    Approved,
    Denied,
    TimedOut,
    Aborted,
}

impl AgentReviewStatus {
    pub(crate) fn from_wire(status: &str) -> Option<Self> {
        use core::agent::review;
        Some(match status {
            review::APPROVED => Self::Approved,
            review::DENIED => Self::Denied,
            review::TIMED_OUT => Self::TimedOut,
            review::ABORTED => Self::Aborted,
            _ => return None,
        })
    }
}

/// A step the agent's own reviewer decided about without asking anyone
/// (Codex's "Approve for me", Claude's Auto). `Approved`: "Approved by
/// Codex's reviewer" (`AgentTimeline.rows` marks it so by itself). `risk`
/// is the reviewer's word ("low", "medium", "high"), `rationale` its own
/// words; Claude's says neither.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentToolReview {
    pub status: AgentReviewStatus,
    pub risk: Option<String>,
    pub rationale: Option<String>,
}

impl std::fmt::Debug for AgentToolReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentToolReview").field("status", &self.status).finish_non_exhaustive()
    }
}

impl AgentToolReview {
    pub(crate) fn from_core(r: core::AgentToolReview) -> Option<Self> {
        Some(AgentToolReview {
            status: AgentReviewStatus::from_wire(&r.status)?,
            risk: r.risk,
            rationale: r.rationale,
        })
    }

    /// Whether the reviewer let the step run.
    pub(crate) fn approved(&self) -> bool {
        self.status == AgentReviewStatus::Approved
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentAskKind {
    Command,
    Edit,
    Other,
}

impl AgentAskKind {
    pub(crate) fn from_wire(kind: &str) -> Option<Self> {
        use core::agent::ask;
        Some(match kind {
            ask::COMMAND => Self::Command,
            ask::EDIT => Self::Edit,
            ask::OTHER => Self::Other,
            _ => return None,
        })
    }
}

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentOutcome {
    Done,
    Failed,
    Interrupted,
}

impl AgentOutcome {
    pub(crate) fn from_wire(outcome: &str) -> Option<Self> {
        use core::agent::outcome;
        Some(match outcome {
            outcome::DONE => Self::Done,
            outcome::FAILED => Self::Failed,
            outcome::INTERRUPTED => Self::Interrupted,
            _ => return None,
        })
    }
}

/// How an ask ended: answered on some device, expired, or its turn ended first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentAskOutcome {
    Allowed,
    Denied,
    Expired,
    Cancelled,
}

impl AgentAskOutcome {
    pub(crate) fn from_wire(outcome: &str) -> Option<Self> {
        use core::agent::asked;
        Some(match outcome {
            asked::ALLOWED => Self::Allowed,
            asked::DENIED => Self::Denied,
            asked::EXPIRED => Self::Expired,
            asked::CANCELLED => Self::Cancelled,
            _ => return None,
        })
    }
}
