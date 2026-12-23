// SPDX-License-Identifier: MPL-2.0
//! Claude's models, commands and usage limits.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc;

use super::{
    ANSWER_TIMEOUT, PROBE_REQUEST_ID, effort_word, note, percent, seconds_to_ms, str_of, valid_model_id,
};
use crate::api::{self, CommandKind, Limit, LimitState, ModelInfo};
use crate::host::agents::{AgentProcess, OutLine};

// ---- Claude ----

/// What Claude's `initialize` answer gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaudeCatalog {
    pub models: Vec<ModelInfo>,
    /// The CLI's own list, unfiltered (F's `commands.rs` filters it).
    pub commands: Vec<api::Command>,
}

/// A stdout line of the probe, read only as far as the answer we wait for.
#[derive(Deserialize)]
struct ProbeLine {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    response: Option<ProbeResponse>,
}

#[derive(Deserialize)]
struct ProbeResponse {
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    response: Option<InitializeAnswer>,
}

/// Exactly the two fields we read. Every other key of the answer (the
/// account, the pid, …) is skipped by the parser without being parsed into
/// anything.
#[derive(Deserialize)]
struct InitializeAnswer {
    #[serde(default)]
    models: Option<Value>,
    #[serde(default)]
    commands: Option<Value>,
}

/// The control request the probe writes.
pub fn initialize_line() -> String {
    crate::host::claude::initialize_line(PROBE_REQUEST_ID)
}

/// One of Claude's models.
pub(super) fn claude_model(entry: &Value) -> Option<ModelInfo> {
    let id = str_of(entry, "value")?;
    if !valid_model_id(id) {
        return None;
    }
    let efforts = if entry.get("supportsEffort").and_then(Value::as_bool) == Some(true) {
        entry
            .get("supportedEffortLevels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(effort_word)
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    ModelInfo {
        id: id.to_owned(),
        name: str_of(entry, "displayName").unwrap_or(id).to_owned(),
        note: str_of(entry, "description").map(str::to_owned),
        default: id == "default",
        efforts,
        default_effort: None,
        images: true,
        short: !id.chars().any(|c| c.is_ascii_digit()),
        // Filled by `exact_names` once the whole list is read.
        exact: None,
        auto: entry.get("supportsAutoMode").and_then(Value::as_bool) == Some(true),
    }
    .sanitized()
}

/// Each model's exact name (§3.2 of the new-thread contract): an alias's is
/// the display name of the entry its `resolvedModel` names, else a name made
/// from that id; a full id's is its own display name. A description is free
/// text and never read for a version.
pub(super) fn exact_names(models: &mut [ModelInfo], resolved: &[Option<String>]) {
    let names: HashMap<String, String> =
        models.iter().filter(|m| !m.short && !m.default).map(|m| (m.id.clone(), m.name.clone())).collect();
    for (model, resolved) in models.iter_mut().zip(resolved) {
        model.exact = match resolved {
            Some(id) => {
                Some(names.get(id).cloned().unwrap_or_else(|| name_from_id(id).unwrap_or_else(|| id.clone())))
            }
            None if !model.short && !model.default => Some(model.name.clone()),
            None => None,
        };
    }
}

/// "Sonnet 4.6" from `claude-sonnet-4-6` (or `claude-sonnet-4-6-20260101`):
/// lowercase letters, one or two numbers, an optional eight-digit date.
/// `None` for any other shape.
pub(super) fn name_from_id(id: &str) -> Option<String> {
    let mut parts = id.strip_prefix("claude-")?.split('-');
    let family = parts.next().filter(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_lowercase()))?;
    let rest: Vec<&str> = parts.collect();
    let rest = match rest.last() {
        Some(date) if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) => &rest[..rest.len() - 1],
        _ => &rest[..],
    };
    let numbers = (1..=2).contains(&rest.len())
        && rest.iter().all(|n| (1..=2).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()));
    if !numbers {
        return None;
    }
    let mut chars = family.chars();
    let first = chars.next()?.to_ascii_uppercase();
    Some(format!("{first}{} {}", chars.as_str(), rest.join(".")))
}

/// One of Claude's slash commands; `None` without a usable name.
fn claude_command(entry: &Value) -> Option<api::Command> {
    let name = str_of(entry, "name")?.trim().trim_start_matches('/');
    if name.is_empty()
        || name.len() > api::MAX_COMMAND_NAME
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Some(api::Command {
        name: name.to_owned(),
        note: note(str_of(entry, "description"), api::MAX_COMMAND_NOTE),
        hint: note(str_of(entry, "argumentHint"), api::MAX_COMMAND_HINT),
        kind: CommandKind::Command,
    })
}

