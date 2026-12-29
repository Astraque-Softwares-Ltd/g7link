// SPDX-License-Identifier: MPL-2.0
//! The timeline object: items in, rows out.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use g7_agents_render as render;

use super::left_out::{AgentLeftOut, render_left};
use super::rows::{AgentCheckpointWhy, AgentMark, AgentMarkKind, AgentRow, AgentStreaming};
use super::rows_from_render::{item_kind, revision, thread_state, tool_status, via};
use super::unix_ms;
use crate::{
    AgentCheckpoint, AgentFileStatus, AgentItem, AgentItemKind, AgentQuestionOutcome, AgentThreadState,
    AgentTurn, AgentTurnFile, AgentTurnPaths,
};

/// One thread's rows, with the parsed answers kept between calls so a
/// finished answer isn't read again. One per open thread; drop it when the
/// thread closes.
#[derive(uniffi::Object)]
pub struct AgentTimeline {
    timeline: Mutex<render::Timeline>,
}

impl std::fmt::Debug for AgentTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTimeline").finish_non_exhaustive()
    }
}

#[uniffi::export]
impl AgentTimeline {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { timeline: Mutex::new(render::Timeline::new()) })
    }

    /// The thread's rows, top to bottom. Never call it on the main thread:
    /// a long thread takes a while.
    ///
    /// `items`: the thread's items as read and updated. `streaming`: item
    /// ids whose text is still arriving, with the text so far (it wins over
    /// the item's own text; an entry whose item hasn't come yet is shown
    /// after the item before it). `state` and `state_since_ms`: the thread's
    /// state and since when (`AgentThread.since_ms`). `marks`: the requests
    /// at their steps; a step with `by_rule` gets the `Rule` mark by itself,
    /// in place of an `Allowed` passed for it. A `Question` item's state is
    /// its `question`'s; a mark on it wins (`Waiting` asked, `Allowed`
    /// answered by `by`, `Denied` dismissed, `Expired` not answered). `open`:
    /// the keys of the rows the user opened. `turns`: the thread's turns
    /// (`agent_turns`, `Event.AgentTurn`), for each turn's `Changes` and the
    /// messages' `acts`; empty from a PC without them. `turn_files`: the
    /// first files of the turns whose `agent_diff_files` were read.
    /// `left_out`: the steps `items` doesn't have (`AgentPage.left_out`).
    #[allow(clippy::too_many_arguments)]
    #[uniffi::method(default(turns = [], turn_files = [], left_out = []))]
    pub fn rows(
        &self,
        items: Vec<AgentItem>,
        streaming: Vec<AgentStreaming>,
        state: AgentThreadState,
        state_since_ms: i64,
        now_ms: i64,
        marks: Vec<AgentMark>,
        open: Vec<String>,
        turns: Vec<AgentTurn>,
        turn_files: Vec<AgentTurnPaths>,
        left_out: Vec<AgentLeftOut>,
    ) -> Vec<AgentRow> {
        let left_out = render_left(&left_out);
        let inputs = inputs(&items, &streaming);
        let marks = marks_for(&items, marks);
        let paths: Vec<(u32, Vec<render::TurnFileIn<'_>>)> =
            turn_files.iter().map(|t| (t.turn, t.files.iter().map(turn_file_in).collect())).collect();
        let turns: Vec<render::TurnIn<'_>> = turns.iter().map(|t| turn_in(t, &paths)).collect();
        let ctx = render::Ctx {
            state: thread_state(state),
            state_since_ms: unix_ms(state_since_ms),
            now_ms: unix_ms(now_ms),
            marks: &marks,
            open: &open,
            turns: &turns,
            left_out: &left_out,
        };
        let rows = self.timeline.lock().unwrap_or_else(|e| e.into_inner()).rows(&inputs, &ctx);
        rows.into_iter().map(Into::into).collect()
    }
}

