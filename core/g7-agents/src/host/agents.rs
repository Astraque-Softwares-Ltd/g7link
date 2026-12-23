// SPDX-License-Identifier: MPL-2.0
//! What the adapters share: finding the CLIs, probing them (installed,
//! signed in), the steps an adapter reports, and running one agent process
//! with its stdin, stdout and process group.

mod probe;
mod process;

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::api::{self, ApprovalKind, Mode, Outcome, Phase, ThreadError, ToolClass, ToolStatus};

pub use probe::{
    ClaudeAuth, Probe, claude_plan_label, parse_claude_auth, parse_codex_account, parse_version,
    probe_claude, probe_codex, resolve_cli,
};
pub use process::{AgentProcess, Driver, OutLine, Output, run_session};

/// The oldest Claude that understands our approval tool's answer.
pub const CLAUDE_MIN_VERSION: [u32; 3] = [2, 1, 207];
const PROBE_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// After an interrupt, how long the agent has to end the turn itself.
pub const INTERRUPT_GRACE: Duration = Duration::from_secs(10);
/// After SIGTERM, how long before SIGKILL.
pub const TERM_GRACE: Duration = Duration::from_secs(3);
/// After stdin closes, how long a process has to exit on its own.
const EXIT_GRACE: Duration = Duration::from_secs(5);
/// Probe output read at most.
const MAX_PROBE_OUTPUT: u64 = 64 * 1024;
/// stderr kept (debug logs only).
const STDERR_TAIL: usize = 4096;

// ---- What adapters report ----

/// A tool call as shown: a step, and the approval it may need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: String,
    pub title: String,
    pub detail: Option<String>,
    pub kind: ApprovalKind,
    pub command: Option<String>,
    pub diff: Option<String>,
    /// The file the step is about (an edit's, a read's). An approval takes
    /// it only for an edit of that one file.
    pub path: Option<String>,
    /// The agent's own words for what the call does (Claude's `Bash.description`).
    pub description: Option<String>,
    /// What kind of step it is, for clients' icons and words.
    pub class: ToolClass,
    /// The agent's key of the step this one runs inside (a sub-agent's).
    pub group: Option<String>,
}

impl ToolSpec {
    /// A step with only a name and a title, of `class`, asked about as "other".
    pub fn other(name: &str, title: &str, class: ToolClass) -> Self {
        Self {
            name: name.to_owned(),
            title: title.to_owned(),
            detail: None,
            kind: ApprovalKind::Other,
            command: None,
            diff: None,
            path: None,
            description: None,
            class,
            group: None,
        }
    }

    /// What a running step is shown as: the agent's description, else the title.
    pub fn step(&self) -> String {
        let text =
            self.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).unwrap_or(&self.title);
        let line = text.lines().next().unwrap_or_default().trim();
        api::clean_cut(line, api::MAX_STEP).0
    }
}

/// An approval an agent asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalSpec {
    pub kind: ApprovalKind,
    pub title: String,
    pub command: Option<String>,
    pub diff: Option<String>,
    pub path: Option<String>,
    pub reason: Option<String>,
    /// The tool step the approval belongs to.
    pub tool_key: Option<String>,
    /// That step, for when the agent asks before it reported it.
    pub tool: Option<ToolSpec>,
    /// Denying it stops the turn ([`api::Approval::deny_stops`]).
    pub deny_stops: bool,
    /// [`api::Approval::phone`].
    pub phone: Option<api::PhoneTarget>,
}

impl ApprovalSpec {
    pub fn from_tool(tool: &ToolSpec, tool_key: Option<String>) -> Self {
        Self {
            kind: tool.kind,
            title: tool.title.clone(),
            command: tool.command.clone(),
            diff: tool.diff.clone(),
            path: tool.path.clone().filter(|_| tool.kind == ApprovalKind::Edit),
            reason: None,
            tool_key,
            tool: Some(tool.clone()),
            deny_stops: false,
            phone: None,
        }
    }
}

/// How a turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnd {
    pub outcome: Outcome,
    pub summary: Option<String>,
    pub error: Option<ThreadError>,
}

