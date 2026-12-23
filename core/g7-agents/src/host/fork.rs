// SPDX-License-Identifier: MPL-2.0
//! Copies of an agent's session (§U6.2, reconcile §5): what rewind,
//! edit-from-here and fork continue from.
//!
//! Codex copies a thread with `thread/fork { lastTurnId }` (stable schema):
//! at once, from a short-lived `app-server`, for a rewind; or from the
//! thread's next process, for a fork. Claude continues a copy with
//! `--resume <x> --fork-session` [docs: cli-reference, headless, sessions],
//! where `x` is the session's id, or the absolute path of a cut copy of its
//! transcript: every byte before the line whose `uuid` is the mark, copied
//! verbatim into a 0600 file in the host's runtime directory. Claude names
//! the copy only when its first message runs [spike S-3.6], so a Claude copy
//! is always made by the thread's next process; a rewind first checks that
//! Claude can open the cut.
//!
//! The source session is only read: G7 never writes, moves or deletes a
//! transcript or a rollout, nor anything under the CLIs' own directories.

mod app_server;
mod cut;

use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::api::{AgentId, Can, ErrorCode, Mode, RpcError};
use crate::host::agents::Probe;
use crate::host::claude;
use crate::host::codex;
use crate::host::db::TurnRow;
use crate::host::sessions::paths;
use crate::host::threads::Entry;
use crate::host::{Host, env};
use app_server::codex_fork;
use cut::{claude_check, cut_start};

pub use app_server::{CodexFork, CodexStep};
pub use cut::{CutError, find_transcript, make_cut, project_folder, sweep};

/// The runtime directory's folder for cut copies and the check's config.
pub const CUT_DIR: &str = "cut";
/// The largest transcript a cut is made from.
pub const MAX_TRANSCRIPT: u64 = 1 << 30;
/// A line longer than this is copied as it is and never taken for a mark.
const MAX_LINE: usize = 256 << 20;
/// A native mark's length at most.
pub const MAX_MARK: usize = 64;
/// Project folders looked through for a transcript not where its folder's
/// name says.
const MAX_PROJECT_FOLDERS: usize = 4096;
/// Entries of the cut folder removed at host start, at most.
const MAX_SWEPT: usize = 4096;
/// How long Claude has to answer the check's `initialize`: it took 0.75 s
/// and a bad copy failed in 0.5 s [spike S-3.7, 3.8]; a loaded laptop and
/// plugins get room.
const CHECK_WAIT: Duration = Duration::from_secs(15);
/// The check's request id.
const CHECK_REQUEST: &str = "g7-fork-check";
/// How long a Codex `app-server` has to start and copy a thread.
const CODEX_WAIT: Duration = Duration::from_secs(30);

// ---- Marks ----

