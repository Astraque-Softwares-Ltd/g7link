// SPDX-License-Identifier: MPL-2.0
//! Threads: their state, and starting, sending to, reading, marking and deleting them.

use serde::{Deserialize, Serialize};

use super::fields::{is_false, is_zero, lenient, lenient_list};
use super::{
    AgentId, Approval, ContextUse, Dispatch, Item, Job, MAX_DEVICE_ID, MAX_DEVICE_NAME, Mode, OriginKind,
    PlanStep, Purpose, Question, Queued, Readonly, RunBrief, State, ThreadMcp, ThreadShow, WorktreeTag,
    Wrote,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub kind: OriginKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
}

impl Origin {
    pub fn launcher() -> Self {
        Self { kind: OriginKind::Launcher, device_id: None, device_name: None }
    }

    pub fn cli() -> Self {
        Self { kind: OriginKind::Cli, device_id: None, device_name: None }
    }

    pub fn phone(device_id: impl Into<String>, device_name: impl Into<String>) -> Self {
        Self {
            kind: OriginKind::Phone,
            device_id: Some(device_id.into()),
            device_name: Some(device_name.into()),
        }
    }

    /// Within the limits.
    pub fn is_valid(&self) -> bool {
        self.device_id.as_ref().is_none_or(|s| s.len() <= MAX_DEVICE_ID)
            && self.device_name.as_ref().is_none_or(|s| s.len() <= MAX_DEVICE_NAME)
    }
}

/// Who answered an approval.
pub type By = Origin;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadInfo {
    /// 32 lowercase hex digits, issued by the host.
    pub id: String,
    pub agent: AgentId,
    pub folder_id: String,
    pub folder_label: String,
    /// The first line of the first prompt.
    pub title: String,
    pub state: State,
    pub mode: Mode,
    pub origin: Origin,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub last_seq: u64,
    /// Approvals waiting.
    pub pending: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ThreadError>,
    /// The Claude session uuid or the Codex thread id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    /// What the running turn is doing: the tool's own description, else its
    /// title. Absent when no turn runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// The agent's plan (Claude's todo list, Codex's turn plan); absent when it made none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Vec<PlanStep>>,
    /// When `state` last changed.
    #[serde(default)]
    pub state_since_ms: u64,
    /// The working directory relative to the folder; set only by `session.continue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
    /// Made by `session.continue`.
    #[serde(default)]
    pub continued: bool,
    /// The model for its next turns; absent: the CLI's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The model the CLI says answered last; clients show it when it differs from `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_model: Option<String>,
    /// Messages waiting for the running turn to end, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<Queued>,
    /// The last turn didn't finish: nothing queued is sent until the user says.
    #[serde(default)]
    pub queue_held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<ThreadMcp>,
    /// Questions waiting (not counted in `pending`).
    #[serde(default)]
    pub asking: u32,
    /// In the "Pinned" section; never pruned.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// On the "Archived" shelf: out of the main list, still searchable.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    /// Marked unread, or something happened in it since anyone looked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unread: bool,
    /// Out of the main list until then, or until it needs the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until_ms: Option<u64>,
    /// The newest turn's number; 0 when none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turns: u32,
    /// Made by `thread.fork` from that thread. Boxed: rarely set, and every
    /// `thread.state` event carries a `ThreadInfo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<Box<ForkedFrom>>,
    /// Brought in from a session found on this PC (`sessions.import`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub found: bool,
    /// It can be read but not continued, and why.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub readonly: Option<Readonly>,
    /// The last rewind can be undone until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<UndoInfo>,
    /// Its folder's branch as last read (phase 4); absent: not a
    /// repository, detached, or never read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// It works in a G7 worktree of its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeTag>,
    /// Files with uncommitted changes in its folder, as last read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u32>,
    /// The agent's answer to "Ask <agent> to write it" (§SC5.4). Boxed
    /// (phase 6): rarely set, and every `thread.state` event carries a
    /// `ThreadInfo`, whose `runs` took the room.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub wrote: Option<Box<Wrote>>,
    /// TCP ports its agent's processes listen on while the agent runs (dev
    /// servers), oldest first, at most [`MAX_PORTS`], none under
    /// [`MIN_PORT`]. Never stored: empty after a restart, and when the
    /// agent's process ends. A port whose `reach` this version doesn't know
    /// is left out.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<Port>,
    /// Its script runs (phase 6): running ones, then ended ones still kept,
    /// newest first in each; at most [`MAX_RUN_BRIEFS`]. Never stored.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<RunBrief>,
}