impl TurnEnd {
    pub fn done(summary: Option<String>) -> Self {
        Self { outcome: Outcome::Done, summary, error: None }
    }

    pub fn interrupted() -> Self {
        Self { outcome: Outcome::Interrupted, summary: None, error: None }
    }

    pub fn failed(code: &str, message: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Failed,
            summary: None,
            error: Some(ThreadError { code: code.to_owned(), message: message.into() }),
        }
    }
}

/// Error codes of ours (besides the CLIs' own).
pub mod code {
    pub const AGENT_EXITED: &str = "AGENT_EXITED";
    pub const AGENT_OUTPUT: &str = "AGENT_OUTPUT";
    pub const AGENT_ERROR: &str = "AGENT_ERROR";
    pub const BRIDGE_FAILED: &str = "BRIDGE_FAILED";
    pub const START_FAILED: &str = "START_FAILED";
    pub const USAGE_LIMIT: &str = "usage_limit";
    pub const LOGIN: &str = "login";
}

/// One thing an adapter's mapper saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The agent's own id for the thread (Codex: `thread.id`).
    NativeId(String),
    AssistantOpen {
        key: String,
    },
    AssistantDelta {
        key: String,
        text: String,
    },
    /// An assistant message ended. `final_answer`: it is known now to be
    /// the turn's answer.
    AssistantDone {
        key: String,
        text: String,
        final_answer: bool,
    },
    /// Where an assistant message stands in its turn, once known; it may
    /// come before or after its `AssistantDone`.
    AssistantPhase {
        key: String,
        phase: Phase,
    },
    /// The agent started thinking. Its text, when the CLI gives any, comes
    /// in deltas or with the end.
    ReasoningOpen {
        key: String,
    },
    ReasoningDelta {
        key: String,
        text: String,
    },
    ReasoningDone {
        key: String,
        text: String,
    },
    ToolStart {
        key: String,
        tool: ToolSpec,
    },
    ToolEnd {
        key: String,
        status: ToolStatus,
        output: Option<String>,
    },
    Notice(String),
    /// The agent's own reviewer decided about a step (Codex's "Approve for
    /// me"): `key` is the step's, absent when the review wasn't about one
    /// (network access).
    ToolReview {
        key: Option<String>,
        review: api::ToolReview,
    },
    /// The agent's plan, replacing the one before.
    Plan(Vec<api::PlanStep>),
    TurnEnded(TurnEnd),
    /// A proposed plan (plan mode) opened: Codex's `plan` item. Its text
    /// streams like an answer's.
    PlanOpen {
        key: String,
    },
    PlanDelta {
        key: String,
        text: String,
    },
    /// The plan is complete with `text` (Codex's `item/completed`, Claude's
    /// `ExitPlanMode`); earlier proposed plans of the thread are replaced.
    PlanDone {
        key: String,
        text: String,
    },
    /// The agent took in a steered message: `id` is its user item's id
    /// ([`UserInput::id`]). Claude: its `isReplay` echo.
    Delivered {
        id: String,
    },
    /// The agent started a turn by itself (Claude: a steer it took in
    /// after its `result`). The registry opens a new turn.
    TurnStarted,
    /// The agent's own mark of the running turn, once per turn as soon as
    /// it is known: Claude's `uuid` of the replayed prompt line that
    /// started it (a steer inside a turn makes none), Codex's turn id. It
    /// comes after [`Step::TurnStarted`] when the agent started the turn
    /// itself, and before [`Step::Delivered`]. A fork or rewind continues
    /// from it.
    TurnMark(String),
    /// What the thread's context holds now.
    Context {
        used: u64,
        max: u64,
    },
    /// The agent's usage windows, replacing the ones before (any thread of
    /// that agent may report them).
    Limits(Vec<api::Limit>),
    /// The user's MCP servers this process loaded (our own bridge left out).
    Mcp {
        names: Vec<String>,
        connected: u16,
        need_login: u16,
    },
    /// The model that answered (not `<synthetic>`).
    AnsweredModel(String),
    /// Claude's `system/init` line: the folder's command names come from it
    /// (`commands.list`).
    Init(Value),
}

