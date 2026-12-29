// SPDX-License-Identifier: MPL-2.0
//! The rows of an agent thread and what each carries.

use g7_agents_render as render;

use super::diff::AgentDiffDoc;
use super::markdown::{AgentBlock, AgentCodeLine, AgentTok};
use crate::{AgentItemKind, AgentItemPhase, AgentNotice, AgentPlanState, AgentToolClass, AgentVia};

// ---- Timeline ----

/// A request's state, shown under the step it's about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentMarkKind {
    /// "Waiting for you".
    Waiting,
    /// Waiting, held by the typing guard: "Waiting for you".
    Held,
    /// "Allowed on %1" (`by`), or "Allowed" when `by` is this device.
    Allowed,
    Denied,
    Expired,
    Cancelled,
    /// Allowed by the PC user's rule for the thread ("Allowed by your rule
    /// for this thread"): a step with `AgentTool.by_rule`, which `rows`
    /// marks by itself.
    Rule,
    /// Approved by the agent's own reviewer ("Approved by Codex's
    /// reviewer", the thread's agent named): a step whose `AgentTool.review`
    /// approved it, which `rows` marks by itself while the step shows.
    Reviewed,
}

/// A request at its tool item (`item_id`): `by` names the device that
/// answered it. Pass `Allowed` and `Denied` only for an answer given on
/// another device (the step's own line says the rest).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentMark {
    pub item_id: String,
    pub kind: AgentMarkKind,
    pub by: String,
}

quiet_debug!(AgentMark { kind });

/// Text still arriving for item `item_id` (`seq`): the text so far, from
/// `Event.AgentDelta`s. Its item may not have come yet.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentStreaming {
    pub item_id: String,
    pub seq: u64,
    pub kind: AgentItemKind,
    pub text: String,
}

quiet_debug!(AgentStreaming { seq, kind });

/// One row of a thread, top to bottom. `key` is stable while the row
/// exists: diff by it and use it as the list key.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentRow {
    pub key: String,
    pub kind: AgentRowKind,
    pub turn: u32,
    /// 1 inside an open fold, group or step.
    pub depth: u8,
    pub item_id: String,
    pub seq: u64,
    /// What may be done from the row (your message, a turn's final answer);
    /// null when nothing is offered.
    #[uniffi(default = None)]
    pub acts: Option<AgentActs>,
}

quiet_debug!(AgentRow { key, kind, turn, depth, seq, acts });

/// The actions of a message. Show an `On` one, show one with a reason
/// disabled with that reason, leave out a `Hidden` one. Copy is the app's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentActs {
    /// "Fork from here": your message and the final answer.
    pub fork: AgentAct,
    /// "Rewind to here": your message.
    pub rewind: AgentAct,
    /// "Edit from here": your message.
    pub edit: AgentAct,
    /// The files part of a rewind: on only where G7 Link on the PC can put
    /// files back; never on a phone.
    pub restore: AgentAct,
}

/// One action of [`AgentActs`], as a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentAct {
    Hidden,
    On,
    /// "%1 can only be forked from its latest message." (`%1` the agent.)
    LatestOnly,
    /// "No restore point for this turn."
    NoRestorePoint,
    /// "This isn't a git repository, so G7 can't undo file changes here."
    NotGit,
}

impl From<render::Act> for AgentAct {
    fn from(act: render::Act) -> Self {
        match act {
            render::Act::Hidden => Self::Hidden,
            render::Act::On => Self::On,
            render::Act::LatestOnly => Self::LatestOnly,
            render::Act::NoRestorePoint => Self::NoRestorePoint,
            render::Act::NotGit => Self::NotGit,
        }
    }
}

impl AgentActs {
    /// The row's actions; `None` when every one is hidden.
    pub(super) fn of(acts: render::Acts) -> Option<Self> {
        (!acts.is_hidden()).then(|| Self {
            fork: acts.fork.into(),
            rewind: acts.rewind.into(),
            edit: acts.edit.into(),
            restore: acts.restore.into(),
        })
    }
}

/// What a `ChangesNote` row says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentChangesNote {
    /// "Recording changes…".
    Recording,
    /// "Changes weren't recorded for this turn." and the reason of `why`.
    Missing,
    /// "This restore point is no longer kept."
    Expired,
    /// "%n files weren't recorded (too large)." (`count`).
    Unrecorded,
}

