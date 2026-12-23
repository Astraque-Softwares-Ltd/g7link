// SPDX-License-Identifier: MPL-2.0
//! The Codex adapter (§5): `codex app-server` over stdio JSON-RPC, one
//! process per thread.
//!
//! Phase 2 (§Q4): each `turn/start` carries the thread's model and effort,
//! and its collaboration mode (plan or default) when Codex accepted the
//! experimental API; a message sent while a turn runs goes in with
//! `turn/steer`; questions come as `item/tool/requestUserInput`.

mod items;
mod mapper;
mod requests;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::api::{self, Mode};
use crate::host::agents::{
    Answer, Driver, LaunchSettings, Output, QuestionReply, QuestionSpec, SessionCmd, Step, TurnEnd,
    UserInput, code, parse_codex_account,
};
use crate::host::{catalog, questions};
use items::s;
use requests::with_permissions;

pub use mapper::{CodexMapper, ServerRequest};
pub use requests::{
    CLIENT_NAME, ForkStart, METHODS, Permissions, fork_params, fork_request, initialize_request,
    initialize_request_with, initialized, is_turn_not_found, permissions, phone_config,
};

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
mod tests;
