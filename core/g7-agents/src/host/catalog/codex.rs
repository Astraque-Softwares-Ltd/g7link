// SPDX-License-Identifier: MPL-2.0
//! Codex's models, skills and usage limits.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{
    CODEX_PROBE_TIMEOUT, CODEX_WARN_PCT, MAX_MODEL_PAGES, effort_word, note, percent, seconds_to_ms, str_of,
    valid_model_id,
};
use crate::api::{self, CommandKind, Limit, LimitState, ModelInfo};
use crate::host::agents::{AgentProcess, ClaudeAuth, OutLine, parse_codex_account};

// ---- Codex ----

/// What a Codex probe learned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexProbe {
    /// `account/read`, reduced to what we keep; `None` when it didn't answer.
    pub auth: Option<ClaudeAuth>,
    pub models: Vec<ModelInfo>,
    pub limits: Vec<Limit>,
    /// `initialize` with `experimentalApi` was accepted (plan mode).
    pub plan_ok: bool,
}

/// One of Codex's models, unless it is hidden.
fn codex_model(entry: &Value) -> Option<ModelInfo> {
    if entry.get("hidden").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = str_of(entry, "id").or_else(|| str_of(entry, "model"))?;
    if !valid_model_id(id) {
        return None;
    }
    let efforts = entry
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| str_of(e, "reasoningEffort"))
        .filter_map(effort_word)
        .map(str::to_owned)
        .collect();
    let images = entry
        .get("inputModalities")
        .and_then(Value::as_array)
        .is_none_or(|m| m.iter().any(|m| m.as_str() == Some("image")));
    ModelInfo {
        id: id.to_owned(),
        name: str_of(entry, "displayName").unwrap_or(id).to_owned(),
        note: str_of(entry, "description").map(str::to_owned),
        default: entry.get("isDefault").and_then(Value::as_bool) == Some(true),
        efforts,
        default_effort: str_of(entry, "defaultReasoningEffort").and_then(effort_word).map(str::to_owned),
        images,
        // Set by `add_codex_models` once the order is known.
        short: false,
        // Codex names each model exactly ("GPT-5.5 Codex").
        exact: Some(str_of(entry, "displayName").unwrap_or(id).to_owned()),
        // Codex's "Approve for me" isn't per model.
        auto: false,
    }
    .sanitized()
}

/// The first three models that aren't the default are offered inline, as
/// Claude's aliases are.
pub(super) fn mark_short(models: &mut [ModelInfo]) {
    let mut left = 3;
    for model in models.iter_mut() {
        model.short = !model.default && left > 0;
        if model.short {
            left -= 1;
        }
    }
}

/// Adds the models of one `model/list` page; its `nextCursor`.
pub fn add_codex_models(models: &mut Vec<ModelInfo>, page: &Value) -> Option<String> {
    let mut full = false;
    for entry in page.get("data").and_then(Value::as_array).into_iter().flatten() {
        if models.len() >= api::MAX_MODELS {
            full = true;
            break;
        }
        if let Some(model) = codex_model(entry)
            && !models.iter().any(|m| m.id == model.id)
        {
            models.push(model);
        }
    }
    mark_short(models);
    if full {
        return None;
    }
    str_of(page, "nextCursor").filter(|c| !c.is_empty()).map(str::to_owned)
}

/// Codex's usage windows from a `rateLimits` snapshot (§Q4.8). Only the
/// windows are read; credits, plan and account fields are not.
pub fn codex_limits(snapshot: &Value) -> Vec<Limit> {
    let reached = snapshot.get("rateLimitReachedType").is_some_and(|t| !t.is_null());
    let windows: Vec<(&str, &Value)> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| snapshot.get(key).filter(|w| w.is_object()).map(|w| (key, w)))
        .collect();
    let full = |w: &Value| w.get("usedPercent").and_then(Value::as_f64).is_some_and(|p| p >= 100.0);
    let any_full = windows.iter().any(|(_, w)| full(w));
    windows
        .into_iter()
        .map(|(key, w)| {
            let used_pct = w.get("usedPercent").and_then(Value::as_f64).map(percent);
            let window = match w.get("windowDurationMins").and_then(Value::as_u64) {
                Some(mins) => mins.to_string(),
                None => key.to_owned(),
            };
            let state = if full(w) || (reached && !any_full) {
                LimitState::Reached
            } else if used_pct.is_some_and(|p| p >= CODEX_WARN_PCT) {
                LimitState::Warn
            } else {
                LimitState::Ok
            };
            Limit { window, used_pct, resets_ms: w.get("resetsAt").and_then(seconds_to_ms), state }
        })
        .collect()
}

