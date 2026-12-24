// SPDX-License-Identifier: MPL-2.0
//! Agents: a thread and its plan.

use serde::{Deserialize, Serialize};

use super::agent_text::{
    clean_line, clean_opt, fits_opt, is_agent_code, is_effort, is_model_id, is_valid_agent_id,
};
use super::phone_contacts::is_zero;
use super::{
    AgentContext, AgentForkedFrom, AgentGitWorktree, AgentMcp, AgentPort, AgentQueued, AgentRunBrief,
    AgentUndo, AgentWrote, agent, agent_beside, agent_git, agent_history, agent_scripts,
};

/// A thread as a phone sees it (`AgentThread`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentThread {
    pub id: String,
    pub agent: String,
    /// The folder's label.
    pub folder: String,
    pub title: String,
    /// One of [`agent::state`].
    pub state: String,
    /// One of [`agent::mode`].
    pub mode: String,
    /// Started by the phone this is sent to.
    #[serde(default)]
    pub from_phone: bool,
    /// Unix milliseconds.
    pub updated: u64,
    /// Requests waiting for an answer.
    #[serde(default)]
    pub asks: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why it failed, as a word: `usage_limit` (`error` may end in
    /// `|resets_ms=<Unix ms>`), `login`, or the agent's own code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// What a running turn is doing now (the tool's own description, else
    /// its title, `Run command`); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// When `state` began, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// The agent's own plan for the turn, when it made one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Vec<AgentPlanStep>>,
    /// The model chosen for its next turn; absent: the CLI's default (§5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort chosen for its next turn; absent: the model's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The model the CLI says answered last, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_model: Option<String>,
    /// Messages waiting for the running turn to end, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<AgentQueued>,
    /// The queue waits for the user: the last turn didn't finish.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_held: bool,
    /// How full the context is, as the CLI last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<AgentContext>,
    /// The user's own MCP servers in this thread: counts, never names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<AgentMcp>,
    /// Questions waiting for an answer (not counted in `asks`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub asking: u32,
    // ---- History and undo (`docs/protocol/agents.md` §6) ----
    /// In the "Pinned" section.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// On the "Archived" shelf: out of the main list, still searchable.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// Marked unread, or something happened in it since anyone looked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// Out of the main list until then, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until_ms: Option<u64>,
    /// The newest turn's number; 0 when none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turns: u32,
    /// Made by a fork of that thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<AgentForkedFrom>,
    /// Brought in from a session found on the PC.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub found: bool,
    /// It can be read but not continued: one of [`history::readonly`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readonly: Option<String>,
    /// The last rewind can be undone until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<AgentUndo>,
    // ---- Source control (`docs/protocol/agents.md` §8) ----
    /// The branch its folder is on; absent: not a repository, or not read yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// It works in a worktree of its own: its label and branch, never its path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<AgentGitWorktree>,
    /// Files with changes not committed, as the PC last read them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u32>,
    /// What its agent wrote when asked for a commit message or a pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<AgentWrote>,
    // ---- The phone beside the PC (`docs/protocol/agents.md` §11) ----
    /// TCP ports its agent's processes listen on (dev servers), oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<AgentPort>,
    // ---- Project scripts (`docs/protocol/agents.md` §12) ----
    /// Its scripts' runs: running first, then ended ones the PC still keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<AgentRunBrief>,
}

/// One step of a thread's plan (`AgentThread.plan`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPlanStep {
    pub text: String,
    /// One of [`agent::plan_status`].
    pub status: String,
}

impl std::fmt::Debug for AgentPlanStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPlanStep").field("status", &self.status).finish_non_exhaustive()
    }
}

impl AgentPlanStep {
    pub(super) fn is_valid(&self) -> bool {
        self.text.len() <= agent::MAX_PLAN_TEXT_BYTES
            && agent::plan_status::ALL.contains(&self.status.as_str())
    }
}

/// Whether `plan` is within its limits.
fn is_valid_plan(plan: &Option<Vec<AgentPlanStep>>) -> bool {
    plan.as_ref()
        .is_none_or(|steps| steps.len() <= agent::MAX_PLAN_STEPS && steps.iter().all(AgentPlanStep::is_valid))
}