/// Why a turn's restore point is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentCheckpointWhy {
    /// "Git was busy."
    Busy,
    /// "It took too long."
    Slow,
    /// "Too many large new files."
    Large,
    /// "Git refused."
    Refused,
    /// "Restore points are off for this folder."
    Off,
    /// "It ran before G7 kept restore points."
    Before,
}

impl From<render::CheckpointWhy> for AgentCheckpointWhy {
    fn from(why: render::CheckpointWhy) -> Self {
        use render::CheckpointWhy as W;
        match why {
            W::Busy => Self::Busy,
            W::Slow => Self::Slow,
            W::Large => Self::Large,
            W::Refused => Self::Refused,
            W::Off => Self::Off,
            W::Before => Self::Before,
        }
    }
}

/// What a row shows. No sentences: the app words the labels.
#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AgentRowKind {
    /// Your message, or one from `from` (a phone's name; empty for the PC).
    /// `deny_of`: you denied a request with it ("You denied it and said").
    /// `via`: sent while the agent worked ("Sent while it worked").
    User { text: String, from: String, deny_of: bool, via: Option<AgentVia> },
    /// One Markdown block of an answer; `index` from 0, `last` for the
    /// message's last block (its "Copy message").
    Block { block: AgentBlock, index: u16, last: bool, phase: Option<AgentItemPhase> },
    /// A step. `adds` and `dels`: an edit's lines added and removed ("+a −d");
    /// `ms`: how long it ran once it ended, else 0 (shown from 1 s up).
    Tool {
        label: AgentToolLabel,
        status: AgentRowStatus,
        has_detail: bool,
        has_output: bool,
        open: bool,
        adds: u32,
        dels: u32,
        ms: i64,
    },
    /// Under an open tool row: its command, its edit or its output.
    Detail { of: AgentDetailOf },
    /// A run of steps in one line; `failed` when one of them failed or was denied.
    Group { summary: AgentSummary, count: u16, failed: bool, open: bool },
    /// What the agent thought: "Thought", "Thought %n times", or the preview.
    Thought { preview: String, count: u16, has_text: bool, open: bool },
    /// A finished turn's fold: "Worked for %1"; `hidden` rows behind it.
    /// `left`: steps of it that were left out (`AgentLeftOut.from`), to read
    /// as it opens.
    Fold {
        worked_ms: i64,
        hidden: u16,
        open: bool,
        #[uniffi(default = [])]
        left: Vec<u64>,
    },
    /// `steps` that were left out, where they go ("Show earlier steps").
    LeftOut { from: u64, steps: u32 },
    /// The files the turn changed: "%n files changed", +adds −dels.
    /// `recorded`: from the turn's restore point; it opens the turn's diff
    /// (`agent_diff_files`). Otherwise from its edits, and a file opens the
    /// edits under it; `left`, as a fold's: steps to read as a file opens.
    Changes {
        files: Vec<AgentFileStat>,
        adds: u32,
        dels: u32,
        more: u16,
        #[uniffi(default = false)]
        recorded: bool,
        #[uniffi(default = [])]
        left: Vec<u64>,
    },
    /// One line in place of, or under, a turn's `Changes`: `why` with
    /// `Missing` when the PC said, `count` with `Unrecorded`.
    ChangesNote { note: AgentChangesNote, why: Option<AgentCheckpointWhy>, count: u32 },
    /// A request's state under its step.
    Mark { kind: AgentMarkKind, by: String },
    /// A line the PC wrote; `notice` says which one when the app acts on it
    /// (Undo on `Rewound` and `EditFromHere` while the thread's `undo` is set).
    Notice {
        text: String,
        #[uniffi(default = None)]
        notice: Option<AgentNotice>,
    },
    /// The head of a plan's card ("Plan"); `shown` of its blocks follow as
    /// `Block` rows, and `more` are left out until it's opened (its key).
    /// A `Replaced` one shows this row only until opened.
    Plan { state: AgentPlanState, shown: u16, more: u16, open: bool },
    /// The agent's questions, one line: "Asked you a question" / "Asked you
    /// %n questions" (`count`, 0 when not known), "You answered", "Answered
    /// on %1" (`by`), "Not answered". Opened, the answers follow as `Block`
    /// rows when the item has them (`has_text`).
    Question { state: AgentQuestionState, count: u8, by: String, has_text: bool, open: bool },
    /// The working line, last: "Starting…" or "Thinking", with the thought
    /// so far when there is one, since `since_ms`.
    Live { label: AgentLiveLabel, thought: String, since_ms: i64 },
}