/// Merges a sparse `account/rateLimits/updated` into what is known.
pub fn merge_limits(known: &mut Vec<Limit>, update: Vec<Limit>) {
    for limit in update {
        match known.iter().position(|l| l.window == limit.window) {
            Some(i) => known[i] = limit,
            None if known.len() < api::MAX_LIMITS => known.push(limit),
            None => {}
        }
    }
}

/// One of Codex's skills: its `commands.list` entry, and the path of its
/// file, which Codex's `{"type": "skill"}` input names. The path stays in
/// the host (never in a client's list, never sent to a phone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexSkill {
    pub command: api::Command,
    pub path: String,
}

/// Codex's enabled skills for a folder from `skills/list` (§Q4.7), with
/// their paths. A skill without a usable name or an absolute path is left out.
pub fn codex_skill_entries_of(result: &Value) -> Vec<CodexSkill> {
    let mut skills_out: Vec<CodexSkill> = Vec::new();
    let skills = result
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("skills").and_then(Value::as_array))
        .flatten();
    for skill in skills {
        if skills_out.len() >= api::MAX_COMMANDS {
            break;
        }
        if skill.get("enabled").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(name) = str_of(skill, "name").map(str::trim) else { continue };
        if name.is_empty()
            || name.len() > api::MAX_COMMAND_NAME
            || name.chars().any(|c| c.is_whitespace() || c.is_control())
            || skills_out.iter().any(|s| s.command.name == name)
        {
            continue;
        }
        let Some(path) = str_of(skill, "path").filter(|p| {
            Path::new(p).is_absolute() && p.len() <= api::MAX_PATH && !p.chars().any(char::is_control)
        }) else {
            continue;
        };
        let text = str_of(skill, "shortDescription")
            .filter(|t| !t.trim().is_empty())
            .or(str_of(skill, "description"));
        skills_out.push(CodexSkill {
            command: api::Command {
                name: name.to_owned(),
                note: note(text, api::MAX_COMMAND_NOTE),
                hint: None,
                kind: CommandKind::Skill,
            },
            path: path.to_owned(),
        });
    }
    skills_out
}

/// [`codex_skill_entries_of`] without the paths: what a client's list shows.
pub fn codex_skills_of(result: &Value) -> Vec<api::Command> {
    codex_skill_entries_of(result).into_iter().map(|s| s.command).collect()
}

/// Codex's own command G7 offers besides its skills.
pub const CODEX_COMPACT: &str = "compact";

/// A short-lived `codex app-server` conversation: requests in order, one at a time.
struct CodexConversation {
    process: AgentProcess,
    lines: mpsc::Receiver<OutLine>,
    next_id: u64,
}

