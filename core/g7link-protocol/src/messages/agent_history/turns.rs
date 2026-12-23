// SPDX-License-Identifier: MPL-2.0
//! A thread's turns, the files each changed, and one file's patch.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{history, is_turn_range};
use crate::messages::{
    clean_agent_text, fits_word, is_bidi_control, is_relative_path, is_valid_agent_id, known_word,
};

/// Body of `agent.turns`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTurnsRequest {
    pub thread: String,
    /// Turns before this one; the newest without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u32>,
    /// Default [`history::DEFAULT_TURNS`], at most [`history::MAX_TURNS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl AgentTurnsRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && self.before != Some(0)
            && self.limit.is_none_or(|l| (1..=history::MAX_TURNS as u32).contains(&l))
    }

    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(history::DEFAULT_TURNS).clamp(1, history::MAX_TURNS as u32)
    }
}

/// One turn of a thread (`agent.turns`, `agent.turn`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTurn {
    /// 1-based per thread, never reused.
    pub turn: u32,
    /// The user item that started it.
    pub prompt_seq: u64,
    /// Its last item, once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seq: Option<u64>,
    /// Unix milliseconds.
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// One of [`history::turn_end`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// One of [`history::checkpoint`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<String>,
    /// With `missing`: one of [`history::why`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// With `ready`: files changed, lines added and removed.
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    /// More files changed than `agent.diff.files` lists.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub more_files: bool,
    /// Large files left out of its restore point.
    #[serde(default)]
    pub skipped: u32,
    /// The PC's verdicts: a fork from here, a rewind to before it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub can_fork: bool,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub can_rewind: bool,
}

impl AgentTurn {
    pub fn is_valid(&self) -> bool {
        self.turn >= 1 && fits_word(&self.ended) && fits_word(&self.checkpoint) && fits_word(&self.why)
    }

    /// Within its limits (unknown words absent), or `None` for turn 0.
    pub fn sanitized(mut self) -> Option<Self> {
        if self.turn == 0 {
            return None;
        }
        known_word(&mut self.ended, history::turn_end::ALL);
        known_word(&mut self.checkpoint, history::checkpoint::ALL);
        known_word(&mut self.why, history::why::ALL);
        Some(self)
    }
}

/// Body of the `agent.turns` answer (paged): newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTurns {
    #[serde(default)]
    pub turns: Vec<AgentTurn>,
}

impl AgentTurns {
    pub fn is_valid(&self) -> bool {
        self.turns.len() <= history::MAX_TURNS && self.turns.iter().all(AgentTurn::is_valid)
    }

    pub fn sanitized(mut self) -> Self {
        self.turns = self.turns.into_iter().filter_map(AgentTurn::sanitized).collect();
        self.turns.truncate(history::MAX_TURNS);
        self
    }
}

/// Body of `agent.diff.files`: the files a turn, or a range of turns,
/// changed. Exactly one of `turn` and `from` with `to`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDiffRequest {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
}

impl AgentDiffRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && is_turn_range(self.turn, self.from, self.to)
    }
}

/// A file a turn changed: relative to the thread's folder, `/` between components.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTurnFile {
    pub path: String,
    /// One of [`history::file_status`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Its earlier path (`renamed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub binary: bool,
}

/// Never prints a path.
impl std::fmt::Debug for AgentTurnFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTurnFile")
            .field("status", &self.status)
            .field("adds", &self.adds)
            .field("dels", &self.dels)
            .field("binary", &self.binary)
            .finish_non_exhaustive()
    }
}

impl AgentTurnFile {
    pub fn is_valid(&self) -> bool {
        is_relative_path(&self.path)
            && self.from.as_deref().is_none_or(is_relative_path)
            && fits_word(&self.status)
    }

    /// Within its limits, or `None` when its path isn't one that stays in
    /// the folder (never cut: a cut path would name another file). An
    /// earlier path that isn't is left out.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_relative_path(&self.path) {
            return None;
        }
        if !self.from.as_deref().is_none_or(is_relative_path) {
            self.from = None;
        }
        known_word(&mut self.status, history::file_status::ALL);
        Some(self)
    }
}

