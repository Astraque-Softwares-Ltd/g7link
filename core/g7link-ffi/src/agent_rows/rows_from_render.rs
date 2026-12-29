// SPDX-License-Identifier: MPL-2.0
//! Rows and their parts, from and to the render crate.

use g7_agents_render as render;

use super::rows::{
    AgentActs, AgentChangesNote, AgentClause, AgentDetailOf, AgentFileStat, AgentLiveLabel, AgentMarkKind,
    AgentQuestionState, AgentRow, AgentRowKind, AgentRowStatus, AgentSummary, AgentToolLabel,
};
use super::signed_ms;
use crate::{
    AgentItemKind, AgentItemPhase, AgentNotice, AgentPlanState, AgentThreadState, AgentToolClass,
    AgentToolStatus, AgentVia,
};

// ---- The timeline ----

impl From<render::Row> for AgentRow {
    fn from(row: render::Row) -> Self {
        AgentRow {
            key: row.key,
            kind: row.kind.into(),
            turn: row.turn,
            depth: row.depth,
            item_id: row.item_id,
            seq: row.seq,
            acts: AgentActs::of(row.acts),
        }
    }
}

impl From<render::RowKind> for AgentRowKind {
    fn from(kind: render::RowKind) -> Self {
        use render::RowKind as K;
        match kind {
            K::User { text, from, deny_of, via } => Self::User {
                text,
                from,
                deny_of,
                via: match via {
                    render::Via::Turn => None,
                    render::Via::Steer => Some(AgentVia::Steer),
                    render::Via::Queue => Some(AgentVia::Queue),
                },
            },
            K::Block { block, index, last, phase } => {
                Self::Block { block: block.into(), index, last, phase: phase.map(Into::into) }
            }
            K::Tool { label, status, has_detail, has_output, open, adds, dels, ms } => Self::Tool {
                label: label.into(),
                status: status.into(),
                has_detail,
                has_output,
                open,
                adds,
                dels,
                ms: signed_ms(ms),
            },
            K::Detail { of } => Self::Detail { of: of.into() },
            K::Group { summary, count, failed, open } => {
                Self::Group { summary: summary.into(), count, failed, open }
            }
            K::Thought { preview, count, has_text, open } => Self::Thought { preview, count, has_text, open },
            K::Fold { worked_ms, hidden, open, left } => {
                Self::Fold { worked_ms: signed_ms(worked_ms), hidden, open, left }
            }
            K::LeftOut { from, steps } => Self::LeftOut { from, steps },
            K::Changes { files, adds, dels, more, recorded, left } => Self::Changes {
                files: files
                    .into_iter()
                    .map(|f| AgentFileStat { path: f.path, adds: f.adds, dels: f.dels, open: f.open })
                    .collect(),
                adds,
                dels,
                more,
                recorded,
                left,
            },
            K::ChangesNote { note, why, count } => Self::ChangesNote {
                note: match note {
                    render::NoteKind::Recording => AgentChangesNote::Recording,
                    render::NoteKind::Missing => AgentChangesNote::Missing,
                    render::NoteKind::Expired => AgentChangesNote::Expired,
                    render::NoteKind::Unrecorded => AgentChangesNote::Unrecorded,
                },
                why: why.map(Into::into),
                count,
            },
            K::Mark { kind, by } => Self::Mark { kind: kind.into(), by },
            K::Notice { text, notice } => Self::Notice { text, notice: notice.map(Into::into) },
            K::Plan { state, shown, more, open } => Self::Plan { state: state.into(), shown, more, open },
            K::Question { state, count, by, has_text, open } => {
                Self::Question { state: state.into(), count, by, has_text, open }
            }
            K::Live { label, thought, since_ms } => Self::Live {
                label: match label {
                    render::LiveLabel::Starting => AgentLiveLabel::Starting,
                    render::LiveLabel::Thinking => AgentLiveLabel::Thinking,
                },
                thought,
                since_ms: signed_ms(since_ms),
            },
        }
    }
}

impl From<render::NoticeKind> for AgentNotice {
    fn from(kind: render::NoticeKind) -> Self {
        match kind {
            render::NoticeKind::Rewound => Self::Rewound,
            render::NoticeKind::EditFromHere => Self::EditFromHere,
            render::NoticeKind::FilesRestored => Self::FilesRestored,
            render::NoticeKind::Forked => Self::Forked,
        }
    }
}

