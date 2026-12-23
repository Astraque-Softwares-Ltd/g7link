// SPDX-License-Identifier: MPL-2.0
//! What G7 sends Codex to start: the handshake, permissions, the thread and its copy.

use std::path::Path;

use serde_json::{Value, json};

use super::items::s;
use crate::api::{self, Mode};
use crate::host::claude::MCP_SERVER;
use crate::host::phone_use;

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
pub(super) fn with_permissions(mut params: Value, mode: Mode) -> Value {
    let p = permissions(mode);
    params["approvalPolicy"] = json!(p.policy);
    params["sandbox"] = json!(p.sandbox);
    params["approvalsReviewer"] = json!(p.reviewer);
    params
}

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