/// Reads the probe's answer from one stdout line: `Some` when the line is
/// the `control_response` to [`PROBE_REQUEST_ID`] (empty lists when it
/// failed or had an unexpected shape).
pub fn parse_claude_answer(line: &[u8]) -> Option<ClaudeCatalog> {
    let parsed: ProbeLine = serde_json::from_slice(line).ok()?;
    if parsed.kind.as_deref() != Some("control_response") {
        return None;
    }
    let response = parsed.response?;
    if response.request_id.as_deref() != Some(PROBE_REQUEST_ID) {
        return None;
    }
    let Some(answer) = response.response.filter(|_| response.subtype.as_deref() == Some("success")) else {
        return Some(ClaudeCatalog::default());
    };
    let mut models: Vec<ModelInfo> = Vec::new();
    let mut resolved: Vec<Option<String>> = Vec::new();
    let entries = |list: &Option<Value>| list.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
    for entry in entries(&answer.models) {
        if models.len() >= api::MAX_MODELS {
            break;
        }
        if let Some(model) = claude_model(&entry)
            && !models.iter().any(|m| m.id == model.id)
        {
            resolved.push(str_of(&entry, "resolvedModel").filter(|r| valid_model_id(r)).map(str::to_owned));
            models.push(model);
        }
    }
    exact_names(&mut models, &resolved);
    let mut commands: Vec<api::Command> = Vec::new();
    for command in entries(&answer.commands) {
        if commands.len() >= api::MAX_COMMANDS {
            break;
        }
        if let Some(command) = claude_command(&command)
            && !commands.iter().any(|c| c.name == command.name)
        {
            commands.push(command);
        }
    }
    Some(ClaudeCatalog { models, commands })
}

/// The probe's arguments: no session kept, none of the user's MCP servers
/// (an empty config), and nothing that would make a model call.
pub fn claude_probe_args(empty_mcp_config: &Path) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--mcp-config",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    args.push(empty_mcp_config.to_string_lossy().into_owned());
    args
}

/// Asks Claude for its models and commands (§Q4.1): one `initialize`
/// control request and no message, so no model is called. `dir` is the
/// host's own directory: the probe runs there and its empty MCP config is
/// written there for the run. `None` when the CLI didn't answer.
pub async fn probe_claude(
    bin: &Path,
    child_env: &[(OsString, OsString)],
    dir: &Path,
) -> Option<ClaudeCatalog> {
    let config = dir.join(format!("probe-mcp-{}-{:08x}.json", std::process::id(), rand::random::<u32>()));
    write_private(&config, br#"{"mcpServers":{}}"#).ok()?;
    let spawned = AgentProcess::spawn(bin, &claude_probe_args(&config), dir, child_env);
    let catalog = match spawned {
        Ok((mut process, mut lines)) => {
            let catalog = if process.write_line(&initialize_line()).await {
                tokio::time::timeout(ANSWER_TIMEOUT, claude_answer(&mut lines)).await.ok().flatten()
            } else {
                None
            };
            // No `user` line is ever written: closing stdin ends it.
            process.finish().await;
            catalog
        }
        Err(e) => {
            tracing::debug!("couldn't start the Claude probe: {}", e.kind());
            None
        }
    };
    let _ = std::fs::remove_file(&config);
    catalog
}

async fn claude_answer(lines: &mut mpsc::Receiver<OutLine>) -> Option<ClaudeCatalog> {
    while let Some(line) = lines.recv().await {
        match line {
            OutLine::Line(bytes) => {
                if let Some(catalog) = parse_claude_answer(&bytes) {
                    return Some(catalog);
                }
            }
            OutLine::TooLong => return None,
        }
    }
    None
}

/// Writes `bytes` to a new file only this user can read.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::remove_file(path);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Claude's usage windows from a `rate_limit_event`'s `rate_limit_info`
/// (§Q4.8): one per `unifiedWindows` entry, else one from `rateLimitType`.
/// Nothing about overage or the account is read.
pub fn claude_limits(info: &Value) -> Vec<Limit> {
    let top_status = str_of(info, "status");
    let mut limits = Vec::new();
    if let Some(windows) = info.get("unifiedWindows").and_then(Value::as_object) {
        for (name, window) in windows.iter().take(api::MAX_LIMITS) {
            let status = str_of(window, "status").or(top_status);
            let warned = window.get("surpassedThreshold").is_some_and(|t| !t.is_null());
            // Where the window has no utilization of its own, the top level's
            // is for the window `rateLimitType` names.
            let top = (str_of(info, "rateLimitType") == Some(name.as_str())).then_some(info);
            let utilization = window.get("utilization").or_else(|| top.and_then(|t| t.get("utilization")));
            let resets = window.get("resetsAt").or_else(|| top.and_then(|t| t.get("resetsAt")));
            if let Some(limit) = claude_limit(name, utilization, resets, status, warned) {
                limits.push(limit);
            }
        }
    }
    if limits.is_empty()
        && let Some(name) = str_of(info, "rateLimitType")
    {
        let warned = info.get("surpassedThreshold").is_some_and(|t| !t.is_null());
        limits.extend(claude_limit(name, info.get("utilization"), info.get("resetsAt"), top_status, warned));
    }
    limits
}

fn claude_limit(
    window: &str,
    utilization: Option<&Value>,
    resets: Option<&Value>,
    status: Option<&str>,
    warned: bool,
) -> Option<Limit> {
    let window = api::clean_cut(window.trim(), api::MAX_LIMIT_WINDOW).0;
    if window.is_empty() {
        return None;
    }
    let used_pct = utilization.and_then(Value::as_f64).map(|u| percent(u * 100.0));
    let status = status.unwrap_or_default().to_ascii_lowercase();
    let state = if status.contains("rejected") {
        LimitState::Reached
    } else if status.contains("warning") || warned {
        LimitState::Warn
    } else {
        LimitState::Ok
    };
    Some(Limit { window, used_pct, resets_ms: resets.and_then(seconds_to_ms), state })
}