/// Where a listening port answers (`Port.reach`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Bound to loopback only: it answers on this PC alone.
    Pc,
    /// Bound to every address or to a network one: a phone on the same
    /// network may open it.
    Lan,
}

/// A TCP port a thread's agent or a process it started listens on: a dev
/// server (`ThreadInfo.ports`). Nothing is probed or connected to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub port: u16,
    pub reach: Reach,
    /// When the host first saw it listen (Unix ms).
    pub since_ms: u64,
}

/// Where a fork came from (`ThreadInfo.forked_from`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkedFrom {
    /// Kept when that thread is deleted.
    pub thread_id: String,
    /// The turn it continues from; absent: the latest when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// That thread's title when it was made (clients show "Fork of <title>").
    pub title: String,
}

/// A rewind that can still be undone (`ThreadInfo.undo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoInfo {
    pub until_ms: u64,
    /// It put files back: only G7 Link on this PC can undo it.
    pub files: bool,
}

impl ThreadInfo {
    /// The thread as a client that didn't say `items3` gets it: mode `plan`
    /// reads as `ask` (it asks as `ask` does).
    pub fn legacy(&self) -> ThreadInfo {
        match self.mode {
            Mode::Plan => ThreadInfo { mode: Mode::Ask, ..self.clone() },
            _ => self.clone(),
        }
    }

