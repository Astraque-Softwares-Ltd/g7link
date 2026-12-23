// SPDX-License-Identifier: GPL-3.0-or-later
//! What phones get of turns, files, hits and rewinds.

use g7_agents::api::{
    self, RewindPlan, SessionsScanResult, ThreadInfo, ThreadsSearchResult, TurnFilesResult, TurnInfo,
};
use g7link_core::{
    AgentForkedFrom, AgentFound, AgentFoundList, AgentHit, AgentHits, AgentRewindPlan, AgentThread,
    AgentTurn, AgentTurnFile, AgentTurnFiles, AgentUndo, TurnRange as WireRange,
};

use crate::agents::word;

// ---- What phones get ----

/// A turn as a phone sees it: never whether its files can be put back.
pub(crate) fn wire_turn(t: &TurnInfo) -> AgentTurn {
    AgentTurn {
        turn: t.turn,
        prompt_seq: t.prompt_seq,
        last_seq: t.last_seq,
        started_ms: t.started_ms,
        ended_ms: t.ended_ms,
        ended: t.ended.as_ref().map(word),
        checkpoint: Some(word(&t.checkpoint)),
        why: t.why.as_ref().map(word),
        files: t.files,
        adds: t.adds,
        dels: t.dels,
        more_files: t.more_files,
        skipped: t.skipped,
        can_fork: t.can_fork,
        can_rewind: t.can_rewind,
    }
}

pub(crate) fn api_range(range: WireRange) -> api::TurnRange {
    match range {
        WireRange::Turn(turn) => api::TurnRange::One(turn),
        WireRange::Span { from, to } => api::TurnRange::Span { from, to },
    }
}

/// A turn's files as a phone sees them: relative to the folder, as the host gives them.
pub(crate) fn wire_files(r: TurnFilesResult) -> AgentTurnFiles {
    AgentTurnFiles {
        files: r
            .files
            .into_iter()
            .map(|f| AgentTurnFile {
                status: Some(word(&f.status)),
                path: f.path,
                from: f.from,
                adds: f.adds,
                dels: f.dels,
                binary: f.binary,
            })
            .collect(),
        more: r.more,
        adds: r.adds,
        dels: r.dels,
    }
}

pub(crate) fn wire_hits(r: ThreadsSearchResult) -> AgentHits {
    AgentHits {
        hits: r
            .hits
            .into_iter()
            .map(|h| AgentHit {
                thread: h.thread_id,
                title: h.title,
                agent: h.agent.as_str().to_owned(),
                folder: h.folder_label,
                state: word(&h.state),
                archived: h.archived,
                seq: h.seq,
                kind: h.kind.as_ref().map(word),
                when: h.ts_ms,
                snippet: h.snippet,
                marks: h.marks,
                more_in_thread: h.more_in_thread,
            })
            .collect(),
        next: r.next,
        titles_only: r.titles_only,
    }
}

/// Sessions found here as a phone sees them: a folder's name, never a `cwd`.
pub(crate) fn wire_found(r: SessionsScanResult) -> AgentFoundList {
    AgentFoundList {
        found: r
            .found
            .into_iter()
            .map(|f| AgentFound {
                id: f.id,
                agent: f.agent.as_str().to_owned(),
                title: f.title,
                folder: f.folder_label,
                folder_id: f.folder_id,
                first_ms: f.first_ms,
                updated_ms: f.updated_ms,
                bytes: f.bytes,
                packed: f.packed,
                source: word(&f.source),
                open: f.open,
                thread: f.thread_id,
                damaged: f.damaged,
            })
            .collect(),
        next_ms: r.next_ms,
        total: r.total,
        scanning: r.scanning,
        partial: r.partial,
    }
}

/// A conversation rewind's plan as a phone sees it: what leaves the
/// thread, never a file. `None` when the conversation can't go back.
pub(crate) fn wire_plan(plan: &RewindPlan) -> Option<AgentRewindPlan> {
    let cut = plan.cut?;
    Some(AgentRewindPlan {
        token: plan.token.clone(),
        expires_ms: plan.expires_ms,
        turns: cut.turns,
        messages: cut.messages,
        blocked: plan.blocked.filter(|b| !b.blocks_files()).as_ref().map(word),
    })
}

/// What phase 3 adds to a thread as a phone sees it.
pub(crate) fn wire_thread_extras(info: &ThreadInfo, thread: &mut AgentThread) {
    thread.pinned = info.pinned;
    thread.archived = info.archived;
    thread.unread = info.unread;
    thread.snoozed_until_ms = info.snoozed_until_ms;
    thread.turns = info.turns;
    thread.forked_from = info.forked_from.as_ref().map(|f| AgentForkedFrom {
        thread: f.thread_id.clone(),
        turn: f.turn,
        title: f.title.clone(),
    });
    thread.found = info.found;
    thread.readonly = info.readonly.as_ref().map(word);
    thread.undo = info.undo.map(|u| AgentUndo { until_ms: u.until_ms, files: u.files });
}
