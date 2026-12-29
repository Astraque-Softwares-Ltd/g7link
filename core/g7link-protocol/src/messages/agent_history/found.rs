// SPDX-License-Identifier: MPL-2.0
//! Sessions found on the PC, looking into one, and bringing them in as threads.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{are_unique_ids, history, is_import_job, is_one_line};
use crate::messages::{
    AgentItem, agent, clean_line, folder_name, is_agent_word, is_valid_agent_id, keep_newest_items,
};

/// Body of `agent.found`: phone to PC, every Claude and Codex session on it.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFoundRequest {
    /// Matches title and folder; one line, at most [`history::MAX_FOUND_QUERY_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// An agent's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// One of [`history::found_show`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
    /// Sessions last active before this, Unix milliseconds (the next page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_ms: Option<u64>,
    /// Default [`history::DEFAULT_FOUND`], at most [`history::MAX_FOUND`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Never prints the query.
impl std::fmt::Debug for AgentFoundRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFoundRequest")
            .field("query_bytes", &self.query.as_ref().map(String::len))
            .field("agent", &self.agent)
            .field("show", &self.show)
            .field("before_ms", &self.before_ms)
            .field("limit", &self.limit)
            .finish()
    }
}

impl AgentFoundRequest {
    pub fn is_valid(&self) -> bool {
        self.query.as_deref().is_none_or(|q| q.len() <= history::MAX_FOUND_QUERY_BYTES && is_one_line(q))
            && self.agent.as_deref().is_none_or(is_valid_agent_id)
            && self.show.as_deref().is_none_or(|s| history::found_show::ALL.contains(&s))
            && self.limit.is_none_or(|l| (1..=history::MAX_FOUND as u32).contains(&l))
    }

    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(history::DEFAULT_FOUND).clamp(1, history::MAX_FOUND as u32)
    }
}

/// A Claude or Codex session on the PC, as a phone sees it: its folder is a
/// label, never a path.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFound {
    pub id: String,
    pub agent: String,
    pub title: String,
    /// Its agent folder's label, else its folder's name.
    pub folder: String,
    /// Set when it's inside an agent folder: only then can it continue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_ms: Option<u64>,
    /// Its newest file's last change, Unix milliseconds.
    pub updated_ms: u64,
    pub bytes: u64,
    /// Kept compressed.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub packed: bool,
    /// One of [`agent::session_source`].
    pub source: String,
    /// Something has it open now.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub open: bool,
    /// The thread brought in from it, while that thread exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// It couldn't be read: it can't be brought in.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub damaged: bool,
}

/// Never prints the title or the folder.
impl std::fmt::Debug for AgentFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFound")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("source", &self.source)
            .field("packed", &self.packed)
            .field("open", &self.open)
            .field("thread", &self.thread)
            .field("damaged", &self.damaged)
            .finish_non_exhaustive()
    }
}

impl AgentFound {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && is_valid_agent_id(&self.agent)
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && self.folder.len() <= agent::MAX_LABEL_BYTES
            && !self.folder.contains(['/', '\\'])
            && self.folder_id.as_deref().is_none_or(is_valid_agent_id)
            && is_agent_word(&self.source)
            && self.thread.as_deref().is_none_or(is_valid_agent_id)
    }

    /// Within its limits (a folder path cut to its last component, an
    /// unknown source read as `other`), or `None` when an id is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.id) || !is_valid_agent_id(&self.agent) {
            return None;
        }
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        self.folder = folder_name(&self.folder).to_owned();
        clean_line(&mut self.folder, agent::MAX_LABEL_BYTES);
        if !self.folder_id.as_deref().is_none_or(is_valid_agent_id) {
            self.folder_id = None;
        }
        if !agent::session_source::ALL.contains(&self.source.as_str()) {
            self.source = agent::session_source::OTHER.to_owned();
        }
        if !self.thread.as_deref().is_none_or(is_valid_agent_id) {
            self.thread = None;
        }
        Some(self)
    }
}

/// Body of the `agent.found` answer (paged).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFoundList {
    #[serde(default)]
    pub found: Vec<AgentFound>,
    /// The `before_ms` of the next page; absent: there's none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_ms: Option<u64>,
    /// Sessions that match, in all.
    #[serde(default)]
    pub total: u32,
    /// The PC is still looking: ask again for more.
    #[serde(default)]
    pub scanning: bool,
    /// The PC stopped at one of its bounds: not every session is listed.
    #[serde(default)]
    pub partial: bool,
}

impl AgentFoundList {
    pub fn is_valid(&self) -> bool {
        self.found.len() <= history::MAX_FOUND && self.found.iter().all(AgentFound::is_valid)
    }

    pub fn sanitized(mut self) -> Self {
        self.found = self.found.into_iter().filter_map(AgentFound::sanitized).collect();
        self.found.truncate(history::MAX_FOUND);
        self
    }
}

/// Body of `agent.found.preview`: the newest messages of a found session,
/// read on demand and kept nowhere.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFoundPreview {
    pub id: String,
    /// Default and most: [`history::MAX_PREVIEW_ITEMS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl AgentFoundPreview {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && self.limit.is_none_or(|l| (1..=history::MAX_PREVIEW_ITEMS as u32).contains(&l))
    }

    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(history::MAX_PREVIEW_ITEMS as u32).clamp(1, history::MAX_PREVIEW_ITEMS as u32)
    }
}

/// Body of the `agent.found.preview` answer (paged). Items' `seq`s come
/// from the session's file: they grow, may be 0 and aren't consecutive.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFoundItems {
    #[serde(default)]
    pub items: Vec<AgentItem>,
}

impl AgentFoundItems {
    pub fn is_valid(&self) -> bool {
        self.items.len() <= history::MAX_PREVIEW_ITEMS
            && self.items.iter().all(AgentItem::is_valid_in_session)
    }

    /// Bad items left out, then the oldest past [`history::MAX_PREVIEW_ITEMS`].
    pub fn sanitized(mut self) -> Self {
        self.items = self.items.into_iter().filter_map(AgentItem::sanitized_in_session).collect();
        keep_newest_items(&mut self.items, agent::MAX_ITEMS);
        self.items.truncate(history::MAX_PREVIEW_ITEMS);
        self
    }
}

/// Body of `agent.import`: bring in found sessions as threads (`ids`), or
/// stop a job (`cancel`). Exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImportRequest {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<String>,
}

impl AgentImportRequest {
    pub fn is_valid(&self) -> bool {
        match (&self.cancel, self.ids.is_empty()) {
            (Some(job), true) => is_import_job(job),
            (None, false) => self.ids.len() <= history::MAX_IMPORT_IDS && are_unique_ids(&self.ids),
            _ => false,
        }
    }
}

/// Body of the `agent.import` answer: the job, and how many it brings in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImportJob {
    pub job: String,
    pub total: u32,
}

impl AgentImportJob {
    pub fn is_valid(&self) -> bool {
        is_import_job(&self.job)
    }
}