/// A mark as an agent writes it: 1 to [`MAX_MARK`] ASCII letters, digits,
/// `-` and `_` (Claude's line `uuid`, Codex's turn id).
pub fn is_mark(mark: &str) -> bool {
    !mark.is_empty()
        && mark.len() <= MAX_MARK
        && mark.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Where a copy of a session ends, in the agent's own words. Claude: the
/// mark of the first turn the copy leaves out (the cut goes before its
/// line). Codex: the mark of the last turn it keeps (`lastTurnId`). Made by
/// [`through`], which knows which is which.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NativeMark(String);

impl NativeMark {
    pub fn new(mark: &str) -> Option<Self> {
        is_mark(mark).then(|| Self(mark.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NativeMark {
    type Error = &'static str;

    fn try_from(mark: String) -> Result<Self, Self::Error> {
        if is_mark(&mark) { Ok(Self(mark)) } else { Err("not a native mark") }
    }
}

impl From<NativeMark> for String {
    fn from(mark: NativeMark) -> Self {
        mark.0
    }
}

/// Where a copy that keeps turns `1..=last` ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Through {
    /// The whole session: `last` is the newest turn (Claude), or Codex has
    /// no mark for it and it is the newest.
    Latest,
    /// At a mark ([`NativeMark`]).
    Mark(NativeMark),
}

impl Through {
    /// What [`fork_native`] and [`launch_hint`] take.
    pub fn mark(&self) -> Option<&NativeMark> {
        match self {
            Self::Latest => None,
            Self::Mark(mark) => Some(mark),
        }
    }
}

/// Where a copy that keeps the thread's turns `1..=last` ends, from its
/// turns (`turns`: at least `last` and every turn after it, in any order;
/// cut ones are skipped). `None` when it can't be made: `last` is not one of
/// them, or a turn whose mark it needs has none (a turn G7 didn't run, §U6.2).
pub fn through(agent: AgentId, turns: &[TurnRow], last: u32) -> Option<Through> {
    let live = || turns.iter().filter(|t| !t.cut);
    let mark_of = |t: &TurnRow| t.native_mark.as_deref().and_then(NativeMark::new);
    let kept = live().find(|t| t.turn == last)?;
    let next = live().filter(|t| t.turn > last).min_by_key(|t| t.turn);
    match agent {
        AgentId::Claude => match next {
            None => Some(Through::Latest),
            Some(next) => mark_of(next).map(Through::Mark),
        },
        AgentId::Codex => match (mark_of(kept), next) {
            (Some(mark), _) => Some(Through::Mark(mark)),
            (None, None) => Some(Through::Latest),
            (None, Some(_)) => None,
        },
    }
}

// ---- What a fork hands the host ----

/// How a thread's next process starts from a copy of a session (§U6.5's
/// lazy fork, and a Claude rewind). The host keeps it with the thread until
/// that process names the copy ([`crate::host::agents::Step::NativeId`]),
/// across restarts ([`LaunchHint::encode`]). Never sent to a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchHint {
    pub agent: AgentId,
    /// The session the copy is made from.
    pub from: String,
    /// Where the copy ends; absent: the whole session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<NativeMark>,
}

impl LaunchHint {
    /// `None` when `from` isn't a session id of `agent`.
    pub fn new(agent: AgentId, from: &str, mark: Option<&NativeMark>) -> Option<Self> {
        is_native_id(agent, from).then(|| Self { agent, from: from.to_owned(), mark: mark.cloned() })
    }

    /// One line of JSON, for the thread's row.
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// What [`LaunchHint::encode`] wrote; `None` for anything else.
    pub fn decode(text: &str) -> Option<Self> {
        let hint: Self = serde_json::from_str(text).ok()?;
        is_native_id(hint.agent, &hint.from).then_some(hint)
    }
}

/// A session id as the agent names one: Claude's lowercase UUID (its
/// transcript's name), Codex's thread id.
pub fn is_native_id(agent: AgentId, id: &str) -> bool {
    match agent {
        AgentId::Claude => paths::is_uuid(id),
        AgentId::Codex => is_mark(id),
    }
}

/// A copy of an agent's session, as [`fork_native`] made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forked {
    /// The copy exists: its native id (Codex).
    Now(String),
    /// The thread's next process makes it (Claude, after checking that the
    /// copy opens).
    AtNextStart(LaunchHint),
}

/// What the agent can do with copies of its sessions (`AgentInfo.can`):
/// both agents copy from the latest message and from any marked turn
/// [spike S-3, S-5, S-6], when the probe found a CLI that can run.
pub fn can(agent: AgentId, probe: &Probe) -> &'static [Can] {
    let runs =
        probe.info.id == agent && probe.info.installed && probe.bin.is_some() && probe.info.problem.is_none();
    if runs { &[Can::Fork, Can::ForkAt] } else { &[] }
}

// ---- What the host calls ----

/// The thread's session, copied to end at `through` (absent: the whole
/// session), for a rewind (§U6.3 step 3). Codex: `thread/fork` now, from a
/// short-lived `app-server` (no model call), and the copy's id. Claude: the
/// cut is made and Claude is asked to open it (no message, so no model call
/// and no file written [spike S-3.7]); the copy itself is made by the
/// thread's next process.
///
/// The returned future borrows `host` only, so the caller can take what it
/// needs under the registry lock and release it before awaiting.
pub fn fork_native<'h>(
    host: &'h Host,
    entry: &Entry,
    through: Option<&NativeMark>,
) -> impl Future<Output = Result<Forked, RpcError>> + Send + 'h {
    let job = Job::of(host, entry, through);
    async move {
        let job = job?;
        let probe = host.agent_info(job.hint.agent).await;
        let bin = probe.bin.filter(|_| probe.info.installed).ok_or_else(|| missing(job.hint.agent))?;
        match job.hint.agent {
            AgentId::Codex => codex_fork(&bin, &job).await.map(Forked::Now),
            AgentId::Claude => {
                claude_check(&bin, &job).await?;
                Ok(Forked::AtNextStart(job.hint))
            }
        }
    }
}

