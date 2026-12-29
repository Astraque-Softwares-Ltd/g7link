// SPDX-License-Identifier: MPL-2.0
//! What the timeline gives back: rows, their kinds and their parts.

use serde::{Deserialize, Serialize};

use super::input::{CheckpointWhy, MarkKind, Phase, PlanState, QuestionState, Via};
use crate::diff::DiffDoc;
use crate::highlight::CodeLine;
use crate::label::{Summary, ToolLabel};
use crate::markdown::{Block, is_false, is_zero};

// ── Output ─────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// Stable while the row exists; clients diff by it. A turn's own rows
    /// are named by its number, or by its first item where the items don't
    /// say it (`f:3`, `f:i:<id>`): counting turns would name them anew each
    /// time earlier ones come in.
    pub key: String,
    #[serde(flatten)]
    pub kind: RowKind,
    pub turn: u32,
    /// 1 inside an open group or fold, more when nested.
    pub depth: u8,
    pub item_id: String,
    pub seq: u64,
    /// What may be done from the row: set on the `User` row that started a
    /// turn and on the last `Block` of a turn's final answer; all hidden
    /// elsewhere, and while the thread works or waits.
    #[serde(default, skip_serializing_if = "Acts::is_hidden")]
    pub acts: Acts,
}

impl std::fmt::Debug for Row {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Row")
            .field("key", &self.key)
            .field("kind", &self.kind)
            .field("turn", &self.turn)
            .field("depth", &self.depth)
            .field("acts", &self.acts)
            .finish_non_exhaustive()
    }
}

/// The actions of a message, each shown as its word says. A client shows
/// an action that is `On`, shows one with a reason disabled with that
/// reason, and leaves out a `Hidden` one. Copy is the client's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Acts {
    /// "Fork from here": your message and the final answer.
    #[serde(skip_serializing_if = "Act::is_hidden")]
    pub fork: Act,
    /// "Rewind to here", your message: on when the conversation or the
    /// files can go back to before it.
    #[serde(skip_serializing_if = "Act::is_hidden")]
    pub rewind: Act,
    /// "Edit from here", your message: a rewind of the conversation that
    /// puts the message back in the composer.
    #[serde(skip_serializing_if = "Act::is_hidden")]
    pub edit: Act,
    /// The files part of a rewind, your message: on when G7 Link on this
    /// PC can put the files back (the rewind dialog's choices).
    #[serde(skip_serializing_if = "Act::is_hidden")]
    pub restore: Act,
}

impl Acts {
    pub fn is_hidden(&self) -> bool {
        *self == Acts::default()
    }
}

/// One action of [`Acts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    #[default]
    Hidden,
    On,
    /// "%1 can only be forked from its latest message." (`%1` the agent.)
    LatestOnly,
    /// "No restore point for this turn."
    NoRestorePoint,
    /// "This isn't a git repository, so G7 can't undo file changes here."
    NotGit,
}

