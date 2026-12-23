// SPDX-License-Identifier: MPL-2.0
//! A job that runs on the PC (a commit, a push…): its lines, its result or its
//! error.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{
    git, is_branch_name, is_git_job_id, is_oid, is_reason, is_remote_name, pull_request::AgentPrInfo,
};
use crate::messages::{clean_line, is_bidi_control, is_valid_agent_id};

/// Body of `agent.git.job`: a job as it stands, or (`stop`) stops it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitJobRequest {
    pub job: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub stop: bool,
}

impl AgentGitJobRequest {
    pub fn is_valid(&self) -> bool {
        is_git_job_id(&self.job)
    }
}

/// What a job that went through made.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentJobResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oid7: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Files committed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    /// The branch pushed, or switched to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// A push the remote had already: "Already up to date".
    #[serde(default, skip_serializing_if = "Not::not")]
    pub up_to_date: bool,
    /// A switch made the branch: "Created %1".
    #[serde(default, skip_serializing_if = "Not::not")]
    pub created: bool,
    /// The pull request opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<AgentPrInfo>,
    /// The pull request merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
}

/// Never prints the subject.
impl std::fmt::Debug for AgentJobResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentJobResult")
            .field("oid7", &self.oid7)
            .field("files", &self.files)
            .field("up_to_date", &self.up_to_date)
            .field("created", &self.created)
            .field("pr", &self.pr.as_ref().map(|p| p.number))
            .finish_non_exhaustive()
    }
}

impl AgentJobResult {
    fn sanitized(mut self) -> Self {
        self.oid7 = self.oid7.filter(|o| is_oid(o));
        if let Some(subject) = &mut self.subject {
            clean_line(subject, git::MAX_SUBJECT_BYTES);
        }
        self.branch = self.branch.filter(|b| is_branch_name(b));
        self.remote = self.remote.filter(|r| is_remote_name(r));
        self.pr = self.pr.and_then(AgentPrInfo::sanitized);
        self
    }
}

/// Why a job didn't go through, or why the PC refused to start it.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentJobError {
    /// A word of [`git::reason`]; one this build doesn't know reads as `failed`.
    pub reason: String,
    /// The PC's own words, at most [`git::MAX_ERROR_MESSAGE_BYTES`]; the
    /// app words the reasons it knows itself.
    #[serde(default)]
    pub message: String,
    /// `pick_remote`: the remotes to choose from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// Never prints the message.
impl std::fmt::Debug for AgentJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentJobError").field("reason", &self.reason).field("names", &self.names).finish()
    }
}

impl AgentJobError {
    pub fn sanitized(mut self) -> Self {
        if !is_reason(&self.reason) {
            self.reason = git::reason::FAILED.to_owned();
        }
        clean_line(&mut self.message, git::MAX_ERROR_MESSAGE_BYTES);
        self.names.retain(|n| is_remote_name(n));
        self.names.truncate(git::MAX_PICK_NAMES);
        self
    }
}

/// A source-control job on the PC: a commit, push, fetch, switch or pull
/// request opened. An answer carries its newest lines; `agent.git.progress`
/// only those new since the last.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentJob {
    /// 16 lowercase hex digits.
    pub id: String,
    pub thread: String,
    /// One of [`git::kind`].
    pub kind: String,
    /// One of [`git::phase`].
    pub phase: String,
    /// Unix milliseconds.
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// The phone this is sent to asked for it (it may stop it).
    #[serde(default, skip_serializing_if = "Not::not")]
    pub mine: bool,
    /// Git's and the hooks' output, oldest first, cleaned: at most
    /// [`git::MAX_JOB_LINES`] and [`git::MAX_JOB_TEXT_BYTES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// The number of `lines[0]`, counting every line the job printed from 0.
    #[serde(default)]
    pub from: u64,
    /// Lines the PC didn't keep: "%n earlier lines not kept".
    #[serde(default)]
    pub dropped: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<AgentJobResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<AgentJobError>,
}

/// Never prints a line.
impl std::fmt::Debug for AgentJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentJob")
            .field("id", &self.id)
            .field("thread", &self.thread)
            .field("kind", &self.kind)
            .field("phase", &self.phase)
            .field("mine", &self.mine)
            .field("lines", &self.lines.len())
            .field("from", &self.from)
            .field("dropped", &self.dropped)
            .field("result", &self.result)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl AgentJob {
    pub fn is_valid(&self) -> bool {
        is_git_job_id(&self.id)
            && is_valid_agent_id(&self.thread)
            && git::kind::ALL.contains(&self.kind.as_str())
            && git::phase::ALL.contains(&self.phase.as_str())
            && self.lines.len() <= git::MAX_JOB_LINES
            && self.lines.iter().map(String::len).sum::<usize>() <= git::MAX_JOB_TEXT_BYTES
            && self.lines.iter().all(|l| l.chars().count() <= git::MAX_LINE_CHARS && is_one_line_or_tab(l))
            && self.error.as_ref().is_none_or(|e| is_reason(&e.reason))
    }

    /// The job as a phone may have it: each line one line of at most
    /// [`git::MAX_LINE_CHARS`] characters, the newest [`git::MAX_JOB_LINES`]
    /// within [`git::MAX_JOB_TEXT_BYTES`] (those left out counted in
    /// `dropped` and `from`); `None` for a bad id or a kind or phase this
    /// build doesn't know.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_git_job_id(&self.id)
            || !is_valid_agent_id(&self.thread)
            || !git::kind::ALL.contains(&self.kind.as_str())
            || !git::phase::ALL.contains(&self.phase.as_str())
        {
            return None;
        }
        let mut lines: Vec<String> =
            std::mem::take(&mut self.lines).into_iter().map(|l| job_line(&l)).collect();
        let mut keep = 0;
        let mut bytes = 0usize;
        for line in lines.iter().rev() {
            if keep == git::MAX_JOB_LINES || bytes + line.len() > git::MAX_JOB_TEXT_BYTES {
                break;
            }
            keep += 1;
            bytes += line.len();
        }
        let cut = lines.len() - keep;
        lines.drain(..cut);
        self.lines = lines;
        self.from = self.from.saturating_add(cut as u64);
        self.dropped = self.dropped.saturating_add(u32::try_from(cut).unwrap_or(u32::MAX));
        self.result = self.result.map(AgentJobResult::sanitized);
        self.error = self.error.map(AgentJobError::sanitized);
        Some(self)
    }

    /// Whether it has ended.
    pub fn ended(&self) -> bool {
        self.phase != git::phase::RUNNING
    }
}

fn is_one_line_or_tab(line: &str) -> bool {
    !line.chars().any(|c| (c.is_control() && c != '\t') || is_bidi_control(c))
}

/// One line of a job's output: control characters (but tab) and bidi
/// controls taken out, at most [`git::MAX_LINE_CHARS`] characters.
fn job_line(line: &str) -> String {
    line.chars()
        .filter(|&c| !is_bidi_control(c) && (!c.is_control() || c == '\t'))
        .take(git::MAX_LINE_CHARS)
        .collect()
}