impl From<AgentNotice> for render::NoticeKind {
    fn from(notice: AgentNotice) -> Self {
        match notice {
            AgentNotice::Rewound => Self::Rewound,
            AgentNotice::EditFromHere => Self::EditFromHere,
            AgentNotice::FilesRestored => Self::FilesRestored,
            AgentNotice::Forked => Self::Forked,
        }
    }
}

impl From<render::DetailOf> for AgentDetailOf {
    fn from(of: render::DetailOf) -> Self {
        match of {
            render::DetailOf::Command { text, lines } => {
                Self::Command { text, lines: lines.into_iter().map(Into::into).collect() }
            }
            render::DetailOf::Diff { doc, edit, edits } => Self::Diff { doc: doc.into(), edit, edits },
            render::DetailOf::Output { text, cut, lines } => {
                Self::Output { text, cut, lines: lines.into_iter().map(Into::into).collect() }
            }
        }
    }
}

impl From<render::RowStatus> for AgentRowStatus {
    fn from(status: render::RowStatus) -> Self {
        match status {
            render::RowStatus::Running => Self::Running,
            render::RowStatus::Asking => Self::Asking,
            render::RowStatus::Ok => Self::Ok,
            render::RowStatus::Failed => Self::Failed,
            render::RowStatus::Denied => Self::Denied,
            render::RowStatus::Stopped => Self::Stopped,
        }
    }
}