/// Body of the `agent.diff.files` answer (paged): `adds` and `dels` count
/// every file, also those past the list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTurnFiles {
    #[serde(default)]
    pub files: Vec<AgentTurnFile>,
    /// More files changed than are listed.
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
}

impl AgentTurnFiles {
    pub fn is_valid(&self) -> bool {
        self.files.len() <= history::MAX_TURN_FILES && self.files.iter().all(AgentTurnFile::is_valid)
    }

    /// Files that stay in the folder, at most [`history::MAX_TURN_FILES`]
    /// (`more` set when some were left out for that).
    pub fn sanitized(mut self) -> Self {
        self.files = self.files.into_iter().filter_map(AgentTurnFile::sanitized).collect();
        if self.files.len() > history::MAX_TURN_FILES {
            self.files.truncate(history::MAX_TURN_FILES);
            self.more = true;
        }
        self
    }
}

/// Body of `agent.diff.patch`: one file's patch in a turn or a range.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPatchRequest {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
    /// As `agent.diff.files` listed it; the PC looks it up, never passes it on trust.
    pub path: String,
}

/// Never prints the path.
impl std::fmt::Debug for AgentPatchRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPatchRequest")
            .field("thread", &self.thread)
            .field("turn", &self.turn)
            .field("from", &self.from)
            .field("to", &self.to)
            .finish_non_exhaustive()
    }
}

impl AgentPatchRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && is_turn_range(self.turn, self.from, self.to)
            && is_relative_path(&self.path)
    }
}

/// Body of the `agent.diff.patch` answer (paged): the file's whole patch,
/// at most [`history::MAX_PATCH_BYTES`]; its parts each carry a piece of
/// `patch`, in order, and the receiver joins them.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPatch {
    #[serde(default)]
    pub patch: String,
    /// The patch was cut.
    #[serde(default)]
    pub truncated: bool,
    /// A binary file: no text.
    #[serde(default)]
    pub binary: bool,
}

/// Never prints the patch.
impl std::fmt::Debug for AgentPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPatch")
            .field("bytes", &self.patch.len())
            .field("truncated", &self.truncated)
            .field("binary", &self.binary)
            .finish()
    }
}

impl AgentPatch {
    pub fn is_valid(&self) -> bool {
        self.patch.len() <= history::MAX_PATCH_BYTES
            && !self
                .patch
                .chars()
                .any(|c| is_bidi_control(c) || (c.is_control() && !matches!(c, '\n' | '\t')))
    }

    /// Without control characters other than newline and tab and without
    /// bidi controls, cut to [`history::MAX_PATCH_BYTES`] (then `truncated`).
    pub fn sanitized(self) -> Self {
        if self.is_valid() {
            return self;
        }
        let (patch, cut) = clean_agent_text(&self.patch, true, history::MAX_PATCH_BYTES);
        Self { patch, truncated: self.truncated || cut, binary: self.binary }
    }

    /// `patch` in pieces of at most [`history::PATCH_PIECE_BYTES`], each
    /// ending at a line end when one is in its second half.
    pub(super) fn pieces(patch: &str) -> Vec<String> {
        let mut pieces = Vec::with_capacity(patch.len() / history::PATCH_PIECE_BYTES + 1);
        let mut rest = patch;
        while !rest.is_empty() {
            let mut end = super::super::cut_text(rest, history::PATCH_PIECE_BYTES).len();
            if end < rest.len()
                && let Some(line) = rest[..end].rfind('\n').filter(|&at| at + 1 > end / 2)
            {
                end = line + 1;
            }
            if end == 0 {
                // A character longer than a piece can't be: take it whole.
                end = rest.chars().next().map_or(rest.len(), char::len_utf8);
            }
            pieces.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        pieces
    }
}

impl crate::lanes::Paged for AgentPatch {
    type Item = String;

    fn take_items(&mut self) -> Vec<String> {
        let patch = std::mem::take(&mut self.patch);
        Self::pieces(&patch)
    }

    fn set_items(&mut self, items: Vec<String>) {
        self.patch = items.concat();
    }

    fn continued(&self, items: Vec<String>) -> Self {
        Self { patch: items.concat(), truncated: self.truncated, binary: self.binary }
    }

    fn append(&mut self, more: Self) {
        self.patch.push_str(&more.patch);
        self.truncated |= more.truncated;
        self.binary |= more.binary;
    }
}
