// SPDX-License-Identifier: MPL-2.0
//! Bringing sessions in (§U4.2), and looking at one first (`session.preview`).
//!
//! A session is read from its first line through the line mappers live
//! following uses, decompressing `.zst` rollouts as they stream, at most
//! [`zst::MAX_DECODED`] bytes per file and [`MAX_LINES`] lines in all (past
//! that the oldest lines are skipped unread). Only the newest
//! [`IMPORT_KEPT_MESSAGES`] messages, the tool steps between them and the
//! first prompt are kept in memory.
//!
//! A Codex thread can be several rollout files. Each later file's
//! `session_meta.history_base` names the file its earlier history is in
//! (a part's own UUID, or the thread's for the first part) and how many
//! bytes of it, decompressed: on the spike's laptop every link pointed at
//! the part before, cut where that part went on differently. So a thread is
//! read from its newest part back through those links, never by joining
//! parts: the lines a later part replaced are left out. A fork's history is
//! in another thread's file, named the same way. At most [`MAX_BASES`] links
//! are followed, and only to files the scan found.
//!
//! Nothing is written to the session's files. Brought in, a session becomes
//! a thread in the store ([`super::FoundStore::bring_in`]); sending to it
//! later starts a copy (§U4.2), which is the host's to do.

mod job;
mod reading;
#[cfg(any(test, feature = "fake-cli"))]
pub mod testing;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::{collect, first_line, folder_of, last_component};
use crate::api::*;
use crate::host::Host;
use crate::host::db::{FoundRow, TurnRow};
use crate::host::threads::{UNFINISHED_OUTPUT, subdir_of};

pub(crate) use job::JobSlot;
pub use job::{ImportJob, cancel, import};
pub use reading::{Keep, LeftOut, LineReader, Piece, Reading, Segments, open, pieces, read_session};

/// Lines read from one session at most; past it the oldest are skipped.
pub const MAX_LINES: u64 = 100_000;
/// `history_base` links followed at most.
pub const MAX_BASES: usize = 8;
/// Items a session brought in keeps at most, tool steps included.
pub const MAX_KEPT_ITEMS: usize = FORK_ITEMS;
/// A line longer than this is skipped, as live following skips it.
const MAX_LINE: u64 = SESSION_TAIL_MAX;
/// When the oldest lines are skipped, the first prompt is looked for in at
/// most this much of the start.
const FIRST_PROMPT_SCAN: u64 = 4 << 20;

pub const HISTORY_GONE: &str = "Earlier messages are in a session that is no longer on this PC.";
pub const LEFT_OUT: &str = "Earlier messages were left out.";
pub const STILL_OPEN: &str = "Brought in from a terminal session that is still open.";

fn left_out(n: usize) -> String {
    if n == 1 {
        "1 earlier message was left out.".to_owned()
    } else {
        format!("{n} earlier messages were left out.")
    }
}

// ---- A session as a thread ----

/// A session ready to become a thread: everything the host needs to make it
/// ([`super::FoundStore::bring_in`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BroughtIn {
    /// The `found` row it comes from (`ThreadCols.found_id`).
    pub found_id: String,
    pub agent: AgentId,
    /// The session's UUID: Claude's session id, Codex's thread id.
    pub native_id: String,
    pub title: String,
    /// The agent folder holding its working directory, and the sub-folder
    /// inside it. `None`: outside every agent folder, so the thread is
    /// read-only (`readonly: outside_folders`) until a folder holding
    /// `cwd` is added.
    pub folder: Option<(String, Option<String>)>,
    /// Its folder's label, else the last component of `cwd`.
    pub folder_label: String,
    /// Its working directory. Never leaves the PC; kept in the thread's row
    /// (`ThreadCols.cwd`) only when `folder` is `None`.
    pub cwd: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub origin: Origin,
    /// `seq` 1, 2, … oldest first, notices included. Nothing is running
    /// and every answer is finished (`end_ms`), so all of it is indexed.
    pub items: Vec<Item>,
    /// One per prompt: `checkpoint: missing`, `why: before`, no mark.
    pub turns: Vec<TurnRow>,
}

impl BroughtIn {
    /// `ThreadCols.next_seq`.
    pub fn next_seq(&self) -> u64 {
        self.items.len() as u64 + 1
    }

    /// `ThreadCols.next_turn`.
    pub fn next_turn(&self) -> u32 {
        u32::try_from(self.turns.len()).unwrap_or(u32::MAX).saturating_add(1)
    }

    /// `ThreadInfo.last_seq` and `ThreadCols.read_seq`: it isn't unread.
    pub fn last_seq(&self) -> u64 {
        self.items.len() as u64
    }
}

fn notice(text: &str, ts_ms: u64) -> Item {
    Item { text: Some(text.to_owned()), ..Item::new(0, "notice", ItemKind::Notice, ts_ms) }
}

/// Where a session's working directory is among the agent folders:
/// `(folder id, sub-folder)` and the label to show.
pub fn place(
    cwd: Option<&str>,
    folders: &[(String, String, PathBuf)],
) -> (Option<(String, Option<String>)>, String) {
    let Some(cwd) = cwd else { return (None, String::new()) };
    let (canonical, folder) = folder_of(cwd, folders);
    match folder.and_then(|(id, label, path)| Some((id, label, subdir_of(&canonical, path).ok()?))) {
        Some((id, label, subdir)) => (Some((id.clone(), subdir)), label.clone()),
        None => (None, last_component(cwd)),
    }
}

