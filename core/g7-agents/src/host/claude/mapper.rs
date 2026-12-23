// SPDX-License-Identifier: MPL-2.0
//! Claude's stdout lines turned into steps (§4.4).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use serde_json::Value;

use super::launch::is_session_id;
use super::tools::{todo_plan, tool_spec};
use super::{
    COMPACTED, LOGIN_MARKERS, MAX_PENDING, MCP_SERVER, context_of, init_summary, mcp_of, usage_limit_message,
};
use crate::api::{self, Mode, Phase, ToolClass, ToolStatus};
use crate::host::agents::{Step, ToolSpec, TurnEnd, code};
use crate::host::{catalog, plan, questions};

/// A message written to Claude and not yet taken in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    /// Its user item's id.
    id: String,
    steer: bool,
    /// It starts a turn: its echo's `uuid` is the turn's mark.
    starts: bool,
}

/// Turns Claude's stdout lines into steps (§4.4).
#[derive(Debug)]
pub struct ClaudeMapper {
    pub(super) cwd: PathBuf,
    pub(super) session_id: Option<String>,
    /// The process's mode (a change restarts the process).
    pub(super) mode: Mode,
    current_message: Option<String>,
    /// Text blocks opened by the stream and not yet finished, in order.
    open_text: Vec<String>,
    synthesized: u64,
    turn_running: bool,
    interrupt_sent: bool,
    /// Set when the CLI said the usage limit stops requests; the reset time
    /// in seconds when it gave one.
    rate_limited: Option<Option<u64>>,
    assistant_error: Option<String>,
    last_text: Option<String>,
    tool_names: HashMap<String, String>,
    /// Thinking blocks opened by the stream and not yet finished: the key
    /// and the text so far. Their signatures are never kept.
    open_thinking: Vec<(String, String)>,
    /// Text items of the current message, in order.
    message_texts: Vec<String>,
    /// Text items of the turn, in order, and whether each has its phase.
    turn_texts: Vec<(String, bool)>,
    /// Messages written and not yet echoed back (`--replay-user-messages`).
    pending: VecDeque<Sent>,
    /// The model that answered last, as reported.
    answered_model: Option<String>,
    /// The model of this turn's last real answer (not `<synthetic>`).
    turn_model: Option<String>,
    /// What was last reported of the MCP servers.
    pub(super) mcp: Option<(u16, u16, Vec<String>)>,
    /// Tool calls shown as items of their own (the plan, a question): no
    /// tool step for them or their results.
    hidden: HashSet<String>,
    /// The process continues a copy of this session (`--fork-session`):
    /// the copy's id comes with its first `system/init`.
    forking: Option<String>,
}

impl ClaudeMapper {
    pub fn new(cwd: PathBuf, session_id: Option<String>) -> Self {
        Self {
            cwd,
            session_id,
            mode: Mode::Ask,
            current_message: None,
            open_text: Vec::new(),
            synthesized: 0,
            turn_running: false,
            interrupt_sent: false,
            rate_limited: None,
            assistant_error: None,
            last_text: None,
            tool_names: HashMap::new(),
            open_thinking: Vec::new(),
            message_texts: Vec::new(),
            turn_texts: Vec::new(),
            pending: VecDeque::new(),
            answered_model: None,
            turn_model: None,
            mcp: None,
            hidden: HashSet::new(),
            forking: None,
        }
    }

    /// The process continues a copy of the session `from`: the first
    /// `system/init` names the copy ([`Step::NativeId`]).
    pub fn set_forking(&mut self, from: &str) {
        self.session_id = None;
        self.forking = Some(from.to_owned());
    }

