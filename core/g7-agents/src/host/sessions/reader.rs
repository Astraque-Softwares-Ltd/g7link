// SPDX-License-Identifier: MPL-2.0
//! One transcript or rollout, read as it is or a window at a time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::claude_files::ClaudeTail;
use super::codex_files::CodexTail;
use super::tail::Line;
use super::{MAX_COLLECT, tail};
use crate::api::*;

// ---- One file's reader ----

/// A transcript or rollout being read.
#[derive(Debug)]
pub(crate) enum Tail {
    Claude(ClaudeTail),
    Codex(CodexTail),
}

impl Tail {
    pub(super) fn new(agent: AgentId, cwd: Option<PathBuf>) -> Tail {
        match agent {
            AgentId::Claude => Tail::Claude(ClaudeTail::new(cwd)),
            AgentId::Codex => Tail::Codex(CodexTail::new(cwd)),
        }
    }

    pub(super) fn feed(&mut self, line: &Line, mtime_ms: u64) -> Vec<Item> {
        match self {
            Tail::Claude(t) => t.feed(line, mtime_ms),
            Tail::Codex(t) => t.feed(line, mtime_ms),
        }
    }

    /// The tail's guess, with a guessed "needs you" as its own value.
    pub(super) fn guess(&self, quiet_ms: u64) -> SessionState {
        let state = match self {
            Tail::Claude(t) => t.guess(quiet_ms),
            Tail::Codex(t) => t.guess(quiet_ms),
        };
        if state == SessionState::NeedsYou { SessionState::NeedsYouGuess } else { state }
    }

    pub(super) fn step(&self) -> Option<String> {
        match self {
            Tail::Claude(t) => t.step(),
            Tail::Codex(t) => t.step(),
        }
    }

    pub(super) fn title(&self) -> Option<String> {
        match self {
            Tail::Claude(t) => t.title(),
            Tail::Codex(t) => t.title(),
        }
    }

    pub(super) fn summary(&self) -> Option<&str> {
        match self {
            Tail::Claude(t) => t.last_assistant_text.as_deref(),
            Tail::Codex(t) => t.last_agent_message.as_deref(),
        }
    }

    pub(super) fn last_seq(&self) -> u64 {
        match self {
            Tail::Claude(t) => t.last_seq,
            Tail::Codex(t) => t.last_seq,
        }
    }

    pub(super) fn line_cwd(&self) -> Option<&str> {
        match self {
            Tail::Claude(t) => t.line_cwd.as_deref(),
            Tail::Codex(_) => None,
        }
    }

    /// The usage limit stopped the last turn: when it resets as the file
    /// says (unchecked), and when that was written.
    pub(super) fn limit(&self) -> Option<(Option<u64>, u64)> {
        match self {
            Tail::Claude(t) => t.limit(),
            Tail::Codex(t) => t.limit(),
        }
    }
}

/// Reads a window and feeds it to a new reader.
pub(super) fn read_tail(
    agent: AgentId,
    path: &Path,
    cwd: Option<PathBuf>,
) -> std::io::Result<(tail::Window, Tail)> {
    let window = tail::read_window(path, None, 0)?;
    let mut reader = Tail::new(agent, cwd);
    let mtime = window.stamp.mtime_ms();
    for line in &window.lines {
        reader.feed(line, mtime);
    }
    Ok((window, reader))
}

/// The session's newest items, at most `limit`, before `before` when given,
/// reading back window by window until there are enough. Also whether
/// earlier items exist.
pub(crate) fn collect(
    agent: AgentId,
    path: &Path,
    cwd: Option<PathBuf>,
    before: Option<u64>,
    limit: usize,
) -> std::io::Result<(Vec<Item>, bool)> {
    let before_off = before.map(|s| s >> 6);
    let mut windows = Vec::new();
    let mut upto = before_off;
    let mut lookahead = if before.is_some() { SESSION_TAIL } else { 0 };
    let mut found = 0usize;
    let mut read = 0u64;
    loop {
        let window = tail::read_window(path, upto, lookahead)?;
        lookahead = 0;
        let mtime = window.stamp.mtime_ms();
        let mut counter = Tail::new(agent, cwd.clone());
        for line in window.lines.iter().filter(|l| before_off.is_none_or(|b| l.offset < b)) {
            found += counter.feed(line, mtime).iter().filter(|i| i.rev == 0).count();
        }
        let span = upto.unwrap_or(window.stamp.size).saturating_sub(window.start).max(1);
        read += span;
        let start = window.start;
        windows.push(window);
        if found >= limit || start == 0 || read >= MAX_COLLECT {
            break;
        }
        upto = Some(start);
    }
    let more = windows.last().is_some_and(tail::Window::more_before);
    let mut reader = Tail::new(agent, cwd);
    let mut items: BTreeMap<u64, Item> = BTreeMap::new();
    for window in windows.iter().rev() {
        let mtime = window.stamp.mtime_ms();
        for line in &window.lines {
            for item in reader.feed(line, mtime) {
                items.insert(item.seq, item);
            }
        }
    }
    if let Some(before) = before {
        items.retain(|seq, _| *seq < before);
    }
    let total = items.len();
    let mut kept: Vec<Item> = items.into_values().rev().take(limit).collect();
    kept.reverse();
    Ok((kept, more || total > limit))
}
