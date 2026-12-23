// SPDX-License-Identifier: MPL-2.0
//! A job on the PC: what runs, how it stands, and its result or its error.

use g7link_core as core;

use super::{
    malformed,
    pull_request::AgentPrInfo,
    words::{AgentJobKind, AgentJobPhase},
};
use crate::{Result, ms};

/// What a job that went through made.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentJobResult {
    pub oid7: Option<String>,
    pub subject: Option<String>,
    /// Files committed.
    pub files: Option<u32>,
    /// The branch pushed, or switched to.
    pub branch: Option<String>,
    pub remote: Option<String>,
    /// "Already up to date".
    pub up_to_date: bool,
    /// "Created %1".
    pub created: bool,
    /// The pull request opened: "Opened pull request #%1".
    pub pr: Option<AgentPrInfo>,
    /// The pull request merged.
    pub number: Option<u32>,
}

quiet_debug!(AgentJobResult { oid7, files, up_to_date, created, number });

/// Why a job didn't go through. `reason` is a word of
/// `docs/protocol/agents.md` §8 (`hook`, `behind`, `changed`, `dirty`, …);
/// show one this build doesn't know as `failed`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentJobError {
    pub reason: String,
    /// The PC's own words, for a reason this build doesn't word itself.
    pub message: String,
    /// `pick_remote`: "Choose a remote", then `agent_git_push` with one.
    pub names: Vec<String>,
}

quiet_debug!(AgentJobError { reason, names });

/// A source-control job on the PC. Its later lines and its end come as
/// `Event.AgentGitJob`; `agent_git_job` reads it again (10 minutes after it
/// ends it's gone).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentJob {
    pub id: String,
    pub thread: String,
    pub kind: AgentJobKind,
    pub phase: AgentJobPhase,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    /// This phone asked for it: it may Stop it (`agent_git_stop`).
    pub mine: bool,
    /// The newest lines, at most 40 and 8 KiB, oldest first.
    pub lines: Vec<String>,
    /// The number of `lines[0]`, counting from the job's first line.
    pub from: u64,
    /// "%n earlier lines not kept".
    pub dropped: u32,
    pub result: Option<AgentJobResult>,
    pub error: Option<AgentJobError>,
}

quiet_debug!(AgentJob { id, thread, kind, phase, mine, from, dropped, error });

impl AgentJob {
    pub(crate) fn from_core(j: core::AgentJob) -> Option<Self> {
        Some(Self {
            kind: AgentJobKind::from_wire(&j.kind)?,
            phase: AgentJobPhase::from_wire(&j.phase)?,
            id: j.id,
            thread: j.thread,
            started_ms: ms(j.started_ms),
            ended_ms: j.ended_ms.map(ms),
            mine: j.mine,
            lines: j.lines,
            from: j.from,
            dropped: j.dropped,
            result: j.result.map(|r| AgentJobResult {
                oid7: r.oid7,
                subject: r.subject,
                files: r.files,
                branch: r.branch,
                remote: r.remote,
                up_to_date: r.up_to_date,
                created: r.created,
                pr: r.pr.and_then(AgentPrInfo::from_core),
                number: r.number,
            }),
            error: j.error.map(|e| AgentJobError { reason: e.reason, message: e.message, names: e.names }),
        })
    }
}

pub(super) fn job_or_internal(job: core::AgentJob) -> Result<AgentJob> {
    AgentJob::from_core(job).ok_or_else(|| malformed("agent.git job"))
}