    /// As a client gets it: [`ThreadInfo::legacy`] without `items3`.
    pub fn for_client(&self, items3: bool) -> ThreadInfo {
        if items3 { self.clone() } else { self.legacy() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadsListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_ms: Option<u64>,
    /// Which shelf; absent: `main`. Only to a host that offers [`cap::HISTORY`].
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub show: Option<ThreadShow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadsListResult {
    pub threads: Vec<ThreadInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadStartParams {
    pub agent: AgentId,
    pub folder_id: String,
    pub prompt: String,
    pub mode: Mode,
    pub origin: Origin,
    /// Absent: the CLI's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// `model` was typed by the user: it need not be in the agent's list.
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_model: bool,
    /// Pending image ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// The message's key ([`SEND_KEY_LEN`] lowercase hex digits): a second
    /// start with it is answered `duplicate` and starts nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Work in a new G7 worktree of the folder (G7 Link and the launcher
    /// only; to a host that offers `cap::GIT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeWanted>,
    /// `review` only (phase 6, §X6.4; PC clients, to a host that offers
    /// `cap::PR_DETAIL`): with an empty `prompt`, `pr` and `repo`, the host
    /// starts the thread with [`ASK_REVIEW_TEXT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// `purpose: review`: the pull request's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u32>,
    /// `purpose: review`: its repository, as `pr.list` or `pr.detail` gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

/// `thread.start`'s new worktree: a new branch from `base`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeWanted {
    /// The new branch; absent: `g7/` and a name from the prompt's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// A branch `git.branches` listed; absent: the folder's `HEAD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl ThreadStartParams {
    /// A start with the CLI's default model and no images.
    pub fn new(agent: AgentId, folder_id: String, prompt: String, mode: Mode, origin: Origin) -> Self {
        Self {
            agent,
            folder_id,
            prompt,
            mode,
            origin,
            model: None,
            effort: None,
            custom_model: false,
            images: Vec::new(),
            key: None,
            worktree: None,
            purpose: None,
            pr: None,
            repo: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadResult {
    pub thread: ThreadInfo,
}

/// `thread.start`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadStartResult {
    pub thread: ThreadInfo,
    /// The key was taken already: nothing was started, `thread` is the one it started.
    #[serde(default, skip_serializing_if = "is_false")]
    pub duplicate: bool,
    /// The job that made its worktree (a start with `worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Job>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadSendParams {
    pub thread_id: String,
    /// Empty only with `purpose`.
    #[serde(default)]
    pub text: String,
    pub origin: Origin,
    /// What to do when the thread works; absent: `auto`, read as `queue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<Dispatch>,
    /// Pending image ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Applied before the turn starts, as `thread.configure` would; refused while it works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_model: bool,
    /// The message's key ([`SEND_KEY_LEN`] lowercase hex digits): taken
    /// once per thread within [`SEND_KEY_MS`]; a second send with it is
    /// answered `duplicate` and sends nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// "Ask <agent> to write it" (§SC5.4): with no `text`, the host sends
    /// [`ASK_COMMIT_TEXT`] or [`ASK_PR_TEXT`] as this message, and sets
    /// `ThreadInfo.wrote` from the answer. To a host that offers `cap::GIT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// `purpose: pr`: the base named in [`ASK_PR_TEXT`]; absent: the default branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// `purpose: review` (phase 6, §X6.4): the pull request's number; the
    /// host sends [`ASK_REVIEW_TEXT`] with it and a link it builds itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u32>,
}

impl ThreadSendParams {
    /// Text only, as a client before phase 2 sends it.
    pub fn new(thread_id: String, text: String, origin: Origin) -> Self {
        Self {
            thread_id,
            text,
            origin,
            dispatch: None,
            images: Vec::new(),
            model: None,
            effort: None,
            mode: None,
            custom_model: false,
            key: None,
            purpose: None,
            base: None,
            pr: None,
        }
    }

    /// "Ask <agent> to write it" for `purpose`.
    pub fn ask(thread_id: String, purpose: Purpose, origin: Origin) -> Self {
        Self { purpose: Some(purpose), ..Self::new(thread_id, String::new(), origin) }
    }

    /// "Ask <agent> to review it" for pull request `number`.
    pub fn ask_review(thread_id: String, number: u32, origin: Origin) -> Self {
        Self { pr: Some(number), ..Self::ask(thread_id, Purpose::Review, origin) }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadSendResult {
    /// The message waits in the queue (asked for, or the agent can't be steered).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<Queued>,
    /// The key was taken already: nothing was sent.
    #[serde(default, skip_serializing_if = "is_false")]
    pub duplicate: bool,
}

/// `thread.configure`: what is absent is unchanged; an empty `model` or
/// `effort` goes back to the CLI's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadConfigureParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_model: bool,
    /// Who changed it; absent: this PC. Any mode the agent offers, from
    /// anyone; a change is remembered on the folder (never `plan`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `thread.interrupt`, `thread.delete`, `thread.terminal_command`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadIdParams {
    pub thread_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadReadParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadReadResult {
    pub thread: ThreadInfo,
    /// Ascending `seq`.
    pub items: Vec<Item>,
    pub more_before: bool,
    pub pending: Vec<Approval>,
    /// Questions waiting, oldest first (a host with `control`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalCommandResult {
    pub argv: Vec<String>,
    pub cwd: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadForkParams {
    pub thread_id: String,
    /// Through this turn; absent: the latest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    pub by: By,
}

/// `thread.mark`: what is absent is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMarkParams {
    /// 1 to [`MAX_MARK_THREADS`].
    pub thread_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// In the future and within [`MAX_SNOOZE_MS`]; 0 ends a snooze.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze_until_ms: Option<u64>,
    pub by: By,
}

impl ThreadMarkParams {
    /// Marks for `thread_ids` that change nothing yet.
    pub fn new(thread_ids: Vec<String>, by: By) -> Self {
        Self { thread_ids, pinned: None, archived: None, unread: None, snooze_until_ms: None, by }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMarkResult {
    /// The threads as they are now.
    pub threads: Vec<ThreadInfo>,
    /// Threads left unarchived because they work or wait. When every thread
    /// named is, the call fails with `BUSY` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub busy: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadRenameParams {
    pub thread_id: String,
    /// At most [`MAX_TITLE`] bytes once trimmed; empty is refused.
    pub title: String,
    /// Who renamed it; absent: this PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `thread.delete` with phase 4's box.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadDeleteParams {
    pub thread_id: String,
    /// "Also remove its worktree" (G7 Link on this PC only).
    #[serde(default, skip_serializing_if = "is_false")]
    pub remove_worktree: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadDeleteResult {
    /// The worktree wasn't removed, and why (`dirty`, `thread_busy`, …): it
    /// stays listed in Setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_left: Option<String>,
}
