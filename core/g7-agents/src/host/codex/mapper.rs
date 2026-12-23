// SPDX-License-Identifier: MPL-2.0
//! Codex's notifications and server requests turned into steps (§5.4, §5.5).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde_json::{Value, json};

use super::COMPACTED;
use super::items::{auto_review, command_tool, file_tool, phase_of, s, summary_text};
use crate::api::{self, ApprovalKind, Limit, Phase, ToolClass, ToolStatus};
use crate::host::agents::{ApprovalSpec, QuestionSpec, Step, ToolSpec, TurnEnd, code, plan_of};
use crate::host::claude::{MCP_SERVER, usage_limit_message};
use crate::host::{catalog, phone_use, plan, questions};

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
    pub(super) cwd: PathBuf,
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
    pub(super) ours: bool,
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

    pub(super) fn end_turn(&mut self, end: TurnEnd) -> Step {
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