/// `plan` within its limits: steps with an unknown status left out, the
/// rest cut to [`agent::MAX_PLAN_STEPS`], their text cleaned and cut.
fn clean_plan(plan: &mut Option<Vec<AgentPlanStep>>) {
    if let Some(steps) = plan {
        steps.retain(|step| agent::plan_status::ALL.contains(&step.status.as_str()));
        steps.truncate(agent::MAX_PLAN_STEPS);
        for step in steps.iter_mut() {
            clean_line(&mut step.text, agent::MAX_PLAN_TEXT_BYTES);
        }
    }
}

/// Never prints the title, summary or error (protocol v1 §11).
impl std::fmt::Debug for AgentThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentThread")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("state", &self.state)
            .field("mode", &self.mode)
            .field("from_phone", &self.from_phone)
            .field("asks", &self.asks)
            .field("queued", &self.queued.len())
            .field("asking", &self.asking)
            .finish_non_exhaustive()
    }
}

impl AgentThread {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && is_valid_agent_id(&self.agent)
            && self.folder.len() <= agent::MAX_LABEL_BYTES
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && agent::state::ALL.contains(&self.state.as_str())
            // The old words too: a phone without `agent.control` is sent them.
            && agent::mode::ALL.contains(&agent::mode::canonical(&self.mode))
            && fits_opt(&self.summary, agent::MAX_SUMMARY_BYTES)
            && fits_opt(&self.error, agent::MAX_ERROR_BYTES)
            && self.error_code.as_deref().is_none_or(is_agent_code)
            && fits_opt(&self.step, agent::MAX_STEP_BYTES)
            && is_valid_plan(&self.plan)
            && self.model.as_deref().is_none_or(is_model_id)
            && self.effort.as_deref().is_none_or(is_effort)
            && fits_opt(&self.answered_model, agent::MAX_MODEL_ID_BYTES)
            && self.queued.len() <= agent::MAX_QUEUED
            && self.queued.iter().all(AgentQueued::is_valid)
            && agent_history::is_valid_thread_history(self)
            && agent_git::is_valid_thread_git(self)
            && agent_beside::is_valid_thread_ports(self)
            && agent_scripts::is_valid_thread_runs(self)
    }

    /// The thread within its limits, or `None` when an id or a wire word is
    /// bad. An old mode word reads as today's.
    pub fn sanitized(mut self) -> Option<Self> {
        self.mode = agent::mode::canonical(&self.mode).to_owned();
        if !is_valid_agent_id(&self.id)
            || !is_valid_agent_id(&self.agent)
            || !agent::state::ALL.contains(&self.state.as_str())
            || !agent::mode::ALL.contains(&self.mode.as_str())
        {
            return None;
        }
        clean_line(&mut self.folder, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        clean_opt(&mut self.summary, false, agent::MAX_SUMMARY_BYTES);
        clean_opt(&mut self.error, false, agent::MAX_ERROR_BYTES);
        if !self.error_code.as_deref().is_none_or(is_agent_code) {
            self.error_code = None;
        }
        clean_opt(&mut self.step, false, agent::MAX_STEP_BYTES);
        clean_plan(&mut self.plan);
        if !self.model.as_deref().is_none_or(is_model_id) {
            self.model = None;
        }
        if !self.effort.as_deref().is_none_or(is_effort) {
            self.effort = None;
        }
        clean_opt(&mut self.answered_model, false, agent::MAX_MODEL_ID_BYTES);
        if self.answered_model.as_deref().is_some_and(str::is_empty) {
            self.answered_model = None;
        }
        self.queued =
            std::mem::take(&mut self.queued).into_iter().filter_map(AgentQueued::sanitized).collect();
        self.queued.truncate(agent::MAX_QUEUED);
        agent_history::clean_thread_history(&mut self);
        agent_git::clean_thread_git(&mut self);
        agent_beside::clean_thread_ports(&mut self);
        agent_scripts::clean_thread_runs(&mut self);
        Some(self)
    }

    /// The thread as a phone without [`agent::CONTROL`] takes it: its mode
    /// in the old words ([`agent::mode::legacy`]), and what §5 added left out.
    pub fn for_legacy(mut self) -> Self {
        self.mode = agent::mode::legacy(&self.mode).to_owned();
        self.model = None;
        self.effort = None;
        self.answered_model = None;
        self.queued = Vec::new();
        self.queue_held = false;
        self.context = None;
        self.mcp = None;
        self.asking = 0;
        self
    }

    /// Whether a turn is running (`working` or `waiting`).
    pub fn is_running(&self) -> bool {
        matches!(self.state.as_str(), agent::state::WORKING | agent::state::WAITING)
    }
}
