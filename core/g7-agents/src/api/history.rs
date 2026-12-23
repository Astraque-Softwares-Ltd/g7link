// SPDX-License-Identifier: MPL-2.0
//! A thread's turns, what they changed, rewinding them, and searching threads.

use serde::{Deserialize, Serialize};

use super::fields::{is_false, lenient, lenient_or_default};
use super::{
    AgentId, By, Checkpoint, CheckpointWhy, FileStatus, ItemKind, Origin, RewindAction, RewindBlock, State,
    ThreadInfo, TurnEnd,
};

// ---- History and undo records (phase 3) ----

/// One turn of a thread (`thread.turns`, `thread.turn`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnInfo {
    /// 1-based per thread, never reused, also after a rewind.
    pub turn: u32,
    /// The user item that started it.
    pub prompt_seq: u64,
    /// Its last item, once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seq: Option<u64>,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub ended: Option<TurnEnd>,
    #[serde(default, deserialize_with = "lenient_or_default")]
    pub checkpoint: Checkpoint,
    /// With `checkpoint: missing`.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub why: Option<CheckpointWhy>,
    /// With `checkpoint: ready`: files changed, lines added and removed.
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    /// More than [`MAX_TURN_FILES`] files changed: `turn.files` lists the first.
    #[serde(default)]
    pub more_files: bool,
    /// Large files left out of its restore point.
    #[serde(default)]
    pub skipped: u32,
    /// The host's verdicts for this turn (the agent's abilities, a native
    /// mark, a restore point, the thread idle), so no client re-derives them.
    #[serde(default)]
    pub can_fork: bool,
    #[serde(default)]
    pub can_rewind: bool,
    /// Its files can be put back. Never true to a phone.
    #[serde(default)]
    pub can_restore: bool,
}

/// A file a turn (or a range of turns) changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFile {
    /// Relative to the thread's folder, `/` separators, at most [`MAX_DIFF_PATH`] bytes.
    pub path: String,
    #[serde(default, deserialize_with = "lenient_or_default")]
    pub status: FileStatus,
    /// Its earlier path (`renamed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    #[serde(default)]
    pub binary: bool,
}

/// One `threads.search` hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub thread_id: String,
    /// The thread's title, at most [`MAX_TITLE`] bytes.
    pub title: String,
    pub agent: AgentId,
    pub folder_label: String,
    pub state: State,
    #[serde(default)]
    pub archived: bool,
    /// The item that matched; 0: the thread's title.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ItemKind>,
    pub ts_ms: u64,
    /// At most [`MAX_SNIPPET_CHARS`] characters of the item's own text around the first match.
    pub snippet: String,
    /// The matches in `snippet` as (start, length) in UTF-16 units, at most [`MAX_SNIPPET_MARKS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<(u16, u16)>,
    /// Hits in the same thread left off this page.
    #[serde(default)]
    pub more_in_thread: u32,
}

/// What a rewind would do (`rewind.preview`). Nothing has changed yet.
/// `cut` is set when the conversation part can be done, `files` when the
/// files part can; `blocked` names why the other part can't
/// ([`RewindBlock::blocks_files`] says which part). When neither part can be
/// done the host answers an error instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPlan {
    /// 32 lowercase hex digits: used once, by the connection that asked.
    pub token: String,
    pub expires_ms: u64,
    pub thread_id: String,
    /// The thread goes back to before this turn.
    pub turn: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<RewindCut>,
    /// Never sent to a phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<RewindFiles>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub blocked: Option<RewindBlock>,
}

/// What leaves the thread when the conversation is rewound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindCut {
    pub turns: u32,
    pub messages: u32,
}

/// The files a rewind would put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindFiles {
    /// At most [`MAX_TURN_FILES`].
    pub change: Vec<RewindFile>,
    /// Paths left off `change`.
    #[serde(default)]
    pub more: u32,
    /// Paths changed after the agent's last turn: left alone unless `include_later`.
    #[serde(default)]
    pub later: u32,
    /// Large files that weren't recorded and aren't touched.
    #[serde(default)]
    pub skipped: u32,
    /// The branch moved since then: files are restored, the branch is not moved.
    #[serde(default)]
    pub head_moved: bool,
    /// The files as they were at the preview (a tree id, 40 hex digits):
    /// `rewind.apply` answers `CONFLICT` when they changed since.
    pub tree: String,
}

/// One path of a rewind plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindFile {
    /// Relative to the thread's folder, at most [`MAX_DIFF_PATH`] bytes.
    pub path: String,
    pub action: RewindAction,
    /// Changed after the agent's last turn.
    #[serde(default)]
    pub later: bool,
}

/// A file a rewind left as it was, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindLeft {
    pub path: String,
    /// At most [`MAX_LEFT_WHY`] bytes.
    pub why: String,
}

/// The size of what the host keeps (`store.info`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreInfo {
    pub threads: u32,
    pub archived: u32,
    pub items: u64,
    /// The thread database's size on disk.
    pub bytes: u64,
    /// Sessions found on this PC.
    pub found: u32,
    /// The restore points' size on disk.
    #[serde(default)]
    pub checkpoint_bytes: u64,
}

