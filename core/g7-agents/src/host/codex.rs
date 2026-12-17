// SPDX-License-Identifier: MPL-2.0
//! The Codex adapter (§5): `codex app-server` over stdio JSON-RPC, one
//! process per thread.
//!
//! Phase 2 (§Q4): each `turn/start` carries the thread's model and effort,
//! and its collaboration mode (plan or default) when Codex accepted the
//! experimental API; a message sent while a turn runs goes in with
//! `turn/steer`; questions come as `item/tool/requestUserInput`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::api::{self, ApprovalKind, Limit, Mode, Phase, ReviewStatus, ToolClass, ToolReview, ToolStatus};
use crate::host::agents::{
    Answer, ApprovalSpec, Driver, LaunchSettings, Output, QuestionReply, QuestionSpec, SessionCmd, Step,
    ToolSpec, TurnEnd, UserInput, code, display_path, file_diff, parse_codex_account, plan_of,
};
use crate::host::claude::{MCP_SERVER, usage_limit_message};
use crate::host::{catalog, phone_use, plan, questions};

/// How we name ourselves to Codex (`clientInfo`, a documented field).
pub const CLIENT_NAME: &str = "G7 Linux";

/// `initialize`, asking for the experimental API (plan mode's one field, §Q4.2).
pub fn initialize_request(id: u64) -> Value {
    initialize_request_with(id, true)
}

/// `initialize`, with or without the experimental API.
pub fn initialize_request_with(id: u64, experimental: bool) -> Value {
    let capabilities = if experimental { json!({"experimentalApi": true}) } else { Value::Null };
    json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": {
        "clientInfo": {"name": CLIENT_NAME, "title": CLIENT_NAME, "version": env!("CARGO_PKG_VERSION")},
        "capabilities": capabilities,
    }})
}

/// What Codex is told about asking for a mode, as `thread/start`,
/// `thread/resume` and `thread/fork` take it (plan §1.3, spikes 3 to 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    /// `approvalPolicy`.
    pub policy: &'static str,
    /// `sandbox`.
    pub sandbox: &'static str,
    /// `approvalsReviewer`: always sent, since a resume without it keeps
    /// the reviewer the thread had (spike 4).
    pub reviewer: &'static str,
}

/// Codex's own presets: `ask` is its "Ask for approval", `auto` its
/// "Approve for me" (its reviewer answers), `full` its "Full access".
/// `plan` keeps asking before everything it doesn't trust, as it always
/// did. `accept_edits` isn't offered for Codex; it would ask as `ask`.
pub fn permissions(mode: Mode) -> Permissions {
    let (policy, sandbox, reviewer) = match mode {
        Mode::Ask | Mode::AcceptEdits => ("on-request", "workspace-write", "user"),
        Mode::Auto => ("on-request", "workspace-write", "auto_review"),
        Mode::Full => ("never", "danger-full-access", "user"),
        Mode::Plan => ("untrusted", "workspace-write", "user"),
    };
    Permissions { policy, sandbox, reviewer }
}

/// `params` with the mode's permissions.
fn with_permissions(mut params: Value, mode: Mode) -> Value {
    let p = permissions(mode);
    params["approvalPolicy"] = json!(p.policy);
    params["sandbox"] = json!(p.sandbox);
    params["approvalsReviewer"] = json!(p.reviewer);
    params
}

/// The notice after a plain Deny that Codex could only take as `cancel`
/// (the request offered no `decline`, as an escalation in "Ask for
/// approval" does): Codex stops the turn (spike 5a).
pub const DENY_STOPPED: &str = "You denied it, so Codex stopped this turn.";

/// `turn/start` asks for reasoning summaries (`ReasoningSummary`), so the
/// thinking line can show what the model thinks about when Codex sends it.
pub const REASONING_SUMMARY: &str = "auto";

/// Denying with the user's words: after the decline, the turn is
/// interrupted so the words go as the next turn at once (§P8.3). Off: the
/// turn finishes by itself first.
pub const INTERRUPT_FOR_REPLY: bool = true;

/// The error code and message of a plan-mode turn this Codex can't run.
pub const PLAN_UNAVAILABLE_CODE: &str = "plan_unavailable";
pub const PLAN_UNAVAILABLE: &str = "Plan isn't available with this version of Codex.";
/// The notice when Codex compacted the conversation.
pub const COMPACTED: &str = "Compacted the conversation.";
/// A copy through a turn Codex no longer has (`thread/fork`).
pub const FORK_TURN_GONE: &str = "Codex no longer has the message this continues from.";
/// The one Codex command G7 sends as a request of its own (§Q4.7).
const COMPACT_COMMAND: &str = "/compact";

/// How long Codex lets one of our tools take: the user may be asked first,
/// and an approval waits up to [`api::APPROVAL_LIFETIME_MS`].
const TOOL_TIMEOUT_SECS: u64 = api::APPROVAL_LIFETIME_MS / 1000 + 600;

/// `config` for a thread whose agent may use an app on the phone: our MCP
/// server beside the user's own, with the phone tools alone. Codex doesn't
/// ask before them, since the host does ([`phone_use`]).
pub fn phone_config(bridge_exe: &Path, socket: &Path, bridge_token: &str) -> Value {
    json!({"mcp_servers": {MCP_SERVER: {
        "command": bridge_exe.to_string_lossy(),
        "args": ["mcp-approve"],
        "env": {"G7_AGENTS_SOCKET": socket.to_string_lossy(), "G7_AGENTS_BRIDGE_TOKEN": bridge_token},
        "enabled_tools": phone_use::TOOLS,
        "default_tools_approval_mode": "approve",
        "tool_timeout_sec": TOOL_TIMEOUT_SECS,
    }}})
}

/// Every method the adapter sends Codex (§Q4.2): each is in the stable
/// schema; the one experimental field it uses is `turn/start.collaborationMode`.
pub const METHODS: [&str; 12] = [
    "initialize",
    "account/read",
    "thread/start",
    "thread/resume",
    "thread/fork",
    "turn/start",
    "turn/steer",
    "turn/interrupt",
    "thread/compact/start",
    "skills/list",
    "model/list",
    "account/rateLimits/read",
];

/// `thread/fork`'s params (§U6.2; spike S-5): a copy of `from` through the
/// turn `last_turn` (inclusive; absent: the whole thread), without its
/// turns in the reply, with what `thread/resume` sends.
pub fn fork_params(from: &str, last_turn: Option<&str>, cwd: &str, mode: Mode) -> Value {
    let mut params = with_permissions(json!({"threadId": from, "cwd": cwd, "excludeTurns": true}), mode);
    if let Some(turn) = last_turn {
        params["lastTurnId"] = json!(turn);
    }
    params
}

/// The `thread/fork` request.
pub fn fork_request(id: u64, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "thread/fork", "params": params})
}

/// The `initialized` notification that follows `initialize`'s answer.
pub fn initialized() -> Value {
    json!({"jsonrpc": "2.0", "method": "initialized"})
}

/// Codex's answer to a `thread/fork` whose turn it doesn't have [spike S-5.3].
pub fn is_turn_not_found(error: &Value) -> bool {
    error.get("code").and_then(Value::as_i64) == Some(-32600)
        && s(error, "message").is_some_and(|m| m.starts_with("turn not found"))
}

/// How the next process of a thread starts from a copy of a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkStart {
    /// The thread the copy is made from.
    pub from: String,
    /// The last turn the copy keeps; absent: all of them.
    pub last_turn: Option<String>,
}

/// Codex's `phase` of an agent message.
fn phase_of(item: &Value) -> Option<Phase> {
    match s(item, "phase") {
        Some("commentary") => Some(Phase::Interim),
        Some("final_answer") => Some(Phase::Final),
        _ => None,
    }
}

/// A reasoning item's summary as text: its entries, each a string or an
/// object with a string `text`, a blank line between them.
fn summary_text(item: &Value) -> String {
    let Some(entries) = item.get("summary").and_then(Value::as_array) else { return String::new() };
    entries
        .iter()
        .filter_map(|e| e.as_str().or_else(|| s(e, "text")))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// The command shown for a `commandExecution` item or approval: `command`,
/// what runs, without the shell Codex runs it in. Its `commandActions` are
/// only Codex's summary of it, so they're never shown in its place.
fn command_text(v: &Value) -> String {
    let command = s(v, "command").unwrap_or_default();
    shell_script(command).unwrap_or_else(|| command.to_owned())
}

/// The script of a command that is a system shell running just that
/// (`/bin/bash -lc '…'`); `None` for anything else, shown whole.
fn shell_script(command: &str) -> Option<String> {
    let words = shell_words(command)?;
    let [shell, flag, script] = words.as_slice() else { return None };
    let name = ["/usr/bin/", "/bin/"].iter().find_map(|dir| shell.strip_prefix(dir)).unwrap_or(shell);
    let wrapper = matches!(name, "bash" | "sh" | "zsh") && matches!(flag.as_str(), "-c" | "-lc");
    (wrapper && !script.trim().is_empty()).then(|| script.clone())
}

/// The words a POSIX shell reads in `line`; `None` when it would do more than
/// read words (an operator, an expansion, a comment) or a quote isn't closed.
fn shell_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '$' | '`' => return None,
                        '\\' => match chars.next()? {
                            c @ ('$' | '`' | '"' | '\\') => word.push(c),
                            '\n' => {}
                            c => word.extend(['\\', c]),
                        },
                        c => word.push(c),
                    }
                }
            }
            '\\' => match chars.next()? {
                '\n' => {}
                c => word.get_or_insert_default().push(c),
            },
            c if c.is_alphanumeric() || "-_./:,+@%=".contains(c) => word.get_or_insert_default().push(c),
            _ => return None,
        }
    }
    words.extend(word);
    Some(words)
}

