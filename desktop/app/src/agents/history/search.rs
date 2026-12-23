// SPDX-License-Identifier: GPL-3.0-or-later
//! Search over the kept threads.

use std::collections::HashMap;

use g7_agents::api::{self, AgentId, ItemKind, SearchHit, ThreadInfo, ThreadsSearchResult};
use g7_agents_render as render;
use serde_json::{Value, json};

use crate::agents::{rows, word};

// ---- Search ----

/// The list's search: what was typed, and the newest answer.
#[derive(Debug, Default)]
pub(crate) struct Search {
    pub query: String,
    pub archived: bool,
    /// Counts searches: only the newest one's answer is shown.
    pub seq: u64,
    pub loading: bool,
    pub hits: Vec<SearchHit>,
    pub titles_only: bool,
    pub failed: bool,
}

impl Search {
    /// The user typed (or turned archived threads on or off): the number of
    /// the search to run after the pause, or `None` when the field is empty
    /// or nothing changed.
    pub fn typed(&mut self, query: &str, archived: bool) -> Option<u64> {
        let query = api::cut(query.trim(), api::MAX_SEARCH_QUERY).to_owned();
        if query == self.query && archived == self.archived {
            return None;
        }
        self.query = query;
        self.archived = archived;
        self.seq += 1;
        self.failed = false;
        if self.query.is_empty() {
            self.loading = false;
            self.hits.clear();
            self.titles_only = false;
            return None;
        }
        self.loading = true;
        Some(self.seq)
    }

    /// Search `seq` answered; false when a newer one replaced it.
    pub fn answered(&mut self, seq: u64, result: Option<ThreadsSearchResult>) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        match result {
            Some(result) => {
                self.hits = result.hits;
                self.titles_only = result.titles_only;
                self.failed = false;
            }
            None => {
                self.hits.clear();
                self.failed = true;
            }
        }
        true
    }

    pub fn json(&self, threads: &HashMap<String, ThreadInfo>) -> Value {
        let mut order: Vec<&str> = Vec::new();
        let mut by_thread: HashMap<&str, Vec<&SearchHit>> = HashMap::new();
        for hit in &self.hits {
            let list = by_thread.entry(hit.thread_id.as_str()).or_insert_with(|| {
                order.push(hit.thread_id.as_str());
                Vec::new()
            });
            list.push(hit);
        }
        let groups: Vec<Value> = order
            .iter()
            .map(|id| {
                let hits = &by_thread[id];
                let first = hits[0];
                let info = threads.get(*id);
                let shown: Vec<Value> = hits
                    .iter()
                    .filter(|h| h.seq > 0)
                    .take(api::MAX_HITS_PER_THREAD)
                    .map(|h| hit_json(h, first.agent))
                    .collect();
                json!({
                    "thread": id,
                    "title": info.map_or(first.title.as_str(), |t| t.title.as_str()),
                    "agent": first.agent.as_str(),
                    "agentName": first.agent.display_name(),
                    "folder": first.folder_label,
                    "state": word(&info.map_or(first.state, |t| t.state)),
                    "archived": first.archived,
                    "updatedMs": info.map_or_else(|| hits.iter().map(|h| h.ts_ms).max().unwrap_or(0), |t| t.updated_ms),
                    "more": hits.iter().map(|h| h.more_in_thread).max().unwrap_or(0),
                    "hits": shown,
                })
            })
            .collect();
        json!({
            "query": self.query,
            "archived": self.archived,
            "loading": self.loading,
            "titlesOnly": self.titles_only,
            "failed": self.failed,
            "groups": groups,
        })
    }
}

/// A hit as the list draws it: the snippet as markup with the matches bold
/// (every character escaped), who wrote it, and when.
fn hit_json(hit: &SearchHit, agent: AgentId) -> Value {
    let marks: Vec<(u32, u32)> = hit.marks.iter().map(|&(s, l)| (u32::from(s), u32::from(l))).collect();
    let parts = render::snippet(&hit.snippet, &marks);
    let mut markup = String::new();
    let mut plain = String::new();
    for part in &parts {
        let text = rows::escaped(&part.text, false);
        if part.mark {
            markup.push_str("<b>");
            markup.push_str(&text);
            markup.push_str("</b>");
        } else {
            markup.push_str(&text);
        }
        plain.push_str(&part.text);
    }
    let who = match hit.kind {
        Some(ItemKind::User) => "you",
        Some(ItemKind::Assistant | ItemKind::Reasoning | ItemKind::Plan | ItemKind::Tool) => "agent",
        _ => "",
    };
    json!({
        "seq": hit.seq.to_string(),
        "who": who,
        "agentName": agent.display_name(),
        "when": hit.ts_ms,
        "markup": markup,
        "text": plain,
    })
}