impl CodexConversation {
    fn start(bin: &Path, child_env: &[(OsString, OsString)]) -> Option<Self> {
        let cwd = crate::host::env::lookup(child_env, "HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/"));
        match AgentProcess::spawn(bin, &["app-server".to_owned()], &cwd, child_env) {
            Ok((process, lines)) => Some(Self { process, lines, next_id: 1 }),
            Err(e) => {
                tracing::debug!("couldn't start a Codex probe: {}", e.kind());
                None
            }
        }
    }

    /// Sends a request and waits for its response; server requests are
    /// refused and notifications skipped meanwhile. `Err` with the error
    /// object when Codex refused it; `None` when the process went away.
    async fn call(&mut self, method: &str, params: Value) -> Option<Result<Value, Value>> {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        if !self.process.write_line(&line).await {
            return None;
        }
        while let Some(line) = self.lines.recv().await {
            let OutLine::Line(bytes) = line else { return None };
            let Ok(msg) = serde_json::from_slice::<Value>(&bytes) else { continue };
            let msg_id = msg.get("id").filter(|i| !i.is_null());
            match (msg.get("method").is_some(), msg_id) {
                (true, Some(request)) => {
                    let refusal = json!({"jsonrpc": "2.0", "id": request, "error": {"code": -32601, "message": "not supported"}});
                    self.process.write_line(&refusal.to_string()).await;
                }
                (false, Some(got)) if got.as_u64() == Some(id) => {
                    return Some(match msg.get("error") {
                        Some(error) => Err(error.clone()),
                        None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                    });
                }
                _ => {}
            }
        }
        None
    }

    async fn notify(&mut self, method: &str) {
        self.process.write_line(&json!({"jsonrpc": "2.0", "method": method}).to_string()).await;
    }

    /// `initialize` with `experimentalApi`, else without; whether the first was accepted.
    async fn initialize(&mut self) -> Option<bool> {
        let params = |experimental: bool| {
            crate::host::codex::initialize_request_with(0, experimental)["params"].clone()
        };
        let plan_ok = match self.call("initialize", params(true)).await? {
            Ok(_) => true,
            Err(_) => {
                self.call("initialize", params(false)).await?.ok()?;
                false
            }
        };
        self.notify("initialized").await;
        Some(plan_ok)
    }
}

/// Probes Codex (§Q4.1) on one short-lived app-server: `initialize`,
/// `account/read`, `model/list` (up to five pages), `account/rateLimits/read`.
/// `None` when it didn't get as far as `initialize`.
pub async fn probe_codex(bin: &Path, child_env: &[(OsString, OsString)]) -> Option<CodexProbe> {
    let mut conversation = CodexConversation::start(bin, child_env)?;
    let probe =
        tokio::time::timeout(CODEX_PROBE_TIMEOUT, codex_probe_steps(&mut conversation)).await.ok().flatten();
    conversation.process.finish().await;
    probe
}

async fn codex_probe_steps(c: &mut CodexConversation) -> Option<CodexProbe> {
    let plan_ok = c.initialize().await?;
    let auth = match c.call("account/read", json!({"refreshToken": false})).await {
        Some(Ok(result)) => Some(parse_codex_account(&result)),
        _ => None,
    };
    let mut models = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_MODEL_PAGES {
        let params = match &cursor {
            Some(cursor) => json!({"cursor": cursor}),
            None => json!({}),
        };
        let Some(Ok(page)) = c.call("model/list", params).await else { break };
        cursor = add_codex_models(&mut models, &page);
        if cursor.is_none() {
            break;
        }
    }
    let limits = match c.call("account/rateLimits/read", Value::Null).await {
        Some(Ok(result)) => result.get("rateLimits").map(codex_limits).unwrap_or_default(),
        _ => Vec::new(),
    };
    Some(CodexProbe { auth, models, limits, plan_ok })
}

/// Codex's enabled skills for `folder` (§Q4.7), with their paths, from a
/// short-lived app-server.
pub async fn codex_skill_entries(
    bin: &Path,
    child_env: &[(OsString, OsString)],
    folder: &Path,
) -> Vec<CodexSkill> {
    let Some(mut conversation) = CodexConversation::start(bin, child_env) else { return Vec::new() };
    let folder = folder.to_string_lossy().into_owned();
    let work = async {
        conversation.initialize().await?;
        match conversation.call("skills/list", json!({"cwds": [folder]})).await? {
            Ok(result) => Some(codex_skill_entries_of(&result)),
            Err(_) => None,
        }
    };
    let skills = tokio::time::timeout(CODEX_PROBE_TIMEOUT, work).await.ok().flatten().unwrap_or_default();
    conversation.process.finish().await;
    skills
}

/// [`codex_skill_entries`] without the paths.
pub async fn codex_skills(
    bin: &Path,
    child_env: &[(OsString, OsString)],
    folder: &Path,
) -> Vec<api::Command> {
    codex_skill_entries(bin, child_env, folder).await.into_iter().map(|s| s.command).collect()
}