impl From<render::ToolLabel> for AgentToolLabel {
    fn from(label: render::ToolLabel) -> Self {
        AgentToolLabel {
            tool_class: label.class.into(),
            target: label.object,
            more: label.more,
            toks: label.toks.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<render::Summary> for AgentSummary {
    fn from(summary: render::Summary) -> Self {
        AgentSummary {
            first: summary.first.into(),
            second: summary.second.map(Into::into),
            others: summary.others,
        }
    }
}

impl From<render::Clause> for AgentClause {
    fn from(clause: render::Clause) -> Self {
        AgentClause { tool_class: clause.class.into(), count: clause.count }
    }
}

impl From<render::MarkKind> for AgentMarkKind {
    fn from(kind: render::MarkKind) -> Self {
        use render::MarkKind as M;
        match kind {
            M::Waiting => Self::Waiting,
            M::Held => Self::Held,
            M::Allowed => Self::Allowed,
            M::Denied => Self::Denied,
            M::Expired => Self::Expired,
            M::Cancelled => Self::Cancelled,
            M::Rule => Self::Rule,
            M::Reviewed => Self::Reviewed,
        }
    }
}

impl From<AgentMarkKind> for render::MarkKind {
    fn from(kind: AgentMarkKind) -> Self {
        use render::MarkKind as M;
        match kind {
            AgentMarkKind::Waiting => M::Waiting,
            AgentMarkKind::Held => M::Held,
            AgentMarkKind::Allowed => M::Allowed,
            AgentMarkKind::Denied => M::Denied,
            AgentMarkKind::Expired => M::Expired,
            AgentMarkKind::Cancelled => M::Cancelled,
            AgentMarkKind::Rule => M::Rule,
            AgentMarkKind::Reviewed => M::Reviewed,
        }
    }
}

impl From<render::Phase> for AgentItemPhase {
    fn from(phase: render::Phase) -> Self {
        match phase {
            render::Phase::Interim => Self::Interim,
            render::Phase::Final => Self::Final,
        }
    }
}

impl From<AgentItemPhase> for render::Phase {
    fn from(phase: AgentItemPhase) -> Self {
        match phase {
            AgentItemPhase::Interim => Self::Interim,
            AgentItemPhase::Final => Self::Final,
        }
    }
}

impl From<render::ToolClass> for AgentToolClass {
    fn from(class: render::ToolClass) -> Self {
        use render::ToolClass as C;
        match class {
            C::Command => Self::Command,
            C::Edit => Self::Edit,
            C::Read => Self::Read,
            C::Search => Self::Search,
            C::Web => Self::Web,
            C::Mcp => Self::Mcp,
            C::Agent => Self::Agent,
            C::Tasks => Self::Tasks,
            C::Other => Self::Other,
            C::Plan => Self::Plan,
        }
    }
}

impl From<AgentToolClass> for render::ToolClass {
    fn from(class: AgentToolClass) -> Self {
        use render::ToolClass as C;
        match class {
            AgentToolClass::Command => C::Command,
            AgentToolClass::Edit => C::Edit,
            AgentToolClass::Read => C::Read,
            AgentToolClass::Search => C::Search,
            AgentToolClass::Web => C::Web,
            AgentToolClass::Mcp => C::Mcp,
            AgentToolClass::Agent => C::Agent,
            AgentToolClass::Tasks => C::Tasks,
            AgentToolClass::Other => C::Other,
            AgentToolClass::Plan => C::Plan,
        }
    }
}

impl From<render::PlanState> for AgentPlanState {
    fn from(state: render::PlanState) -> Self {
        match state {
            render::PlanState::Proposed => Self::Proposed,
            render::PlanState::Implemented => Self::Implemented,
            render::PlanState::Replaced => Self::Replaced,
        }
    }
}

impl From<AgentPlanState> for render::PlanState {
    fn from(state: AgentPlanState) -> Self {
        match state {
            AgentPlanState::Proposed => Self::Proposed,
            AgentPlanState::Implemented => Self::Implemented,
            AgentPlanState::Replaced => Self::Replaced,
        }
    }
}

impl From<render::QuestionState> for AgentQuestionState {
    fn from(state: render::QuestionState) -> Self {
        match state {
            render::QuestionState::Asked => Self::Asked,
            render::QuestionState::Answered => Self::Answered,
            render::QuestionState::Dismissed => Self::Dismissed,
            render::QuestionState::Expired => Self::Expired,
        }
    }
}

pub(super) fn via(via: Option<AgentVia>) -> render::Via {
    match via {
        None => render::Via::Turn,
        Some(AgentVia::Steer) => render::Via::Steer,
        Some(AgentVia::Queue) => render::Via::Queue,
    }
}

pub(super) fn item_kind(kind: AgentItemKind) -> render::ItemKind {
    match kind {
        AgentItemKind::User => render::ItemKind::User,
        AgentItemKind::Assistant => render::ItemKind::Assistant,
        AgentItemKind::Tool => render::ItemKind::Tool,
        AgentItemKind::Notice => render::ItemKind::Notice,
        AgentItemKind::Reasoning => render::ItemKind::Reasoning,
        AgentItemKind::Plan => render::ItemKind::Plan,
        AgentItemKind::Question => render::ItemKind::Question,
    }
}

pub(super) fn tool_status(status: AgentToolStatus) -> render::ToolStatus {
    match status {
        AgentToolStatus::Running => render::ToolStatus::Running,
        AgentToolStatus::Ok => render::ToolStatus::Ok,
        AgentToolStatus::Error => render::ToolStatus::Error,
        AgentToolStatus::Denied => render::ToolStatus::Denied,
    }
}

pub(super) fn thread_state(state: AgentThreadState) -> render::ThreadState {
    match state {
        AgentThreadState::Working => render::ThreadState::Working,
        AgentThreadState::Waiting => render::ThreadState::Waiting,
        AgentThreadState::Done => render::ThreadState::Done,
        AgentThreadState::Failed => render::ThreadState::Failed,
        AgentThreadState::Interrupted => render::ThreadState::Interrupted,
    }
}

/// A stand-in for the revision the wire doesn't carry: it changes when an
/// item's text or detail is replaced by another of the same length, so the
/// timeline's cache (keyed by revision and length) never shows the old one.
/// Reads at most 256 bytes of the two, whatever their size.
pub(super) fn revision(text: &str, detail: &str) -> u32 {
    const EDGE: usize = 64;
    let mut hash: u32 = 0x811c_9dc5;
    for part in [text, detail] {
        let bytes = part.as_bytes();
        let head = &bytes[..bytes.len().min(EDGE)];
        let tail = &bytes[bytes.len().saturating_sub(EDGE)..];
        for &b in head.iter().chain(tail) {
            hash = (hash ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
        hash = (hash ^ 0xff).wrapping_mul(0x0100_0193);
    }
    hash
}
