// SPDX-License-Identifier: MPL-2.0
//! Searching the threads, and where in each hit's snippet the words are.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{history, is_one_line, one_line};
use crate::messages::{agent, clean_line, fits_word, folder_name, is_valid_agent_id, known_word};

/// Body of `agent.search`: phone to PC, the PC's threads by what was said in them.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSearchRequest {
    /// 1 to [`history::MAX_QUERY_BYTES`], one line. Words of one or two
    /// letters match titles only.
    pub query: String,
    /// Default [`history::DEFAULT_HITS`], at most [`history::MAX_HITS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Archived threads too.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub archived: bool,
}

/// Never prints the query or the cursor.
impl std::fmt::Debug for AgentSearchRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSearchRequest")
            .field("bytes", &self.query.len())
            .field("limit", &self.limit)
            .field("paged", &self.cursor.is_some())
            .field("archived", &self.archived)
            .finish()
    }
}

/// Whether `cursor` is a cursor the PC could have handed out.
fn is_cursor(cursor: &str) -> bool {
    (1..=history::MAX_CURSOR_BYTES).contains(&cursor.len()) && is_one_line(cursor)
}

impl AgentSearchRequest {
    pub fn is_valid(&self) -> bool {
        self.query.len() <= history::MAX_QUERY_BYTES
            && !self.query.trim().is_empty()
            && is_one_line(&self.query)
            && self.limit.is_none_or(|l| (1..=history::MAX_HITS as u32).contains(&l))
            && self.cursor.as_deref().is_none_or(is_cursor)
    }

    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(history::DEFAULT_HITS).clamp(1, history::MAX_HITS as u32)
    }
}

/// One search hit: a message, or a thread's title (`seq` 0).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentHit {
    pub thread: String,
    pub title: String,
    pub agent: String,
    /// The folder's label.
    pub folder: String,
    /// The thread's: one of [`agent::state`].
    pub state: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub archived: bool,
    /// The item that matched; 0: the title.
    pub seq: u64,
    /// The item's kind, when it's one known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// When the item was written, Unix milliseconds.
    pub when: u64,
    /// At most [`history::MAX_SNIPPET_CHARS`] characters of the text around
    /// the first match, one line.
    pub snippet: String,
    /// The matches in `snippet` as (start, length) in UTF-16 units, at most
    /// [`history::MAX_MARKS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<(u16, u16)>,
    /// Hits in the same thread left off this page.
    #[serde(default)]
    pub more_in_thread: u32,
}

/// Never prints the title or the snippet.
impl std::fmt::Debug for AgentHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentHit")
            .field("thread", &self.thread)
            .field("seq", &self.seq)
            .field("kind", &self.kind)
            .field("marks", &self.marks.len())
            .field("more_in_thread", &self.more_in_thread)
            .finish_non_exhaustive()
    }
}

/// UTF-16 units in `text`.
fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Whether every mark lies inside `snippet`, with a length.
fn are_marks_inside(marks: &[(u16, u16)], snippet: &str) -> bool {
    let units = utf16_len(snippet);
    marks.len() <= history::MAX_MARKS
        && marks.iter().all(|&(start, len)| len > 0 && usize::from(start) + usize::from(len) <= units)
}

impl AgentHit {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && is_valid_agent_id(&self.agent)
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && self.folder.len() <= agent::MAX_LABEL_BYTES
            && agent::state::ALL.contains(&self.state.as_str())
            && fits_word(&self.kind)
            && self.snippet.chars().count() <= history::MAX_SNIPPET_CHARS
            && is_one_line(&self.snippet)
            && are_marks_inside(&self.marks, &self.snippet)
    }

    /// Within its limits, or `None` when an id or the state is bad. The
    /// snippet's control and bidi characters become spaces, one for one,
    /// so the marks keep their places; marks past its end go.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.thread)
            || !is_valid_agent_id(&self.agent)
            || !agent::state::ALL.contains(&self.state.as_str())
        {
            return None;
        }
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        self.folder = folder_name(&self.folder).to_owned();
        clean_line(&mut self.folder, agent::MAX_LABEL_BYTES);
        known_word(&mut self.kind, agent::item::ALL);
        self.snippet = one_line(&self.snippet).chars().take(history::MAX_SNIPPET_CHARS).collect();
        let units = utf16_len(&self.snippet);
        self.marks.retain(|&(start, len)| len > 0 && usize::from(start) + usize::from(len) <= units);
        self.marks.truncate(history::MAX_MARKS);
        Some(self)
    }
}

/// Body of the `agent.search` answer (paged): newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentHits {
    #[serde(default)]
    pub hits: Vec<AgentHit>,
    /// The cursor for the next page; absent: there's none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Every word was shorter than three letters: titles were searched,
    /// not messages ("Type 3 letters or more to search messages.").
    #[serde(default, skip_serializing_if = "Not::not")]
    pub titles_only: bool,
}

impl AgentHits {
    pub fn is_valid(&self) -> bool {
        self.hits.len() <= history::MAX_HITS
            && self.hits.iter().all(AgentHit::is_valid)
            && self.next.as_deref().is_none_or(is_cursor)
    }

    pub fn sanitized(mut self) -> Self {
        self.hits = self.hits.into_iter().filter_map(AgentHit::sanitized).collect();
        self.hits.truncate(history::MAX_HITS);
        if !self.next.as_deref().is_none_or(is_cursor) {
            self.next = None;
        }
        self
    }
}
