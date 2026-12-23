// SPDX-License-Identifier: MPL-2.0
//! The Claude adapter (§4): `claude -p` with stream-json on stdin and
//! stdout, one process per thread, approvals through our MCP bridge.
//!
//! Phase 2 (§Q4): the thread's mode, model and effort are flags of the
//! process (a change restarts it with `--resume`); a message sent while a
//! turn runs is written at once and Claude takes it in at its next step;
//! `--replay-user-messages` tells us when it did.

mod launch;
mod mapper;
mod tools;

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::api::{self, Mode};
use crate::host::agents::{Driver, LaunchSettings, Output, SessionCmd, Step, TurnEnd, UserInput, code};

pub use launch::{
    CutFile, ForkFrom, ForkStart, Launch, args, check_answer, check_args, fork_args, is_cut_name,
    is_session_id, new_session_id, permission_mode, spawn, spawn_fork, spawn_session, spawn_with,
    write_mcp_config,
};
pub use mapper::ClaudeMapper;
pub use tools::{mcp_parts, todo_plan, tool_class, tool_spec};

/// The MCP server name and our tool, as Claude sees them.
pub const MCP_SERVER: &str = "g7";
pub const PERMISSION_TOOL: &str = "mcp__g7__approve";

/// The only control requests the host ever sends Claude (§Q0.2): Stop, and
/// the catalog probe's question. Nothing that changes a setting.
pub const CONTROL_SUBTYPES: [&str; 2] = ["interrupt", "initialize"];

/// Messages written and not yet taken in, remembered at most.
const MAX_PENDING: usize = 32;

/// The notice when Claude compacted the conversation.
pub const COMPACTED: &str = "Compacted the conversation.";

/// The stdin line for a user message of text alone.
pub fn user_line(text: &str) -> String {
    json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}})
        .to_string()
}

/// The stdin line for a message (§Q4.5): its images, as the host built
/// them (`image` content blocks), before the text.
pub fn input_line(input: &UserInput) -> String {
    let mut content: Vec<Value> = input.images.clone();
    content.push(json!({"type": "text", "text": input.text}));
    json!({"type": "user", "message": {"role": "user", "content": content}}).to_string()
}

/// The stdin line for an interrupt.
pub fn interrupt_line(request_id: &str) -> String {
    json!({"type": "control_request", "request_id": request_id, "request": {"subtype": "interrupt"}})
        .to_string()
}

/// The stdin line that asks Claude for its models and commands (the
/// catalog probe, §Q4.1).
pub fn initialize_line(request_id: &str) -> String {
    json!({"type": "control_request", "request_id": request_id, "request": {"subtype": "initialize"}})
        .to_string()
}

/// Our reply to a control request the CLI sent us, and whether it was an
/// MCP server asking for input (elicitation), which phase 2 declines with
/// a notice (§Q4.4). Anything else is refused, so no turn waits on it.
/// [unverified: the CLI's request and response shapes for these.]
pub fn cli_request_reply(line: &Value) -> Option<(String, bool)> {
    let id = line.get("request_id").and_then(Value::as_str)?;
    let subtype = line.pointer("/request/subtype").and_then(Value::as_str).unwrap_or_default();
    let elicitation = subtype.contains("elicitation");
    let response = if elicitation {
        json!({"subtype": "success", "request_id": id, "response": {"action": "decline"}})
    } else {
        json!({"subtype": "error", "request_id": id, "error": "Not supported"})
    };
    Some((json!({"type": "control_response", "response": response}).to_string(), elicitation))
}

/// Signs that the CLI refused the login (compliance §4).
const LOGIN_MARKERS: &[&str] = &[
    "authentication_failed",
    "oauth_org_not_allowed",
    "account_on_hold",
    "billing_error",
    "please run /login",
    "not logged in",
    "invalid api key",
    "only authorized for use with claude code",
    "oauth token has expired",
    "oauth token revoked",
];

/// `resets_ms=` text for a reset time in seconds or milliseconds.
pub fn usage_limit_message(resets: Option<u64>) -> String {
    match resets {
        Some(t) => {
            let ms = if t < 100_000_000_000 { t.saturating_mul(1000) } else { t };
            format!("Usage limit reached|resets_ms={ms}")
        }
        None => "Usage limit reached".to_owned(),
    }
}

/// The user's MCP servers in a `system/init` line, ours left out: how many
/// are connected, how many need a sign-in, and their names.
pub fn mcp_of(init: &Value) -> Option<(u16, u16, Vec<String>)> {
    let servers = init.get("mcp_servers")?.as_array()?;
    let mut connected = 0u16;
    let mut need_login = 0u16;
    let mut names = Vec::new();
    for server in servers {
        let Some(name) = server.get("name").and_then(Value::as_str) else { continue };
        if name == MCP_SERVER {
            continue;
        }
        match server.get("status").and_then(Value::as_str) {
            Some("connected") => connected = connected.saturating_add(1),
            Some("needs-auth") => need_login = need_login.saturating_add(1),
            _ => {}
        }
        let name = api::clean_cut(name.trim(), api::MAX_MCP_NAME).0;
        if !name.is_empty() && names.len() < api::MAX_MCP_NAMES && !names.contains(&name) {
            names.push(name);
        }
    }
    Some((connected, need_login, names))
}