    /// The process's mode: in plan mode the plan file's write is marked.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn turn_started(&mut self) {
        self.turn_running = true;
        self.interrupt_sent = false;
        self.rate_limited = None;
        self.assistant_error = None;
        self.last_text = None;
        self.turn_model = None;
    }

    pub fn turn_running(&self) -> bool {
        self.turn_running
    }

    pub fn interrupt_sent(&mut self) {
        self.interrupt_sent = true;
    }

    /// A message was written to stdin: `steer` when it went to steer (into
    /// a running turn, or starting one when none runs).
    pub fn wrote(&mut self, id: &str, steer: bool) {
        if self.pending.len() >= MAX_PENDING {
            self.pending.pop_front();
        }
        let starts = !steer || !self.turn_running;
        self.pending.push_back(Sent { id: id.to_owned(), steer, starts });
    }

    pub(super) fn end_turn(&mut self, end: TurnEnd) -> Step {
        self.turn_running = false;
        self.interrupt_sent = false;
        self.open_text.clear();
        self.tool_names.clear();
        self.open_thinking.clear();
        self.message_texts.clear();
        self.turn_texts.clear();
        self.hidden.clear();
        Step::TurnEnded(end)
    }

    /// Gives a text item its phase, unless it has one.
    fn set_phase(&mut self, key: &str, phase: Phase, steps: &mut Vec<Step>) {
        if let Some((_, phased)) = self.turn_texts.iter_mut().find(|(k, phased)| k == key && !*phased) {
            *phased = true;
            steps.push(Step::AssistantPhase { key: key.to_owned(), phase });
        }
    }

    /// How a message ended places its texts: before a tool call they were
    /// said on the way; at the end of the turn its last one is the answer.
    fn message_ended(&mut self, stop_reason: Option<&str>, steps: &mut Vec<Step>) {
        let keys = self.message_texts.clone();
        let last = keys.len().saturating_sub(1);
        for (i, key) in keys.iter().enumerate() {
            match stop_reason {
                Some("tool_use") => self.set_phase(key, Phase::Interim, steps),
                Some("end_turn") if i == last => self.set_phase(key, Phase::Final, steps),
                Some("end_turn") => self.set_phase(key, Phase::Interim, steps),
                _ => {}
            }
        }
    }

    /// The turn succeeded: a text still without a phase is the answer when
    /// it is the turn's last, else said on the way.
    fn settle_phases(&mut self, steps: &mut Vec<Step>) {
        let keys: Vec<String> = self.turn_texts.iter().map(|(k, _)| k.clone()).collect();
        let last = keys.len().saturating_sub(1);
        for (i, key) in keys.iter().enumerate() {
            self.set_phase(key, if i == last { Phase::Final } else { Phase::Interim }, steps);
        }
    }

    /// A text item is done.
    fn text_done(&mut self, key: &str) {
        self.message_texts.push(key.to_owned());
        if !self.turn_texts.iter().any(|(k, _)| k == key) {
            self.turn_texts.push((key.to_owned(), false));
        }
    }

    pub fn feed(&mut self, line: &Value) -> Vec<Step> {
        let mut steps = Vec::new();
        match line.get("parent_tool_use_id") {
            None | Some(Value::Null) => {}
            Some(Value::String(parent)) if !parent.is_empty() => {
                self.subagent(parent, line, &mut steps);
                return steps;
            }
            Some(_) => return steps,
        }
        let kind = line.get("type").and_then(Value::as_str).unwrap_or_default();
        let subtype = line.get("subtype").and_then(Value::as_str).unwrap_or_default();
        match (kind, subtype) {
            ("system", "init") => {
                let reported = line.get("session_id").and_then(Value::as_str);
                if let Some(from) = self.forking.take() {
                    match reported.filter(|id| is_session_id(id) && *id != from) {
                        Some(id) => {
                            self.session_id = Some(id.to_owned());
                            steps.push(Step::NativeId(id.to_owned()));
                        }
                        None => {
                            tracing::warn!("Claude didn't report a copy of the session");
                            self.forking = Some(from);
                        }
                    }
                } else if !reported.is_some_and(|id| self.session_id.as_deref().is_none_or(|s| s == id)) {
                    tracing::warn!("Claude reported a different session id");
                }
                let bridge_up = line.get("mcp_servers").and_then(Value::as_array).is_some_and(|servers| {
                    servers.iter().any(|s| {
                        s.get("name").and_then(Value::as_str) == Some(MCP_SERVER)
                            && s.get("status").and_then(Value::as_str) == Some("connected")
                    })
                });
                if !bridge_up && self.turn_running {
                    steps.push(self.end_turn(TurnEnd::failed(
                        code::BRIDGE_FAILED,
                        "The approval service didn't start.",
                    )));
                    return steps;
                }
                if let Some(mcp) = mcp_of(line)
                    && self.mcp.as_ref() != Some(&mcp)
                {
                    self.mcp = Some(mcp.clone());
                    let (connected, need_login, names) = mcp;
                    steps.push(Step::Mcp { names, connected, need_login });
                }
                steps.push(Step::Init(init_summary(line)));
            }
            ("system", "api_retry") => {
                if let Some(error) = line.get("error").and_then(Value::as_str) {
                    self.assistant_error = Some(error.to_owned());
                }
            }
            ("system", "status") => self.status(line, &mut steps),
            ("rate_limit_event", _) => {
                let info = line.get("rate_limit_info");
                let status = info.and_then(|i| i.get("status")).and_then(Value::as_str);
                if status == Some("rejected") {
                    self.rate_limited = Some(info.and_then(|i| i.get("resetsAt")).and_then(Value::as_u64));
                }
                let limits = info.map(catalog::claude_limits).unwrap_or_default();
                if !limits.is_empty() {
                    steps.push(Step::Limits(limits));
                }
            }
            ("stream_event", _) => self.stream_event(line.get("event").unwrap_or(&Value::Null), &mut steps),
            ("assistant", _) => self.assistant(line, &mut steps),
            ("user", _) if line.get("isReplay").and_then(Value::as_bool) == Some(true) => {
                self.replayed(line, &mut steps);
            }
            ("user", _) => self.user(line, &mut steps),
            ("result", _) if self.turn_running => {
                if let Some((used, max)) = context_of(line, self.turn_model.as_deref()) {
                    steps.push(Step::Context { used, max });
                }
                let end = self.result(line);
                if end.outcome == crate::api::Outcome::Done {
                    self.settle_phases(&mut steps);
                }
                steps.push(self.end_turn(end));
            }
            _ => {}
        }
        steps
    }

    /// Claude took in a message we wrote. After its `result` that starts a
    /// turn of its own (a steer that came too late for the last one).
    fn replayed(&mut self, line: &Value, steps: &mut Vec<Step>) {
        let Some(sent) = self.pending.pop_front() else { return };
        let starts = sent.starts || !self.turn_running;
        if !self.turn_running {
            self.turn_started();
            steps.push(Step::TurnStarted);
        }
        // The echo's `uuid` is its transcript line's [spike S-3.3]: a cut
        // made before it leaves this turn out (§U6.2).
        if starts && let Some(mark) = line.get("uuid").and_then(Value::as_str).filter(|m| is_session_id(m)) {
            steps.push(Step::TurnMark(mark.to_owned()));
        }
        if sent.steer && !sent.id.is_empty() {
            steps.push(Step::Delivered { id: sent.id });
        }
    }

    /// `system/status`: a compaction's outcome is a notice.
    pub(super) fn status(&mut self, line: &Value, steps: &mut Vec<Step>) {
        let error =
            line.get("compact_error").and_then(Value::as_str).map(str::trim).filter(|e| !e.is_empty());
        if let Some(error) = error {
            steps.push(Step::Notice(api::clean_cut(error, api::MAX_ERROR_MESSAGE).0));
            return;
        }
        let result = line.get("compact_result").filter(|r| !r.is_null());
        let failed = result.is_some_and(|r| {
            r.as_bool() == Some(false) || matches!(r.as_str(), Some("failed" | "error" | "failure"))
        });
        if result.is_some() && !failed {
            steps.push(Step::Notice(COMPACTED.to_owned()));
        }
    }

    /// The key of the block an event is about: `<message id>:<index>`.
    fn block_key(&self, event: &Value) -> Option<String> {
        let msg = self.current_message.as_ref()?;
        let index = event.get("index").and_then(Value::as_u64)?;
        Some(format!("{msg}:{index}"))
    }

    fn stream_event(&mut self, event: &Value, steps: &mut Vec<Step>) {
        match event.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                self.current_message =
                    event.get("message").and_then(|m| m.get("id")).and_then(Value::as_str).map(str::to_owned);
                self.message_texts.clear();
            }
            Some("content_block_start") => {
                let block = event.get("content_block").and_then(|b| b.get("type")).and_then(Value::as_str);
                let Some(key) = self.block_key(event) else { return };
                match block {
                    Some("text") => {
                        self.open_text.push(key.clone());
                        steps.push(Step::AssistantOpen { key });
                    }
                    Some("thinking" | "redacted_thinking")
                        if !self.open_thinking.iter().any(|(k, _)| *k == key) =>
                    {
                        self.open_thinking.push((key.clone(), String::new()));
                        steps.push(Step::ReasoningOpen { key });
                    }
                    _ => {}
                }
            }
            Some("content_block_delta") => {
                let delta = event.get("delta");
                let field = |name: &str| delta.and_then(|d| d.get(name)).and_then(Value::as_str);
                let Some(key) = self.block_key(event) else { return };
                match field("type") {
                    Some("text_delta") => {
                        let text = field("text").unwrap_or_default();
                        if self.open_text.contains(&key) && !text.is_empty() {
                            steps.push(Step::AssistantDelta { key, text: text.to_owned() });
                        }
                    }
                    Some("thinking_delta") => {
                        let text = field("thinking").unwrap_or_default();
                        if let Some((_, so_far)) = self.open_thinking.iter_mut().find(|(k, _)| *k == key)
                            && !text.is_empty()
                        {
                            so_far.push_str(text);
                            steps.push(Step::ReasoningDelta { key, text: text.to_owned() });
                        }
                    }
                    // `signature_delta` and anything else: not ours to keep.
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                let Some(key) = self.block_key(event) else { return };
                if let Some(pos) = self.open_thinking.iter().position(|(k, _)| *k == key) {
                    let (key, text) = self.open_thinking.remove(pos);
                    steps.push(Step::ReasoningDone { key, text });
                }
            }
            Some("message_delta") => {
                let reason = event.get("delta").and_then(|d| d.get("stop_reason")).and_then(Value::as_str);
                self.message_ended(reason, steps);
            }
            _ => {}
        }
    }

    /// The answering model; a change is reported.
    fn answered_by(&mut self, model: &str, steps: &mut Vec<Step>) {
        let model = api::clean_cut(model.trim(), api::MAX_MODEL_ID).0;
        if model.is_empty() {
            return;
        }
        self.turn_model = Some(model.clone());
        if self.answered_model.as_deref() != Some(model.as_str()) {
            self.answered_model = Some(model.clone());
            steps.push(Step::AnsweredModel(model));
        }
    }

    fn assistant(&mut self, line: &Value, steps: &mut Vec<Step>) {
        if let Some(error) = line.get("error").and_then(Value::as_str) {
            self.assistant_error = Some(error.to_owned());
        }
        let Some(message) = line.get("message") else { return };
        let model = message.get("model").and_then(Value::as_str);
        let Some(blocks) = message.get("content").and_then(Value::as_array) else { return };
        if model == Some(catalog::SYNTHETIC_MODEL) {
            // Answered by the CLI itself (a slash command): a notice, never
            // the model that answered.
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(text) =
                        block.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty())
                {
                    steps.push(Step::Notice(text.to_owned()));
                }
            }
            return;
        }
        if let Some(model) = model {
            self.answered_by(model, steps);
        }
        let id = message.get("id").and_then(Value::as_str).unwrap_or("message").to_owned();
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = block.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
                    let prefix = format!("{id}:");
                    let key = match self.open_text.iter().position(|k| k.starts_with(&prefix)) {
                        Some(pos) => self.open_text.remove(pos),
                        None => {
                            self.synthesized += 1;
                            let key = format!("{id}:t{}", self.synthesized);
                            steps.push(Step::AssistantOpen { key: key.clone() });
                            key
                        }
                    };
                    if !text.trim().is_empty() {
                        self.last_text = Some(text.clone());
                    }
                    self.text_done(&key);
                    steps.push(Step::AssistantDone { key, text, final_answer: false });
                }
                Some(kind @ ("thinking" | "redacted_thinking")) => {
                    let given = if kind == "thinking" {
                        block.get("thinking").and_then(Value::as_str).unwrap_or_default()
                    } else {
                        ""
                    };
                    let prefix = format!("{id}:");
                    match self.open_thinking.iter().position(|(k, _)| k.starts_with(&prefix)) {
                        Some(pos) => {
                            let (key, so_far) = self.open_thinking.remove(pos);
                            let text = if so_far.is_empty() { given.to_owned() } else { so_far };
                            steps.push(Step::ReasoningDone { key, text });
                        }
                        // Streamed and already done: nothing more.
                        None if self.current_message.as_deref() == Some(id.as_str()) => {}
                        None => {
                            self.synthesized += 1;
                            let key = format!("{id}:r{}", self.synthesized);
                            steps.push(Step::ReasoningOpen { key: key.clone() });
                            steps.push(Step::ReasoningDone { key, text: given.to_owned() });
                        }
                    }
                }
                Some("tool_use") => {
                    let Some(key) = block.get("id").and_then(Value::as_str) else { continue };
                    let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                    let input = block.get("input").unwrap_or(&Value::Null);
                    if name == plan::EXIT_PLAN_TOOL || name == questions::ASK_TOOL {
                        // The bridge makes its plan or question item.
                        self.hidden.insert(key.to_owned());
                        continue;
                    }
                    self.tool_names.insert(key.to_owned(), name.to_owned());
                    if let Some(plan) = todo_plan(name, input) {
                        steps.push(Step::Plan(plan));
                    }
                    let mut tool = tool_spec(name, input, &self.cwd);
                    if self.mode == Mode::Plan && plan::is_plan_file(name, input, &self.cwd) {
                        tool.class = ToolClass::Plan;
                    }
                    steps.push(Step::ToolStart { key: key.to_owned(), tool });
                }
                _ => {}
            }
        }
    }

    /// A line of a sub-agent's work (`parent_tool_use_id` names the tool
    /// it runs inside): its tool calls and their results only, as steps of
    /// that tool's group. Its text, thinking and plan stay its own.
    fn subagent(&mut self, parent: &str, line: &Value, steps: &mut Vec<Step>) {
        match line.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let blocks = line.pointer("/message/content").and_then(Value::as_array);
                for block in blocks.into_iter().flatten() {
                    if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                        continue;
                    }
                    let Some(key) = block.get("id").and_then(Value::as_str) else { continue };
                    let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                    let input = block.get("input").unwrap_or(&Value::Null);
                    self.tool_names.insert(key.to_owned(), name.to_owned());
                    let tool =
                        ToolSpec { group: Some(parent.to_owned()), ..tool_spec(name, input, &self.cwd) };
                    steps.push(Step::ToolStart { key: key.to_owned(), tool });
                }
            }
            Some("user") => self.user(line, steps),
            _ => {}
        }
    }

    fn user(&mut self, line: &Value, steps: &mut Vec<Step>) {
        let Some(blocks) = line.get("message").and_then(|m| m.get("content")).and_then(Value::as_array)
        else {
            return;
        };
        let metas = line.get("tool_result_meta").and_then(Value::as_array);
        for (i, block) in blocks.iter().enumerate() {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let Some(key) = block.get("tool_use_id").and_then(Value::as_str) else { continue };
            if self.hidden.contains(key) {
                continue;
            }
            let meta = metas.and_then(|metas| {
                metas
                    .iter()
                    .find(|m| m.get("id").and_then(Value::as_str) == Some(key))
                    .or_else(|| metas.get(i))
            });
            let rejected = meta.is_some_and(|m| {
                m.get("permission_decision").and_then(|d| d.get("decision")).and_then(Value::as_str)
                    == Some("reject")
                    || m.get("non_execution_kind").is_some()
            });
            let status = if rejected {
                ToolStatus::Denied
            } else if block.get("is_error").and_then(Value::as_bool) == Some(true) {
                ToolStatus::Error
            } else {
                ToolStatus::Ok
            };
            let output = match block.get("content") {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Array(parts)) => Some(
                    parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                _ => None,
            }
            .filter(|s| !s.is_empty());
            // Auto: what Claude's classifier let through without asking (spike 1).
            let decision = meta.and_then(|m| m.get("permission_decision"));
            if !rejected
                && decision.and_then(|d| d.get("reason_type")).and_then(Value::as_str) == Some("classifier")
                && decision.and_then(|d| d.get("decision")).and_then(Value::as_str) == Some("accept")
            {
                let review =
                    api::ToolReview { status: api::ReviewStatus::Approved, risk: None, rationale: None };
                steps.push(Step::ToolReview { key: Some(key.to_owned()), review });
            }
            steps.push(Step::ToolEnd { key: key.to_owned(), status, output });
        }
    }

    fn result(&mut self, line: &Value) -> TurnEnd {
        let is_error = line.get("is_error").and_then(Value::as_bool).unwrap_or(false);
        let result_text = line.get("result").and_then(Value::as_str);
        if !is_error {
            let summary = result_text.map(str::to_owned).or_else(|| self.last_text.clone());
            return TurnEnd::done(summary);
        }
        if self.interrupt_sent {
            return TurnEnd::interrupted();
        }
        let subtype = line.get("subtype").and_then(Value::as_str).unwrap_or("error");
        let first_error =
            line.get("errors").and_then(Value::as_array).and_then(|e| e.first()).and_then(Value::as_str);
        let message = first_error.or(result_text).unwrap_or(subtype).to_owned();
        let haystack = format!(
            "{} {} {}",
            message,
            result_text.unwrap_or_default(),
            self.assistant_error.as_deref().unwrap_or_default()
        )
        .to_lowercase();
        if LOGIN_MARKERS.iter().any(|m| haystack.contains(m)) {
            return TurnEnd::failed(code::LOGIN, message);
        }
        let limited = self.rate_limited.is_some()
            || self.assistant_error.as_deref() == Some("rate_limit")
            || haystack.contains("usage limit")
            || haystack.contains("limit reached");
        if limited {
            let resets = self.rate_limited.flatten().or_else(|| {
                // "Claude AI usage limit reached|1700000000"
                message.rsplit_once('|').and_then(|(_, t)| t.trim().parse::<u64>().ok())
            });
            return TurnEnd::failed(code::USAGE_LIMIT, usage_limit_message(resets));
        }
        TurnEnd::failed(api::cut(subtype, api::MAX_ERROR_CODE), message)
    }

    /// The process exited: ends a turn still running.
    pub fn on_exit(&mut self, code: Option<i32>) -> Vec<Step> {
        if !self.turn_running {
            return Vec::new();
        }
        let end = if self.interrupt_sent {
            TurnEnd::interrupted()
        } else {
            let text = code.map_or_else(|| "exit signal".to_owned(), |c| format!("exit {c}"));
            TurnEnd::failed(code::AGENT_EXITED, text)
        };
        vec![self.end_turn(end)]
    }
}
