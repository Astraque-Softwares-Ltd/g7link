// SPDX-License-Identifier: MPL-2.0
//! Sessions started outside G7: listed, read, followed, continued, imported, answered and closed.

use serde::{Deserialize, Serialize};

use super::fields::lenient;
use super::{AgentId, By, ContinueBlock, FoundShow, Item, Mode, Origin, SessionSource, SessionState};

/// A session started outside G7 (a terminal, the Claude or Codex app),
/// followed read-only from its own files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// `"sc"` (Claude) or `"sx"` (Codex) and the agent's UUID without dashes.
    pub id: String,
    pub agent: AgentId,
    pub title: String,
    /// Never leaves the PC.
    pub cwd: String,
    /// Set when `cwd` is inside an agent folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    /// That folder's label, else the last component of `cwd`.
    pub folder_label: String,
    pub state: SessionState,
    /// The state was inferred from the file, not reported by the agent.
    #[serde(default)]
    pub state_guess: bool,
    /// When `state` began (as far as the host saw).
    #[serde(default)]
    pub state_since_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    pub source: SessionSource,
    /// Some process has the session now.
    pub open: bool,
    pub updated_ms: u64,
    pub last_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub can_continue: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<ContinueBlock>,
    /// The session's last turn stopped on the agent's usage limit, and
    /// nothing came after it. Its `state` is then `idle`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<SessionLimit>,
}

/// A session stopped by its usage limit (`Session.limit`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLimit {
    /// When the agent said the limit resets (Unix ms); absent when it didn't
    /// say, or said a time past or more than [`SESSION_LIMIT_AHEAD_MS`] ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_ms: Option<u64>,
}

impl Session {
    /// The order `sessions.list` uses: exact "needs you", working, guessed
    /// "needs you", idle, ended.
    pub fn rank(&self) -> u8 {
        match self.state {
            SessionState::NeedsYou if !self.state_guess => 0,
            SessionState::Working => 1,
            SessionState::NeedsYou | SessionState::NeedsYouGuess => 2,
            SessionState::Idle => 3,
            SessionState::Ended => 4,
        }
    }
}