/// The keys of `system/init` the host uses (the folder's commands and the
/// mode and model Claude runs with); its paths, tools and the rest stay here.
pub fn init_summary(init: &Value) -> Value {
    const KEPT: [&str; 5] =
        ["slash_commands", "terminal_slash_commands", "skills", "permissionMode", "model"];
    let kept: serde_json::Map<String, Value> =
        KEPT.iter().filter_map(|k| init.get(*k).map(|v| ((*k).to_owned(), v.clone()))).collect();
    Value::Object(kept)
}

/// The context a turn's `result` reports (§Q4.8): the last model call's
/// input, cache and output tokens, against the answering model's window.
pub fn context_of(result: &Value, model: Option<&str>) -> Option<(u64, u64)> {
    let last = result.pointer("/usage/iterations")?.as_array()?.last()?;
    let n = |key: &str| last.get(key).and_then(Value::as_u64).unwrap_or(0);
    let used = n("input_tokens")
        .saturating_add(n("cache_read_input_tokens"))
        .saturating_add(n("cache_creation_input_tokens"))
        .saturating_add(n("output_tokens"));
    let usage = result.get("modelUsage")?.as_object()?;
    let window = |v: &Value| v.get("contextWindow").and_then(Value::as_u64);
    // The usage key may carry a suffix (`claude-opus-5-5[1m]`).
    let named = model.and_then(|m| {
        usage.get(m).or_else(|| usage.iter().find(|(k, _)| k.starts_with(&format!("{m}["))).map(|(_, v)| v))
    });
    let max = match named {
        Some(entry) => window(entry)?,
        None => usage.values().filter_map(window).max()?,
    };
    (used > 0 && max > 0).then_some((used, max))
}

/// The Claude side of [`crate::host::agents::run_session`].
#[derive(Debug)]
pub struct ClaudeDriver {
    mapper: ClaudeMapper,
    first: Option<UserInput>,
    interrupts: u64,
    /// The cut copy this process was started from, until Claude has read it.
    cut: Option<CutFile>,
}

impl ClaudeDriver {
    /// A driver whose first message is text alone, in a supervised process.
    pub fn new(cwd: PathBuf, session_id: String, first_text: String) -> Self {
        Self::with_settings(cwd, session_id, &LaunchSettings::new(Mode::Ask), UserInput::text(first_text))
    }

    /// A driver for a process started with `settings`, sending `first`.
    pub fn with_settings(
        cwd: PathBuf,
        session_id: String,
        settings: &LaunchSettings,
        first: UserInput,
    ) -> Self {
        let mut mapper = ClaudeMapper::new(cwd, Some(session_id));
        mapper.set_mode(settings.mode);
        Self { mapper, first: Some(first), interrupts: 0, cut: None }
    }

    /// A driver for a process started with [`spawn_fork`] from `start`: the
    /// copy's id is reported when Claude names it, and the cut file, if
    /// any, is removed then or when the process ends (§U6.2 step 4).
    pub fn forking(cwd: PathBuf, settings: &LaunchSettings, first: UserInput, start: ForkStart) -> Self {
        let mut mapper = ClaudeMapper::new(cwd, None);
        mapper.set_mode(settings.mode);
        mapper.set_forking(&start.from);
        Self { mapper, first: Some(first), interrupts: 0, cut: start.cut }
    }

    /// Writes a message; `steer` when it goes into the running turn.
    fn write(&mut self, input: &UserInput, steer: bool, out: &mut Output) {
        out.stdin.push(input_line(input));
        self.mapper.wrote(&input.id, steer);
    }
}

impl Driver for ClaudeDriver {
    fn start(&mut self, out: &mut Output) {
        if let Some(first) = self.first.take() {
            self.write(&first, false, out);
            self.mapper.turn_started();
        }
    }

    fn on_line(&mut self, line: Value, out: &mut Output) {
        if self.cut.is_some()
            && line.get("type").and_then(Value::as_str) == Some("system")
            && line.get("subtype").and_then(Value::as_str) == Some("init")
        {
            // Claude has loaded the copy and named it: the cut is not needed.
            self.cut = None;
        }
        if line.get("type").and_then(Value::as_str) == Some("control_request") {
            if let Some((reply, elicitation)) = cli_request_reply(&line) {
                out.stdin.push(reply);
                if elicitation {
                    out.steps.push(Step::Notice(crate::host::questions::MCP_DECLINED.to_owned()));
                }
            }
            return;
        }
        for step in self.mapper.feed(&line) {
            if matches!(&step, Step::TurnEnded(end) if end.error.as_ref().is_some_and(|e| e.code == code::BRIDGE_FAILED))
            {
                out.close = true;
            }
            out.steps.push(step);
        }
    }

    fn on_cmd(&mut self, cmd: SessionCmd, out: &mut Output) {
        match cmd {
            SessionCmd::Send(input) => {
                self.write(&input, false, out);
                self.mapper.turn_started();
            }
            SessionCmd::Steer(input) => {
                // Written now: Claude takes it in at its next step (§Q4.5).
                // With no turn running it starts one.
                let running = self.mapper.turn_running();
                self.write(&input, true, out);
                if !running {
                    self.mapper.turn_started();
                    out.steps.push(Step::TurnStarted);
                }
            }
            SessionCmd::Interrupt => {
                if self.mapper.turn_running() {
                    self.interrupts += 1;
                    out.stdin.push(interrupt_line(&format!("g7-int-{}", self.interrupts)));
                    self.mapper.interrupt_sent();
                }
            }
            SessionCmd::Close | SessionCmd::Kill => {}
        }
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
        self.cut = None;
        self.mapper.on_exit(code)
    }
}

#[cfg(test)]
pub(crate) mod tests;
