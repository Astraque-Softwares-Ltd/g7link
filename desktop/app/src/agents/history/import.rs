// SPDX-License-Identifier: GPL-3.0-or-later
//! Bringing in sessions found on this PC.

use std::collections::{HashMap, HashSet};

use g7_agents::api::{self, AgentId, Folder, Found, SessionsScanResult};
use serde_json::{Value, json};

use crate::agents::{shown_path, word};

// ---- Bringing in sessions ----

/// An import that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    pub id: String,
    pub ids: Vec<String>,
    pub done: u32,
    pub failed: u32,
    pub total: u32,
}

/// The "Bring in earlier sessions" screen.
#[derive(Debug, Default)]
pub(crate) struct Import {
    pub query: String,
    pub agent: Option<AgentId>,
    /// Counts scans asked for: only the newest answer is kept.
    pub seq: u64,
    pub loading: bool,
    pub found: Vec<Found>,
    pub total: u32,
    pub scanning: bool,
    pub partial: bool,
    pub next_ms: Option<u64>,
    pub failed: bool,
    /// Ids picked to bring in, in the order picked.
    pub selected: Vec<String>,
    pub job: Option<Job>,
    /// The last job ended: how many came in, and the sessions that couldn't be read.
    pub done: Option<(u32, Vec<Found>)>,
}

/// Where a found session is grouped: its agent folder, else its own folder.
fn group_key(found: &Found) -> String {
    match &found.folder_id {
        Some(id) => format!("f:{id}"),
        None => format!("d:{}", found.cwd),
    }
}

impl Import {
    /// A session can be picked: not brought in already, and readable.
    pub fn selectable(found: &Found) -> bool {
        !found.damaged && found.thread_id.is_none()
    }

    /// A new scan is asked for (the query or the agent changed): its number.
    pub fn rescan(&mut self) -> u64 {
        self.seq += 1;
        self.loading = true;
        self.seq
    }

