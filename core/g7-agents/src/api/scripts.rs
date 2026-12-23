// SPDX-License-Identifier: MPL-2.0
//! A folder's scripts and their runs (`cap::SCRIPTS`).

use serde::{Deserialize, Serialize};

use super::Origin;

/// A folder's script (§X3.1): what a person typed in G7 Link, run as their
/// shell's `-c` line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    /// "s" and [`SCRIPT_ID_HEX`] lowercase hex digits, issued by the host.
    pub id: String,
    /// 1 to [`MAX_SCRIPT_NAME`] bytes, unique in the folder without regard to case.
    pub name: String,
    /// 1 to [`MAX_SCRIPT_COMMAND`] bytes, one line.
    pub command: String,
}

/// A script as `folders.set` takes it: one with a known `id` keeps it, one
/// without gets a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptWanted {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub command: String,
}

// ---- Project scripts records (phase 6, §X3.6): only from a host that offers `cap::SCRIPTS` ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Running,
    /// Exit 0.
    Done,
    /// Any other exit, a signal G7 didn't send, or a shell that couldn't start.
    Failed,
    /// Stopped: by a person, the thread's deletion, the folder's removal or the host's stop.
    Stopped,
}

/// Why a run failed without an exit code of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunError {
    /// `spawn` (the shell couldn't be started) or `signal` (killed by a
    /// signal G7 didn't send); a later version may add words.
    pub reason: String,
    /// At most [`MAX_ERROR_MESSAGE`] bytes.
    pub message: String,
}

/// A run of a folder's script in a thread (§X3.2). `script.output` gives
/// every line kept; a `script.progress` event only the new ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRun {
    /// [`RUN_ID_LEN`] lowercase hex digits.
    pub id: String,
    pub thread_id: String,
    pub folder_id: String,
    pub script_id: String,
    /// The script's name and command when it started: editing the script later changes neither.
    pub name: String,
    pub command: String,
    pub phase: RunPhase,
    /// The shell's exit code, once it exited by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// Who started it.
    pub by: Origin,
    /// Cleaned output, oldest first, each at most [`MAX_JOB_LINE`] characters.
    #[serde(default)]
    pub lines: Vec<String>,
    /// The number of `lines[0]`, counting every line the run printed from 0.
    #[serde(default)]
    pub from: u64,
    /// Lines dropped to stay within [`MAX_RUN_LINES`] and [`MAX_RUN_BYTES`], or in a flood.
    #[serde(default)]
    pub dropped: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RunError>,
}

impl ScriptRun {
    /// What `ThreadInfo.runs` carries of it.
    pub fn brief(&self) -> RunBrief {
        RunBrief {
            id: self.id.clone(),
            script_id: self.script_id.clone(),
            name: self.name.clone(),
            phase: self.phase,
            exit: self.exit,
        }
    }
}

/// A run in `ThreadInfo.runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunBrief {
    pub id: String,
    pub script_id: String,
    pub name: String,
    pub phase: RunPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
}

// ---- Project scripts (phase 6, §X3.6): only to a host that offers `cap::SCRIPTS` ----
//
// A refusal's `data` is `{"reason": <word>}`: `no_script`, `script_running`
// (with `run`, the running one), `runs`, `folder_missing`,
// `phone_scripts_off`; `folders.set`'s are `name`, `command`, `duplicate`
// and `many`.

/// `script.run`: a person starts one of the thread's folder's scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRunParams {
    pub thread_id: String,
    pub script_id: String,
    /// The phone it was asked from (G7 Link only); absent: this PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `script.stop`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptStopParams {
    pub run: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `script.runs`: a thread's runs, newest first, without their lines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRunsParams {
    pub thread_id: String,
}

/// `script.output`: a run with its kept lines numbered `from` and later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptOutputParams {
    pub run: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRunResult {
    pub run: ScriptRun,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRunsResult {
    pub runs: Vec<ScriptRun>,
}