/// The thread a session becomes.
pub fn brought_in(
    row: &FoundRow,
    reading: Reading,
    folders: &[(String, String, PathBuf)],
    origin: Origin,
    still_open: bool,
) -> BroughtIn {
    let Reading { items, first_user, left_out: left, history_gone } = reading;
    let first_ts = first_user.as_ref().or(items.first()).map_or(row.updated_ms, |i| i.ts_ms);
    let created_ms = row.first_ms.unwrap_or(first_ts);
    let updated_ms = row.updated_ms.max(created_ms);
    let title = Some(row.title.trim())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            first_user
                .as_ref()
                .or_else(|| items.iter().find(|i| i.kind == ItemKind::User))?
                .text
                .as_deref()
                .and_then(first_line)
        })
        .map(|t| clean_cut(&t, MAX_TITLE).0)
        .unwrap_or_else(|| row.agent.display_name().to_owned());
    let mut all: Vec<Item> = Vec::with_capacity(items.len() + 4);
    if history_gone {
        all.push(notice(HISTORY_GONE, created_ms));
    }
    match left {
        LeftOut::Count(0) => {}
        LeftOut::Count(n) => all.push(notice(&left_out(n), created_ms)),
        LeftOut::Uncounted => all.push(notice(LEFT_OUT, created_ms)),
    }
    all.extend(first_user);
    all.extend(items);
    if still_open {
        all.push(notice(STILL_OPEN, updated_ms));
    }
    let mut turns: Vec<TurnRow> = Vec::new();
    for (n, item) in all.iter_mut().enumerate() {
        let seq = n as u64 + 1;
        item.seq = seq;
        item.rev = 0;
        if item.kind == ItemKind::Notice {
            item.id = format!("notice-{seq}");
        }
        if let Some(tool) = item.tool.as_mut()
            && tool.status == ToolStatus::Running
        {
            tool.status = ToolStatus::Error;
            tool.output = Some(UNFINISHED_OUTPUT.to_owned());
        }
        if item.kind == ItemKind::Assistant && item.end_ms.is_none() {
            item.end_ms = Some(item.ts_ms);
        }
        if item.kind == ItemKind::User {
            let number = u32::try_from(turns.len()).unwrap_or(u32::MAX).saturating_add(1);
            let mut turn = TurnRow::new(number, seq, item.ts_ms);
            turn.checkpoint = Checkpoint::Missing;
            turn.why = Some(CheckpointWhy::Before);
            turns.push(turn);
        }
        if let Some(turn) = turns.last_mut()
            && item.kind != ItemKind::Notice
        {
            item.turn = Some(turn.turn);
            turn.last_seq = Some(seq);
            turn.ended_ms = Some(item.ts_ms.max(turn.started_ms));
            turn.ended = Some(TurnEnd::Done);
        }
    }
    let (folder, folder_label) = place(row.cwd.as_deref(), folders);
    BroughtIn {
        found_id: row.id.clone(),
        agent: row.agent,
        native_id: row.native_id.clone(),
        title,
        folder,
        folder_label,
        cwd: row.cwd.clone(),
        created_ms,
        updated_ms,
        origin,
        items: all,
        turns,
    }
}

// ---- Preview ----

fn unreadable() -> RpcError {
    RpcError::new(ErrorCode::Unavailable, "This session can't be read.")
}

/// `session.preview`: the session's newest `limit` items (at most
/// [`MAX_PREVIEW_LIMIT`]), read now and kept nowhere, within
/// `session.read`'s reply size.
pub async fn preview(host: &Host, id: &str, limit: u32) -> Result<Vec<Item>, RpcError> {
    if !is_valid_session_id(id) {
        return Err(super::not_found());
    }
    let store = host.sessions.found_store()?;
    let limit = usize::try_from(limit.clamp(1, MAX_PREVIEW_LIMIT)).unwrap_or(1);
    let id = id.to_owned();
    let items = tokio::task::spawn_blocking(move || -> Result<Vec<Item>, RpcError> {
        let row = store
            .found_row(&id)
            .map_err(|e| {
                tracing::warn!("a session found couldn't be read from the store: {}", e.kind());
                unreadable()
            })?
            .ok_or_else(super::not_found)?;
        if row.damaged {
            return Err(unreadable());
        }
        let mut segments = Segments::new(store);
        let (pieces, gone) = pieces(&row, &mut segments).map_err(|e| {
            tracing::info!("a session couldn't be previewed: {}", e.kind());
            unreadable()
        })?;
        // One plain file: read back from its end, as `session.read` does.
        if let [piece] = pieces.as_slice()
            && !piece.packed
            && !gone
        {
            return collect(row.agent, &piece.path, row.cwd.as_deref().map(PathBuf::from), None, limit)
                .map(|(items, _)| items)
                .map_err(|_| unreadable());
        }
        let never = AtomicBool::new(false);
        read_session(&row, &mut segments, Keep::preview(limit), &never).map(|r| r.items).map_err(|e| {
            tracing::info!("a session couldn't be previewed: {}", e.kind());
            unreadable()
        })
    })
    .await
    .map_err(|_| RpcError::new(ErrorCode::Internal, "The read failed."))??;
    Ok(within_reply(items))
}

/// The newest items that fit a reply.
fn within_reply(mut items: Vec<Item>) -> Vec<Item> {
    let mut budget = MAX_READ_RESULT.saturating_sub(64);
    let mut keep = items.len();
    for (i, item) in items.iter().enumerate().rev() {
        let size = serde_json::to_vec(item).map_or(0, |v| v.len() + 1);
        if size > budget {
            break;
        }
        budget -= size;
        keep = i;
    }
    items.drain(..keep);
    items
}

#[cfg(test)]
pub(crate) mod tests;