/// A plan from the agent's `(text, status)` pairs: at most
/// [`api::MAX_PLAN_STEPS`] entries, each text cleaned and cut, empty ones dropped.
pub fn plan_of<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<api::PlanStep> {
    entries
        .into_iter()
        .filter(|(text, _)| !text.trim().is_empty())
        .take(api::MAX_PLAN_STEPS)
        .map(|(text, status)| api::PlanStep {
            text: api::clean_cut(text.trim(), api::MAX_PLAN_TEXT).0,
            status: match status {
                "completed" => api::PlanStatus::Completed,
                "in_progress" | "inProgress" => api::PlanStatus::InProgress,
                _ => api::PlanStatus::Pending,
            },
        })
        .collect()
}

/// The user's answer to an approval, as the agent gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny(DenyReason),
    /// Denied by the user, who said what to do instead (cleaned).
    DenySaying(String),
}

impl Answer {
    /// What the agent is told when it is a denial.
    pub fn deny_message(&self) -> Option<String> {
        match self {
            Self::Allow => None,
            Self::Deny(reason) => Some(reason.message().to_owned()),
            Self::DenySaying(words) => Some(format!("{}{words}", api::DENY_SAID_PREFIX)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyReason {
    User,
    Expired,
    /// The turn ended first.
    Cancelled,
    TooMany,
}

impl DenyReason {
    /// What the agent is told.
    pub fn message(self) -> &'static str {
        match self {
            Self::User | Self::Cancelled => "The user denied this.",
            Self::Expired => "Nobody answered in time. Treat this as denied.",
            Self::TooMany => "Too many requests waiting",
        }
    }
}

/// A question an agent asks the user (§Q4.4), before the host gives it a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionSpec {
    /// The agent's id for it (Codex's `itemId`); the `question` item takes it.
    pub key: Option<String>,
    /// 1 to [`api::MAX_ASKS`]; the host cleans and cuts them.
    pub asks: Vec<api::Ask>,
}

/// The answers to a question, as the agent gets them. Its `Debug` prints
/// nothing of them, and they are overwritten with zeros when dropped: a
/// secret ask's answer exists only here and in the reply to the agent.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SecretAnswers(Vec<api::Answer>);

impl SecretAnswers {
    pub fn new(answers: Vec<api::Answer>) -> Self {
        Self(answers)
    }

    pub fn answers(&self) -> &[api::Answer] {
        &self.0
    }

    /// The answer to the ask `id`.
    pub fn get(&self, id: &str) -> Option<&api::Answer> {
        self.0.iter().find(|a| a.id == id)
    }
}

fn zero(text: &mut String) {
    let mut bytes = std::mem::take(text).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
}

impl Drop for SecretAnswers {
    fn drop(&mut self) {
        for answer in &mut self.0 {
            answer.labels.iter_mut().for_each(zero);
            if let Some(other) = answer.other.as_mut() {
                zero(other);
            }
        }
    }
}

impl std::fmt::Debug for SecretAnswers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretAnswers(..)")
    }
}

/// How a question ended, as the agent is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionReply {
    Answered(SecretAnswers),
    /// The user dismissed it.
    Dismissed,
    /// Nobody answered in time.
    Expired,
    /// The turn ended, or too many were waiting.
    Cancelled,
}

/// What a session sends the registry.
#[derive(Debug)]
pub enum AgentEvent {
    Step(Step),
    Approval {
        spec: Box<ApprovalSpec>,
        reply: oneshot::Sender<Answer>,
    },
    /// The agent asks the user (Codex's `item/tool/requestUserInput`).
    Question {
        spec: QuestionSpec,
        reply: oneshot::Sender<QuestionReply>,
    },
    /// The process is gone; `code` is its exit status when it had one.
    Exited {
        code: Option<i32>,
    },
}

