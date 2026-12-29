// SPDX-License-Identifier: MPL-2.0
//! Agents: sessions started on the PC, and exports.

use g7link_core as core;

use crate::agent_rows::AgentLeftOut;
use crate::agent_thread_records::AgentItem;
use crate::ms;

/// A session's state on a PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentSessionState {
    Working,
    /// Waiting for an answer, as the agent reported: "Needs you".
    NeedsYou,
    /// It looks like it waits, guessed from its file: "May need you". Never
    /// counted in a badge, a chip or Home.
    MayNeedYou,
    Idle,
    /// No process has it open any more: "Ended".
    Ended,
}

impl AgentSessionState {
    pub(crate) fn from_wire(state: &str, guess: bool) -> Option<Self> {
        use core::agent::session_state;
        Some(match state {
            session_state::WORKING => Self::Working,
            session_state::NEEDS_YOU if guess => Self::MayNeedYou,
            session_state::NEEDS_YOU => Self::NeedsYou,
            session_state::MAY_NEED_YOU => Self::MayNeedYou,
            session_state::IDLE => Self::Idle,
            session_state::ENDED => Self::Ended,
            _ => return None,
        })
    }
}

/// Where a session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentSessionSource {
    /// "Terminal".
    Terminal,
    /// "Claude app" (or the agent's own desktop app).
    DesktopApp,
    Other,
}

impl AgentSessionSource {
    pub(crate) fn from_wire(source: &str) -> Self {
        use core::agent::session_source;
        match source {
            session_source::TERMINAL => Self::Terminal,
            session_source::DESKTOP_APP => Self::DesktopApp,
            _ => Self::Other,
        }
    }
}

/// Why a session can't be continued here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentContinueBlock {
    /// Something still has it open.
    Open,
    /// Its folder isn't one of the PC's agent folders.
    Folder,
    /// The agent can't run now (not installed or signed out).
    Agent,
}

impl AgentContinueBlock {
    pub(crate) fn from_wire(blocked: &str) -> Option<Self> {
        use core::agent::session_blocked;
        Some(match blocked {
            session_blocked::OPEN => Self::Open,
            session_blocked::FOLDER => Self::Folder,
            session_blocked::AGENT => Self::Agent,
            _ => return None,
        })
    }
}

/// A session started on a PC outside G7 Link (in a terminal or the
/// agent's own app). Read-only: it can't be typed into or answered from
/// here. `folder` is the folder's name, never its path.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentSession {
    pub id: String,
    /// The agent's id (`claude`, `codex`).
    pub agent: String,
    pub folder: String,
    pub title: String,
    pub state: AgentSessionState,
    /// The state is inferred from its file, not reported by the agent.
    pub guess: bool,
    pub source: AgentSessionSource,
    /// Unix milliseconds.
    pub updated_ms: i64,
    pub step: Option<String>,
    pub summary: Option<String>,
    /// What it waits for (`permission prompt`), while it needs you.
    pub waiting_for: Option<String>,
    /// "Continue here" can make it a thread now.
    pub can_continue: bool,
    pub blocked: Option<AgentContinueBlock>,
    /// When `state` began, Unix milliseconds.
    #[uniffi(default = None)]
    pub since_ms: Option<i64>,
    /// It stopped at its agent's usage limit (`state` is `Idle`): "Limit
    /// reached · resets %1", or "Limit reached" without a time.
    #[uniffi(default = None)]
    pub limit: Option<AgentSessionLimit>,
}

/// A session's stop at its agent's usage limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentSessionLimit {
    /// When the limit resets, Unix milliseconds, when the agent said.
    #[uniffi(default = None)]
    pub resets_ms: Option<i64>,
}

impl From<core::AgentSessionLimit> for AgentSessionLimit {
    fn from(l: core::AgentSessionLimit) -> Self {
        Self { resets_ms: l.resets_ms.map(ms) }
    }
}

impl std::fmt::Debug for AgentSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSession")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("state", &self.state)
            .field("can_continue", &self.can_continue)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl AgentSession {
    pub(crate) fn from_core(s: core::AgentSession) -> Option<Self> {
        Some(AgentSession {
            state: AgentSessionState::from_wire(&s.state, s.guess)?,
            guess: s.guess || s.state == core::agent::session_state::MAY_NEED_YOU,
            source: AgentSessionSource::from_wire(&s.source),
            blocked: s.blocked.as_deref().and_then(AgentContinueBlock::from_wire),
            id: s.id,
            agent: s.agent,
            folder: s.folder,
            title: s.title,
            updated_ms: ms(s.updated),
            step: s.step,
            summary: s.summary,
            waiting_for: s.waiting_for,
            can_continue: s.can_continue,
            since_ms: s.since.map(ms),
            limit: s.limit.map(Into::into),
        })
    }
}

/// A page of a session (`agent_session_read`): its items in `seq` order.
/// The `seq`s grow but aren't consecutive: read again after reconnecting
/// rather than looking for gaps.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentSessionPage {
    pub session: AgentSession,
    pub items: Vec<AgentItem>,
    pub more_before: bool,
    /// As `AgentPage.left_out`.
    #[uniffi(default = [])]
    pub left_out: Vec<AgentLeftOut>,
}

impl AgentSessionPage {
    pub(crate) fn from_core(p: core::AgentSessionItems) -> Option<Self> {
        Some(AgentSessionPage {
            session: AgentSession::from_core(p.session)?,
            items: p.items.into_iter().filter_map(AgentItem::from_core).collect(),
            more_before: p.more_before,
            left_out: p.left_out.into_iter().map(Into::into).collect(),
        })
    }
}

/// A thread or a session as Markdown (`agent_export`), to share or save.
/// Kept in memory only.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentExport {
    /// At most 2 MiB, plain text: newlines and tabs, no other controls.
    pub text: String,
    /// Items were left out to fit; the text says so at its end.
    pub truncated: bool,
    /// A name to save it as (`claude-<title>-<date>.md`): `[A-Za-z0-9._-]`,
    /// not starting with a dot.
    pub file_name: String,
}

impl std::fmt::Debug for AgentExport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentExport")
            .field("bytes", &self.text.len())
            .field("truncated", &self.truncated)
            .finish_non_exhaustive()
    }
}

impl From<core::AgentExport> for AgentExport {
    fn from(e: core::AgentExport) -> Self {
        AgentExport { text: e.text, truncated: e.truncated, file_name: e.file_name }
    }
}
