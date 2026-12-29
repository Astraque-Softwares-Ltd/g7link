// SPDX-License-Identifier: MPL-2.0
//! Agents: sessions started on the PC (docs/protocol/agents.md §3).

use serde::{Deserialize, Serialize};

use super::agent;
use super::agent_items::{AgentItem, keep_newest_items};
use super::agent_left_out::{self, AgentLeftOut};
use super::agent_text::{clean_line, clean_opt, fits_opt, is_agent_word, is_valid_agent_id};

// ---- Agents: sessions started on the PC (docs/protocol/agents.md §3) ----

/// A folder's name: the last component of `folder` if it looks like a path,
/// so a session never carries one.
pub(super) fn folder_name(folder: &str) -> &str {
    folder.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("")
}

/// A session started on the PC outside G7 Link, as a phone sees it
/// (`AgentSession`, `docs/protocol/agents.md` §3). Its folder is a name,
/// never a path.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: String,
    /// The agent's id (`claude`, `codex`).
    pub agent: String,
    /// The folder's name.
    pub folder: String,
    pub title: String,
    /// One of [`agent::session_state`].
    pub state: String,
    /// The state is inferred from the session's file, not reported by the
    /// agent. A guessed `needs_you` is always sent as `may_need_you`.
    #[serde(default)]
    pub guess: bool,
    /// One of [`agent::session_source`].
    pub source: String,
    /// Unix milliseconds.
    pub updated: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// What it waits for (`permission prompt`), while `needs_you`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    #[serde(default)]
    pub can_continue: bool,
    /// Why it can't be continued: one of [`agent::session_blocked`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// When `state` began, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// It stopped at its agent's usage limit (and reads as `idle`). A
    /// receiver that doesn't know it shows the state alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<AgentSessionLimit>,
}

/// A session's stop at its agent's usage limit (`AgentSession.limit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessionLimit {
    /// When the limit resets, Unix milliseconds, when the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_ms: Option<u64>,
}

/// Never prints the title, folder, step or summary (protocol v1 §11).
impl std::fmt::Debug for AgentSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSession")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("state", &self.state)
            .field("guess", &self.guess)
            .field("source", &self.source)
            .field("can_continue", &self.can_continue)
            .field("blocked", &self.blocked)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl AgentSession {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && is_valid_agent_id(&self.agent)
            && self.folder.len() <= agent::MAX_LABEL_BYTES
            && !self.folder.contains(['/', '\\'])
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && agent::session_state::ALL.contains(&self.state.as_str())
            && is_agent_word(&self.source)
            && fits_opt(&self.step, agent::MAX_STEP_BYTES)
            && fits_opt(&self.summary, agent::MAX_SUMMARY_BYTES)
            && fits_opt(&self.waiting_for, agent::MAX_WAITING_FOR_BYTES)
            && self.blocked.as_deref().is_none_or(is_agent_word)
            && !(self.guess && self.state == agent::session_state::NEEDS_YOU)
    }

    /// The session within its limits: a folder path cut to its last
    /// component, a guessed `needs_you` made `may_need_you`, text cleaned and
    /// cut, an unknown `source` read as `other` and an unknown `blocked` left
    /// out. `None` when an id or the state is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        use agent::{session_blocked, session_source, session_state};
        if !is_valid_agent_id(&self.id)
            || !is_valid_agent_id(&self.agent)
            || !session_state::ALL.contains(&self.state.as_str())
        {
            return None;
        }
        if self.guess && self.state == session_state::NEEDS_YOU {
            self.state = session_state::MAY_NEED_YOU.to_owned();
        }
        if self.state == session_state::MAY_NEED_YOU {
            self.guess = true;
        }
        self.folder = folder_name(&self.folder).to_owned();
        clean_line(&mut self.folder, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        if !session_source::ALL.contains(&self.source.as_str()) {
            self.source = session_source::OTHER.to_owned();
        }
        clean_opt(&mut self.step, false, agent::MAX_STEP_BYTES);
        clean_opt(&mut self.summary, false, agent::MAX_SUMMARY_BYTES);
        clean_opt(&mut self.waiting_for, false, agent::MAX_WAITING_FOR_BYTES);
        if !self.blocked.as_deref().is_some_and(|b| session_blocked::ALL.contains(&b)) {
            self.blocked = None;
        }
        Some(self)
    }
}

/// Body of `agent.sessions` (the reply): at most [`agent::MAX_SESSIONS`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessions {
    #[serde(default)]
    pub sessions: Vec<AgentSession>,
}

impl std::fmt::Debug for AgentSessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSessions").field("sessions", &self.sessions.len()).finish()
    }
}