    /// Scan `seq` answered; a page after the first adds to the list.
    pub fn scanned(&mut self, seq: u64, more: bool, result: Option<SessionsScanResult>) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        match result {
            Some(r) => {
                if more {
                    let have: HashSet<String> = self.found.iter().map(|f| f.id.clone()).collect();
                    self.found.extend(r.found.into_iter().filter(|f| !have.contains(&f.id)));
                } else {
                    self.found = r.found;
                }
                self.total = r.total;
                self.scanning = r.scanning;
                self.partial = r.partial;
                self.next_ms = r.next_ms;
                self.failed = false;
                // A session brought in meanwhile can't be picked any more.
                let found = &self.found;
                self.selected.retain(|id| found.iter().find(|f| &f.id == id).is_none_or(Import::selectable));
            }
            None => self.failed = true,
        }
        true
    }

    /// Picks a session, or leaves it; at most 50 at a time.
    pub fn toggle(&mut self, id: &str) {
        if let Some(at) = self.selected.iter().position(|s| s == id) {
            self.selected.remove(at);
            return;
        }
        let ok = self.found.iter().find(|f| f.id == id).is_some_and(Import::selectable);
        if ok && self.selected.len() < api::MAX_IMPORT_IDS {
            self.selected.push(id.to_owned());
        }
    }

    /// Picks every session of a group that can be, or leaves them all when
    /// every one is picked already.
    pub fn toggle_group(&mut self, key: &str) {
        let ids: Vec<String> = self
            .found
            .iter()
            .filter(|f| group_key(f) == key && Import::selectable(f))
            .map(|f| f.id.clone())
            .collect();
        if ids.iter().all(|id| self.selected.contains(id)) {
            self.selected.retain(|id| !ids.contains(id));
            return;
        }
        for id in ids {
            if self.selected.len() >= api::MAX_IMPORT_IDS {
                break;
            }
            if !self.selected.contains(&id) {
                self.selected.push(id);
            }
        }
    }

    /// The job `job` moved on; true when it ended.
    pub fn progress(&mut self, job: &str, done: u32, failed: u32, total: u32) -> bool {
        let Some(j) = self.job.as_mut().filter(|j| j.id == job) else { return false };
        j.done = done;
        j.failed = failed;
        j.total = total;
        u64::from(done) + u64::from(failed) >= u64::from(total)
    }

    /// The job ended and the list was read again: what came in, and which
    /// of the sessions it named still aren't threads.
    pub fn finish(&mut self) {
        let Some(job) = self.job.take() else { return };
        let failed: Vec<Found> = job
            .ids
            .iter()
            .filter_map(|id| self.found.iter().find(|f| &f.id == id))
            .filter(|f| f.thread_id.is_none())
            .cloned()
            .collect();
        let brought = job.done;
        self.selected.retain(|id| !job.ids.contains(id));
        self.done = Some((brought, failed));
    }

    pub fn json(&self, folders: &[Folder], home: Option<&std::path::Path>) -> Value {
        let mut order: Vec<String> = Vec::new();
        let mut groups: HashMap<String, Vec<&Found>> = HashMap::new();
        for f in &self.found {
            let key = group_key(f);
            groups
                .entry(key.clone())
                .or_insert_with(|| {
                    order.push(key);
                    Vec::new()
                })
                .push(f);
        }
        let groups: Vec<Value> = order
            .iter()
            .map(|key| {
                let rows = &groups[key];
                let first = rows[0];
                let path = match &first.folder_id {
                    Some(id) => folders.iter().find(|f| &f.id == id).map(|f| shown_path(&f.path, home)),
                    None => None,
                }
                .unwrap_or_else(|| shown_path(&first.cwd, home));
                let pickable: Vec<&&Found> = rows.iter().filter(|f| Import::selectable(f)).collect();
                json!({
                    "key": key,
                    "path": path,
                    "label": first.folder_label,
                    "count": rows.len(),
                    "selectable": !pickable.is_empty(),
                    "selected": !pickable.is_empty() && pickable.iter().all(|f| self.selected.contains(&f.id)),
                    "rows": rows.iter().map(|f| self.found_json(f, &path)).collect::<Vec<_>>(),
                })
            })
            .collect();
        let job = self.job.as_ref().map_or_else(
            || json!({}),
            |j| json!({ "done": j.done.saturating_add(j.failed), "total": j.total.max(j.ids.len() as u32) }),
        );
        let done = self.done.as_ref().map_or_else(
            || json!({}),
            |(brought, failed)| {
                json!({
                    "brought": brought,
                    "failed": failed.iter().map(|f| self.found_json(f, &shown_path(&f.cwd, home))).collect::<Vec<_>>(),
                })
            },
        );
        json!({
            "query": self.query,
            "agent": self.agent.map(|a| a.as_str()).unwrap_or_default(),
            "loading": self.loading,
            "failed": self.failed,
            "total": self.total,
            "scanning": self.scanning,
            "partial": self.partial,
            "more": self.next_ms.is_some(),
            "selected": self.selected.len(),
            "selectedShown": self.selected.iter().filter(|id| self.found.iter().any(|f| &f.id == *id)).count(),
            "groups": groups,
            "job": job,
            "done": done,
        })
    }

    fn found_json(&self, f: &Found, path: &str) -> Value {
        let badge = if f.damaged {
            "damaged"
        } else if f.thread_id.is_some() {
            "in"
        } else if f.open {
            "open"
        } else if f.folder_id.is_none() {
            "outside"
        } else {
            ""
        };
        json!({
            "id": f.id,
            "title": f.title,
            "agent": f.agent.as_str(),
            "agentName": f.agent.display_name(),
            "path": path,
            "updatedMs": f.updated_ms,
            "source": word(&f.source),
            "badge": badge,
            "selectable": Import::selectable(f),
            "selected": self.selected.contains(&f.id),
            "thread": f.thread_id.clone().unwrap_or_default(),
        })
    }
}