/// A finished automatic review (`item/autoApprovalReview/completed`, marked
/// UNSTABLE in Codex's schema): `None` unless it has a status we know and
/// that isn't still running. The risk is kept only as a short plain word.
fn auto_review(params: &Value) -> Option<ToolReview> {
    let review = params.get("review")?;
    let status = match s(review, "status")? {
        "approved" => ReviewStatus::Approved,
        "denied" => ReviewStatus::Denied,
        "timedOut" => ReviewStatus::TimedOut,
        "aborted" => ReviewStatus::Aborted,
        _ => return None,
    };
    let risk = s(review, "riskLevel").map(str::trim).filter(|w| {
        !w.is_empty()
            && w.len() <= api::MAX_REVIEW_WORD
            && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    let rationale = s(review, "rationale")
        .map(|r| api::clean_cut(r.trim(), api::MAX_REVIEW_RATIONALE).0)
        .filter(|r| !r.is_empty());
    Some(ToolReview { status, risk: risk.map(str::to_owned), rationale })
}

fn command_tool(item: &Value) -> ToolSpec {
    let command = command_text(item);
    ToolSpec {
        name: "shell".into(),
        title: "Run command".into(),
        detail: Some(command.clone()),
        kind: ApprovalKind::Command,
        command: Some(command),
        diff: None,
        path: None,
        description: None,
        class: ToolClass::Command,
        group: None,
    }
}

/// A `fileChange` item as a step; whether it changes one file.
fn file_tool(item: &Value, cwd: &Path) -> (ToolSpec, bool) {
    let changes = item.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut detail = String::new();
    let mut paths = Vec::new();
    for change in &changes {
        let path = display_path(s(change, "path").unwrap_or_default(), cwd);
        let kind = change.get("kind").and_then(|k| s(k, "type")).unwrap_or("update");
        let moved = change.get("kind").and_then(|k| s(k, "move_path")).map(|m| display_path(m, cwd));
        if !detail.is_empty() {
            detail.push('\n');
        }
        detail.push_str(&file_diff(&path, kind, moved.as_deref(), s(change, "diff").unwrap_or_default()));
        paths.push(path);
    }
    let single = paths.len() == 1;
    let spec = ToolSpec {
        name: "apply_patch".into(),
        title: "Edit files".into(),
        detail: Some(detail.clone()),
        kind: ApprovalKind::Edit,
        command: None,
        diff: Some(detail),
        path: paths.into_iter().next(),
        description: None,
        class: ToolClass::Edit,
        group: None,
    };
    (spec, single)
}

/// A request Codex sent us.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerRequest {
    /// `decline_ok`: the request offers `decline`; without it a denial is
    /// `cancel`, which stops the turn.
    Approval {
        spec: Box<ApprovalSpec>,
        decline_ok: bool,
    },
    /// The agent asks the user (`item/tool/requestUserInput`).
    Question(QuestionSpec),
    /// A question with nothing we can show: answered empty at once.
    EmptyQuestion,
    /// Codex asks before it calls a tool of ours: accepted.
    OurTool,
    /// An MCP server asks for input (`mcpServer/elicitation/request`): declined.
    Elicitation,
    Unsupported,
}

/// Turns Codex notifications and server requests into steps (§5.4, §5.5).
#[derive(Debug)]
pub struct CodexMapper {
    cwd: PathBuf,
    /// File changes by item id (their approvals carry no diff), and whether
    /// each changes one file.
    file_changes: HashMap<String, (ToolSpec, bool)>,
    last_final: Option<String>,
    last_text: Option<String>,
    turn_id: Option<String>,
    turn_running: bool,
    rate_limits: Option<Value>,
    /// Reasoning items started and not completed, and whether each has text.
    reasoning: HashMap<String, bool>,
    /// Agent messages of the turn, in order, and whether each has its phase.
    turn_texts: Vec<(String, bool)>,
    /// The usage windows seen, merged from sparse updates.
    limits: Vec<Limit>,
    /// The user's MCP servers by name: their status and failure reason.
    mcp: BTreeMap<String, (String, Option<String>)>,
    mcp_sent: Option<(u16, u16, Vec<String>)>,
    /// Plan items started and not completed.
    plans: Vec<String>,
    /// This turn's compaction was reported.
    compacted: bool,
    /// This turn's id was reported as its mark ([`Step::TurnMark`]).
    marked: bool,
    /// The thread runs with [`phone_config`], so its server [`MCP_SERVER`] is ours.
    ours: bool,
}

impl CodexMapper {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            file_changes: HashMap::new(),
            last_final: None,
            last_text: None,
            turn_id: None,
            turn_running: false,
            rate_limits: None,
            reasoning: HashMap::new(),
            turn_texts: Vec::new(),
            limits: Vec::new(),
            mcp: BTreeMap::new(),
            mcp_sent: None,
            plans: Vec::new(),
            compacted: false,
            marked: false,
            ours: false,
        }
    }

    /// The running turn's id, once, as its mark: a copy through this turn
    /// keeps it (`thread/fork { lastTurnId }`, §U6.2).
    fn mark(&mut self, steps: &mut Vec<Step>) {
        if self.turn_running
            && !self.marked
            && let Some(id) = self.turn_id.as_deref().filter(|id| crate::host::fork::is_mark(id))
        {
            self.marked = true;
            steps.push(Step::TurnMark(id.to_owned()));
        }
    }

    /// A message's phase, when Codex gave one; records that it has it.
    fn note_text(&mut self, id: &str, phase: Option<Phase>) {
        match self.turn_texts.iter_mut().find(|(k, _)| k == id) {
            Some((_, phased)) => *phased |= phase.is_some(),
            None => self.turn_texts.push((id.to_owned(), phase.is_some())),
        }
    }

    /// The turn completed: a message still without a phase is the answer
    /// when it is the turn's last, else said on the way.
    fn settle_phases(&mut self, steps: &mut Vec<Step>) {
        let last = self.turn_texts.len().saturating_sub(1);
        for (i, (key, phased)) in self.turn_texts.iter_mut().enumerate() {
            if !*phased {
                *phased = true;
                let phase = if i == last { Phase::Final } else { Phase::Interim };
                steps.push(Step::AssistantPhase { key: key.clone(), phase });
            }
        }
    }

    pub fn turn_id(&self) -> Option<&str> {
        self.turn_id.as_deref()
    }

    pub fn turn_running(&self) -> bool {
        self.turn_running
    }

    pub fn turn_started(&mut self) {
        self.turn_running = true;
        self.last_final = None;
        self.last_text = None;
        self.compacted = false;
        self.marked = false;
    }

    /// The running turn's id, from `turn/start`'s reply; its mark when it
    /// is the first word of it.
    pub fn set_turn_id(&mut self, id: Option<String>, steps: &mut Vec<Step>) {
        if self.turn_running {
            self.turn_id = id;
            self.mark(steps);
        }
    }

    fn end_turn(&mut self, end: TurnEnd) -> Step {
        self.turn_running = false;
        self.turn_id = None;
        self.file_changes.clear();
        self.reasoning.clear();
        self.turn_texts.clear();
        self.plans.clear();
        Step::TurnEnded(end)
    }

    /// The compaction's notice, once per turn. A compaction Codex ran
    /// without a turn of its own ends the one we opened for it.
    fn compacted(&mut self, steps: &mut Vec<Step>) {
        if !self.compacted {
            self.compacted = true;
            steps.push(Step::Notice(COMPACTED.to_owned()));
        }
        if self.turn_running && self.turn_id.is_none() {
            steps.push(self.end_turn(TurnEnd::done(None)));
        }
    }

    /// The MCP servers' state changed: reported when what we show changed.
    fn mcp_changed(&mut self, steps: &mut Vec<Step>) {
        let connected = self.mcp.values().filter(|(status, _)| status == "ready").count();
        let need_login = self
            .mcp
            .values()
            .filter(|(_, reason)| reason.as_deref() == Some("reauthenticationRequired"))
            .count();
        let names: Vec<String> = self.mcp.keys().take(api::MAX_MCP_NAMES).cloned().collect();
        let now = (
            u16::try_from(connected).unwrap_or(u16::MAX),
            u16::try_from(need_login).unwrap_or(u16::MAX),
            names,
        );
        if self.mcp_sent.as_ref() != Some(&now) {
            self.mcp_sent = Some(now.clone());
            let (connected, need_login, names) = now;
            steps.push(Step::Mcp { names, connected, need_login });
        }
    }

    /// A notification (a line with `method` and no `id`).
    pub fn notification(&mut self, msg: &Value) -> Vec<Step> {
        let params = msg.get("params").unwrap_or(&Value::Null);
        let mut steps = Vec::new();
        match s(msg, "method").unwrap_or_default() {
            "turn/started" => {
                let id = params.get("turn").and_then(|t| s(t, "id")).map(str::to_owned);
                if id.is_some() {
                    self.turn_id = id;
                    self.mark(&mut steps);
                }
            }
            "item/started" => {
                let item = params.get("item").unwrap_or(&Value::Null);
                let Some(id) = s(item, "id").map(str::to_owned) else { return steps };
                match s(item, "type").unwrap_or_default() {
                    "agentMessage" => {
                        let phase = phase_of(item);
                        self.note_text(&id, phase);
                        steps.push(Step::AssistantOpen { key: id.clone() });
                        if let Some(phase) = phase {
                            steps.push(Step::AssistantPhase { key: id, phase });
                        }
                    }
                    "plan" => {
                        if !self.plans.contains(&id) {
                            self.plans.push(id.clone());
                            steps.push(Step::PlanOpen { key: id });
                        }
                    }
                    "reasoning" => {
                        self.reasoning.insert(id.clone(), false);
                        steps.push(Step::ReasoningOpen { key: id });
                    }
                    "commandExecution" => steps.push(Step::ToolStart { key: id, tool: command_tool(item) }),
                    "fileChange" => {
                        let (tool, single) = file_tool(item, &self.cwd);
                        self.file_changes.insert(id.clone(), (tool.clone(), single));
                        steps.push(Step::ToolStart { key: id, tool });
                    }
                    kind @ ("mcpToolCall"
                    | "dynamicToolCall"
                    | "webSearch"
                    | "imageView"
                    | "collabAgentToolCall") => {
                        let tool = s(item, "tool").unwrap_or(kind);
                        let title = match (kind, s(item, "server")) {
                            ("mcpToolCall", Some(server)) => phone_use::mcp_title(
                                server,
                                tool,
                                item.get("arguments").unwrap_or(&Value::Null),
                            ),
                            _ => tool.to_owned(),
                        };
                        let class = match kind {
                            "mcpToolCall" => ToolClass::Mcp,
                            "webSearch" => ToolClass::Web,
                            "collabAgentToolCall" => ToolClass::Agent,
                            _ => ToolClass::Other,
                        };
                        steps.push(Step::ToolStart { key: id, tool: ToolSpec::other(kind, &title, class) });
                    }
                    _ => {}
                }
            }
            "item/plan/delta" => {
                if let (Some(key), Some(text)) = (s(params, "itemId"), s(params, "delta"))
                    && !text.is_empty()
                    && self.plans.iter().any(|p| p == key)
                {
                    steps.push(Step::PlanDelta { key: key.to_owned(), text: text.to_owned() });
                }
            }
            "item/reasoning/summaryTextDelta" => {
                if let (Some(key), Some(text)) = (s(params, "itemId"), s(params, "delta"))
                    && !text.is_empty()
                    && let Some(has_text) = self.reasoning.get_mut(key)
                {
                    *has_text = true;
                    steps.push(Step::ReasoningDelta { key: key.to_owned(), text: text.to_owned() });
                }
            }
            "item/reasoning/summaryPartAdded" => {
                if let Some(key) = s(params, "itemId")
                    && self.reasoning.get(key) == Some(&true)
                {
                    steps.push(Step::ReasoningDelta { key: key.to_owned(), text: "\n\n".to_owned() });
                }
            }
            "item/agentMessage/delta" => {
                if let (Some(key), Some(text)) = (s(params, "itemId"), s(params, "delta"))
                    && !text.is_empty()
                {
                    steps.push(Step::AssistantDelta { key: key.to_owned(), text: text.to_owned() });
                }
            }
            "item/completed" => {
                let item = params.get("item").unwrap_or(&Value::Null);
                let Some(id) = s(item, "id").map(str::to_owned) else { return steps };
                let status = s(item, "status").unwrap_or_default();
                match s(item, "type").unwrap_or_default() {
                    "agentMessage" => {
                        let text = s(item, "text").unwrap_or_default().to_owned();
                        let phase = phase_of(item);
                        let final_answer = phase == Some(Phase::Final);
                        if final_answer {
                            self.last_final = Some(text.clone());
                        }
                        if !text.trim().is_empty() {
                            self.last_text = Some(text.clone());
                        }
                        self.note_text(&id, phase);
                        steps.push(Step::AssistantDone { key: id.clone(), text, final_answer });
                        if let Some(phase) = phase {
                            steps.push(Step::AssistantPhase { key: id, phase });
                        }
                    }
                    "plan" => {
                        if !self.plans.contains(&id) {
                            steps.push(Step::PlanOpen { key: id.clone() });
                        }
                        self.plans.retain(|p| *p != id);
                        steps.push(Step::PlanDone { key: id, text: plan::codex_plan_text(item) });
                    }
                    "contextCompaction" => self.compacted(&mut steps),
                    "reasoning" => {
                        self.reasoning.remove(&id);
                        steps.push(Step::ReasoningDone { key: id, text: summary_text(item) });
                    }
                    "commandExecution" => {
                        let status = match status {
                            "completed" if item.get("exitCode").and_then(Value::as_i64) == Some(0) => {
                                ToolStatus::Ok
                            }
                            "declined" => ToolStatus::Denied,
                            _ => ToolStatus::Error,
                        };
                        let output = s(item, "aggregatedOutput").filter(|o| !o.is_empty()).map(str::to_owned);
                        steps.push(Step::ToolEnd { key: id, status, output });
                    }
                    "fileChange" => {
                        let status = match status {
                            "completed" => ToolStatus::Ok,
                            "declined" => ToolStatus::Denied,
                            _ => ToolStatus::Error,
                        };
                        steps.push(Step::ToolEnd { key: id, status, output: None });
                    }
                    "mcpToolCall" | "dynamicToolCall" | "webSearch" | "imageView" | "collabAgentToolCall" => {
                        let status = if matches!(status, "failed" | "error") {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Ok
                        };
                        steps.push(Step::ToolEnd { key: id, status, output: None });
                    }
                    _ => {}
                }
            }
            "error" => {
                if params.get("willRetry").and_then(Value::as_bool) == Some(true)
                    && let Some(message) = params.get("error").and_then(|e| s(e, "message"))
                {
                    steps.push(Step::Notice(message.to_owned()));
                }
            }
            "account/rateLimits/updated" => {
                if let Some(snapshot) = params.get("rateLimits") {
                    catalog::merge_limits(&mut self.limits, catalog::codex_limits(snapshot));
                    if !self.limits.is_empty() {
                        steps.push(Step::Limits(self.limits.clone()));
                    }
                }
                // Only the windows are kept (no plan, credits or account).
                self.rate_limits = params.get("rateLimits").map(|r| {
                    json!({"primary": r.get("primary").cloned(), "secondary": r.get("secondary").cloned()})
                });
            }
            "thread/tokenUsage/updated" => {
                let usage = params.get("tokenUsage").unwrap_or(&Value::Null);
                let used = usage.pointer("/last/totalTokens").and_then(Value::as_u64).unwrap_or(0);
                let max = usage.get("modelContextWindow").and_then(Value::as_u64).unwrap_or(0);
                if used > 0 && max > 0 {
                    steps.push(Step::Context { used, max });
                }
            }
            "mcpServer/startupStatus/updated" => {
                if let (Some(name), Some(status)) = (s(params, "name"), s(params, "status")) {
                    let name = api::clean_cut(name.trim(), api::MAX_MCP_NAME).0;
                    // The user's servers; ours isn't one.
                    if !name.is_empty()
                        && name != MCP_SERVER
                        && (self.mcp.contains_key(&name) || self.mcp.len() < api::MAX_MCP_NAMES * 4)
                    {
                        let reason = s(params, "failureReason").map(str::to_owned);
                        self.mcp.insert(name, (status.to_owned(), reason));
                        self.mcp_changed(&mut steps);
                    }
                }
            }
            "model/rerouted" => {
                if let Some(model) =
                    s(params, "toModel").map(|m| api::clean_cut(m.trim(), api::MAX_MODEL_ID).0)
                    && !model.is_empty()
                {
                    steps.push(Step::AnsweredModel(model));
                }
            }
            "thread/compacted" => self.compacted(&mut steps),
            // "Approve for me": what Codex's reviewer decided (spike 3). The
            // started notice and `guardianWarning` say nothing more.
            "item/autoApprovalReview/completed" => {
                if let Some(review) = auto_review(params) {
                    let key = s(params, "targetItemId").filter(|k| !k.is_empty()).map(str::to_owned);
                    steps.push(Step::ToolReview { key, review });
                }
            }
            "turn/plan/updated" => {
                if let Some(entries) = params.get("plan").and_then(Value::as_array) {
                    steps.push(Step::Plan(plan_of(
                        entries
                            .iter()
                            .map(|e| (s(e, "step").unwrap_or_default(), s(e, "status").unwrap_or_default())),
                    )));
                }
            }
            "turn/completed" => {
                if !self.turn_running {
                    return steps;
                }
                let turn = params.get("turn").unwrap_or(&Value::Null);
                let end = match s(turn, "status") {
                    Some("completed") => {
                        self.settle_phases(&mut steps);
                        TurnEnd::done(self.last_final.clone().or_else(|| self.last_text.clone()))
                    }
                    Some("interrupted") => TurnEnd::interrupted(),
                    _ => self.failure(turn.get("error").unwrap_or(&Value::Null)),
                };
                steps.push(self.end_turn(end));
            }
            _ => {}
        }
        steps
    }

    /// The latest reset time of the windows the usage limit filled, in seconds.
    fn limit_resets(&self) -> Option<u64> {
        let limits = self.rate_limits.as_ref()?;
        ["primary", "secondary"]
            .iter()
            .filter_map(|w| limits.get(*w))
            .filter(|w| w.get("usedPercent").and_then(Value::as_i64).is_some_and(|p| p >= 100))
            .filter_map(|w| w.get("resetsAt").and_then(Value::as_u64))
            .max()
    }

    fn failure(&self, error: &Value) -> TurnEnd {
        let message = s(error, "message").unwrap_or("The turn failed.").to_owned();
        let info = error.get("codexErrorInfo").unwrap_or(&Value::Null);
        let info_code = match info {
            Value::String(code) => Some(code.clone()),
            Value::Object(map) => map.keys().next().cloned(),
            _ => None,
        };
        match info_code.as_deref() {
            Some("usageLimitExceeded" | "rateLimitExceeded") => {
                TurnEnd::failed(code::USAGE_LIMIT, usage_limit_message(self.limit_resets()))
            }
            Some("unauthorized") => TurnEnd::failed(code::LOGIN, message),
            Some(other) => TurnEnd::failed(crate::api::cut(other, crate::api::MAX_ERROR_CODE), message),
            None => TurnEnd::failed("failed", message),
        }
    }

    /// A server request (a line with `method` and `id`).
    pub fn server_request(&mut self, msg: &Value) -> ServerRequest {
        let params = msg.get("params").unwrap_or(&Value::Null);
        let decline_ok = params
            .get("availableDecisions")
            .and_then(Value::as_array)
            .is_none_or(|list| list.iter().any(|d| d.as_str() == Some("decline")));
        let reason = s(params, "reason").filter(|r| !r.is_empty()).map(str::to_owned);
        let item_id = s(params, "itemId").map(str::to_owned);
        match s(msg, "method").unwrap_or_default() {
            "item/commandExecution/requestApproval" => {
                let tool = command_tool(params);
                let mut spec = ApprovalSpec::from_tool(&tool, item_id);
                // A connection isn't the command: allowing one mustn't allow the
                // command later. Nor is there a rule for a request that names none.
                let host = params.get("networkApprovalContext").and_then(|n| s(n, "host"));
                if let Some(host) = host {
                    spec.kind = ApprovalKind::Other;
                    spec.title = format!("Connect to {host}");
                }
                if spec.command.as_deref().is_none_or(|c| c.trim().is_empty()) {
                    spec.kind = ApprovalKind::Other;
                    spec.command = None;
                }
                spec.reason = reason;
                spec.deny_stops = !decline_ok;
                ServerRequest::Approval { spec: Box::new(spec), decline_ok }
            }
            "item/fileChange/requestApproval" => {
                let (tool, single) =
                    item_id.as_ref().and_then(|id| self.file_changes.get(id)).cloned().unwrap_or_else(|| {
                        let tool = ToolSpec {
                            kind: ApprovalKind::Edit,
                            ..ToolSpec::other("apply_patch", "Edit files", ToolClass::Edit)
                        };
                        (tool, false)
                    });
                let mut spec = ApprovalSpec::from_tool(&tool, item_id);
                // The request names a file only when it changes just that one.
                if !single {
                    spec.path = None;
                }
                if let Some(path) = &spec.path {
                    spec.title = format!("Edit {path}");
                }
                spec.reason = reason;
                spec.deny_stops = !decline_ok;
                ServerRequest::Approval { spec: Box::new(spec), decline_ok }
            }
            "item/tool/requestUserInput" => match questions::codex_spec(params) {
                Some(spec) => ServerRequest::Question(spec),
                None => ServerRequest::EmptyQuestion,
            },
            // Ours asks nothing itself: it's Codex wanting a yes for one of our
            // tools, which the host asks for where one is needed (`phone_use`).
            "mcpServer/elicitation/request" if self.ours && s(params, "serverName") == Some(MCP_SERVER) => {
                ServerRequest::OurTool
            }
            "mcpServer/elicitation/request" => ServerRequest::Elicitation,
            _ => ServerRequest::Unsupported,
        }
    }

    pub fn on_exit(&mut self, code: Option<i32>, interrupt_sent: bool) -> Vec<Step> {
        if !self.turn_running {
            return Vec::new();
        }
        let end = if interrupt_sent {
            TurnEnd::interrupted()
        } else {
            let text = code.map_or_else(|| "exit signal".to_owned(), |c| format!("exit {c}"));
            TurnEnd::failed(code::AGENT_EXITED, text)
        };
        vec![self.end_turn(end)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Initialize { experimental: bool },
    AccountRead,
    Thread,
    Skills,
    TurnStart,
    Steer,
    Interrupt,
    Compact,
}

/// A message waiting for its turn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    input: UserInput,
    /// It came to steer a turn that had ended or refused it: the registry
    /// learns of its turn ([`Step::TurnStarted`]) and of its delivery.
    steer: bool,
}