/// The hint for a fork made lazily (§U6.5, reconcile §5): nothing is run
/// and nothing is written until the new thread's first message.
pub fn launch_hint(entry: &Entry, through: Option<&NativeMark>) -> Result<LaunchHint, RpcError> {
    let native = entry.info.native_id.as_deref().ok_or_else(nothing_yet)?;
    LaunchHint::new(entry.info.agent, native, through).ok_or_else(nothing_yet)
}

/// What [`claude::Launch::fork`] carries for a thread whose pending copy
/// is `encoded` ([`LaunchHint::encode`]).
pub fn launch_fork(config: &crate::host::Config, encoded: &str) -> claude::ForkFrom {
    claude::ForkFrom {
        hint: encoded.to_owned(),
        claude_home: config.claude_home.clone(),
        cut_dir: config.runtime_dir.join(CUT_DIR),
    }
}

/// How a Codex thread whose pending copy is `encoded` starts:
/// [`codex::CodexDriver::forking`] with this. `None`: not a Codex copy.
pub fn codex_fork_start(encoded: &str) -> Option<codex::ForkStart> {
    let hint = LaunchHint::decode(encoded).filter(|h| h.agent == AgentId::Codex)?;
    Some(codex::ForkStart { last_turn: hint.mark.map(String::from), from: hint.from })
}

/// Claude's start from a pending copy in `cwd`: the session's id, or a cut
/// copy of its transcript when the copy ends at a mark. Blocking (it reads
/// the transcript, at most [`MAX_TRANSCRIPT`]); [`claude::spawn_session`]
/// calls it. The error's message is for the user.
pub fn claude_fork_start(from: &claude::ForkFrom, cwd: &Path) -> io::Result<claude::ForkStart> {
    let hint = LaunchHint::decode(&from.hint)
        .filter(|h| h.agent == AgentId::Claude)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "This copy isn't Claude's."))?;
    cut_start(&hint, cwd, &from.claude_home, &from.cut_dir).map_err(|e| {
        let kind = match &e {
            CutError::Io(io) => io.kind(),
            CutError::NoTranscript | CutError::NoMark => io::ErrorKind::NotFound,
            CutError::Twice | CutError::TooLarge => io::ErrorKind::InvalidData,
        };
        io::Error::new(kind, e.rpc().message)
    })
}

// ---- One job ----

/// What a copy needs, taken from the thread and the host's config.
#[derive(Debug, Clone)]
struct Job {
    hint: LaunchHint,
    cwd: PathBuf,
    mode: Mode,
    env: Vec<(OsString, OsString)>,
    cut_dir: PathBuf,
    claude_home: PathBuf,
}

impl Job {
    fn new(host: &Host, cwd: PathBuf, mode: Mode, hint: LaunchHint) -> Self {
        Self {
            env: env::child_env(hint.agent, host.config.env.iter().cloned()),
            hint,
            cwd,
            mode,
            cut_dir: host.config.runtime_dir.join(CUT_DIR),
            claude_home: host.config.claude_home.clone(),
        }
    }

    fn of(host: &Host, entry: &Entry, through: Option<&NativeMark>) -> Result<Self, RpcError> {
        let hint = launch_hint(entry, through)?;
        let cwd = entry.cwd.clone().ok_or_else(|| {
            RpcError::new(ErrorCode::Unavailable, "This thread's folder isn't one of the agent folders.")
        })?;
        Ok(Self::new(host, cwd, entry.info.mode, hint))
    }
}

fn missing(agent: AgentId) -> RpcError {
    RpcError::new(ErrorCode::Unavailable, format!("{} isn't available.", agent.display_name()))
}

fn nothing_yet() -> RpcError {
    RpcError::new(ErrorCode::Unavailable, "There's no conversation to copy yet.")
}

fn not_found(agent: AgentId) -> RpcError {
    RpcError::new(ErrorCode::NotFound, format!("{} no longer has that message.", agent.display_name()))
}

fn copy_failed(agent: AgentId) -> RpcError {
    RpcError::new(
        ErrorCode::Unavailable,
        format!("{} couldn't open a copy of this conversation.", agent.display_name()),
    )
}

#[cfg(test)]
mod tests;
