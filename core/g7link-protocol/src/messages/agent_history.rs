// SPDX-License-Identifier: MPL-2.0
//! Bodies of the agents' history and undo messages (`docs/protocol/agents.md`
//! §6): a thread's turns and what each changed, search, marks and renames,
//! forks, rewinding the conversation, and bringing in sessions found on the
//! PC. Plain protocol v1: no capability, governed by the `agents` toggle
//! (and `agent_sessions` for what was found).
//!
//! A phone never receives a folder's path, an absolute path, a restore
//! plan's file list, or anything to restore files with: the PC's core makes
//! every answer fit before it leaves. A word this build doesn't know reads
//! as absent, never as a reason to drop the message.

mod found;
mod rewind;
mod search;
mod turns;

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{
    AgentThread, agent, clean_line, fits_word, is_bidi_control, is_lower_hex, is_valid_agent_id, known_word,
};

pub use found::*;
pub use rewind::*;
pub use search::*;
pub use turns::*;

/// Limits and wire words of §6.
pub mod history {
    /// Turns in an `agent.turns` answer.
    pub const MAX_TURNS: usize = 100;
    /// Turns an `agent.turns` request gets when it doesn't say.
    pub const DEFAULT_TURNS: u32 = 30;
    /// Files in an `agent.diff.files` answer.
    pub const MAX_TURN_FILES: usize = 500;
    /// The most of one file's patch a phone gets; the PC stops there and
    /// sets `truncated`.
    pub const MAX_PATCH_BYTES: usize = 1024 * 1024;
    /// What a patch is split into before its parts are made: about a
    /// quarter of a part, cut at a line end where one is near.
    pub const PATCH_PIECE_BYTES: usize = 64 * 1024;
    /// An `agent.search` query.
    pub const MAX_QUERY_BYTES: usize = 200;
    /// Hits in an `agent.search` answer, and the default a request gets.
    pub const MAX_HITS: usize = 50;
    pub const DEFAULT_HITS: u32 = 20;
    /// A paging cursor the PC hands out (`agent.search`'s `next`).
    pub const MAX_CURSOR_BYTES: usize = 256;
    /// A hit's snippet, in characters.
    pub const MAX_SNIPPET_CHARS: usize = 240;
    /// Marks in one snippet.
    pub const MAX_MARKS: usize = 8;
    /// Threads one `agent.mark` changes.
    pub const MAX_MARK_THREADS: usize = 50;
    /// How far ahead a snooze may go: 30 days.
    pub const MAX_SNOOZE_MS: u64 = 30 * 24 * 60 * 60 * 1000;
    /// An `agent.found` query.
    pub const MAX_FOUND_QUERY_BYTES: usize = 128;
    /// Sessions in an `agent.found` answer, and the default a request gets.
    pub const MAX_FOUND: usize = 100;
    pub const DEFAULT_FOUND: u32 = 50;
    /// Items in an `agent.found.preview` answer, and the default.
    pub const MAX_PREVIEW_ITEMS: usize = 50;
    /// Sessions one `agent.import` brings in.
    pub const MAX_IMPORT_IDS: usize = 50;
    /// An import job's id, and a message's `key`: lowercase hex digits.
    pub const JOB_ID_BYTES: usize = 16;
    pub const KEY_BYTES: usize = 16;

    /// `agent.threads`' `show`: which shelf.
    pub mod show {
        /// Not archived and not snoozed (the default).
        pub const MAIN: &str = "main";
        pub const ARCHIVED: &str = "archived";
        pub const SNOOZED: &str = "snoozed";
        pub const ALL: &[&str] = &[MAIN, ARCHIVED, SNOOZED];
    }

    /// `agent.found`'s `show`.
    pub mod found_show {
        pub const ALL_SESSIONS: &str = "all";
        /// Not brought in yet.
        pub const NEW: &str = "new";
        pub const ALL: &[&str] = &[ALL_SESSIONS, NEW];
    }

    /// A turn's `checkpoint`: its restore point.
    pub mod checkpoint {
        pub const PENDING: &str = "pending";
        pub const READY: &str = "ready";
        pub const MISSING: &str = "missing";
        /// The folder isn't in a git work tree.
        pub const NONE: &str = "none";
        pub const EXPIRED: &str = "expired";
        pub const ALL: &[&str] = &[PENDING, READY, MISSING, NONE, EXPIRED];
    }

    /// A turn's `why`: why its restore point is missing.
    pub mod why {
        pub const BUSY: &str = "busy";
        pub const SLOW: &str = "slow";
        pub const LARGE: &str = "large";
        pub const REFUSED: &str = "refused";
        pub const OFF: &str = "off";
        pub const BEFORE: &str = "before";
        pub const ALL: &[&str] = &[BUSY, SLOW, LARGE, REFUSED, OFF, BEFORE];
    }