/// A turn as the timeline takes it. A phone never puts files back, so
/// `can_restore` is never set here; a restore point in a word this build
/// doesn't know reads as missing.
fn turn_in<'a>(t: &AgentTurn, paths: &'a [(u32, Vec<render::TurnFileIn<'a>>)]) -> render::TurnIn<'a> {
    render::TurnIn {
        turn: t.turn,
        checkpoint: match t.checkpoint {
            Some(AgentCheckpoint::Pending) => render::Checkpoint::Pending,
            Some(AgentCheckpoint::Ready) => render::Checkpoint::Ready,
            Some(AgentCheckpoint::NotGit) => render::Checkpoint::NotGit,
            Some(AgentCheckpoint::Expired) => render::Checkpoint::Expired,
            Some(AgentCheckpoint::Missing) | None => render::Checkpoint::Missing,
        },
        why: t.why.map(|why| match why {
            AgentCheckpointWhy::Busy => render::CheckpointWhy::Busy,
            AgentCheckpointWhy::Slow => render::CheckpointWhy::Slow,
            AgentCheckpointWhy::Large => render::CheckpointWhy::Large,
            AgentCheckpointWhy::Refused => render::CheckpointWhy::Refused,
            AgentCheckpointWhy::Off => render::CheckpointWhy::Off,
            AgentCheckpointWhy::Before => render::CheckpointWhy::Before,
        }),
        ended_ms: t.ended_ms.map(unix_ms),
        files: t.files,
        adds: t.adds,
        dels: t.dels,
        skipped: t.skipped,
        paths: paths.iter().find(|(turn, _)| *turn == t.turn).map_or(&[][..], |(_, files)| files.as_slice()),
        can_fork: t.can_fork,
        can_rewind: t.can_rewind,
        can_restore: false,
    }
}

fn turn_file_in(f: &AgentTurnFile) -> render::TurnFileIn<'_> {
    render::TurnFileIn {
        path: &f.path,
        status: match f.status {
            Some(AgentFileStatus::Added) => render::TurnFileStatus::Added,
            Some(AgentFileStatus::Deleted) => render::TurnFileStatus::Deleted,
            Some(AgentFileStatus::Renamed) => render::TurnFileStatus::Renamed,
            Some(AgentFileStatus::TypeChanged) => render::TurnFileStatus::Type,
            Some(AgentFileStatus::Unrecorded) => render::TurnFileStatus::Unrecorded,
            Some(AgentFileStatus::Modified) | None => render::TurnFileStatus::Modified,
        },
        adds: f.adds,
        dels: f.dels,
    }
}

/// `marks` for the timeline. A step the PC's rule allowed shows the `Rule`
/// mark, which says more than "Allowed on <device>": an `Allowed` mark for
/// it is left out so the timeline gives it that one.
fn marks_for(items: &[AgentItem], marks: Vec<AgentMark>) -> Vec<render::Mark> {
    let by_rule =
        |id: &str| items.iter().any(|item| item.id == id && item.tool.as_ref().is_some_and(|t| t.by_rule));
    marks
        .into_iter()
        .filter(|m| !(m.kind == AgentMarkKind::Allowed && by_rule(&m.item_id)))
        .map(|m| render::Mark { item_id: m.item_id, kind: m.kind.into(), by: m.by })
        .collect()
}

/// What a `Question` item says of itself, so a thread opened again reads as
/// it ended: its `question` (the host's count and outcome), or, from a PC
/// that doesn't send it, answered when it has the answers as text. A mark
/// on the item wins over either.
fn question_in<'a>(item: &'a AgentItem, text: &str) -> Option<render::QuestionIn<'a>> {
    if item.kind != AgentItemKind::Question {
        return None;
    }
    let Some(q) = &item.question else {
        return (!text.trim().is_empty()).then_some(render::QuestionIn {
            state: render::QuestionState::Answered,
            count: 0,
            by: "",
        });
    };
    let state = match q.outcome {
        None => render::QuestionState::Asked,
        Some(AgentQuestionOutcome::Answered) => render::QuestionState::Answered,
        Some(AgentQuestionOutcome::Dismissed) => render::QuestionState::Dismissed,
        Some(AgentQuestionOutcome::Expired | AgentQuestionOutcome::Cancelled) => {
            render::QuestionState::Expired
        }
    };
    Some(render::QuestionIn { state, count: q.count, by: q.by_name.as_deref().unwrap_or("") })
}

/// The timeline's view of `items` and the text still arriving, in `seq` order.
pub(super) fn inputs<'a>(items: &'a [AgentItem], streaming: &'a [AgentStreaming]) -> Vec<render::ItemIn<'a>> {
    let live: HashMap<&str, &AgentStreaming> = streaming.iter().map(|s| (s.item_id.as_str(), s)).collect();
    let mut inputs: Vec<render::ItemIn<'a>> = items
        .iter()
        .map(|item| {
            let arriving = live.get(item.id.as_str()).copied();
            let text = arriving.map_or(item.text.as_deref().unwrap_or(""), |s| s.text.as_str());
            let tool = item.tool.as_ref().map(|t| render::ToolIn {
                name: &t.name,
                title: &t.title,
                class: t.tool_class.map_or(render::ToolClass::Other, Into::into),
                detail: t.detail.as_deref().unwrap_or(""),
                path: t.path.as_deref().unwrap_or(""),
                status: tool_status(t.status),
                output: t.output.as_deref().unwrap_or(""),
                by_rule: t.by_rule,
                reviewed: t.review.as_ref().is_some_and(crate::AgentToolReview::approved),
            });
            render::ItemIn {
                seq: item.seq,
                id: &item.id,
                kind: item_kind(item.kind),
                ts_ms: unix_ms(item.when_ms),
                end_ms: item.end_ms.map(unix_ms),
                rev: revision(text, tool.as_ref().map_or("", |t| t.detail)),
                text,
                streaming: arriving.is_some(),
                turn: item.turn,
                group: item.group.as_deref(),
                phase: item.phase.map(Into::into),
                from: "",
                deny_of: item.deny_of.as_deref(),
                tool,
                truncated: item.truncated,
                via: via(item.via),
                plan_state: item.plan_state.map(Into::into),
                question: question_in(item, text),
                notice: item.notice.map(Into::into),
            }
        })
        .collect();
    inputs.sort_by_key(|input| input.seq);
    for s in streaming {
        if items.iter().any(|item| item.id == s.item_id) {
            continue;
        }
        let (ts_ms, turn, group) = inputs
            .iter()
            .rev()
            .find(|input| input.seq < s.seq)
            .map_or((0, 0, None), |before| (before.ts_ms, before.turn, before.group));
        inputs.push(render::ItemIn {
            seq: s.seq,
            id: &s.item_id,
            kind: item_kind(s.kind),
            ts_ms,
            end_ms: None,
            rev: revision(&s.text, ""),
            text: &s.text,
            streaming: true,
            turn,
            group,
            phase: None,
            from: "",
            deny_of: None,
            tool: None,
            truncated: false,
            via: render::Via::Turn,
            plan_state: None,
            question: None,
            notice: None,
        });
    }
    inputs.sort_by_key(|input| input.seq);
    inputs
}