/// Names the row kind only.
impl std::fmt::Debug for AgentRowKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::User { .. } => "User",
            Self::Block { .. } => "Block",
            Self::Tool { .. } => "Tool",
            Self::Detail { .. } => "Detail",
            Self::Group { .. } => "Group",
            Self::Thought { .. } => "Thought",
            Self::Fold { .. } => "Fold",
            Self::LeftOut { .. } => "LeftOut",
            Self::Changes { .. } => "Changes",
            Self::ChangesNote { .. } => "ChangesNote",
            Self::Mark { .. } => "Mark",
            Self::Notice { .. } => "Notice",
            Self::Plan { .. } => "Plan",
            Self::Question { .. } => "Question",
            Self::Live { .. } => "Live",
        })
    }
}

/// Where a question stands, for its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentQuestionState {
    /// Waiting for the user.
    Asked,
    Answered,
    /// The user chose not to answer.
    Dismissed,
    /// It ended unanswered: it lapsed, or its turn ended.
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentRowStatus {
    Running,
    Ok,
    Failed,
    Denied,
    /// Was running when its turn ended.
    Stopped,
    /// Waits for an answer to its request: "Wants to run %1".
    Asking,
}

/// What an open tool row, or an open file of a `Changes` row, shows under it.
#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AgentDetailOf {
    /// The whole command; `lines`: its shell colours, empty when it's too
    /// long to colour (show `text` plain).
    Command {
        text: String,
        #[uniffi(default = [])]
        lines: Vec<AgentCodeLine>,
    },
    /// An edit. Under a `Changes` file: edit `edit` of `edits`, from 1 ("Edit
    /// %1 of %2" when `edits` > 1); both 0 under a tool row.
    Diff { doc: AgentDiffDoc, edit: u16, edits: u16 },
    /// The tail of what it printed; `cut`: the start was left out.
    /// `lines`: what reports an error, a warning or a pass, and places,
    /// marked; empty when nothing is (show `text` plain).
    Output {
        text: String,
        cut: bool,
        #[uniffi(default = [])]
        lines: Vec<AgentCodeLine>,
    },
}

impl std::fmt::Debug for AgentDetailOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Command { lines, .. } => {
                f.debug_struct("Command").field("lines", lines).finish_non_exhaustive()
            }
            Self::Diff { doc, edit, edits } => {
                f.debug_struct("Diff").field("doc", doc).field("edit", edit).field("edits", edits).finish()
            }
            Self::Output { cut, lines, .. } => {
                f.debug_struct("Output").field("cut", cut).field("lines", lines).finish_non_exhaustive()
            }
        }
    }
}

/// A step's label: its class and what it acted on ("Ran %1", "Edited %1"),
/// one line; `more` further files ("%1 and %n more").
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentToolLabel {
    pub tool_class: AgentToolClass,
    pub target: String,
    pub more: u16,
    /// Coloured runs over `target`, covering it exactly; empty for plain. A
    /// command as shell, a path as `Dir`, `File` and `Pos`, a search term as
    /// `String`, a web address's host as `File` and the rest as `Dir`.
    #[uniffi(default = [])]
    pub toks: Vec<AgentTok>,
}

quiet_debug!(AgentToolLabel { tool_class, more, toks });

/// A group's line: its first one or two clauses and how many other actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentSummary {
    pub first: AgentClause,
    pub second: Option<AgentClause>,
    pub others: u16,
}

/// "Ran %n commands", "Changed %n files", "Read %n files", "Searched %n
/// times", "Searched the web %n times", "Used %n tools" (`Other`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentClause {
    pub tool_class: AgentToolClass,
    pub count: u16,
}

/// A file the turn changed. Its key is `"c:<turn>:<index>"` (index from 0
/// in `files`); while that key is open, the row is followed by the turn's
/// edits to the file as `Detail` rows ("Edit %1 of %2").
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentFileStat {
    pub path: String,
    pub adds: u32,
    pub dels: u32,
    pub open: bool,
}

quiet_debug!(AgentFileStat { adds, dels, open });

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentLiveLabel {
    /// Nothing has come since your message: "Starting…".
    Starting,
    Thinking,
}