    /// How a turn ended (`ended`).
    pub mod turn_end {
        pub const DONE: &str = "done";
        pub const FAILED: &str = "failed";
        pub const STOPPED: &str = "stopped";
        pub const ALL: &[&str] = &[DONE, FAILED, STOPPED];
    }

    /// What happened to a file in a turn (`status`).
    pub mod file_status {
        pub const ADDED: &str = "added";
        pub const MODIFIED: &str = "modified";
        pub const DELETED: &str = "deleted";
        pub const RENAMED: &str = "renamed";
        /// Its type changed (a file became a link).
        pub const TYPE: &str = "type";
        /// Too large to record: no diff, and a rewind never touches it.
        pub const UNRECORDED: &str = "unrecorded";
        pub const ALL: &[&str] = &[ADDED, MODIFIED, DELETED, RENAMED, TYPE, UNRECORDED];
    }

    /// Why part of a rewind can't be done (`blocked`).
    pub mod rewind_blocked {
        pub const SHARED: &str = "shared";
        pub const BUSY: &str = "busy";
        pub const NO_CHECKPOINT: &str = "no_checkpoint";
        pub const NOT_GIT: &str = "not_git";
        pub const EXPIRED: &str = "expired";
        pub const OFF: &str = "off";
        /// The agent can't continue from that turn.
        pub const AGENT: &str = "agent";
        pub const ALL: &[&str] = &[SHARED, BUSY, NO_CHECKPOINT, NOT_GIT, EXPIRED, OFF, AGENT];
    }

    /// Which notice a `notice` item is (`AgentItem.notice`), for those a
    /// client acts on. Receivers read a word they don't know as absent.
    pub mod notice {
        /// "Rewound to here": carries Undo while the thread's `undo` is set.
        pub const REWOUND: &str = "rewound";
        /// "Rewound to here" after Edit from here: the message went back to the composer.
        pub const EDIT_FROM_HERE: &str = "edit_from_here";
        /// Files only: "Restored the files to before this message. …"
        pub const FILES_RESTORED: &str = "files_restored";
        /// "Forked from here. …", a fork's first item.
        pub const FORKED: &str = "forked";
        pub const ALL: &[&str] = &[REWOUND, EDIT_FROM_HERE, FILES_RESTORED, FORKED];
    }

    /// Why a thread can be read but not continued (`readonly`).
    pub mod readonly {
        /// Brought in from a session outside every agent folder.
        pub const OUTSIDE_FOLDERS: &str = "outside_folders";
        /// Its agent folder is no longer listed.
        pub const FOLDER_MISSING: &str = "folder_missing";
        pub const ALL: &[&str] = &[OUTSIDE_FOLDERS, FOLDER_MISSING];
    }
}

/// Whether `key` is a message's idempotency key: 16 lowercase hex digits.
pub fn is_send_key(key: &str) -> bool {
    is_lower_hex(key, history::KEY_BYTES)
}

/// Whether `job` is an import job's id: 16 lowercase hex digits.
pub fn is_import_job(job: &str) -> bool {
    is_lower_hex(job, history::JOB_ID_BYTES)
}

/// Whether `text` has no control or bidi characters.
fn is_one_line(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || is_bidi_control(c))
}

/// `text` on one line: each control or bidi character becomes a space, so
/// what's typed keeps its words apart.
pub fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || is_bidi_control(c) { ' ' } else { c }).collect()
}

/// Ids, each valid and none twice.
fn are_unique_ids(ids: &[String]) -> bool {
    ids.iter().all(|id| is_valid_agent_id(id)) && ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id))
}

/// A turn, or a range of turns from `from` to `to`: exactly one of the two.
fn is_turn_range(turn: Option<u32>, from: Option<u32>, to: Option<u32>) -> bool {
    match (turn, from, to) {
        (Some(turn), None, None) => turn >= 1,
        (None, Some(from), Some(to)) => from >= 1 && from <= to,
        _ => false,
    }
}

// ---- What `AgentThread` gains ----

/// Where a fork came from (`AgentThread.forked_from`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentForkedFrom {
    /// That thread's id; kept after it's deleted.
    pub thread: String,
    /// The turn it continues from; absent: the latest when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// That thread's title when it was made ("Fork of <title>").
    #[serde(default)]
    pub title: String,
}

/// Never prints the title.
impl std::fmt::Debug for AgentForkedFrom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentForkedFrom")
            .field("thread", &self.thread)
            .field("turn", &self.turn)
            .finish_non_exhaustive()
    }
}

impl AgentForkedFrom {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.turn != Some(0) && self.title.len() <= agent::MAX_TITLE_BYTES
    }

    /// Within its limits, or `None` when its thread isn't an id.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.thread) {
            return None;
        }
        if self.turn == Some(0) {
            self.turn = None;
        }
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        Some(self)
    }
}