impl AgentSessions {
    pub fn is_valid(&self) -> bool {
        self.sessions.len() <= agent::MAX_SESSIONS && self.sessions.iter().all(AgentSession::is_valid)
    }

    pub fn sanitized(mut self) -> Self {
        self.sessions = self.sessions.into_iter().filter_map(AgentSession::sanitized).collect();
        self.sessions.truncate(agent::MAX_SESSIONS);
        self
    }
}

/// Body of `agent.session`: a session appeared or changed, or (`removed`)
/// left. Exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessionEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSession>,
    /// The id of a session that left the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<String>,
}

impl AgentSessionEvent {
    pub fn is_valid(&self) -> bool {
        match (&self.session, &self.removed) {
            (Some(session), None) => session.is_valid(),
            (None, Some(removed)) => is_valid_agent_id(removed),
            _ => false,
        }
    }

    pub fn sanitized(self) -> Option<Self> {
        match (self.session, self.removed) {
            (Some(session), None) => Some(Self { session: Some(session.sanitized()?), removed: None }),
            (None, Some(removed)) if is_valid_agent_id(&removed) => {
                Some(Self { session: None, removed: Some(removed) })
            }
            _ => None,
        }
    }

    /// The session's id, changed or removed.
    pub fn id(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.id.as_str()).or(self.removed.as_deref())
    }
}

/// Body of `agent.session.read`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionRead {
    pub session: String,
    /// Items before this `seq`; the newest without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Default [`agent::MAX_ITEMS`], most [`agent::MAX_PAGE_ITEMS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Whole exchanges instead of `limit` items: your messages and the
    /// answers, the steps between them left out (`left_out`). A PC that
    /// doesn't know it sends `limit` items.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

impl AgentSessionRead {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.session) && self.limit != Some(0)
    }

    /// How many items to send: `limit`, at most [`agent::MAX_PAGE_ITEMS`].
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(agent::MAX_ITEMS as u32).clamp(1, agent::MAX_PAGE_ITEMS as u32)
    }
}

/// The answer to `agent.session.read` (paged): a page of a session's
/// transcript. Its items' `seq`s grow but aren't consecutive.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionItems {
    pub session: AgentSession,
    #[serde(default)]
    pub items: Vec<AgentItem>,
    #[serde(default)]
    pub more_before: bool,
    /// As [`AgentItems::left_out`](super::AgentItems::left_out).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<AgentLeftOut>,
}

impl std::fmt::Debug for AgentSessionItems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSessionItems")
            .field("session", &self.session)
            .field("items", &self.items.len())
            .field("more_before", &self.more_before)
            .field("left_out", &self.left_out.len())
            .finish()
    }
}

impl AgentSessionItems {
    pub fn is_valid(&self) -> bool {
        self.session.is_valid()
            && self.items.len() <= agent::MAX_PAGE_ITEMS
            && self.items.iter().all(AgentItem::is_valid_in_session)
            && agent_left_out::are_valid(&self.left_out)
    }

    /// The page within its limits: bad items left out, then the oldest past
    /// [`agent::MAX_PAGE_ITEMS`] (`more_before` is then set). `None` when the
    /// session is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        self.session = self.session.sanitized()?;
        self.items = self.items.into_iter().filter_map(AgentItem::sanitized_in_session).collect();
        let cut = keep_newest_items(&mut self.items, agent::MAX_PAGE_ITEMS);
        self.more_before |= cut;
        let from = self.items.first().filter(|_| cut).map(|i| i.seq);
        self.left_out = agent_left_out::sanitized(self.left_out, from);
        Some(self)
    }
}

/// Body of `agent.session.watch`: the one session whose items the phone
/// shows; none without `session`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessionWatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl AgentSessionWatch {
    pub fn is_valid(&self) -> bool {
        self.session.as_deref().is_none_or(is_valid_agent_id)
    }
}

/// Body of `agent.session.item`: an item of the watched session was added
/// or updated (PC to the watching phone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionItem {
    pub session: String,
    pub item: AgentItem,
}

impl AgentSessionItem {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.session) && self.item.is_valid_in_session()
    }

    pub fn sanitized(self) -> Option<Self> {
        if !is_valid_agent_id(&self.session) {
            return None;
        }
        Some(Self { session: self.session, item: self.item.sanitized_in_session()? })
    }
}

/// Body of `agent.session.continue`: make the session a thread started by
/// this phone (answered `agent.thread`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionContinue {
    pub session: String,
}

impl AgentSessionContinue {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.session)
    }
}
