// SPDX-License-Identifier: MPL-2.0
//! A row for each session, from the heads of its files.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::HEAD_BYTES;
use super::walk::{Candidate, head_lines};
use crate::api::*;
use crate::host::db::FoundRow;
use crate::host::sessions::claude_files::ClaudeTail;
use crate::host::sessions::codex_files::{self, CodexMeta, CodexTail};
use crate::host::sessions::folder_of;
use crate::host::sessions::import;
use crate::host::sessions::paths;
use crate::host::sessions::tail::Stamp;

/// What the head of one rollout part said.
struct Part {
    candidate: Candidate,
    /// `None`: it couldn't be read.
    meta: Option<CodexMeta>,
    head: Vec<(u64, Value)>,
}

/// The facts a row needs from the lines at the start of a conversation:
/// the first prompt (the title, unless the agent named the session) and when.
fn first_prompt(
    agent: AgentId,
    head: &[(u64, Value)],
    mtime_ms: u64,
) -> (Option<String>, Option<u64>, ClaudeFacts) {
    let mut first_ms = None;
    match agent {
        AgentId::Claude => {
            let mut tail = ClaudeTail::new(None);
            for (offset, v) in head {
                for item in tail.feed_value(v, *offset, mtime_ms) {
                    if item.kind == ItemKind::User && first_ms.is_none() {
                        first_ms = Some(item.ts_ms);
                    }
                }
            }
            let facts = ClaudeFacts { cwd: tail.line_cwd.clone(), entrypoint: tail.entrypoint.clone() };
            (tail.title(), first_ms, facts)
        }
        AgentId::Codex => {
            let mut tail = CodexTail::new(None);
            for (offset, v) in head {
                for item in tail.feed_value(v, *offset, mtime_ms) {
                    if item.kind == ItemKind::User && first_ms.is_none() {
                        first_ms = Some(item.ts_ms);
                    }
                }
            }
            (tail.title(), first_ms, ClaudeFacts::default())
        }
    }
}

#[derive(Debug, Default)]
struct ClaudeFacts {
    cwd: Option<String>,
    entrypoint: Option<String>,
}

/// Where a Claude session was started, from its first prompt's `entrypoint`.
fn claude_source(entrypoint: Option<&str>) -> Option<SessionSource> {
    match entrypoint? {
        "cli" => Some(SessionSource::Terminal),
        "claude-desktop" => Some(SessionSource::DesktopApp),
        _ => Some(SessionSource::Other),
    }
}

fn title_of(title: Option<String>) -> String {
    title.map(|t| clean_cut(t.trim(), MAX_TITLE).0).unwrap_or_default()
}

/// Reads heads within the scan's budget.
pub(super) struct Budget {
    pub(super) left: u64,
    pub(super) out: bool,
}

impl Budget {
    fn head(&mut self, path: &Path, packed: bool) -> Option<io::Result<Vec<(u64, Value)>>> {
        if self.left == 0 {
            self.out = true;
            return None;
        }
        let read = head_lines(path, packed);
        let used = read.as_ref().map_or(HEAD_BYTES, |(_, used)| *used);
        self.left = self.left.saturating_sub(used.max(1));
        Some(read.map(|(lines, _)| lines))
    }
}

pub(super) fn claude_row(
    id: String,
    c: &Candidate,
    folders: &[(String, String, PathBuf)],
    budget: &mut Budget,
) -> Option<FoundRow> {
    let head = budget.head(&c.path, false)?;
    let mut row = FoundRow {
        id,
        agent: AgentId::Claude,
        native_id: c.uuid.clone(),
        cwd: None,
        folder_id: None,
        title: String::new(),
        first_ms: None,
        updated_ms: c.meta.mtime_ms(),
        bytes: c.meta.size,
        source: None,
        base_thread: None,
        base_end: None,
        damaged: false,
        thread_id: None,
        files: vec![c.file()],
    };
    match head {
        Ok(head) => {
            let (title, first_ms, facts) = first_prompt(AgentId::Claude, &head, row.updated_ms);
            row.title = title_of(title);
            row.first_ms = first_ms;
            row.source = claude_source(facts.entrypoint.as_deref());
            row.cwd = facts.cwd.map(|c| cut(&c, MAX_PATH).to_owned());
        }
        Err(e) => {
            tracing::debug!("a transcript couldn't be read: {}", e.kind());
            row.damaged = true;
        }
    }
    row.folder_id = row.cwd.as_deref().and_then(|c| folder_of(c, folders).1).map(|f| f.0.clone());
    Some(row)
}