impl Act {
    pub fn is_hidden(&self) -> bool {
        *self == Act::Hidden
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RowKind {
    User {
        text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        from: String,
        #[serde(default, skip_serializing_if = "is_false")]
        deny_of: bool,
        /// Sent while the agent worked: taken in (`steer`) or sent after
        /// (`queue`).
        #[serde(default, skip_serializing_if = "Via::is_turn")]
        via: Via,
    },
    /// One Markdown block of an answer, a message or an opened thought.
    Block {
        block: Block,
        index: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        last: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase: Option<Phase>,
    },
    Tool {
        label: ToolLabel,
        status: RowStatus,
        #[serde(default, skip_serializing_if = "is_false")]
        has_detail: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        has_output: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
        /// Edits: lines added and removed.
        #[serde(default, skip_serializing_if = "is_zero")]
        adds: u32,
        #[serde(default, skip_serializing_if = "is_zero")]
        dels: u32,
        /// How long it ran, once it ended; 0 before.
        #[serde(default, skip_serializing_if = "is_zero")]
        ms: u64,
    },
    /// Under an open tool, or a file of an open `Changes` row.
    Detail { of: DetailOf },
    Group {
        summary: Summary,
        count: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        failed: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    Thought {
        preview: String,
        count: u16,
        has_text: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    Fold {
        worked_ms: u64,
        hidden: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
        /// Its steps that were left out, by their `LeftOut::from`: read
        /// before it opens.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left: Vec<u64>,
    },
    /// Steps that were left out, where they belong: in a turn that hasn't
    /// folded, in an open fold, or under a changed file they edited (key
    /// `l:<from>`, and `:<index>` under a file). The row's `seq` is the last
    /// one's. Opening it reads the newest of them.
    #[serde(rename = "left_out")]
    LeftOut { from: u64, steps: u32 },
    /// What a turn changed: `files` named (at most `MAX_CHANGED_FILES`)
    /// and `more` not, with the lines added and removed over all of them.
    /// `recorded`: from the turn's restore point, in the host's order, and
    /// it opens the diff (`turn.files`); else (no git, a turn from before
    /// restore points, no word from the host) from the turn's edit tools,
    /// by path, and a file opens the edits under it (the row's key and
    /// `:<index>`).
    Changes {
        files: Vec<FileStat>,
        adds: u32,
        dels: u32,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        recorded: bool,
        /// Steps left out that changed some of them, by their
        /// `LeftOut::from`: read before a file opens.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left: Vec<u64>,
    },
    /// One line in place of, or under, a turn's `Changes`.
    #[serde(rename = "changes_note")]
    ChangesNote {
        note: NoteKind,
        /// With `Missing`, when the host gave one; never `Before`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<CheckpointWhy>,
        /// With `Unrecorded`: how many files.
        #[serde(default, skip_serializing_if = "is_zero")]
        count: u32,
    },
    Mark {
        #[serde(rename = "mark_kind")]
        kind: MarkKind,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        by: String,
    },
    Notice {
        text: String,
        /// Which notice, when it is one a client acts on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<NoticeKind>,
    },
    /// The head of a plan's card; `shown` of its blocks follow as `Block`
    /// rows (`index` 0 up), and `more` are left out until it is opened
    /// (key `p:<item id>`): a long plan shows its first
    /// `PLAN_FOLD_LINES` lines, a replaced one only this row.
    Plan {
        state: PlanState,
        #[serde(default, skip_serializing_if = "is_zero")]
        shown: u16,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u16,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    /// The agent's questions, one line; opened (key `q:<item id>`), the
    /// answers follow as `Block` rows when the item has them.
    Question {
        state: QuestionState,
        #[serde(default, skip_serializing_if = "is_zero")]
        count: u8,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        by: String,
        #[serde(default, skip_serializing_if = "is_false")]
        has_text: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    Live {
        label: LiveLabel,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        thought: String,
        since_ms: u64,
    },
}

impl RowKind {
    /// The kind's name, as in the JSON and the desktop model's `kind` role.
    pub fn name(&self) -> &'static str {
        match self {
            RowKind::User { .. } => "user",
            RowKind::Block { .. } => "block",
            RowKind::Tool { .. } => "tool",
            RowKind::Detail { .. } => "detail",
            RowKind::Group { .. } => "group",
            RowKind::Thought { .. } => "thought",
            RowKind::Fold { .. } => "fold",
            RowKind::LeftOut { .. } => "left_out",
            RowKind::Changes { .. } => "changes",
            RowKind::ChangesNote { .. } => "changes_note",
            RowKind::Mark { .. } => "mark",
            RowKind::Notice { .. } => "notice",
            RowKind::Plan { .. } => "plan",
            RowKind::Question { .. } => "question",
            RowKind::Live { .. } => "live",
        }
    }
}

impl std::fmt::Debug for RowKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowStatus {
    Running,
    /// Waiting for the user's answer (a `Waiting` or `Held` mark).
    Asking,
    Ok,
    Failed,
    Denied,
    /// Still running when its turn ended.
    Stopped,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum DetailOf {
    /// The whole command, with its shell colours (`lines`, empty when it is
    /// over a bound of `highlight`).
    Command {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lines: Vec<CodeLine>,
    },
    /// An edit's diff. Under a `Changes` file: `edit` of `edits` (1-based);
    /// both 0 under a tool.
    Diff {
        doc: DiffDoc,
        #[serde(default, skip_serializing_if = "is_zero")]
        edit: u16,
        #[serde(default, skip_serializing_if = "is_zero")]
        edits: u16,
    },
    /// The output's tail; `cut` when the host dropped its start. `lines`
    /// marks what reports an error, a warning or a pass and splits places
    /// (`output_lines`); empty when nothing is marked.
    Output {
        text: String,
        #[serde(default, skip_serializing_if = "is_false")]
        cut: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lines: Vec<CodeLine>,
    },
}

impl std::fmt::Debug for DetailOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DetailOf::Command { lines, .. } => {
                f.debug_struct("Command").field("lines", &lines.len()).finish()
            }
            DetailOf::Diff { doc, edit, edits } => {
                f.debug_struct("Diff").field("doc", doc).field("edit", edit).field("edits", edits).finish()
            }
            DetailOf::Output { cut, lines, .. } => f
                .debug_struct("Output")
                .field("cut", cut)
                .field("lines", &lines.len())
                .finish_non_exhaustive(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileStat {
    pub path: String,
    pub adds: u32,
    pub dels: u32,
    /// Its key, the row's and `:<index>`, is open: its edits follow the row.
    #[serde(default, skip_serializing_if = "is_false")]
    pub open: bool,
}

impl std::fmt::Debug for FileStat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileStat")
            .field("adds", &self.adds)
            .field("dels", &self.dels)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

/// A notice the host marked (`Item.notice`); the client words the row from
/// its text as before, and puts Undo on a rewind's while the thread can
/// undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// "Rewound to here".
    Rewound,
    /// "Rewound to here" after Edit from here: the message went back to the
    /// composer.
    EditFromHere,
    /// Files only: "Restored the files to before this message. …"
    FilesRestored,
    /// "Forked from here. …"
    Forked,
}

/// What a `ChangesNote` row says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    /// "Recording changes…": the restore point is still being made, a
    /// second (`RECORDING_AFTER_MS`) after the turn ended.
    Recording,
    /// "Changes weren't recorded for this turn." and the reason of `why`.
    Missing,
    /// "This restore point is no longer kept."
    Expired,
    /// "%n files weren't recorded (too large)." under a recorded turn's
    /// `Changes`, or alone when nothing else changed.
    Unrecorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveLabel {
    Starting,
    Thinking,
}