/// A Claude or Codex session found on this PC (`sessions.scan`), whether or
/// not anything has it open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// `"sc"` or `"sx"` and the session's UUID without dashes, as [`Session::id`].
    pub id: String,
    pub agent: AgentId,
    /// At most [`MAX_TITLE`] bytes.
    pub title: String,
    /// Its agent folder's label, else the last component of `cwd`.
    pub folder_label: String,
    /// Set when `cwd` is inside an agent folder: only then can it continue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    /// Never leaves the PC.
    #[serde(default)]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_ms: Option<u64>,
    /// Its newest file's last change.
    pub updated_ms: u64,
    pub bytes: u64,
    /// Kept compressed (`.zst`).
    #[serde(default)]
    pub packed: bool,
    pub source: SessionSource,
    /// Something has it open now.
    #[serde(default)]
    pub open: bool,
    /// The thread brought in from it, while that thread exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// It couldn't be read: it can't be brought in.
    #[serde(default)]
    pub damaged: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsListResult {
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionReadParams {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionReadResult {
    pub session: Session,
    /// Ascending `seq`. Session seqs are not consecutive.
    pub items: Vec<Item>,
    pub more_before: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionWatchParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// What `thread.export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Markdown,
}

/// `thread.export`: one of `thread_id` and `session_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadExportParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub format: ExportFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadExportResult {
    /// At most [`MAX_EXPORT`] bytes.
    pub text: String,
    /// Items were left out to stay under the limit.
    pub truncated: bool,
    /// A suggested name: `claude-<title>-<yyyy-mm-dd>.md`.
    pub file_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsSetFollowingParams {
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionContinueParams {
    pub session_id: String,
    pub mode: Mode,
    pub origin: Origin,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsScanParams {
    /// Matches titles and folders; at most [`MAX_SCAN_QUERY`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentId>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub show: Option<FoundShow>,
    /// Sessions last changed before this; absent: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_ms: Option<u64>,
    /// At most [`MAX_SCAN_LIMIT`]; absent: [`DEFAULT_SCAN_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsScanResult {
    /// Newest first.
    pub found: Vec<Found>,
    /// `before_ms` for the next page; absent: this was the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_ms: Option<u64>,
    /// Matching sessions in all.
    pub total: u32,
    /// A scan is still running: more may come (`sessions.scanned`).
    pub scanning: bool,
    /// The last scan stopped at a bound before it saw everything.
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsImportParams {
    /// 1 to [`MAX_IMPORT_IDS`] ids from `sessions.scan`.
    pub ids: Vec<String>,
    pub by: By,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsImportResult {
    /// [`IMPORT_JOB_LEN`] lowercase hex digits.
    pub job: String,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCancelParams {
    pub job: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPreviewParams {
    /// A `sessions.scan` id.
    pub id: String,
    /// At most [`MAX_PREVIEW_LIMIT`]; absent: [`DEFAULT_PREVIEW_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPreviewResult {
    /// The newest messages, ascending; read on demand, nothing stored.
    pub items: Vec<Item>,
}

// ---- Reply on the PC (0.1.21): only to a host that offers `cap::PLACE` ----
//
// `session.place` is host-local: G7 Link on this PC asks it right before it
// enters a reply and again right before Enter, and never sends it on.

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPlaceParams {
    /// A `sessions.list` id.
    pub session_id: String,
}

/// `session.place`'s answer: `{"place": SessionPlace}` or `{"refused": PlaceRefused}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlaceResult {
    /// Exactly one process has the session.
    Place(SessionPlace),
    /// There is no one process a reply could go to.
    Refused(PlaceRefused),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceRefused {
    pub reason: PlaceRefusal,
    pub agent: AgentId,
    /// Where it was started (as `Session.source`).
    pub source: SessionSource,
}

/// Why `session.place` found no process to reply to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceRefusal {
    /// No process has the session.
    Ended,
    /// Two or more processes have it (it was resumed twice).
    Ambiguous,
    /// It runs where a reply can't be entered: the Claude app, the Codex
    /// app, or a Codex whose command line doesn't name it (`codex resume <uuid>`).
    Place,
    /// A word this version doesn't know.
    #[serde(other)]
    Unknown,
}

/// The one process a followed session runs in, the processes above it, and
/// a few runs of its newest text. Every field is read when asked.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPlace {
    pub agent: AgentId,
    /// `terminal` for a Codex TUI found by its command line.
    pub source: SessionSource,
    pub state: SessionState,
    /// `state` is what Claude's status file says now. Otherwise it was
    /// inferred from the session's file (always, for Codex).
    pub state_exact: bool,
    pub pid: u32,
    /// `/proc/<pid>/stat` field 22: with `pid`, names this process and no later one.
    pub start_ticks: u64,
    /// stat field 5.
    pub pgrp: u32,
    /// stat field 7 (`tty_nr`), the terminal's device number; absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tty: Option<u32>,
    /// stat field 8 (`tpgid`) is `pgrp`: the agent is its terminal's
    /// foreground job, so what is typed there reaches it and not a shell.
    pub foreground: bool,
    /// Parent first, at most [`MAX_PLACE_CHAIN`]. Ends before pid 1, a
    /// process of another user, one that is gone, or one that started after
    /// the process below it (a reused pid).
    #[serde(default)]
    pub chain: Vec<Ancestor>,
    /// Up to [`MAX_PLACE_MARKS`] runs of [`PLACE_MARK_CHARS`] characters of
    /// the session's newest user or assistant text, whitespace removed,
    /// newest first; never across markdown marks or list markers. Empty when
    /// it has no such text. Compared in memory, never logged or stored.
    #[serde(default)]
    pub marks: Vec<String>,
    /// What would still stop `session.continue` once this process is gone:
    /// `folder` (the session's folder isn't an agent folder, or isn't
    /// allowed under one) or `agent` (it isn't installed or signed in);
    /// absent: nothing would. `open` only for a session from the Codex app,
    /// whose own server may keep it open with no trace. From a host that
    /// offers [`cap::MOVE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_block: Option<ContinueBlock>,
}

impl std::fmt::Debug for SessionPlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionPlace")
            .field("agent", &self.agent)
            .field("source", &self.source)
            .field("state", &self.state)
            .field("state_exact", &self.state_exact)
            .field("pid", &self.pid)
            .field("start_ticks", &self.start_ticks)
            .field("pgrp", &self.pgrp)
            .field("tty", &self.tty)
            .field("foreground", &self.foreground)
            .field("chain", &self.chain)
            .field("marks", &self.marks.len())
            .field("continue_block", &self.continue_block)
            .finish()
    }
}

/// A process above the agent (`SessionPlace.chain`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ancestor {
    pub pid: u32,
    pub start_ticks: u64,
    /// stat's `comm`: `ptyxis-agent`, `gnome-terminal-`, `tmux: server`.
    pub comm: String,
    /// The file name of `/proc/<pid>/exe`, never a path, without
    /// ` (deleted)`; absent when it can't be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe_name: Option<String>,
    /// How many distinct terminals (`tty_nr`) its descendants hold, of any
    /// user; absent when the process scan stopped at [`MAX_PROC_SCAN`] (the
    /// count would be a lower bound, which proves nothing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ptys_under: Option<u32>,
}

// ---- Move to G7: only to a host that offers `cap::MOVE` ----
//
// `session.close` is host-local: G7 Link on this PC asks it when a phone
// moves a session here, then continues the session (`session.continue`),
// whose own check of what has it open still decides.

/// `session.close`: the process `session.place` answered, by pid and start
/// time. The host places the session again and ends only that process.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCloseParams {
    /// A `sessions.list` id.
    pub session_id: String,
    /// `SessionPlace.pid`.
    pub pid: u32,
    /// `SessionPlace.start_ticks`.
    pub start_ticks: u64,
}

/// `session.close`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCloseResult {
    pub result: CloseOutcome,
    /// With `refused`: why nothing was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<CloseRefusal>,
}

/// What `session.close` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseOutcome {
    /// It was sent SIGTERM and exited within [`CLOSE_WAIT_MS`].
    Closed,
    /// Nothing was sent: see `reason`.
    Refused,
    /// It was sent SIGTERM, by this request or an earlier one, and still
    /// runs after [`CLOSE_WAIT_MS`]. Nothing more is ever sent to it.
    Open,
    /// A word this version doesn't know.
    #[serde(other)]
    Unknown,
}

/// Why `session.close` sent nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseRefusal {
    /// No process has the session.
    Ended,
    /// Two or more processes have it.
    Ambiguous,
    /// It doesn't run where it can be closed: an app, not a terminal; a
    /// stopped process; a Claude whose state isn't known from its status
    /// file; a session from the Codex app.
    Place,
    /// Another process has it now, not the one asked for.
    NoProcess,
    /// It is in the middle of a turn.
    Busy,
    /// It waits for its user, or may.
    NeedsYou,
    /// It couldn't be continued afterwards: its folder isn't an agent
    /// folder (`ContinueBlock::Folder`).
    Folder,
    /// It couldn't be continued afterwards: the agent isn't installed or
    /// signed in (`ContinueBlock::Agent`).
    Agent,
    /// A word this version doesn't know.
    #[serde(other)]
    Unknown,
}