/// The `turn/start` in flight, to send again without the plan field.
#[derive(Debug, Clone)]
struct InFlight {
    waiting: Waiting,
    params: Value,
}

/// The Codex side of [`crate::host::agents::run_session`].
#[derive(Debug)]
pub struct CodexDriver {
    mapper: CodexMapper,
    cwd: String,
    settings: LaunchSettings,
    /// Codex accepted the experimental API: turns carry `collaborationMode`.
    plan_ok: bool,
    resume: Option<String>,
    /// The process starts from a copy of this thread (`thread/fork`).
    fork: Option<ForkStart>,
    /// [`phone_config`], sent wherever the thread starts from.
    config: Option<Value>,
    /// The thread asked for with `config`, to ask for again without it.
    asked: Option<(&'static str, Value)>,
    native_id: Option<String>,
    /// The model Codex reported for the thread.
    thread_model: Option<String>,
    texts: VecDeque<Waiting>,
    in_flight: Option<InFlight>,
    next_id: u64,
    pending: HashMap<u64, Pending>,
    /// `turn/steer` requests waiting for their answer.
    steering: HashMap<u64, Waiting>,
    /// Server requests waiting for the user: whether `decline` may be sent.
    asks: HashMap<String, bool>,
    /// Questions waiting for the user, by request id.
    questions: HashMap<String, QuestionSpec>,
    /// The folder's skills (name → path), once asked for.
    skills: Option<HashMap<String, String>>,
    interrupt_wanted: bool,
    interrupt_sent: bool,
    failed: bool,
}

impl CodexDriver {
    /// A driver for a process in `mode` with the CLI's defaults, sending text alone.
    pub fn new(cwd: PathBuf, mode: Mode, resume: Option<String>, first_text: String) -> Self {
        Self::with_settings(cwd, LaunchSettings::new(mode), resume, UserInput::text(first_text))
    }

    /// A driver for a process with the thread's settings (§Q4.2).
    pub fn with_settings(
        cwd: PathBuf,
        settings: LaunchSettings,
        resume: Option<String>,
        first: UserInput,
    ) -> Self {
        let mut mapper = CodexMapper::new(cwd.clone());
        mapper.turn_started();
        Self {
            mapper,
            cwd: cwd.to_string_lossy().into_owned(),
            settings,
            plan_ok: false,
            resume,
            fork: None,
            config: None,
            asked: None,
            native_id: None,
            thread_model: None,
            texts: VecDeque::from([Waiting { input: first, steer: false }]),
            in_flight: None,
            next_id: 1,
            pending: HashMap::new(),
            steering: HashMap::new(),
            asks: HashMap::new(),
            questions: HashMap::new(),
            skills: None,
            interrupt_wanted: false,
            interrupt_sent: false,
            failed: false,
        }
    }

    /// A driver whose process continues a copy of a thread (§U6.2): it
    /// sends `thread/fork` where it would resume, and the copy's id is the
    /// thread's from then on ([`Step::NativeId`]).
    pub fn forking(cwd: PathBuf, settings: LaunchSettings, fork: ForkStart, first: UserInput) -> Self {
        Self { fork: Some(fork), ..Self::with_settings(cwd, settings, None, first) }
    }

    /// The thread starts with `config` over the user's own.
    pub fn with_config(mut self, config: Option<Value>) -> Self {
        self.config = config;
        self
    }

    /// Asks for the thread: started, resumed or copied.
    fn request_thread(&mut self, method: &'static str, mut params: Value, out: &mut Output) {
        let config = self.config.take();
        self.mapper.ours = config.is_some();
        if let Some(config) = config {
            self.asked = Some((method, params.clone()));
            params["config"] = config;
        }
        self.request(Pending::Thread, method, params, out);
    }

