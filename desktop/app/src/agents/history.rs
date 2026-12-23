// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 3 of the Agents page, without I/O: a thread's turns for the
//! timeline, search, bringing in sessions found on this PC, the diff, and the
//! rewind dialog; and what phones get of them (never a path outside a folder,
//! a `cwd`, or a file restore).
//!
//! Everything here is data for the page; its words are the page's own
//! (`qsTr`), except the few the host writes (the reasons a file was left).

use std::collections::{HashMap, HashSet};

use g7_agents::api::{self, Checkpoint, CheckpointWhy, FileStatus, ThreadInfo, TurnFile, TurnInfo};
use g7_agents_render as render;
use serde_json::{Value, json};

use super::word;

mod diff;
mod import;
mod phones;
mod rewind;
mod search;
#[cfg(test)]
mod tests;

pub(crate) use diff::{Diff, Patch, PrScope, patch_doc};
pub(crate) use import::{Import, Job};
pub(crate) use phones::{
    api_range, wire_files, wire_found, wire_hits, wire_plan, wire_thread_extras, wire_turn,
};
pub(crate) use rewind::{Choice, Confirm, Rewind, left_reason};
pub(crate) use search::Search;

// ---- Turns, for the timeline ----

/// The notices a client acts on; source control's are only their text.
pub(crate) fn render_notice(notice: api::NoticeKind) -> Option<render::NoticeKind> {
    match notice {
        api::NoticeKind::Rewound => Some(render::NoticeKind::Rewound),
        api::NoticeKind::EditFromHere => Some(render::NoticeKind::EditFromHere),
        api::NoticeKind::FilesRestored => Some(render::NoticeKind::FilesRestored),
        api::NoticeKind::Forked => Some(render::NoticeKind::Forked),
        api::NoticeKind::Committed
        | api::NoticeKind::Pushed
        | api::NoticeKind::Switched
        | api::NoticeKind::PrOpened
        | api::NoticeKind::PrMerged => None,
    }
}

fn render_checkpoint(checkpoint: Checkpoint) -> render::Checkpoint {
    match checkpoint {
        Checkpoint::Pending => render::Checkpoint::Pending,
        Checkpoint::Ready => render::Checkpoint::Ready,
        Checkpoint::Missing => render::Checkpoint::Missing,
        Checkpoint::NotGit => render::Checkpoint::NotGit,
        Checkpoint::Expired => render::Checkpoint::Expired,
    }
}

fn render_why(why: CheckpointWhy) -> render::CheckpointWhy {
    match why {
        CheckpointWhy::Busy => render::CheckpointWhy::Busy,
        CheckpointWhy::Slow => render::CheckpointWhy::Slow,
        CheckpointWhy::Large => render::CheckpointWhy::Large,
        CheckpointWhy::Refused => render::CheckpointWhy::Refused,
        CheckpointWhy::Off => render::CheckpointWhy::Off,
        CheckpointWhy::Before => render::CheckpointWhy::Before,
    }
}

fn render_status(status: FileStatus) -> render::TurnFileStatus {
    match status {
        FileStatus::Added => render::TurnFileStatus::Added,
        FileStatus::Modified => render::TurnFileStatus::Modified,
        FileStatus::Deleted => render::TurnFileStatus::Deleted,
        FileStatus::Renamed => render::TurnFileStatus::Renamed,
        FileStatus::Type => render::TurnFileStatus::Type,
        FileStatus::Unrecorded => render::TurnFileStatus::Unrecorded,
    }
}

/// A file of `turn.files` as the timeline reads it.
pub(crate) fn file_in(file: &TurnFile) -> render::TurnFileIn<'_> {
    render::TurnFileIn {
        path: &file.path,
        status: render_status(file.status),
        adds: file.adds,
        dels: file.dels,
    }
}

