// SPDX-License-Identifier: MPL-2.0
//! Finding and probing the CLIs.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use super::{CLAUDE_MIN_VERSION, MAX_PROBE_OUTPUT, PROBE_COMMAND_TIMEOUT};
use crate::api::{self, AgentId, AgentInfo, AuthKind};
use crate::host::env;

// ---- Finding and probing the CLIs ----

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The CLI's absolute path: `overridden` if given, else `name` on the
/// child's `PATH` (which includes `~/.local/bin`).
pub fn resolve_cli(
    name: &str,
    overridden: Option<&Path>,
    child_env: &[(OsString, OsString)],
) -> Option<PathBuf> {
    if let Some(path) = overridden {
        return (path.is_absolute() && is_executable(path)).then(|| path.to_owned());
    }
    let path = env::lookup(child_env, "PATH")?;
    std::env::split_paths(path).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|p| is_executable(p))
}

/// Runs a short command and returns its exit success and stdout.
async fn run_capture(
    bin: &Path,
    args: &[&str],
    child_env: &[(OsString, OsString)],
    timeout: Duration,
) -> Option<(bool, String)> {
    let mut child = Command::new(bin)
        .args(args)
        .env_clear()
        .envs(child_env.iter().map(|(k, v)| (k, v)))
        .current_dir(home_dir(child_env).unwrap_or_else(|| PathBuf::from("/")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let work = async {
        let mut out = Vec::new();
        (&mut stdout).take(MAX_PROBE_OUTPUT).read_to_end(&mut out).await.ok()?;
        let status = child.wait().await.ok()?;
        Some((status.success(), String::from_utf8_lossy(&out).into_owned()))
    };
    tokio::time::timeout(timeout, work).await.ok().flatten()
}

fn home_dir(child_env: &[(OsString, OsString)]) -> Option<PathBuf> {
    env::lookup(child_env, "HOME").map(PathBuf::from).filter(|p| p.is_absolute())
}

/// `"2.1.310 (Claude Code)"` → `[2, 1, 310]`.
pub fn parse_version(text: &str) -> Option<[u32; 3]> {
    let token = text.split_whitespace().find(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let mut parts = token.split(['.', '-', '+']).map(|p| p.parse::<u32>().ok());
    Some([parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)])
}

pub(super) fn version_text(text: &str) -> Option<String> {
    let token = text.split_whitespace().find(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    Some(api::clean_cut(token, api::MAX_VERSION).0)
}

fn plan_text(plan: Option<&str>) -> Option<String> {
    plan.filter(|p| !p.is_empty()).map(|p| api::clean_cut(p, api::MAX_PLAN).0)
}

/// What `claude auth status` says, reduced to what we keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeAuth {
    pub signed_in: bool,
    pub auth: Option<AuthKind>,
    pub plan: Option<String>,
}

/// Reads `claude auth status`. Nothing else in it (email, org) is kept.
pub fn parse_claude_auth(success: bool, stdout: &str) -> ClaudeAuth {
    let signed_out = ClaudeAuth { signed_in: false, auth: None, plan: None };
    if !success {
        return signed_out;
    }
    let Ok(value) = serde_json::from_str::<Value>(stdout.trim()) else { return signed_out };
    if value.get("loggedIn").and_then(Value::as_bool) != Some(true) {
        return signed_out;
    }
    let auth = if value.get("authMethod").and_then(Value::as_str) == Some("claude.ai") {
        AuthKind::Subscription
    } else if value.get("apiProvider").and_then(Value::as_str) == Some("firstParty") {
        AuthKind::ApiKey
    } else {
        AuthKind::Other
    };
    ClaudeAuth {
        signed_in: true,
        auth: Some(auth),
        plan: plan_text(value.get("subscriptionType").and_then(Value::as_str)),
    }
}

/// The plan's own name from `claude auth status --text`: the "Login method: Claude Ultra account"
/// line gives "Ultra". The JSON only has `subscriptionType` ("max" for several plans). Every other
/// line (email, organization) is ignored.
pub fn claude_plan_label(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find_map(|l| l.strip_prefix("Login method:"))?;
    let label = line.trim().strip_suffix(" account")?.trim();
    let label = label.strip_prefix("Claude ").unwrap_or(label).trim();
    plan_text(Some(label))
}

/// What Codex `account/read` says, reduced to what we keep.
pub fn parse_codex_account(result: &Value) -> ClaudeAuth {
    let account = result.get("account").filter(|a| !a.is_null());
    let signed_in =
        account.is_some() || result.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(false);
    let auth = account.map(|a| match a.get("type").and_then(Value::as_str) {
        Some("chatgpt") => AuthKind::Subscription,
        Some("apiKey") => AuthKind::ApiKey,
        _ => AuthKind::Other,
    });
    let plan = account.and_then(|a| plan_text(a.get("planType").and_then(Value::as_str)));
    ClaudeAuth { signed_in, auth, plan }
}

/// A probe's result: what to show, and the binary to run.
#[derive(Debug, Clone)]
pub struct Probe {
    pub info: AgentInfo,
    pub bin: Option<PathBuf>,
    /// The slash commands or skills the CLI reported (§Q4.7), unfiltered.
    pub commands: Vec<api::Command>,
}

impl Probe {
    /// An agent that isn't installed.
    pub fn missing(id: AgentId) -> Self {
        Self { info: AgentInfo::missing(id), bin: None, commands: Vec::new() }
    }
}

/// Probes Claude: `--version`, then `auth status`.
pub async fn probe_claude(overridden: Option<&Path>, host_env: &[(OsString, OsString)]) -> Probe {
    let child_env = env::child_env(AgentId::Claude, host_env.iter().cloned());
    let mut info = AgentInfo::missing(AgentId::Claude);
    let Some(bin) = resolve_cli("claude", overridden, &child_env) else {
        return Probe { info, bin: None, commands: Vec::new() };
    };
    let Some((true, version)) = run_capture(&bin, &["--version"], &child_env, PROBE_COMMAND_TIMEOUT).await
    else {
        return Probe { info, bin: None, commands: Vec::new() };
    };
    info.installed = true;
    info.version = version_text(&version);
    if parse_version(&version).is_some_and(|v| v < CLAUDE_MIN_VERSION) {
        info.problem = Some("Update Claude Code".into());
        return Probe { info, bin: Some(bin), commands: Vec::new() };
    }
    let status = run_capture(&bin, &["auth", "status"], &child_env, PROBE_COMMAND_TIMEOUT).await;
    let auth = status.map_or(ClaudeAuth { signed_in: false, auth: None, plan: None }, |(ok, out)| {
        parse_claude_auth(ok, &out)
    });
    info.signed_in = auth.signed_in;
    info.auth = auth.auth;
    info.plan = auth.plan;
    if auth.auth == Some(AuthKind::Subscription)
        && let Some((true, text)) =
            run_capture(&bin, &["auth", "status", "--text"], &child_env, PROBE_COMMAND_TIMEOUT).await
        && let Some(label) = claude_plan_label(&text)
    {
        info.plan = Some(label);
    }
    if env::lookup(&child_env, "ANTHROPIC_API_KEY").is_some_and(|k| !k.is_empty()) {
        // `claude -p` bills the key when it is set.
        info.signed_in = true;
        info.auth = Some(AuthKind::ApiKey);
        info.plan = None;
    }
    info.can = crate::host::catalog::can(AgentId::Claude, true);
    with_fork(AgentId::Claude, Probe { info, bin: Some(bin), commands: Vec::new() })
}

/// `probe` with the fork abilities its CLI gives (§U6.2).
fn with_fork(agent: AgentId, mut probe: Probe) -> Probe {
    let more = crate::host::fork::can(agent, &probe);
    for can in more {
        if !probe.info.can.contains(can) {
            probe.info.can.push(*can);
        }
    }
    probe
}

/// Probes Codex: `--version`, then one app-server conversation for the
/// account, the models and the usage windows (§Q4.1). The windows come back
/// beside the probe: they are kept with the other agents' limits.
pub async fn probe_codex(
    overridden: Option<&Path>,
    host_env: &[(OsString, OsString)],
) -> (Probe, Option<Vec<api::Limit>>) {
    let child_env = env::child_env(AgentId::Codex, host_env.iter().cloned());
    let mut info = AgentInfo::missing(AgentId::Codex);
    let Some(bin) = resolve_cli("codex", overridden, &child_env) else {
        return (Probe { info, bin: None, commands: Vec::new() }, None);
    };
    let Some((true, version)) = run_capture(&bin, &["--version"], &child_env, PROBE_COMMAND_TIMEOUT).await
    else {
        return (Probe { info, bin: None, commands: Vec::new() }, None);
    };
    info.installed = true;
    info.version = version_text(&version);
    let mut limits = None;
    if let Some(probe) = crate::host::catalog::probe_codex(&bin, &child_env).await {
        if let Some(auth) = probe.auth {
            info.signed_in = auth.signed_in;
            info.auth = auth.auth;
            info.plan = auth.plan;
        }
        info.models = probe.models;
        info.can = crate::host::catalog::can(AgentId::Codex, probe.plan_ok);
        limits = Some(probe.limits);
    } else {
        info.can = crate::host::catalog::can(AgentId::Codex, false);
    }
    (with_fork(AgentId::Codex, Probe { info, bin: Some(bin), commands: Vec::new() }), limits)
}