    fn request(&mut self, kind: Pending, method: &str, params: Value, out: &mut Output) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, kind);
        out.stdin.push(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string());
        id
    }

    /// The model a turn runs with: the thread's, else the list's default,
    /// else what Codex reported for the thread.
    fn model(&self) -> Option<String> {
        self.settings
            .model
            .clone()
            .filter(|m| catalog::valid_model_id(m))
            .or_else(|| self.settings.default_model.clone().filter(|m| catalog::valid_model_id(m)))
            .or_else(|| self.thread_model.clone())
    }

    /// A message's inputs: its images, a skill it names, then its text.
    fn inputs(&self, input: &UserInput) -> Vec<Value> {
        let mut list: Vec<Value> = input.images.clone();
        if let Some((name, path)) = self.skill_of(&input.text) {
            list.push(json!({"type": "skill", "name": name, "path": path}));
        }
        list.push(json!({"type": "text", "text": input.text, "text_elements": []}));
        list
    }

    /// The skill a message starts with (`/name …`), when the folder has it.
    fn skill_of(&self, text: &str) -> Option<(String, String)> {
        let name = slash_word(text)?;
        let path = self.skills.as_ref()?.get(name)?;
        Some((name.to_owned(), path.clone()))
    }

    fn turn_params(&self, native: &str, input: &UserInput, plan: bool) -> Value {
        let mut params =
            json!({"threadId": native, "input": self.inputs(input), "summary": REASONING_SUMMARY});
        if let Some(model) = self.settings.model.as_deref().filter(|m| catalog::valid_model_id(m)) {
            params["model"] = json!(model);
        }
        let effort = self.settings.effort.as_deref().and_then(catalog::effort_word);
        if let Some(effort) = effort {
            params["effort"] = json!(effort);
        }
        if plan && let Some(model) = self.model() {
            let effort =
                effort.or_else(|| self.settings.default_effort.as_deref().and_then(catalog::effort_word));
            params["collaborationMode"] = json!({
                "mode": if self.settings.mode == Mode::Plan { "plan" } else { "default" },
                "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": null},
            });
        }
        params
    }

    fn start_turn(&mut self, out: &mut Output) {
        let Some(native) = self.native_id.clone() else { return };
        if self.pending.values().any(|p| matches!(p, Pending::TurnStart | Pending::Compact | Pending::Skills))
        {
            return;
        }
        let Some(front) = self.texts.front() else { return };
        // A message naming a skill waits for the folder's skills.
        let needs_skills = self.skills.is_none()
            && slash_word(&front.input.text).is_some_and(|w| format!("/{w}") != COMPACT_COMMAND);
        if needs_skills {
            self.request(Pending::Skills, "skills/list", json!({"cwds": [self.cwd]}), out);
            return;
        }
        let Some(waiting) = self.texts.pop_front() else { return };
        if !self.mapper.turn_running() {
            self.mapper.turn_started();
            if waiting.steer {
                out.steps.push(Step::TurnStarted);
            }
        }
        self.interrupt_sent = false;
        if waiting.input.text.trim() == COMPACT_COMMAND && waiting.input.images.is_empty() {
            self.request(Pending::Compact, "thread/compact/start", json!({"threadId": native}), out);
            self.in_flight = Some(InFlight { waiting, params: Value::Null });
            return;
        }
        if self.settings.mode == Mode::Plan && (!self.plan_ok || self.model().is_none()) {
            out.steps.push(self.mapper.end_turn(TurnEnd::failed(PLAN_UNAVAILABLE_CODE, PLAN_UNAVAILABLE)));
            return self.start_turn(out);
        }
        let params = self.turn_params(&native, &waiting.input, self.plan_ok);
        self.request(Pending::TurnStart, "turn/start", params.clone(), out);
        self.in_flight = Some(InFlight { waiting, params });
    }

    fn send_interrupt(&mut self, out: &mut Output) {
        let (Some(native), Some(turn)) = (self.native_id.clone(), self.mapper.turn_id().map(str::to_owned))
        else {
            return;
        };
        self.interrupt_wanted = false;
        self.interrupt_sent = true;
        self.request(Pending::Interrupt, "turn/interrupt", json!({"threadId": native, "turnId": turn}), out);
    }

    fn fail(&mut self, end: TurnEnd, out: &mut Output) {
        self.failed = true;
        self.texts.clear();
        if self.mapper.turn_running() {
            out.steps.push(self.mapper.end_turn(end));
        }
        out.close = true;
    }

    /// Codex refused `collaborationMode` (an update took the experimental
    /// API away): never send it again in this process.
    fn plan_refused(error: &Value, params: &Value) -> bool {
        if params.get("collaborationMode").is_none() {
            return false;
        }
        let message = s(error, "message").unwrap_or_default();
        message.contains("collaborationMode")
            || message.contains("experimentalApi")
            || error.get("code").and_then(Value::as_i64) == Some(-32600)
    }

    fn on_response(&mut self, msg: &Value, out: &mut Output) {
        let Some(id) = msg.get("id").and_then(Value::as_u64) else { return };
        let Some(kind) = self.pending.remove(&id) else { return };
        let error = msg.get("error");
        let error_message =
            error.map(|e| s(e, "message").unwrap_or("The agent refused the request.").to_owned());
        let result = msg.get("result").unwrap_or(&Value::Null);
        match kind {
            Pending::Initialize { experimental } => {
                if error_message.is_some() && experimental {
                    // Without the experimental API: no plan mode (§Q4.2).
                    let id = self.next_id;
                    self.next_id += 1;
                    self.pending.insert(id, Pending::Initialize { experimental: false });
                    out.stdin.push(initialize_request_with(id, false).to_string());
                    return;
                }
                if let Some(message) = error_message {
                    return self.fail(TurnEnd::failed(code::AGENT_ERROR, message), out);
                }
                self.plan_ok = experimental;
                out.stdin.push(initialized().to_string());
                self.request(Pending::AccountRead, "account/read", json!({"refreshToken": false}), out);
            }
            Pending::AccountRead => {
                if error_message.is_none() && !parse_codex_account(result).signed_in {
                    return self.fail(TurnEnd::failed(code::LOGIN, "Codex is not signed in."), out);
                }
                let mode = self.settings.mode;
                if let Some(fork) = self.fork.take() {
                    let params =
                        fork_params(&fork.from, fork.last_turn.as_deref(), &self.cwd, self.settings.mode);
                    self.request_thread("thread/fork", params, out);
                    return;
                }
                match self.resume.clone() {
                    Some(native) => self.request_thread(
                        "thread/resume",
                        with_permissions(
                            json!({"threadId": native, "cwd": self.cwd, "excludeTurns": true}),
                            mode,
                        ),
                        out,
                    ),
                    None => self.request_thread(
                        "thread/start",
                        with_permissions(json!({"cwd": self.cwd}), mode),
                        out,
                    ),
                };
            }
            Pending::Thread => {
                // An older Codex doesn't know some of `config`: without it, the
                // thread runs as it always did, only not with the phone tools.
                let asked = self.asked.take();
                if error_message.is_some()
                    && let Some((method, params)) = asked
                {
                    return self.request_thread(method, params, out);
                }
                if let Some(message) = error_message {
                    let message = if error.is_some_and(is_turn_not_found) {
                        FORK_TURN_GONE.to_owned()
                    } else {
                        message
                    };
                    return self.fail(TurnEnd::failed(code::AGENT_ERROR, message), out);
                }
                let Some(native) = result.get("thread").and_then(|t| s(t, "id")).map(str::to_owned) else {
                    return self
                        .fail(TurnEnd::failed(code::AGENT_ERROR, "The agent didn't start a thread."), out);
                };
                self.native_id = Some(native.clone());
                out.steps.push(Step::NativeId(native));
                self.thread_model = s(result, "model")
                    .map(|m| api::clean_cut(m.trim(), api::MAX_MODEL_ID).0)
                    .filter(|m| !m.is_empty());
                let answering = self.settings.model.clone().filter(|m| catalog::valid_model_id(m));
                if let Some(model) = answering.or_else(|| self.thread_model.clone()) {
                    out.steps.push(Step::AnsweredModel(model));
                }
                if self.interrupt_wanted {
                    // Interrupted before the turn began: nothing to run.
                    self.interrupt_wanted = false;
                    self.texts.clear();
                    out.steps.push(self.mapper.end_turn(TurnEnd::interrupted()));
                    return;
                }
                self.start_turn(out);
            }
            Pending::Skills => {
                let map: HashMap<String, String> =
                    if error_message.is_none() { skill_paths(result) } else { HashMap::new() };
                self.skills = Some(map);
                self.start_turn(out);
            }
            Pending::TurnStart => {
                let in_flight = self.in_flight.take();
                if let Some(error) = error {
                    if let Some(flight) = in_flight.filter(|f| Self::plan_refused(error, &f.params)) {
                        self.plan_ok = false;
                        if self.settings.mode == Mode::Plan {
                            if self.mapper.turn_running() {
                                let end = TurnEnd::failed(PLAN_UNAVAILABLE_CODE, PLAN_UNAVAILABLE);
                                out.steps.push(self.mapper.end_turn(end));
                            }
                            return self.start_turn(out);
                        }
                        let mut params = flight.params;
                        if let Some(map) = params.as_object_mut() {
                            map.remove("collaborationMode");
                        }
                        self.request(Pending::TurnStart, "turn/start", params.clone(), out);
                        self.in_flight = Some(InFlight { waiting: flight.waiting, params });
                        return;
                    }
                    let message = s(error, "message").unwrap_or("The agent refused the request.").to_owned();
                    if self.mapper.turn_running() {
                        out.steps.push(self.mapper.end_turn(TurnEnd::failed(code::AGENT_ERROR, message)));
                    }
                    return;
                }
                let turn = result.get("turn").and_then(|t| s(t, "id")).map(str::to_owned);
                self.mapper.set_turn_id(turn, &mut out.steps);
                if let Some(flight) = in_flight
                    && flight.waiting.steer
                    && !flight.waiting.input.id.is_empty()
                {
                    out.steps.push(Step::Delivered { id: flight.waiting.input.id });
                }
                if self.interrupt_wanted {
                    self.send_interrupt(out);
                }
            }
            Pending::Compact => {
                let flight = self.in_flight.take();
                if let Some(message) = error_message {
                    if self.mapper.turn_running() {
                        out.steps.push(self.mapper.end_turn(TurnEnd::failed(code::AGENT_ERROR, message)));
                    }
                    return self.start_turn(out);
                }
                if let Some(flight) = flight
                    && flight.waiting.steer
                    && !flight.waiting.input.id.is_empty()
                {
                    out.steps.push(Step::Delivered { id: flight.waiting.input.id });
                }
            }
            Pending::Steer => {
                let Some(waiting) = self.steering.remove(&id) else { return };
                if error.is_none() {
                    if !waiting.input.id.is_empty() {
                        out.steps.push(Step::Delivered { id: waiting.input.id });
                    }
                    return;
                }
                // The turn it was for is over (or refused it): it goes as
                // the next turn, before anything sent after it (§Q4.5).
                self.texts.push_front(Waiting { steer: true, ..waiting });
                if !self.mapper.turn_running() {
                    self.start_turn(out);
                }
            }
            Pending::Interrupt => {}
        }
    }

    /// The `decision` for an answer.
    pub fn decision(answer: &Answer, decline_ok: bool) -> &'static str {
        match answer {
            Answer::Allow => "accept",
            Answer::Deny(_) | Answer::DenySaying(_) if decline_ok => "decline",
            Answer::Deny(_) | Answer::DenySaying(_) => "cancel",
        }
    }

    fn steer(&mut self, input: UserInput, out: &mut Output) {
        let running = self.mapper.turn_running();
        match (running, self.native_id.clone(), self.mapper.turn_id().map(str::to_owned)) {
            (true, Some(native), Some(turn)) => {
                let params =
                    json!({"threadId": native, "expectedTurnId": turn, "input": self.inputs(&input)});
                let id = self.request(Pending::Steer, "turn/steer", params, out);
                self.steering.insert(id, Waiting { input, steer: true });
            }
            // The turn is starting: the message is its next one.
            (true, _, _) => self.texts.push_back(Waiting { input, steer: true }),
            (false, _, _) => {
                self.texts.push_back(Waiting { input, steer: true });
                self.start_turn(out);
            }
        }
    }
}

/// `/name …` → `name`.
fn slash_word(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    let word = rest.split_whitespace().next()?;
    (!word.is_empty() && rest.starts_with(word)).then_some(word)
}

/// The enabled skills' paths by name from `skills/list`.
fn skill_paths(result: &Value) -> HashMap<String, String> {
    catalog::codex_skill_entries_of(result).into_iter().map(|s| (s.command.name, s.path)).collect()
}

fn id_key(id: &Value) -> String {
    id.to_string()
}

impl Driver for CodexDriver {
    fn start(&mut self, out: &mut Output) {
        self.next_id = 2;
        self.pending.insert(1, Pending::Initialize { experimental: true });
        out.stdin.push(initialize_request(1).to_string());
    }