/// One row for a Codex thread from its parts: the newest part is where it
/// continues; the parts its history comes from lead back to the first.
pub(super) fn codex_row(
    id: String,
    uuid: &str,
    candidates: &[Candidate],
    titles: &HashMap<String, String>,
    folders: &[(String, String, PathBuf)],
    budget: &mut Budget,
    refused: &mut HashMap<PathBuf, Stamp>,
) -> Option<FoundRow> {
    let mut parts: Vec<Part> = Vec::new();
    for c in candidates {
        if refused.get(&c.path).is_some_and(|s| *s == c.meta) {
            continue;
        }
        let head = budget.head(&c.path, c.packed)?;
        match head {
            Ok(head) => {
                let meta = head.first().and_then(|(_, v)| codex_files::meta_of(v));
                // A file is part of this thread only when its first line says so.
                if meta.as_ref().and_then(|m| m.id.as_deref()) != Some(uuid) {
                    refused.insert(c.path.clone(), c.meta);
                    continue;
                }
                parts.push(Part { candidate: c.clone(), meta, head });
            }
            Err(e) => {
                tracing::debug!("a rollout couldn't be read: {}", e.kind());
                parts.push(Part { candidate: c.clone(), meta: None, head: Vec::new() });
            }
        }
    }
    parts.sort_by(|a, b| {
        (&a.candidate.stamp, &a.candidate.path).cmp(&(&b.candidate.stamp, &b.candidate.path))
    });
    let newest = parts.iter().rev().find(|p| p.meta.is_some()).or(parts.last())?;
    // Back from the newest part through the parts its history names.
    let by_segment: HashMap<String, &Part> = parts
        .iter()
        .filter_map(|p| {
            let name = p.candidate.path.file_name()?.to_str()?;
            Some((paths::rollout_name(name)?.segment().to_owned(), p))
        })
        .collect();
    let mut root = newest;
    let mut seen: HashSet<&Path> = HashSet::from([newest.candidate.path.as_path()]);
    let mut base = None;
    while let Some(hb) = root.meta.as_ref().and_then(|m| m.history_base.as_ref()) {
        match by_segment.get(&hb.segment) {
            Some(part)
                if seen.insert(part.candidate.path.as_path()) && seen.len() <= import::MAX_BASES + 1 =>
            {
                root = *part;
            }
            Some(_) => break,
            None => {
                base = Some((hb.segment.clone(), hb.end_byte));
                break;
            }
        }
    }
    let mtime = newest.candidate.meta.mtime_ms();
    let (title, first_ms, _) = first_prompt(AgentId::Codex, &root.head, mtime);
    let meta = newest.meta.clone().unwrap_or_default();
    let cwd = meta.cwd.clone().or_else(|| root.meta.as_ref().and_then(|m| m.cwd.clone()));
    let title = titles.get(uuid).cloned().or(title);
    Some(FoundRow {
        id,
        agent: AgentId::Codex,
        native_id: uuid.to_owned(),
        folder_id: cwd.as_deref().and_then(|c| folder_of(c, folders).1).map(|f| f.0.clone()),
        cwd: cwd.map(|c| cut(&c, MAX_PATH).to_owned()),
        title: title_of(title),
        first_ms,
        updated_ms: parts.iter().map(|p| p.candidate.meta.mtime_ms()).max().unwrap_or(0),
        bytes: parts.iter().map(|p| p.candidate.meta.size).sum(),
        source: newest.meta.as_ref().map(CodexMeta::source),
        base_thread: base.as_ref().map(|(segment, _)| segment.clone()),
        base_end: base.map(|(_, end)| end),
        damaged: parts.iter().any(|p| p.meta.is_none()),
        thread_id: None,
        files: parts.iter().map(|p| p.candidate.file()).collect(),
    })
}
