// SPDX-License-Identifier: MPL-2.0
//! What a client gives the timeline: items, requests, the thread's state and its turns.

use serde::{Deserialize, Serialize};

use super::rows::NoticeKind;
use super::shorten::LeftOut;

// ── Input ──────────────────────────────────────────────────────────────────

/// What the timeline needs of an item; each client builds it from its own.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ItemIn<'a> {
    pub seq: u64,
    pub id: &'a str,
    pub kind: ItemKind,
    pub ts_ms: u64,
    pub end_ms: Option<u64>,
    pub rev: u32,
    pub text: &'a str,
    /// Its text is still arriving.
    pub streaming: bool,
    /// 1-based; 0 for items stored before turns were recorded.
    pub turn: u32,
    /// The tool item this was produced inside (a sub-agent's work).
    pub group: Option<&'a str>,
    pub phase: Option<Phase>,
    /// A user item: the phone's name; empty for this PC.
    pub from: &'a str,
    /// A user item: the tool item this message denied.
    pub deny_of: Option<&'a str>,
    pub tool: Option<ToolIn<'a>>,
    /// The host cut the item's text or output.
    pub truncated: bool,
    /// A user item: how it reached the agent.
    pub via: Via,
    /// A plan item: where it stands; `None` reads as proposed.
    pub plan_state: Option<PlanState>,
    /// A question item: what the client knows of it; `None` reads as asked,
    /// with no count. A mark on the item overrides its state (see
    /// [`QuestionIn`]).
    pub question: Option<QuestionIn<'a>>,
    /// A notice item: which notice, for those a client acts on (Undo goes
    /// on a rewind's); `None` for the rest, and on other kinds.
    pub notice: Option<NoticeKind>,
}

impl std::fmt::Debug for ItemIn<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItemIn")
            .field("seq", &self.seq)
            .field("kind", &self.kind)
            .field("rev", &self.rev)
            .field("turn", &self.turn)
            .field("streaming", &self.streaming)
            .field("tool", &self.tool)
            .field("via", &self.via)
            .field("plan_state", &self.plan_state)
            .field("question", &self.question)
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    User,
    Assistant,
    Tool,
    Notice,
    Reasoning,
    /// A plan the agent proposed in plan mode; its text is the plan.
    Plan,
    /// Questions the agent asked; its text, when any, is the answers.
    Question,
}

/// How a user item reached the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// It started a turn.
    #[default]
    Turn,
    /// Sent while the agent worked, and taken into the running turn.
    Steer,
    /// Sent while the agent worked, and sent when the turn ended.
    Queue,
}