/// A turn as the timeline reads it, with the first of its files once read.
pub(crate) fn turn_in<'a>(turn: &TurnInfo, paths: &'a [render::TurnFileIn<'a>]) -> render::TurnIn<'a> {
    render::TurnIn {
        turn: turn.turn,
        checkpoint: render_checkpoint(turn.checkpoint),
        why: turn.why.map(render_why),
        ended_ms: turn.ended_ms,
        files: turn.files,
        adds: turn.adds,
        dels: turn.dels,
        skipped: turn.skipped,
        paths,
        can_fork: turn.can_fork,
        can_rewind: turn.can_rewind,
        can_restore: turn.can_restore,
    }
}

/// The files of `turn.files` a turn's Changes row names (the timeline shows
/// at most this many).
pub(crate) const PATHS_KEPT: usize = render::bounds::MAX_CHANGED_FILES;

/// Puts `turn` among `turns` (ordered by number), replacing the one with its number.
pub(crate) fn upsert_turn(turns: &mut Vec<TurnInfo>, turn: TurnInfo) {
    match turns.binary_search_by_key(&turn.turn, |t| t.turn) {
        Ok(at) => turns[at] = turn,
        Err(at) => turns.insert(at, turn),
    }
}

/// Recorded turns whose files the Changes row needs and nobody asked for yet.
pub(crate) fn paths_wanted(
    turns: &[TurnInfo],
    known: &HashMap<u32, Vec<TurnFile>>,
    asked: &HashSet<u32>,
) -> Vec<u32> {
    turns
        .iter()
        .filter(|t| t.checkpoint == Checkpoint::Ready && t.files > 0)
        .map(|t| t.turn)
        .filter(|n| !known.contains_key(n) && !asked.contains(n))
        .collect()
}

/// When a turn still recording its changes must be drawn again: a second
/// after it ended, the row says "Recording changes…".
pub(crate) fn recording_due(turns: &[TurnInfo], now_ms: u64) -> Option<u64> {
    turns
        .iter()
        .filter(|t| t.checkpoint == Checkpoint::Pending)
        .filter_map(|t| t.ended_ms)
        .map(|ended| ended.saturating_add(render::bounds::RECORDING_AFTER_MS))
        .filter(|due| *due > now_ms)
        .min()
}

/// The newest turns that are recorded one after another up to the newest
/// recorded one: what "Whole thread" covers (`None` when nothing is).
/// The newest turn that changed a file, for Ctrl+Shift+D.
pub(crate) fn last_changed_turn(turns: &[TurnInfo]) -> Option<u32> {
    turns.iter().filter(|t| t.files > 0).map(|t| t.turn).max()
}

pub(crate) fn whole_span(turns: &[TurnInfo]) -> Option<(u32, u32)> {
    let mut ready = turns.iter().rev().skip_while(|t| t.checkpoint != Checkpoint::Ready);
    let last = ready.next()?.turn;
    let mut first = last;
    for t in ready {
        if t.checkpoint != Checkpoint::Ready || t.turn + 1 != first {
            break;
        }
        first = t.turn;
    }
    Some((first, last))
}

// ---- Lists ----

/// Snoozed now: out of the main list until then.
pub(crate) fn is_snoozed(info: &ThreadInfo, now_ms: u64) -> bool {
    info.snoozed_until_ms.is_some_and(|until| until > now_ms)
}

/// A snooze the host takes: in the future and at most 30 days ahead (0 ends one).
pub(crate) fn snooze_ok(until_ms: u64, now_ms: u64) -> bool {
    until_ms == 0 || (until_ms > now_ms && until_ms - now_ms <= api::MAX_SNOOZE_MS)
}

/// The fields phase 3 adds to a thread's row on the page.
pub(crate) fn thread_extras(t: &ThreadInfo, agent: Option<&api::AgentInfo>, now_ms: u64) -> Value {
    json!({
        "pinned": t.pinned,
        "archived": t.archived,
        "unread": t.unread,
        "snoozedUntil": t.snoozed_until_ms.filter(|_| is_snoozed(t, now_ms)).unwrap_or(0),
        "turns": t.turns,
        "forkOf": t.forked_from.as_ref().map(|f| json!({ "id": f.thread_id, "title": f.title, "turn": f.turn }))
            .unwrap_or_else(|| json!({})),
        "found": t.found,
        "readonly": t.readonly.as_ref().map(word).unwrap_or_default(),
        "undo": t.undo.filter(|u| u.until_ms > now_ms).map(|u| json!({ "until": u.until_ms, "files": u.files }))
            .unwrap_or_else(|| json!({})),
        "limitResets": agent.and_then(|a| limit_resets(a, now_ms)).unwrap_or(0),
    })
}

/// When the agent's limit that holds it back resets: the reached window's,
/// else the one near its end; `None` while it reports none ahead.
pub(crate) fn limit_resets(agent: &api::AgentInfo, now_ms: u64) -> Option<u64> {
    let ahead = |state| {
        agent
            .limits
            .iter()
            .filter(|l| l.state == state)
            .filter_map(|l| l.resets_ms)
            .filter(|r| *r > now_ms)
            .min()
    };
    ahead(api::LimitState::Reached).or_else(|| ahead(api::LimitState::Warn))
}