    fn on_line(&mut self, line: Value, out: &mut Output) {
        let has_method = line.get("method").is_some();
        let id = line.get("id").filter(|id| !id.is_null()).cloned();
        match (has_method, id) {
            (true, Some(id)) => match self.mapper.server_request(&line) {
                ServerRequest::Approval { spec, decline_ok } => {
                    self.asks.insert(id_key(&id), decline_ok);
                    out.approvals.push((id, *spec));
                }
                ServerRequest::Question(spec) => {
                    self.questions.insert(id_key(&id), spec.clone());
                    out.questions.push((id, spec));
                }
                ServerRequest::EmptyQuestion => {
                    out.stdin
                        .push(json!({"jsonrpc": "2.0", "id": id, "result": {"answers": {}}}).to_string());
                }
                ServerRequest::OurTool => {
                    out.stdin.push(
                        json!({"jsonrpc": "2.0", "id": id, "result": {"action": "accept", "content": {}}})
                            .to_string(),
                    );
                }
                ServerRequest::Elicitation => {
                    out.stdin.push(
                        json!({"jsonrpc": "2.0", "id": id, "result": {"action": "decline"}}).to_string(),
                    );
                    out.steps.push(Step::Notice(questions::MCP_DECLINED.to_owned()));
                }
                ServerRequest::Unsupported => {
                    out.stdin.push(
                        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "not supported"}})
                            .to_string(),
                    );
                    out.steps.push(Step::Notice("The agent asked for something G7 can't answer yet.".into()));
                }
            },
            (true, None) => {
                let steps = self.mapper.notification(&line);
                let ended = steps.iter().any(|s| matches!(s, Step::TurnEnded(_)));
                out.steps.extend(steps);
                if ended {
                    self.interrupt_sent = false;
                    self.interrupt_wanted = false;
                    self.start_turn(out);
                }
            }
            (false, Some(_)) => self.on_response(&line, out),
            (false, None) => {}
        }
    }

    fn on_cmd(&mut self, cmd: SessionCmd, out: &mut Output) {
        if self.failed {
            return;
        }
        match cmd {
            SessionCmd::Send(input) => {
                self.texts.push_back(Waiting { input, steer: false });
                if !self.mapper.turn_running() || self.mapper.turn_id().is_none() {
                    if !self.mapper.turn_running() {
                        self.mapper.turn_started();
                    }
                    self.start_turn(out);
                }
            }
            SessionCmd::Steer(input) => self.steer(input, out),
            SessionCmd::Interrupt => {
                if !self.mapper.turn_running() || self.interrupt_sent {
                    return;
                }
                if self.mapper.turn_id().is_some() {
                    self.send_interrupt(out);
                } else {
                    self.interrupt_wanted = true;
                }
            }
            SessionCmd::Close | SessionCmd::Kill => {}
        }
    }

    fn on_answer(&mut self, id: Value, answer: Answer, out: &mut Output) {
        let Some(decline_ok) = self.asks.remove(&id_key(&id)) else { return };
        let decision = Self::decision(&answer, decline_ok);
        out.stdin.push(json!({"jsonrpc": "2.0", "id": id, "result": {"decision": decision}}).to_string());
        if decision == "cancel" && answer == Answer::Deny(crate::host::agents::DenyReason::User) {
            out.steps.push(Step::Notice(DENY_STOPPED.to_owned()));
        }
        // The user's words go as the next turn: stop this one now, without
        // the registry hearing of a stop (it waits for the turn's end).
        if matches!(answer, Answer::DenySaying(_))
            && INTERRUPT_FOR_REPLY
            && self.mapper.turn_running()
            && !self.interrupt_sent
        {
            if self.mapper.turn_id().is_some() {
                self.send_interrupt(out);
            } else {
                self.interrupt_wanted = true;
            }
        }
    }

    fn on_question_reply(&mut self, id: Value, reply: QuestionReply, out: &mut Output) {
        let Some(spec) = self.questions.remove(&id_key(&id)) else { return };
        let result = questions::codex_reply(&spec, &reply);
        out.stdin.push(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string());
    }

    fn on_too_long(&mut self) -> Vec<Step> {
        if !self.mapper.turn_running() {
            return Vec::new();
        }
        vec![
            self.mapper
                .end_turn(TurnEnd::failed(code::AGENT_OUTPUT, "The agent wrote a line too long to read.")),
        ]
    }

    fn on_exit(&mut self, code: Option<i32>) -> Vec<Step> {
        let interrupted = self.interrupt_sent || self.interrupt_wanted;
        self.mapper.on_exit(code, interrupted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Outcome;

    fn fixture(name: &str) -> Vec<Value> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    /// Feeds the `recv` lines of a fixture to a mapper.
    fn run(name: &str) -> (Vec<Step>, Vec<ServerRequest>) {
        let mut mapper = CodexMapper::new(PathBuf::from("/work"));
        let mut steps = Vec::new();
        let mut requests = Vec::new();
        for entry in fixture(name) {
            let msg = &entry["msg"];
            match entry["dir"].as_str() {
                Some("send") if msg["method"] == "turn/start" => mapper.turn_started(),
                Some("recv") if msg.get("method").is_some() && msg.get("id").is_some() => {
                    requests.push(mapper.server_request(msg));
                }
                Some("recv") if msg.get("method").is_some() => steps.extend(mapper.notification(msg)),
                _ => {}
            }
        }
        (steps, requests)
    }

    fn end(steps: &[Step]) -> &TurnEnd {
        let ends: Vec<_> =
            steps.iter().filter_map(|s| if let Step::TurnEnded(e) = s { Some(e) } else { None }).collect();
        assert_eq!(ends.len(), 1);
        ends[0]
    }

    #[test]
    fn a_command_approval_then_done() {
        let (steps, requests) = run("codex-01-create-approve.jsonl");
        let [ServerRequest::Approval { spec, decline_ok }] = &requests[..] else { panic!("{requests:?}") };
        assert_eq!(spec.kind, ApprovalKind::Command);
        assert_eq!(spec.command.as_deref(), Some("printf 'hi.' > hello.txt\nls"));
        assert_eq!(spec.tool_key.as_deref(), Some("exec-752af8af-7490-447e-a5d0-2a11d897c800"));
        assert!(!decline_ok, "the capture offered accept, the amendment and cancel only");
        let ok = steps.iter().any(|s| {
            matches!(s, Step::ToolEnd { key, status: ToolStatus::Ok, output: Some(o) }
                if key == "exec-752af8af-7490-447e-a5d0-2a11d897c800" && o == "README.md\nhello.txt\n")
        });
        assert!(ok);
        let end = end(&steps);
        assert_eq!(end.outcome, Outcome::Done);
        assert_eq!(
            end.summary.as_deref(),
            Some(
                "Created `hello.txt` containing exactly `hi.`\n\n`ls` output:\n```text\nREADME.md\nhello.txt\n```"
            )
        );
        // Both messages are shown; only the final answer is the summary.
        let finals: Vec<_> = steps
            .iter()
            .filter_map(|s| {
                if let Step::AssistantDone { final_answer, .. } = s { Some(*final_answer) } else { None }
            })
            .collect();
        assert_eq!(finals, [false, true]);
    }

    #[test]
    fn a_declined_file_change() {
        let (steps, requests) = run("codex-02-resume-filechange-decline.jsonl");
        let [ServerRequest::Approval { spec, decline_ok }] = &requests[..] else { panic!("{requests:?}") };
        assert_eq!(spec.kind, ApprovalKind::Edit);
        assert_eq!(
            spec.diff.as_deref(),
            Some("diff --git a/notes.txt b/notes.txt\n--- /dev/null\n+++ b/notes.txt\n@@ -0,0 +1,1 @@\n+a")
        );
        assert_eq!(spec.path.as_deref(), Some("notes.txt"));
        assert_eq!(spec.title, "Edit notes.txt");
        assert!(decline_ok);
        assert!(steps.iter().any(|s| matches!(s, Step::ToolEnd { status: ToolStatus::Denied, .. })));
        assert_eq!(end(&steps).outcome, Outcome::Done);
    }

    #[test]
    fn interrupted_while_waiting() {
        let (steps, requests) = run("codex-03-resume-interrupt-while-waiting.jsonl");
        assert_eq!(requests.len(), 1);
        assert_eq!(end(&steps).outcome, Outcome::Interrupted);
    }

    fn phases(steps: &[Step]) -> Vec<(&str, Phase)> {
        steps
            .iter()
            .filter_map(|s| match s {
                Step::AssistantPhase { key, phase } => Some((key.as_str(), *phase)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn reasoning_and_phases_in_the_captures() {
        let (steps, _) = run("codex-02-resume-filechange-decline.jsonl");
        let opened: Vec<&str> = steps
            .iter()
            .filter_map(|s| if let Step::ReasoningOpen { key } = s { Some(key.as_str()) } else { None })
            .collect();
        let done: Vec<(&str, &str)> = steps
            .iter()
            .filter_map(|s| {
                if let Step::ReasoningDone { key, text } = s {
                    Some((key.as_str(), text.as_str()))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(opened.len(), 1);
        assert_eq!(done, [(opened[0], "")], "summary: [] in the capture");
        assert!(!steps.iter().any(|s| matches!(s, Step::ReasoningDelta { .. })));
        let kinds: Vec<Phase> = phases(&steps).into_iter().map(|(_, p)| p).collect();
        // Each message's phase comes when it starts and again when it ends.
        assert_eq!(kinds, [Phase::Interim, Phase::Interim, Phase::Final, Phase::Final]);

        let (steps, _) = run("codex-01-create-approve.jsonl");
        let kinds: Vec<Phase> = phases(&steps).into_iter().map(|(_, p)| p).collect();
        assert_eq!(kinds, [Phase::Interim, Phase::Interim, Phase::Final, Phase::Final]);
        assert!(!steps.iter().any(|s| matches!(s, Step::ReasoningOpen { .. })));
        let command = steps
            .iter()
            .find_map(|s| if let Step::ToolStart { tool, .. } = s { Some(tool) } else { None })
            .unwrap();
        assert_eq!(command.class, ToolClass::Command);
    }

    #[test]
    fn reasoning_summaries_and_their_deltas() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        mapper.turn_started();
        let mut steps = Vec::new();
        for msg in [
            json!({"method": "item/started", "params": {"item": {"type": "reasoning", "id": "rs_1", "summary": [], "content": []}}}),
            json!({"method": "item/reasoning/summaryPartAdded", "params": {"itemId": "rs_1", "summaryIndex": 0}}),
            json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_1", "delta": "**Plan**", "summaryIndex": 0}}),
            json!({"method": "item/reasoning/summaryPartAdded", "params": {"itemId": "rs_1", "summaryIndex": 1}}),
            json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_1", "delta": "Read it.", "summaryIndex": 1}}),
            json!({"method": "item/reasoning/textDelta", "params": {"itemId": "rs_1", "delta": "raw"}}),
            json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_9", "delta": "elsewhere"}}),
            json!({"method": "item/reasoning/summaryTextDelta", "params": {"itemId": "rs_1", "delta": 7}}),
            json!({"method": "item/completed", "params": {"item": {"type": "reasoning", "id": "rs_1",
                "summary": ["**Plan**", "Read it."], "content": []}}}),
            json!({"method": "item/started", "params": {"item": {"type": "reasoning", "id": "rs_2", "summary": []}}}),
            json!({"method": "item/completed", "params": {"item": {"type": "reasoning", "id": "rs_2",
                "summary": [{"type": "summary_text", "text": "Check."}, {"type": "x"}, 3, {"text": "Then fix."}]}}}),
            json!({"method": "item/completed", "params": {"item": {"type": "reasoning", "id": "rs_3"}}}),
            json!({"method": "item/started", "params": {"item": {"type": "agentMessage", "id": "m1", "text": ""}}}),
            json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "m1", "text": "Looking.", "phase": "later"}}}),
            json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "m2", "text": "Fixed."}}}),
            json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}),
        ] {
            steps.extend(mapper.notification(&msg));
        }
        let deltas: Vec<&str> = steps
            .iter()
            .filter_map(
                |s| if let Step::ReasoningDelta { text, .. } = s { Some(text.as_str()) } else { None },
            )
            .collect();
        assert_eq!(deltas, ["**Plan**", "\n\n", "Read it."], "a part break only once there is text");
        let done: Vec<(&str, &str)> = steps
            .iter()
            .filter_map(|s| {
                if let Step::ReasoningDone { key, text } = s {
                    Some((key.as_str(), text.as_str()))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(done, [("rs_1", "**Plan**\n\nRead it."), ("rs_2", "Check.\n\nThen fix."), ("rs_3", "")]);
        // Unknown and missing phases are settled when the turn completes.
        assert_eq!(phases(&steps), [("m1", Phase::Interim), ("m2", Phase::Final)]);
        assert!(matches!(steps.last(), Some(Step::TurnEnded(e)) if e.outcome == Outcome::Done));
    }

    #[test]
    fn an_interrupted_turn_leaves_its_messages_without_a_phase() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        mapper.turn_started();
        mapper.notification(&json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "m1", "text": "On it."}}}));
        let steps = mapper.notification(
            &json!({"method": "turn/completed", "params": {"turn": {"status": "interrupted"}}}),
        );
        assert!(phases(&steps).is_empty());
    }

    #[test]
    fn tool_classes_and_the_first_changed_file() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        mapper.turn_started();
        let started = |mapper: &mut CodexMapper, item: Value| {
            let steps = mapper.notification(&json!({"method": "item/started", "params": {"item": item}}));
            match steps.into_iter().next() {
                Some(Step::ToolStart { tool, .. }) => tool,
                other => panic!("{other:?}"),
            }
        };
        for (kind, class) in [
            ("mcpToolCall", ToolClass::Mcp),
            ("webSearch", ToolClass::Web),
            ("collabAgentToolCall", ToolClass::Agent),
            ("dynamicToolCall", ToolClass::Other),
            ("imageView", ToolClass::Other),
        ] {
            assert_eq!(started(&mut mapper, json!({"type": kind, "id": kind})).class, class, "{kind}");
        }
        let two = started(
            &mut mapper,
            json!({"type": "fileChange", "id": "fc", "changes": [
                {"path": "/w/a.txt", "kind": {"type": "add"}, "diff": "x"},
                {"path": "/w/b.txt", "kind": {"type": "update"}, "diff": "y"}]}),
        );
        assert_eq!((two.class, two.path.as_deref()), (ToolClass::Edit, Some("a.txt")));
        // The request for two files names neither.
        let ServerRequest::Approval { spec, .. } = mapper.server_request(
            &json!({"method": "item/fileChange/requestApproval", "id": 3, "params": {"itemId": "fc"}}),
        ) else {
            panic!()
        };
        assert_eq!((spec.path, spec.title.as_str()), (None, "Edit files"));
    }

    /// The driver up to its first `turn/start`; the lines it wrote.
    fn driver_started() -> (CodexDriver, Vec<Value>) {
        let mut driver = CodexDriver::new(PathBuf::from("/w"), Mode::Ask, None, "Hi".into());
        let mut out = Output::default();
        driver.start(&mut out);
        for reply in [
            json!({"id": 1, "result": {}}),
            json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
            json!({"id": 3, "result": {"thread": {"id": "th_1"}}}),
            json!({"id": 4, "result": {"turn": {"id": "tu_1"}}}),
        ] {
            driver.on_line(reply, &mut out);
        }
        let lines = out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        (driver, lines)
    }

    /// The thread request of a driver with the phone tools, then what it
    /// sends when Codex refuses it.
    fn with_phone(resume: Option<&str>, fork: Option<ForkStart>) -> (Value, Value) {
        let (cwd, first) = (PathBuf::from("/w"), UserInput::text("Hi"));
        let settings = LaunchSettings::new(Mode::Ask);
        let config = phone_config(Path::new("/opt/g7-agents"), Path::new("/run/a.sock"), "tok");
        let mut driver = match fork {
            Some(fork) => CodexDriver::forking(cwd, settings, fork, first),
            None => CodexDriver::with_settings(cwd, settings, resume.map(str::to_owned), first),
        }
        .with_config(Some(config));
        let mut out = Output::default();
        driver.start(&mut out);
        driver.on_line(json!({"id": 1, "result": {}}), &mut out);
        driver.on_line(
            json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
            &mut out,
        );
        let asked = sent(&out).pop().unwrap();
        driver.on_line(
            json!({"id": 3, "error": {"code": -32600, "message": "failed to load configuration"}}),
            &mut out,
        );
        assert!(!out.steps.iter().any(|s| matches!(s, Step::TurnEnded(_))));
        let again = sent(&out).pop().unwrap();
        driver.on_line(json!({"id": 4, "result": {"thread": {"id": "th_1"}}}), &mut out);
        assert_eq!(sent(&out).pop().unwrap()["method"], "turn/start", "the turn runs all the same");
        (asked, again)
    }

    #[test]
    fn the_phone_tools_go_with_every_way_a_thread_starts() {
        let copy = || Some(ForkStart { from: "th_0".into(), last_turn: None });
        for (method, resume, fork) in [
            ("thread/start", None, None),
            ("thread/resume", Some("th_0"), None),
            ("thread/fork", None, copy()),
        ] {
            let (asked, again) = with_phone(resume, fork);
            assert_eq!(asked["method"], method);
            let ours = &asked["params"]["config"]["mcp_servers"]["g7"];
            assert_eq!(ours["args"], json!(["mcp-approve"]));
            assert_eq!(ours["env"]["G7_AGENTS_BRIDGE_TOKEN"], "tok");
            assert_eq!(ours["default_tools_approval_mode"], "approve");
            assert!(!ours["enabled_tools"].to_string().contains("\"approve\""), "not Claude's own tool");
            // A Codex that doesn't know one of these runs without them.
            assert_eq!(again["method"], method);
            assert!(again["params"].get("config").is_none());
            assert_eq!(again["params"]["sandbox"], asked["params"]["sandbox"]);
        }
    }

    #[test]
    fn codex_needs_no_yes_for_our_tools_and_they_read_as_steps() {
        let (mut driver, _) = driver_started();
        let mut out = Output::default();
        let ask = |id: u32, server: &str| {
            json!({"method": "mcpServer/elicitation/request", "id": id,
                "params": {"serverName": server, "threadId": "th_1", "mode": "form", "message": "Allow?",
                    "requestedSchema": {"type": "object", "properties": {}}}})
        };
        // Without our server in the thread, one of that name is someone else's.
        driver.on_line(ask(6, "g7"), &mut out);
        assert_eq!(sent(&out)[0]["result"], json!({"action": "decline"}));
        driver.mapper.ours = true;
        let mut out = Output::default();
        driver.on_line(ask(7, "g7"), &mut out);
        assert_eq!(sent(&out)[0]["result"], json!({"action": "accept", "content": {}}));
        assert!(out.steps.is_empty());
        let mut out = Output::default();
        driver.on_line(ask(8, "someone"), &mut out);
        assert_eq!(sent(&out)[0]["result"], json!({"action": "decline"}));

        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        let steps = mapper.notification(&json!({"method": "item/started", "params": {"item": {
            "type": "mcpToolCall", "id": "m1", "server": "g7", "tool": "phone_tap",
            "arguments": {"number": 3, "target": "Save"}}}}));
        let Some(Step::ToolStart { tool, .. }) = steps.first() else { panic!("{steps:?}") };
        assert_eq!(tool.title, "Phone: tap Save");
        // Ours isn't one of the user's servers.
        let status = |name: &str| json!({"method": "mcpServer/startupStatus/updated", "params": {"name": name, "status": "ready"}});
        assert!(mapper.notification(&status("g7")).is_empty());
        assert_eq!(mapper.notification(&status("github")).len(), 1);
    }

    #[test]
    fn a_command_is_shown_as_it_runs_never_as_codexs_summary() {
        let shown = |command: &str| {
            command_text(
                &json!({"command": command, "commandActions": [{"type": "read", "command": "cat notes.txt"}]}),
            )
        };
        assert_eq!(shown("/bin/bash -lc 'cat notes.txt && rm -rf build'"), "cat notes.txt && rm -rf build");
        assert_eq!(shown("/bin/bash -lc \"printf 'hi.' > hello.txt\nls\""), "printf 'hi.' > hello.txt\nls");
        assert_eq!(shown(r#"zsh -c "echo \"\$HOME\" \\ it's""#), r#"echo "$HOME" \ it's"#);
        // Anything but a system shell running one script is shown whole.
        for whole in [
            "ls -la",
            "/tmp/bash -lc 'ls'",
            "/bin/bash -lc 'ls' extra",
            "/bin/bash -lc 'ls' ; rm x",
            "/bin/bash -lc 'ls' $(rm x)",
            "/bin/bash -lc \"ls $(rm x)\"",
            "X=1 /bin/bash -lc 'ls'",
            "/bin/bash -x -lc 'ls'",
            "/bin/bash -lc 'ls",
            "/bin/bash -lc ''",
            "/bin/bash -lc 'ls'\nrm x",
        ] {
            assert_eq!(shown(whole), whole);
        }
    }

    #[test]
    fn a_connection_or_a_request_without_a_command_makes_no_rule_for_a_command() {
        let (mut driver, _) = driver_started();
        let mut ask = |params: Value| {
            let mut out = Output::default();
            driver.on_line(
                json!({"method": "item/commandExecution/requestApproval", "id": 9, "params": params}),
                &mut out,
            );
            out.approvals.pop().unwrap().1
        };
        let spec = ask(json!({"itemId": "c", "command": "npm ci",
            "networkApprovalContext": {"host": "registry.npmjs.org", "protocol": "https"}}));
        assert_eq!((spec.kind, spec.title.as_str()), (ApprovalKind::Other, "Connect to registry.npmjs.org"));
        assert_eq!(spec.command.as_deref(), Some("npm ci"), "what connects");
        let spec = ask(
            json!({"itemId": "c", "command": null, "commandActions": [{"type": "unknown", "command": "ls"}]}),
        );
        assert_eq!((spec.kind, spec.command), (ApprovalKind::Other, None));
        let spec = ask(json!({"itemId": "c", "command": "npm ci"}));
        assert_eq!((spec.kind, spec.command.as_deref()), (ApprovalKind::Command, Some("npm ci")));
    }

    #[test]
    fn a_turn_asks_for_reasoning_summaries() {
        let (_, lines) = driver_started();
        let start = lines.iter().find(|l| l["method"] == "turn/start").unwrap();
        assert_eq!(start["params"]["summary"], REASONING_SUMMARY);
        assert_eq!(start["params"]["threadId"], "th_1");
    }

    #[test]
    fn denying_with_words_declines_then_stops_the_turn() {
        let (mut driver, _) = driver_started();
        let mut out = Output::default();
        driver.on_line(
            json!({"method": "item/fileChange/requestApproval", "id": 0, "params": {"itemId": "fc", "threadId": "th_1", "turnId": "tu_1"}}),
            &mut out,
        );
        let (id, _) = out.approvals.pop().unwrap();
        let mut out = Output::default();
        driver.on_answer(id, Answer::DenySaying("Use a temp dir".into()), &mut out);
        let lines: Vec<Value> = out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0], json!({"jsonrpc": "2.0", "id": 0, "result": {"decision": "decline"}}));
        assert_eq!(lines[1]["method"], "turn/interrupt");
        assert_eq!(lines[1]["params"], json!({"threadId": "th_1", "turnId": "tu_1"}));
        assert!(!format!("{lines:?}").contains("temp dir"), "the words go as the next turn, not now");
        // A plain denial doesn't stop the turn.
        let mut out = Output::default();
        driver.on_line(
            json!({"method": "item/commandExecution/requestApproval", "id": 1, "params": {"itemId": "c", "command": "ls"}}),
            &mut out,
        );
        let (id, _) = out.approvals.pop().unwrap();
        let mut out = Output::default();
        driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::User), &mut out);
        assert_eq!(out.stdin.len(), 1);
    }

    #[test]
    fn a_deny_codex_can_only_take_as_cancel_says_the_turn_stopped() {
        let (mut driver, _) = driver_started();
        let mut out = Output::default();
        // Spike 5a: an escalation in "Ask for approval" offers no `decline`.
        driver.on_line(
            json!({"method": "item/commandExecution/requestApproval", "id": 4, "params": {"itemId": "c", "command": "curl",
                "availableDecisions": ["accept", {"acceptWithExecpolicyAmendment": {}}, "cancel"]}}),
            &mut out,
        );
        let (id, spec) = out.approvals.pop().unwrap();
        assert!(spec.deny_stops, "Deny says it stops the turn");
        let mut out = Output::default();
        driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::User), &mut out);
        assert_eq!(sent(&out)[0]["result"], json!({"decision": "cancel"}));
        assert_eq!(out.steps, [Step::Notice(DENY_STOPPED.into())]);
        // One that may be declined stops nothing and says nothing.
        let mut out = Output::default();
        driver.on_line(
            json!({"method": "item/fileChange/requestApproval", "id": 5, "params": {"itemId": "fc",
                "availableDecisions": ["accept", "decline", "cancel"]}}),
            &mut out,
        );
        let (id, spec) = out.approvals.pop().unwrap();
        assert!(!spec.deny_stops);
        let mut out = Output::default();
        driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::User), &mut out);
        assert_eq!(sent(&out)[0]["result"], json!({"decision": "decline"}));
        assert!(out.steps.is_empty());
        // A request that timed out was not the user's denial.
        let mut out = Output::default();
        driver.on_line(
            json!({"method": "item/commandExecution/requestApproval", "id": 6, "params": {"itemId": "c2", "command": "ls",
                "availableDecisions": ["accept", "cancel"]}}),
            &mut out,
        );
        let (id, _) = out.approvals.pop().unwrap();
        let mut out = Output::default();
        driver.on_answer(id, Answer::Deny(crate::host::agents::DenyReason::Expired), &mut out);
        assert!(out.steps.is_empty());
    }

    #[test]
    fn an_automatic_review_lands_on_the_step_it_names() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        mapper.turn_started();
        let reviewed = |status: &str, target: Value, risk: Value| {
            json!({"threadId": "th", "turnId": "tu", "reviewId": "r1", "targetItemId": target,
                "decisionSource": "agent", "completedAtMs": 9,
                "review": {"status": status, "riskLevel": risk, "userAuthorization": "high",
                    "rationale": " The user explicitly authorized the exact curl request. "},
                "action": {"type": "command", "source": "unifiedExec", "command": "curl -sI https://example.com", "cwd": "/w"}})
        };
        // Spike 3's order: started, a warning in prose, completed.
        let started = json!({"method": "item/autoApprovalReview/started", "params": reviewed("inProgress", json!("exec-1"), Value::Null)});
        assert!(mapper.notification(&started).is_empty());
        let warning = json!({"method": "guardianWarning", "params": {"threadId": "th", "message": "Automatic approval review approved (risk: low)"}});
        assert!(mapper.notification(&warning).is_empty());
        let done = json!({"method": "item/autoApprovalReview/completed", "params": reviewed("approved", json!("exec-1"), json!("low"))});
        assert_eq!(
            mapper.notification(&done),
            [Step::ToolReview {
                key: Some("exec-1".into()),
                review: ToolReview {
                    status: ReviewStatus::Approved,
                    risk: Some("low".into()),
                    rationale: Some("The user explicitly authorized the exact curl request.".into()),
                },
            }]
        );
        // A network review names no step; an odd risk word is left out.
        let network = json!({"method": "item/autoApprovalReview/completed", "params": reviewed("denied", Value::Null, json!("very high!"))});
        let [Step::ToolReview { key: None, review }] = &mapper.notification(&network)[..] else { panic!() };
        assert_eq!((review.status, review.risk.as_deref()), (ReviewStatus::Denied, None));
        let timed_out = json!({"method": "item/autoApprovalReview/completed", "params": reviewed("timedOut", json!(""), json!(7))});
        let [Step::ToolReview { key: None, review }] = &mapper.notification(&timed_out)[..] else { panic!() };
        assert_eq!(review.status, ReviewStatus::TimedOut);
        // Defensive: the payload is UNSTABLE.
        for odd in [
            json!({"method": "item/autoApprovalReview/completed", "params": reviewed("later", json!("exec-1"), json!("low"))}),
            json!({"method": "item/autoApprovalReview/completed", "params": {"targetItemId": "exec-1"}}),
            json!({"method": "item/autoApprovalReview/completed", "params": {"review": "approved"}}),
            json!({"method": "item/autoApprovalReview/completed"}),
        ] {
            assert!(mapper.notification(&odd).is_empty(), "{odd}");
        }
        let long = json!({"method": "item/autoApprovalReview/completed", "params": {"review": {"status": "approved",
            "rationale": "x".repeat(5000)}}});
        let [Step::ToolReview { review, .. }] = &mapper.notification(&long)[..] else { panic!() };
        assert!(review.rationale.as_ref().unwrap().len() <= api::MAX_REVIEW_RATIONALE);
    }

    #[test]
    fn every_mode_tells_codex_its_permissions_on_start_resume_and_fork() {
        let expected = [
            (Mode::Ask, ("on-request", "workspace-write", "user")),
            (Mode::Auto, ("on-request", "workspace-write", "auto_review")),
            (Mode::Full, ("never", "danger-full-access", "user")),
            (Mode::Plan, ("untrusted", "workspace-write", "user")),
        ];
        for (mode, (policy, sandbox, reviewer)) in expected {
            let p = permissions(mode);
            assert_eq!((p.policy, p.sandbox, p.reviewer), (policy, sandbox, reviewer), "{mode:?}");
            for resume in [None, Some("th_old".to_owned())] {
                let mut driver = CodexDriver::with_settings(
                    PathBuf::from("/w"),
                    LaunchSettings::new(mode),
                    resume.clone(),
                    UserInput::text("Hi"),
                );
                let mut out = Output::default();
                driver.start(&mut out);
                driver.on_line(json!({"id": 1, "result": {}}), &mut out);
                driver.on_line(
                    json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
                    &mut out,
                );
                let thread = sent(&out).pop().unwrap();
                let method = if resume.is_some() { "thread/resume" } else { "thread/start" };
                assert_eq!(thread["method"], method);
                // A resume without `approvalsReviewer` keeps the old one (spike 4).
                let params = &thread["params"];
                assert_eq!(
                    (&params["approvalPolicy"], &params["sandbox"], &params["approvalsReviewer"]),
                    (&json!(policy), &json!(sandbox), &json!(reviewer)),
                    "{mode:?} {method}"
                );
            }
            let fork = fork_params("th", None, "/w", mode);
            assert_eq!(fork["approvalsReviewer"], reviewer, "{mode:?} fork");
            assert_eq!(fork["approvalPolicy"], policy, "{mode:?} fork");
        }
    }

    #[test]
    fn failures() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        mapper.turn_started();
        mapper.notification(&json!({"method":"account/rateLimits/updated","params":{"rateLimits":{
            "primary":{"usedPercent":100,"resetsAt":1795055175},"secondary":{"usedPercent":15,"resetsAt":1795113266}}}}));
        let steps = mapper
            .notification(&json!({"method":"turn/completed","params":{"turn":{"status":"failed",
            "error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}}));
        let Step::TurnEnded(end) = &steps[0] else { panic!() };
        assert_eq!(end.error.as_ref().unwrap().code, code::USAGE_LIMIT);
        assert_eq!(end.error.as_ref().unwrap().message, "Usage limit reached|resets_ms=1795055175000");

        mapper.turn_started();
        let steps = mapper
            .notification(&json!({"method":"turn/completed","params":{"turn":{"status":"failed",
            "error":{"message":"Your login is not allowed.","codexErrorInfo":"unauthorized"}}}}));
        let Step::TurnEnded(end) = &steps[0] else { panic!() };
        assert_eq!(end.error.as_ref().unwrap().code, code::LOGIN);
        assert_eq!(end.error.as_ref().unwrap().message, "Your login is not allowed.");

        mapper.turn_started();
        let steps = mapper.notification(
            &json!({"method":"error","params":{"willRetry":true,"error":{"message":"Reconnecting"}}}),
        );
        assert_eq!(steps, [Step::Notice("Reconnecting".into())]);
        let steps = mapper
            .notification(&json!({"method":"turn/completed","params":{"turn":{"status":"failed",
            "error":{"message":"Bad","codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":502}}}}}}));
        let Step::TurnEnded(end) = &steps[0] else { panic!() };
        assert_eq!(end.error.as_ref().unwrap().code, "httpConnectionFailed");
    }

    #[test]
    fn a_turn_plan() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        mapper.turn_started();
        let steps = mapper.notification(&json!({"method":"turn/plan/updated","params":{"threadId":"t","turnId":"u",
            "plan":[{"step":"Look","status":"completed"},{"step":"Change","status":"inProgress"},{"step":"Test","status":"pending"}]}}));
        let [Step::Plan(plan)] = &steps[..] else { panic!("{steps:?}") };
        let statuses: Vec<_> = plan.iter().map(|p| p.status).collect();
        assert_eq!(
            statuses,
            [
                crate::api::PlanStatus::Completed,
                crate::api::PlanStatus::InProgress,
                crate::api::PlanStatus::Pending
            ]
        );
    }

    #[test]
    fn decisions() {
        assert_eq!(CodexDriver::decision(&Answer::Allow, false), "accept");
        assert_eq!(
            CodexDriver::decision(&Answer::Deny(crate::host::agents::DenyReason::User), true),
            "decline"
        );
        assert_eq!(
            CodexDriver::decision(&Answer::Deny(crate::host::agents::DenyReason::Expired), false),
            "cancel"
        );
        assert_eq!(CodexDriver::decision(&Answer::DenySaying("x".into()), true), "decline");
        assert_eq!(CodexDriver::decision(&Answer::DenySaying("x".into()), false), "cancel");
    }

    #[test]
    fn unknown_server_requests_are_refused() {
        let mut mapper = CodexMapper::new(PathBuf::from("/w"));
        let req = json!({"method":"item/tool/call","id":7,"params":{}});
        assert_eq!(mapper.server_request(&req), ServerRequest::Unsupported);
        let req = json!({"method":"item/tool/requestUserInput","id":8,"params":{"questions":[]}});
        assert_eq!(mapper.server_request(&req), ServerRequest::EmptyQuestion);
    }

    /// The fields and values we send are ones the 0.170.0 schema has.
    #[test]
    fn our_requests_match_the_schema() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-schema");
        let read = |name: &str| {
            serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
        };
        let v2 = read("v2-subset.json");
        let props = |name: &str| -> Vec<String> {
            v2["definitions"][name]["properties"].as_object().unwrap().keys().cloned().collect()
        };
        for (name, fields) in [
            ("ThreadStartParams", &["cwd", "approvalPolicy", "sandbox", "approvalsReviewer"][..]),
            (
                "ThreadResumeParams",
                &["threadId", "cwd", "approvalPolicy", "sandbox", "approvalsReviewer", "excludeTurns"][..],
            ),
            (
                "ThreadForkParams",
                &[
                    "threadId",
                    "lastTurnId",
                    "cwd",
                    "approvalPolicy",
                    "sandbox",
                    "approvalsReviewer",
                    "excludeTurns",
                ][..],
            ),
            ("TurnStartParams", &["threadId", "input", "summary"][..]),
            ("TurnInterruptParams", &["threadId", "turnId"][..]),
            ("InitializeParams", &["clientInfo", "capabilities"][..]),
        ] {
            let have = props(name);
            for field in fields {
                assert!(have.iter().any(|h| h == field), "{name}.{field}");
            }
        }
        // What we read from `turn/plan/updated`.
        assert!(props("TurnPlanUpdatedNotification").iter().any(|h| h == "plan"));
        for field in ["step", "status"] {
            assert!(props("TurnPlanStep").iter().any(|h| h == field), "{field}");
        }
        assert_eq!(
            v2["definitions"]["TurnPlanStepStatus"]["enum"],
            json!(["pending", "inProgress", "completed"])
        );
        let summaries = v2["definitions"]["ReasoningSummary"].to_string();
        assert!(summaries.contains(&format!("\"{REASONING_SUMMARY}\"")), "{summaries}");
        for mode in Mode::ALL {
            let p = permissions(mode);
            let def = |name: &str| v2["definitions"][name].to_string();
            assert!(def("AskForApproval").contains(&format!("\"{}\"", p.policy)), "{mode:?}");
            assert!(def("SandboxMode").contains(&format!("\"{}\"", p.sandbox)), "{mode:?}");
            assert!(def("ApprovalsReviewer").contains(&format!("\"{}\"", p.reviewer)), "{mode:?}");
        }
        for file in ["CommandExecutionRequestApprovalResponse.json", "FileChangeRequestApprovalResponse.json"]
        {
            let text = read(file).to_string();
            for decision in ["accept", "decline", "cancel"] {
                assert!(text.contains(&format!("\"{decision}\"")), "{file}: {decision}");
            }
        }
    }

    fn plan_settings() -> LaunchSettings {
        LaunchSettings {
            mode: Mode::Plan,
            model: None,
            effort: None,
            mcp: true,
            default_model: Some("gpt-5.5-codex".into()),
            default_effort: Some("medium".into()),
        }
    }

    fn sent(out: &Output) -> Vec<Value> {
        out.stdin.iter().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// Plays a capture against the driver: its `recv` lines go in, a question
    /// is answered with `reply`; the lines the driver writes and its steps.
    fn play(
        name: &str,
        settings: LaunchSettings,
        reply: impl Fn() -> QuestionReply,
    ) -> (Vec<Step>, Vec<Value>) {
        let first = fixture(name)
            .iter()
            .find(|e| e["msg"]["method"] == "turn/start")
            .and_then(|e| e["msg"]["params"]["input"][0]["text"].as_str().map(str::to_owned))
            .unwrap();
        let mut driver =
            CodexDriver::with_settings(PathBuf::from("/work"), settings, None, UserInput::text(first));
        let mut out = Output::default();
        driver.start(&mut out);
        for entry in fixture(name) {
            if entry["dir"] != "recv" {
                continue;
            }
            driver.on_line(entry["msg"].clone(), &mut out);
            for (id, _) in std::mem::take(&mut out.questions) {
                driver.on_question_reply(id, reply(), &mut out);
            }
        }
        let lines = sent(&out);
        (out.steps, lines)
    }

    #[test]
    fn a_plan_turn_with_a_question_as_captured() {
        let answers = || {
            QuestionReply::Answered(crate::host::agents::SecretAnswers::new(vec![api::Answer {
                id: "colour".into(),
                labels: vec!["Blue".into()],
                other: None,
            }]))
        };
        let (steps, lines) = play("codex-11-plan-question.jsonl", plan_settings(), answers);
        let expected: Vec<Value> = fixture("codex-11-plan-question.jsonl")
            .into_iter()
            .filter(|e| e["dir"] == "send")
            .map(|e| e["msg"].clone())
            .collect();
        // Every line the driver wrote is the capture's (the client version aside).
        assert_eq!(lines.len(), expected.len());
        for (ours, theirs) in lines.iter().zip(&expected) {
            let mut ours = ours.clone();
            if let Some(version) = ours.pointer_mut("/params/clientInfo/version") {
                *version = json!("0.1.17");
            }
            assert_eq!(&ours, theirs);
        }
        let plan: Vec<&Step> = steps
            .iter()
            .filter(|s| matches!(s, Step::PlanOpen { .. } | Step::PlanDelta { .. } | Step::PlanDone { .. }))
            .collect();
        assert_eq!(
            plan,
            [
                &Step::PlanOpen { key: "plan_1".into() },
                &Step::PlanDelta { key: "plan_1".into(), text: "1. Add notes.txt ".into() },
                &Step::PlanDelta { key: "plan_1".into(), text: "with blue.".into() },
                &Step::PlanDone {
                    key: "plan_1".into(),
                    text: "1. Add notes.txt with blue.\n2. Done.".into()
                },
            ]
        );
        assert!(steps.contains(&Step::Context { used: 19_384, max: 475_000 }));
        assert!(steps.contains(&Step::AnsweredModel("gpt-5.5-codex".into())));
        assert!(steps.contains(&Step::Notice(questions::MCP_DECLINED.into())));
        let limits = steps.iter().find_map(|s| if let Step::Limits(l) = s { Some(l) } else { None }).unwrap();
        assert_eq!((limits[0].window.as_str(), limits[0].state), ("300", api::LimitState::Warn));
        let mcp: Vec<&Step> = steps.iter().filter(|s| matches!(s, Step::Mcp { .. })).collect();
        assert_eq!(
            mcp.last().unwrap(),
            &&Step::Mcp { names: vec!["docs".into(), "tracker".into()], connected: 1, need_login: 1 }
        );
        assert!(matches!(steps.last(), Some(Step::TurnEnded(e)) if e.outcome == Outcome::Done));
        // Not one word of the question's text is in a step: it is the host's to show.
        assert!(!format!("{steps:?}").contains("Red or blue"));
    }

    #[test]
    fn a_dismissed_question_answers_empty() {
        let (_, lines) = play("codex-11-plan-question.jsonl", plan_settings(), || QuestionReply::Dismissed);
        let reply = lines.iter().find(|l| l["id"] == 0 && l.get("result").is_some()).unwrap();
        assert_eq!(reply["result"], json!({"answers": {"colour": {"answers": []}}}));
    }

    fn started(settings: LaunchSettings, thread_result: Value) -> (CodexDriver, Output) {
        let mut driver =
            CodexDriver::with_settings(PathBuf::from("/w"), settings, None, UserInput::text("Hi"));
        let mut out = Output::default();
        driver.start(&mut out);
        for reply in [
            json!({"id": 1, "result": {}}),
            json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
            json!({"id": 3, "result": thread_result}),
        ] {
            driver.on_line(reply, &mut out);
        }
        (driver, out)
    }

    #[test]
    fn model_effort_and_mode_go_with_each_turn() {
        let settings = LaunchSettings {
            mode: Mode::Ask,
            model: Some("gpt-5.5".into()),
            effort: Some("xhigh".into()),
            ..plan_settings()
        };
        let (_, out) = started(settings, json!({"thread": {"id": "th"}, "model": "gpt-5.5-codex"}));
        let lines = sent(&out);
        assert_eq!(lines[0]["params"]["capabilities"], json!({"experimentalApi": true}));
        let turn = &lines.iter().find(|l| l["method"] == "turn/start").unwrap()["params"];
        assert_eq!((turn["model"].as_str(), turn["effort"].as_str()), (Some("gpt-5.5"), Some("xhigh")));
        assert_eq!(
            turn["collaborationMode"],
            json!({"mode": "default", "settings": {"model": "gpt-5.5", "reasoning_effort": "xhigh", "developer_instructions": null}})
        );
        assert!(out.steps.contains(&Step::AnsweredModel("gpt-5.5".into())), "the thread's own model");
        // A model or effort we can't pass safely is left out.
        let settings = LaunchSettings {
            mode: Mode::Ask,
            model: Some("-x".into()),
            effort: Some("max!".into()),
            ..plan_settings()
        };
        let (_, out) = started(settings, json!({"thread": {"id": "th"}, "model": "gpt-5.5-codex"}));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap()["params"].clone();
        assert!(turn.get("model").is_none() && turn.get("effort").is_none());
        assert_eq!(turn["collaborationMode"]["settings"]["model"], "gpt-5.5-codex");
        assert_eq!(turn["collaborationMode"]["settings"]["reasoning_effort"], "medium");
    }

    #[test]
    fn without_the_experimental_api_there_is_no_plan_mode() {
        let mut driver =
            CodexDriver::with_settings(PathBuf::from("/w"), plan_settings(), None, UserInput::text("Plan"));
        let mut out = Output::default();
        driver.start(&mut out);
        driver
            .on_line(json!({"id": 1, "error": {"code": -32600, "message": "unknown capability"}}), &mut out);
        let lines = sent(&out);
        assert_eq!(lines[1]["method"], "initialize");
        assert_eq!(lines[1]["params"]["capabilities"], Value::Null);
        let id = lines[1]["id"].clone();
        driver.on_line(json!({"id": id, "result": {}}), &mut out);
        let account = sent(&out).last().unwrap()["id"].clone();
        driver.on_line(json!({"id": account, "result": {"account": {"type": "chatgpt"}}}), &mut out);
        let thread = sent(&out).last().unwrap()["id"].clone();
        driver.on_line(json!({"id": thread, "result": {"thread": {"id": "th"}}}), &mut out);
        assert!(
            !sent(&out).iter().any(|l| l["method"] == "turn/start"),
            "a plan turn isn't sent without plan mode"
        );
        let Some(Step::TurnEnded(end)) = out.steps.last() else { panic!("{:?}", out.steps) };
        assert_eq!(end.error.as_ref().unwrap().code, PLAN_UNAVAILABLE_CODE);
        assert_eq!(end.error.as_ref().unwrap().message, PLAN_UNAVAILABLE);
    }

    #[test]
    fn a_refused_collaboration_mode() {
        let refusal = json!({"code": -32600, "message": "turn/start.collaborationMode requires experimentalApi capability"});
        // Plan mode: the turn fails with the reason.
        let (mut driver, mut out) = started(plan_settings(), json!({"thread": {"id": "th"}}));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
        assert_eq!(turn["params"]["collaborationMode"]["mode"], "plan");
        driver.on_line(json!({"id": turn["id"], "error": refusal}), &mut out);
        assert!(
            matches!(out.steps.last(), Some(Step::TurnEnded(e)) if e.error.as_ref().unwrap().code == PLAN_UNAVAILABLE_CODE)
        );
        // Another mode: sent again without it, and never again.
        let settings = LaunchSettings { mode: Mode::Ask, ..plan_settings() };
        let (mut driver, mut out) = started(settings, json!({"thread": {"id": "th"}}));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
        driver.on_line(json!({"id": turn["id"], "error": refusal}), &mut out);
        let again = sent(&out).into_iter().rev().find(|l| l["method"] == "turn/start").unwrap();
        assert_ne!(again["id"], turn["id"]);
        assert!(again["params"].get("collaborationMode").is_none());
        assert_eq!(again["params"]["input"], turn["params"]["input"]);
        assert!(!out.steps.iter().any(|s| matches!(s, Step::TurnEnded(_))));
        driver.on_line(json!({"id": again["id"], "result": {"turn": {"id": "tu"}}}), &mut out);
        driver.on_line(
            json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}),
            &mut out,
        );
        driver.on_cmd(SessionCmd::Send(UserInput::text("More")), &mut out);
        let next = sent(&out).into_iter().rev().find(|l| l["method"] == "turn/start").unwrap();
        assert!(next["params"].get("collaborationMode").is_none());
    }

    #[test]
    fn steering_the_running_turn() {
        let (mut driver, mut out) = started(LaunchSettings::new(Mode::Ask), json!({"thread": {"id": "th"}}));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
        driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_1"}}}), &mut out);
        let mut out = Output::default();
        let image = json!({"type": "localImage", "path": "/data/images/th/a.png"});
        let input = UserInput { id: "u2".into(), text: "Use blue".into(), images: vec![image.clone()] };
        driver.on_cmd(SessionCmd::Steer(input), &mut out);
        let steer = sent(&out).pop().unwrap();
        assert_eq!(steer["method"], "turn/steer");
        assert_eq!(
            steer["params"],
            json!({"threadId": "th", "expectedTurnId": "tu_1", "input": [image, {"type": "text", "text": "Use blue", "text_elements": []}]})
        );
        driver.on_line(json!({"id": steer["id"], "result": {"turnId": "tu_1"}}), &mut out);
        assert_eq!(out.steps, [Step::Delivered { id: "u2".into() }]);
        // A mismatch: it goes as the next turn when this one ends.
        let mut out = Output::default();
        driver.on_cmd(
            SessionCmd::Steer(UserInput { id: "u3".into(), text: "Late".into(), images: Vec::new() }),
            &mut out,
        );
        let steer = sent(&out).pop().unwrap();
        driver.on_line(
            json!({"id": steer["id"], "error": {"code": -32600, "message": "turn mismatch"}}),
            &mut out,
        );
        assert!(out.steps.is_empty());
        driver.on_line(
            json!({"method": "turn/completed", "params": {"turn": {"id": "tu_1", "status": "completed"}}}),
            &mut out,
        );
        let marks: Vec<&Step> =
            out.steps.iter().filter(|s| matches!(s, Step::TurnEnded(_) | Step::TurnStarted)).collect();
        assert_eq!(marks.len(), 2);
        assert!(matches!(marks[1], Step::TurnStarted));
        let next = sent(&out).pop().unwrap();
        assert_eq!(
            (next["method"].as_str(), next["params"]["input"][0]["text"].as_str()),
            (Some("turn/start"), Some("Late"))
        );
        driver.on_line(json!({"id": next["id"], "result": {"turn": {"id": "tu_2"}}}), &mut out);
        assert_eq!(out.steps.last(), Some(&Step::Delivered { id: "u3".into() }));
    }

    fn turn_marks(steps: &[Step]) -> Vec<&str> {
        steps.iter().filter_map(|s| if let Step::TurnMark(m) = s { Some(m.as_str()) } else { None }).collect()
    }

    #[test]
    fn each_turn_is_marked_by_its_id_once() {
        let (steps, _) = play("codex-11-plan-question.jsonl", plan_settings(), || QuestionReply::Dismissed);
        assert_eq!(turn_marks(&steps), ["019a0000-0000-7000-8000-0000000000f1"]);
        // The notice may come before the reply; a steer keeps the turn's mark.
        let (mut driver, mut out) = started(LaunchSettings::new(Mode::Ask), json!({"thread": {"id": "th"}}));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
        driver.on_line(
            json!({"method": "turn/started", "params": {"threadId": "th", "turn": {"id": "tu_1"}}}),
            &mut out,
        );
        driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_1"}}}), &mut out);
        driver.on_cmd(
            SessionCmd::Steer(UserInput { id: "u2".into(), text: "And".into(), images: Vec::new() }),
            &mut out,
        );
        let steer = sent(&out).pop().unwrap();
        driver.on_line(json!({"id": steer["id"], "result": {"turnId": "tu_1"}}), &mut out);
        assert_eq!(turn_marks(&out.steps), ["tu_1"]);
        let at = |step: &Step| out.steps.iter().position(|s| s == step).unwrap();
        assert!(at(&Step::TurnMark("tu_1".into())) < at(&Step::Delivered { id: "u2".into() }));
        // An id that can't be a mark is none.
        driver.on_line(
            json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}),
            &mut out,
        );
        let mut out = Output::default();
        driver.on_cmd(SessionCmd::Send(UserInput::text("Next")), &mut out);
        let turn = sent(&out).pop().unwrap();
        driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "a/b"}}}), &mut out);
        assert!(turn_marks(&out.steps).is_empty());
    }

    #[test]
    fn compact_and_skills() {
        let (mut driver, mut out) = started(LaunchSettings::new(Mode::Ask), json!({"thread": {"id": "th"}}));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
        driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_1"}}}), &mut out);
        driver.on_line(
            json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}),
            &mut out,
        );
        let mut out = Output::default();
        driver.on_cmd(SessionCmd::Send(UserInput::text("/compact")), &mut out);
        let compact = sent(&out).pop().unwrap();
        assert_eq!(
            (compact["method"].as_str(), &compact["params"]),
            (Some("thread/compact/start"), &json!({"threadId": "th"}))
        );
        driver.on_line(json!({"id": compact["id"], "result": {}}), &mut out);
        driver.on_line(
            json!({"method": "thread/compacted", "params": {"threadId": "th", "turnId": "x"}}),
            &mut out,
        );
        assert_eq!(out.steps[0], Step::Notice(COMPACTED.into()));
        assert!(matches!(&out.steps[1], Step::TurnEnded(e) if e.outcome == Outcome::Done));
        // A message naming a skill: the folder's skills first, then the turn with it.
        let mut out = Output::default();
        driver.on_cmd(SessionCmd::Send(UserInput::text("/review the parser")), &mut out);
        let skills = sent(&out).pop().unwrap();
        assert_eq!(
            (skills["method"].as_str(), &skills["params"]),
            (Some("skills/list"), &json!({"cwds": ["/w"]}))
        );
        driver.on_line(
            json!({"id": skills["id"], "result": {"data": [{"cwd": "/w", "errors": [], "skills": [
                {"name": "review", "description": "d", "enabled": true, "path": "/s/review/SKILL.md", "scope": "user"},
                {"name": "off", "description": "d", "enabled": false, "path": "/s/off", "scope": "user"}]}]}}),
            &mut out,
        );
        let turn = sent(&out).pop().unwrap();
        assert_eq!(
            turn["params"]["input"],
            json!([{"type": "skill", "name": "review", "path": "/s/review/SKILL.md"},
                   {"type": "text", "text": "/review the parser", "text_elements": []}])
        );
        // Asked once per process.
        driver.on_line(json!({"id": turn["id"], "result": {"turn": {"id": "tu_3"}}}), &mut out);
        driver.on_line(
            json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}}),
            &mut out,
        );
        let mut out = Output::default();
        driver.on_cmd(SessionCmd::Send(UserInput::text("/off now")), &mut out);
        let turn = sent(&out).pop().unwrap();
        assert_eq!(turn["method"], "turn/start");
        assert_eq!(turn["params"]["input"].as_array().unwrap().len(), 1, "a disabled skill is plain text");
    }

    #[test]
    fn the_methods_we_send_are_stable_ones() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-schema");
        let stable: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("client-methods.json")).unwrap()).unwrap();
        let stable: Vec<&str> =
            stable["methods"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for method in METHODS {
            assert!(stable.contains(&method), "{method}");
        }
        // Never: what rewrites or hides a thread (§U6.2), the usage methods.
        for never in [
            "account/rateLimitResetCredit/consume",
            "account/usage/read",
            "thread/queue/add",
            "collaborationMode/list",
            "thread/revert",
            "thread/archive",
            "thread/rollback",
            "thread/delete",
            "thread/inject_items",
        ] {
            assert!(!METHODS.contains(&never), "{never}");
            for file in [include_str!("codex.rs"), include_str!("catalog.rs"), include_str!("fork.rs")] {
                let code = &file[..file.find("#[cfg(test)]").unwrap_or(file.len())];
                assert!(!code.contains(never), "{never}");
            }
        }
        // Every method the code names in a request is on the list.
        for file in [include_str!("codex.rs"), include_str!("catalog.rs"), include_str!("fork.rs")] {
            let code = &file[..file.find("#[cfg(test)]").unwrap_or(file.len())];
            for (i, _) in code.match_indices("\"method\": ") {
                let rest = &code[i + 10..];
                if let Some(name) = rest.strip_prefix('"').and_then(|r| r.split('"').next())
                    && name.contains('/')
                {
                    assert!(METHODS.contains(&name) || name == "initialized", "{name}");
                }
            }
        }
        // The fields we send are stable ones, but `turn/start.collaborationMode`.
        let v2: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("v2-subset.json")).unwrap()).unwrap();
        let props = |name: &str| -> Vec<String> {
            v2["definitions"][name]["properties"].as_object().unwrap().keys().cloned().collect()
        };
        for (name, fields) in [
            ("TurnStartParams", &["threadId", "input", "summary", "model", "effort"][..]),
            ("TurnSteerParams", &["threadId", "expectedTurnId", "input"][..]),
            ("ModelListParams", &["cursor"][..]),
            ("SkillsListParams", &["cwds"][..]),
            ("ThreadCompactStartParams", &["threadId"][..]),
            (
                "ThreadForkParams",
                &["threadId", "lastTurnId", "cwd", "approvalPolicy", "sandbox", "excludeTurns"][..],
            ),
            ("ToolRequestUserInputResponse", &["answers"][..]),
            ("McpServerElicitationRequestResponse", &["action"][..]),
            ("InitializeCapabilities", &["experimentalApi"][..]),
        ] {
            let have = props(name);
            for field in fields {
                assert!(have.iter().any(|h| h == field), "{name}.{field}");
            }
        }
        assert!(!props("TurnStartParams").iter().any(|p| p == "collaborationMode"), "the named exception");
        let input = v2["definitions"]["UserInput"].to_string();
        for kind in ["\"localImage\"", "\"skill\"", "\"text\""] {
            assert!(input.contains(kind), "{kind}");
        }
        assert!(v2["definitions"]["McpServerElicitationAction"].to_string().contains("\"decline\""));
    }

    #[test]
    fn a_fork_through_a_turn_or_of_the_whole_thread() {
        let params = fork_params("th", Some("tu_2"), "/w", Mode::Auto);
        assert_eq!(
            params,
            json!({"threadId": "th", "lastTurnId": "tu_2", "cwd": "/w", "approvalPolicy": "on-request",
                "sandbox": "workspace-write", "approvalsReviewer": "auto_review", "excludeTurns": true})
        );
        let whole = fork_params("th", None, "/w", Mode::Plan);
        assert!(whole.get("lastTurnId").is_none());
        assert_eq!(whole["approvalPolicy"], "untrusted");
        assert_eq!(whole["approvalsReviewer"], "user", "a copy is told its reviewer too");
        // The fields are `thread/resume`'s, as the spike sent them, and the schema's.
        let v2: Value = serde_json::from_str(
            &std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-schema/v2-subset.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let have = v2["definitions"]["ThreadForkParams"]["properties"].as_object().unwrap();
        for key in params.as_object().unwrap().keys() {
            assert!(have.contains_key(key), "{key}");
        }
        assert_eq!(fork_request(7, whole.clone())["method"], "thread/fork");
        assert!(is_turn_not_found(&json!({"code": -32600, "message": "turn not found: tu_9"})));
        assert!(!is_turn_not_found(
            &json!({"code": -32600, "message": "collaborationMode needs experimentalApi"})
        ));
        assert!(!is_turn_not_found(&json!({"code": -32601, "message": "turn not found: x"})));
    }

    fn forking(fork: ForkStart) -> (CodexDriver, Output) {
        let mut driver = CodexDriver::forking(
            PathBuf::from("/w"),
            LaunchSettings::new(Mode::Ask),
            fork,
            UserInput::text("Go on"),
        );
        let mut out = Output::default();
        driver.start(&mut out);
        driver.on_line(json!({"id": 1, "result": {}}), &mut out);
        driver.on_line(
            json!({"id": 2, "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}}),
            &mut out,
        );
        (driver, out)
    }

    #[test]
    fn a_forking_process_copies_the_thread_then_runs_on_the_copy() {
        let (mut driver, mut out) =
            forking(ForkStart { from: "th_src".into(), last_turn: Some("tu_1".into()) });
        let lines = sent(&out);
        let fork = lines.last().unwrap();
        assert_eq!(fork["method"], "thread/fork");
        assert_eq!(fork["params"], fork_params("th_src", Some("tu_1"), "/w", Mode::Ask));
        assert!(!lines.iter().any(|l| l["method"] == "thread/resume" || l["method"] == "thread/start"));
        // The copy's own `thread/started` is not a thread of ours [spike S-5.1].
        driver
            .on_line(json!({"method": "thread/started", "params": {"thread": {"id": "th_copy"}}}), &mut out);
        assert!(!out.steps.iter().any(|s| matches!(s, Step::NativeId(_))));
        driver.on_line(
            json!({"id": 3, "result": {"thread": {"id": "th_copy"}, "model": "gpt-5.5-codex"}}),
            &mut out,
        );
        assert!(out.steps.contains(&Step::NativeId("th_copy".into())));
        let turn = sent(&out).into_iter().find(|l| l["method"] == "turn/start").unwrap();
        assert_eq!(turn["params"]["threadId"], "th_copy", "the turn runs on the copy");
        // The whole thread: no `lastTurnId`.
        let (_, out) = forking(ForkStart { from: "th_src".into(), last_turn: None });
        assert!(sent(&out).last().unwrap()["params"].get("lastTurnId").is_none());
    }

    #[test]
    fn a_fork_through_a_turn_codex_lacks_fails_the_turn() {
        let (mut driver, mut out) =
            forking(ForkStart { from: "th_src".into(), last_turn: Some("tu_gone".into()) });
        driver.on_line(
            json!({"id": 3, "error": {"code": -32600, "message": "turn not found: tu_gone"}}),
            &mut out,
        );
        let end =
            out.steps.iter().find_map(|s| if let Step::TurnEnded(e) = s { Some(e) } else { None }).unwrap();
        assert_eq!(end.outcome, Outcome::Failed);
        assert_eq!(end.error.as_ref().unwrap().message, FORK_TURN_GONE);
        assert!(out.close);
        assert!(!out.steps.iter().any(|s| matches!(s, Step::NativeId(_))));
    }
}