impl Via {
    pub fn is_turn(&self) -> bool {
        matches!(self, Via::Turn)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanState {
    #[default]
    Proposed,
    Implemented,
    /// A newer plan of the thread took its place.
    Replaced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionState {
    /// Waiting for the user.
    #[default]
    Asked,
    Answered,
    /// The user chose not to answer.
    Dismissed,
    /// It ended unanswered: it lapsed, or the turn ended or was stopped.
    Expired,
}

/// A question item as the client knows it from the item and the question's
/// events. A mark on the item, when there is one, decides the state
/// instead: `Waiting` and `Held` → asked, `Allowed` → answered by the mark's
/// `by`, `Denied` → dismissed, `Expired` and `Cancelled` → expired. A
/// question still asked when its turn has ended reads as expired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct QuestionIn<'a> {
    pub state: QuestionState,
    /// How many questions it asked, 1 to 4; 0 when not known (a secret
    /// question on a phone).
    pub count: u8,
    /// Who answered: a phone's name; empty for this device.
    pub by: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Interim,
    Final,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ToolIn<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub class: ToolClass,
    /// The command, or a diff.
    pub detail: &'a str,
    /// The file an edit or read is about; may be empty.
    pub path: &'a str,
    pub status: ToolStatus,
    /// The tail of the output.
    pub output: &'a str,
    /// The host allowed it from the thread's "Always allow" rule: a `Rule`
    /// mark unless `Ctx.marks` names the tool.
    pub by_rule: bool,
    /// The agent's own reviewer approved it without asking anyone (Codex's
    /// "Approve for me", Claude's Auto): a `Reviewed` mark unless `Ctx.marks`
    /// names the tool or a rule allowed it. It shows while the step does,
    /// and never ends a run of steps.
    pub reviewed: bool,
}

impl std::fmt::Debug for ToolIn<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolIn")
            .field("class", &self.class)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolClass {
    Command,
    Edit,
    Read,
    Search,
    Web,
    Mcp,
    Agent,
    Tasks,
    #[default]
    Other,
    /// Writing the plan file in plan mode: no row (the plan item shows it).
    Plan,
}

/// The tool search an agent runs to find its tools: no row, not counted.
const TOOL_SEARCH: &str = "ToolSearch";

/// Whether a tool item makes a line of its own: not a task list, not the
/// plan file, not a tool search.
pub(crate) fn is_shown_tool(tool: &ToolIn<'_>) -> bool {
    match tool.class {
        ToolClass::Tasks | ToolClass::Plan => false,
        ToolClass::Other => tool.name != TOOL_SEARCH,
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolStatus {
    Running,
    Ok,
    Error,
    Denied,
}

/// A request, at its tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub item_id: String,
    pub kind: MarkKind,
    /// Who answered: a phone's name; empty for this device.
    #[serde(default)]
    pub by: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    Waiting,
    /// Waiting, and the typing guard holds it.
    Held,
    Allowed,
    Denied,
    Expired,
    Cancelled,
    /// Allowed by an "Always allow" rule of the thread.
    Rule,
    /// Approved by the agent's own reviewer ([`ToolIn::reviewed`]).
    Reviewed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadState {
    Working,
    Waiting,
    Done,
    Failed,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ctx<'a> {
    pub state: ThreadState,
    pub state_since_ms: u64,
    pub now_ms: u64,
    pub marks: &'a [Mark],
    /// Keys of the rows the user opened.
    pub open: &'a [String],
    /// The host's turns (`thread.turns`), in any order; empty for a host
    /// without them. A turn missing here shows its changes from its tool
    /// items, as before, and offers no actions.
    pub turns: &'a [TurnIn<'a>],
    /// Steps that were left out of the items (`shorten`, `trim`), as they
    /// said it then: those read since are both here and among the items,
    /// the newest of each run first.
    pub left_out: &'a [LeftOut],
}

/// What the timeline needs of a turn: `TurnInfo` as the host sends it, and
/// the start of its `turn.files` once the client has read them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TurnIn<'a> {
    /// The turn's number, as the items carry it.
    pub turn: u32,
    pub checkpoint: Checkpoint,
    /// Why a `Missing` restore point is missing, when the host says.
    pub why: Option<CheckpointWhy>,
    /// When the turn ended; `None` while it runs.
    pub ended_ms: Option<u64>,
    /// Files the restore point recorded as changed, lines added and removed.
    pub files: u32,
    pub adds: u32,
    pub dels: u32,
    /// Files left out of the restore point (too large).
    pub skipped: u32,
    /// The first files of `turn.files` in the host's order; may be empty
    /// (not read yet). `Unrecorded` ones are passed over.
    pub paths: &'a [TurnFileIn<'a>],
    /// The host's verdicts for the turn.
    pub can_fork: bool,
    pub can_rewind: bool,
    pub can_restore: bool,
}

/// A file of `turn.files`.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TurnFileIn<'a> {
    pub path: &'a str,
    pub status: TurnFileStatus,
    pub adds: u32,
    pub dels: u32,
}

impl std::fmt::Debug for TurnFileIn<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurnFileIn")
            .field("status", &self.status)
            .field("adds", &self.adds)
            .field("dels", &self.dels)
            .finish_non_exhaustive()
    }
}

/// A turn's restore point (`TurnInfo.checkpoint`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checkpoint {
    /// Being made.
    Pending,
    Ready,
    /// Not made; `TurnIn.why` says why.
    Missing,
    /// The folder is not in a git work tree (the word is `none`).
    #[serde(rename = "none")]
    NotGit,
    /// Made, and since pruned.
    Expired,
}

/// Why a restore point is missing (`TurnInfo.why`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckpointWhy {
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
    /// It ran before G7 kept restore points (an older thread, one brought
    /// in, a fork's copied turns): no note; its Changes come from its edit
    /// tools, as for a folder without git.
    Before,
}

/// A file's change in a restore point (`TurnFile.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnFileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// Its type changed (a file became a link, say).
    Type,
    /// Left out of the restore point: too large.
    Unrecorded,
}