// ---- History and undo (phase 3): only to a host that offers `cap::HISTORY` or `cap::UNDO` ----

/// The turns a diff covers: one turn (its `pre` to its `post`), or a span
/// (the first's `pre` to the last's `post`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnRange {
    One(u32),
    Span { from: u32, to: u32 },
}

impl TurnRange {
    pub fn first(self) -> u32 {
        match self {
            Self::One(turn) => turn,
            Self::Span { from, .. } => from,
        }
    }

    pub fn last(self) -> u32 {
        match self {
            Self::One(turn) => turn,
            Self::Span { to, .. } => to,
        }
    }

    /// The range the three wire fields name: `turn` alone, or `from_turn`
    /// and `to_turn` with `0 < from <= to`. `None` for any other shape.
    pub fn of(turn: Option<u32>, from: Option<u32>, to: Option<u32>) -> Option<TurnRange> {
        match (turn, from, to) {
            (Some(turn), None, None) if turn > 0 => Some(Self::One(turn)),
            (None, Some(from), Some(to)) if 0 < from && from <= to => Some(Self::Span { from, to }),
            _ => None,
        }
    }

    /// The wire fields `(turn, from_turn, to_turn)`.
    fn fields(self) -> (Option<u32>, Option<u32>, Option<u32>) {
        match self {
            Self::One(turn) => (Some(turn), None, None),
            Self::Span { from, to } => (None, Some(from), Some(to)),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadTurnsParams {
    pub thread_id: String,
    /// Turns older than this one; absent: from the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_turn: Option<u32>,
    /// At most [`MAX_TURNS_LIMIT`]; absent: [`DEFAULT_TURNS_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadTurnsResult {
    /// Newest first; turns rewound away are left out.
    pub turns: Vec<TurnInfo>,
}

/// `turn.files`: `turn`, or `from_turn` and `to_turn` (see [`TurnRange`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFilesParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_turn: Option<u32>,
}

impl TurnFilesParams {
    pub fn new(thread_id: String, range: TurnRange) -> Self {
        let (turn, from_turn, to_turn) = range.fields();
        Self { thread_id, turn, from_turn, to_turn }
    }

    /// `None` when the fields don't name a range.
    pub fn range(&self) -> Option<TurnRange> {
        TurnRange::of(self.turn, self.from_turn, self.to_turn)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFilesResult {
    /// At most [`MAX_TURN_FILES`]; files that weren't recorded come last.
    pub files: Vec<TurnFile>,
    /// More files changed than are listed.
    pub more: bool,
    pub adds: u32,
    pub dels: u32,
}

/// `turn.patch`: one file's patch in a turn or a range, a page at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnPatchParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_turn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_turn: Option<u32>,
    /// A path `turn.files` listed for the same range; anything else is refused.
    pub path: String,
    /// The `next` of the page before; absent: the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

impl TurnPatchParams {
    pub fn new(thread_id: String, range: TurnRange, path: String, offset: Option<u64>) -> Self {
        let (turn, from_turn, to_turn) = range.fields();
        Self { thread_id, turn, from_turn, to_turn, path, offset }
    }

    /// `None` when the fields don't name a range.
    pub fn range(&self) -> Option<TurnRange> {
        TurnRange::of(self.turn, self.from_turn, self.to_turn)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnPatchResult {
    /// At most [`MAX_PATCH_PAGE`] bytes, cut at a line end.
    pub patch: String,
    /// The offset of the next page; absent: this was the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// The file's patch passed [`MAX_PATCH_FILE`]: the rest isn't served.
    #[serde(default)]
    pub truncated: bool,
    /// A binary file: no text.
    #[serde(default)]
    pub binary: bool,
}

/// `rewind.preview`: at least one of `conversation` and `files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPreviewParams {
    pub thread_id: String,
    /// Back to before this turn.
    pub turn: u32,
    pub conversation: bool,
    pub files: bool,
    /// Who asks; absent: this PC. A phone may ask for the conversation only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPreviewResult {
    pub plan: RewindPlan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindApplyParams {
    pub token: String,
    /// Also undo the changes made after the agent's last turn.
    #[serde(default)]
    pub include_later: bool,
    /// Put the turn's message back in the thread's draft (edit from here).
    #[serde(default)]
    pub refill: bool,
    pub by: By,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindApplyResult {
    pub thread: ThreadInfo,
    /// Files left as they were, at most [`MAX_REWIND_LEFT`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<RewindLeft>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindUndoParams {
    pub thread_id: String,
    pub by: By,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadsSearchParams {
    /// At most [`MAX_SEARCH_QUERY`] bytes.
    pub query: String,
    /// At most [`MAX_SEARCH_LIMIT`]; absent: [`DEFAULT_SEARCH_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Archived threads too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadsSearchResult {
    /// Newest first, at most [`MAX_HITS_PER_THREAD`] per thread.
    pub hits: Vec<SearchHit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Every term was shorter than [`MIN_INDEXED_TERM`]: only titles were searched.
    #[serde(default, skip_serializing_if = "is_false")]
    pub titles_only: bool,
}