/// A rewind that can still be undone (`AgentThread.undo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentUndo {
    /// Unix milliseconds.
    pub until_ms: u64,
    /// It put files back: only G7 Link on the PC can undo it ("Undo it on <PC>").
    #[serde(default)]
    pub files: bool,
}

/// Body of the `agent.send` answer: `duplicate` when the PC had already
/// taken a message with that `key` (in the last 24 h) and sent nothing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSent {
    #[serde(default, skip_serializing_if = "Not::not")]
    pub duplicate: bool,
}

/// Whether the fields §6 added to `thread` are within their limits.
pub(super) fn is_valid_thread_history(thread: &AgentThread) -> bool {
    thread.forked_from.as_ref().is_none_or(AgentForkedFrom::is_valid) && fits_word(&thread.readonly)
}

/// The fields §6 added to `thread`, within their limits: a bad fork origin
/// and a `readonly` this build doesn't know read as absent.
pub(super) fn clean_thread_history(thread: &mut AgentThread) {
    thread.forked_from = thread.forked_from.take().and_then(AgentForkedFrom::sanitized);
    known_word(&mut thread.readonly, history::readonly::ALL);
}

// ---- Threads by shelf ----

/// Body of `agent.threads`: phone to PC. Without `show`, the main list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentThreadsRequest {
    /// One of [`history::show`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
    /// Threads last changed before this, Unix milliseconds (the next page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_ms: Option<u64>,
}

impl AgentThreadsRequest {
    pub fn is_valid(&self) -> bool {
        self.show.as_deref().is_none_or(|s| history::show::ALL.contains(&s))
    }

    /// Whether it asks for anything but the newest of the main list.
    pub fn is_paged(&self) -> bool {
        self.before_ms.is_some() || self.show.as_deref().is_some_and(|s| s != history::show::MAIN)
    }
}

// ---- Marks and renames ----

/// Body of `agent.mark`: pin, archive, mark unread or snooze up to
/// [`history::MAX_MARK_THREADS`] threads; at least one change. Answered
/// with the threads that changed (`AgentThreads`, paged).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentMark {
    pub threads: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// Hidden until then, Unix milliseconds; 0 brings it back now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze: Option<u64>,
}

impl AgentMark {
    pub fn is_valid(&self) -> bool {
        (1..=history::MAX_MARK_THREADS).contains(&self.threads.len())
            && are_unique_ids(&self.threads)
            && (self.pinned.is_some()
                || self.archived.is_some()
                || self.unread.is_some()
                || self.snooze.is_some())
    }

    /// Whether its snooze, if any, is in the future and within
    /// [`history::MAX_SNOOZE_MS`] of `now_ms` (the receiver's clock).
    pub fn is_snooze_in_range(&self, now_ms: u64) -> bool {
        match self.snooze {
            None | Some(0) => true,
            Some(until) => until > now_ms && until - now_ms <= history::MAX_SNOOZE_MS,
        }
    }
}

/// Body of `agent.rename`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentRename {
    pub thread: String,
    /// 1 to [`agent::MAX_TITLE_BYTES`], one line.
    pub title: String,
}

/// Never prints the title.
impl std::fmt::Debug for AgentRename {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentRename").field("thread", &self.thread).finish_non_exhaustive()
    }
}

impl AgentRename {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && !self.title.trim().is_empty()
            && is_one_line(&self.title)
    }
}

// ---- Events, PC to phone on the agent lane ----

/// Body of `agent.turn`: a turn started or ended, or its restore point settled.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTurnEvent {
    pub thread: String,
    pub turn: AgentTurn,
}

impl AgentTurnEvent {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.turn.is_valid()
    }

    pub fn sanitized(self) -> Option<Self> {
        if !is_valid_agent_id(&self.thread) {
            return None;
        }
        Some(Self { thread: self.thread, turn: self.turn.sanitized()? })
    }
}

/// Body of `agent.cut`: items `from_seq` to `to_seq` of a thread left it
/// (a rewind), or came back (`restored`, its undo). Drop or read again
/// that range.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCut {
    pub thread: String,
    pub from_seq: u64,
    pub to_seq: u64,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub restored: bool,
}

impl AgentCut {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.from_seq >= 1 && self.from_seq <= self.to_seq
    }
}

/// Body of `agent.import.progress`: how an import job is going. The last
/// one has `done + failed == total`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImportProgress {
    pub job: String,
    pub done: u32,
    pub failed: u32,
    pub total: u32,
    /// The thread the session just brought in became.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

impl AgentImportProgress {
    pub fn is_valid(&self) -> bool {
        is_import_job(&self.job)
            && u64::from(self.done) + u64::from(self.failed) <= u64::from(self.total)
            && self.thread.as_deref().is_none_or(is_valid_agent_id)
    }

    /// Whether the job ended.
    pub fn is_finished(&self) -> bool {
        u64::from(self.done) + u64::from(self.failed) == u64::from(self.total)
    }
}

#[cfg(test)]
mod tests;