/// One process's settings (§Q4.2), from the thread and its folder. The
/// host checks them; adapters map them to fixed flags and fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSettings {
    pub mode: Mode,
    /// Absent: the CLI's default.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The folder's MCP switch.
    pub mcp: bool,
    /// The agent's default model and its default effort, from its list,
    /// for fields that need a model named (Codex's `collaborationMode`).
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
}

impl LaunchSettings {
    /// `mode` with the CLI's defaults and the MCP switch on.
    pub fn new(mode: Mode) -> Self {
        Self { mode, model: None, effort: None, mcp: true, default_model: None, default_effort: None }
    }
}

/// A message for the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInput {
    /// Its user item's id: [`Step::Delivered`] names it.
    pub id: String,
    pub text: String,
    /// The images, as this agent takes them, built by the host from its
    /// image store: Claude `image` content blocks, Codex `localImage`
    /// inputs. They go before the text, in order.
    pub images: Vec<Value>,
}

impl UserInput {
    /// Text alone, with no item id.
    pub fn text(text: impl Into<String>) -> Self {
        Self { id: String::new(), text: text.into(), images: Vec::new() }
    }
}

/// What the registry tells a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCmd {
    /// A message that starts the next turn.
    Send(UserInput),
    /// A message for the running turn (§Q4.5). An adapter that can't take
    /// it now reports nothing for it; the registry only steers agents that
    /// say `can: steer`.
    Steer(UserInput),
    Interrupt,
    /// Close stdin; the process exits when it's done.
    Close,
    /// Close stdin, SIGTERM the process group, SIGKILL after [`TERM_GRACE`].
    Kill,
}

/// Events go here, tagged with the thread and the session generation.
pub type EventTx = mpsc::UnboundedSender<(String, u64, AgentEvent)>;

/// The CLI flags for a mode, for logs and tests.
pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "ask",
        Mode::AcceptEdits => "accept_edits",
        Mode::Auto => "auto",
        Mode::Plan => "plan",
        Mode::Full => "full",
    }
}

/// A path shown relative to `cwd` when it's inside it.
pub fn display_path(path: &str, cwd: &Path) -> String {
    let p = Path::new(path);
    match p.strip_prefix(cwd) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().into_owned(),
        _ => path.to_owned(),
    }
}

/// `text` as diff lines with `prefix` on each.
pub fn prefixed_lines(text: &str, prefix: char) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 16 + 2);
    for line in text.lines() {
        out.push(prefix);
        out.push_str(line);
        out.push('\n');
    }
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

/// One file's change as a git-style unified diff, so clients can count
/// its lines and tell its file: `diff --git`, `---`/`+++`, then the hunks.
/// `body`: an added or deleted file's content, or an update's unified diff
/// (with or without headers of its own).
pub fn file_diff(path: &str, kind: &str, move_path: Option<&str>, body: &str) -> String {
    let body = body.trim_end_matches('\n');
    let lines = body.lines().count();
    let (old, new, hunks) = match kind {
        "add" => {
            let hunk = format!("@@ -0,0 +1,{lines} @@\n{}", prefixed_lines(body, '+'));
            ("/dev/null".to_owned(), format!("b/{path}"), (lines > 0).then_some(hunk))
        }
        "delete" => {
            let hunk = format!("@@ -1,{lines} +0,0 @@\n{}", prefixed_lines(body, '-'));
            (format!("a/{path}"), "/dev/null".to_owned(), (lines > 0).then_some(hunk))
        }
        _ => {
            if body.starts_with("diff --git ") {
                return body.to_owned();
            }
            let new = move_path.filter(|m| !m.is_empty()).unwrap_or(path);
            let head = format!("diff --git a/{path} b/{new}");
            if body.starts_with("--- ") {
                return format!("{head}\n{body}");
            }
            (format!("a/{path}"), format!("b/{new}"), (!body.is_empty()).then(|| body.to_owned()))
        }
    };
    let shown = if new == "/dev/null" { path } else { &new[2..] };
    let mut out = format!("diff --git a/{path} b/{shown}\n--- {old}\n+++ {new}");
    if let Some(hunks) = hunks {
        out.push('\n');
        out.push_str(&hunks);
    }
    out
}

#[cfg(test)]
mod tests;
