// SPDX-License-Identifier: MPL-2.0
//! What each CLI says it offers (§Q4.1): models, effort levels, commands
//! and usage windows, read from the CLI itself and never from a vendor.
//!
//! Claude answers a `control_request` `initialize` on its control channel
//! before any message is sent; only its `models` and `commands` are read,
//! everything else in that answer (the account among it) is skipped by the
//! parser without being kept. Codex lists models with `model/list`.

mod claude;
mod codex;

use std::time::Duration;

use serde_json::Value;

use crate::api::{self, AgentId, AgentInfo, Can, Mode};

pub use claude::{
    ClaudeCatalog, claude_limits, claude_probe_args, initialize_line, parse_claude_answer, probe_claude,
};
pub use codex::{
    CODEX_COMPACT, CodexProbe, CodexSkill, add_codex_models, codex_limits, codex_skill_entries,
    codex_skill_entries_of, codex_skills, codex_skills_of, merge_limits, probe_codex,
};

/// The id of the probe's one control request.
pub const PROBE_REQUEST_ID: &str = "g7-init-1";
/// How long Claude has to answer `initialize`.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a Codex probe may take in all.
const CODEX_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// `model/list` pages followed at most.
const MAX_MODEL_PAGES: usize = 5;
/// A Codex window at or over this share is close to its limit.
const CODEX_WARN_PCT: u8 = 80;
/// The model Claude names for a reply it made itself (a slash command).
pub const SYNTHETIC_MODEL: &str = "<synthetic>";

// ---- Checks on what a client asks for (§Q7) ----

/// A model id that may be passed to a CLI as one argument: 1 to 64 bytes,
/// no whitespace or control character, not starting with `-`.
pub fn valid_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= api::MAX_MODEL_ID
        && !id.starts_with('-')
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The fixed CLI word for an effort level; `None` for anything else, so a
/// client's string is never passed on.
pub fn effort_word(effort: &str) -> Option<&'static str> {
    const WORDS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    WORDS.into_iter().find(|w| *w == effort)
}

/// What an agent can do (§Q4.1). Codex plans only when its probe could turn
/// on the experimental API; Codex has no MCP switch (its `config` override
/// leaves the user's servers loaded: smoke §Q12 #7).
pub fn can(agent: AgentId, plan_ok: bool) -> Vec<Can> {
    match agent {
        AgentId::Claude => {
            vec![Can::Plan, Can::Questions, Can::Steer, Can::Images, Can::McpSwitch, Can::Commands]
        }
        AgentId::Codex => {
            let mut can = vec![Can::Questions, Can::Steer, Can::Images, Can::Commands];
            if plan_ok {
                can.insert(0, Can::Plan);
            }
            can
        }
    }
}

/// The modes an agent offers, in its CLI's own order (plan §2.1): Claude
/// `auto` (only with a model that supports it), `ask`, `accept_edits`,
/// `plan`, `full`; Codex `ask`, `auto`, `full`, `plan`. `plan` only with
/// [`Can::Plan`]. None for an agent that isn't installed.
pub fn modes(info: &AgentInfo) -> Vec<Mode> {
    if !info.installed {
        return Vec::new();
    }
    let plan = info.can(Can::Plan);
    match info.id {
        AgentId::Claude => {
            let auto = info.models.iter().any(|m| m.auto);
            [
                (Mode::Auto, auto),
                (Mode::Ask, true),
                (Mode::AcceptEdits, true),
                (Mode::Plan, plan),
                (Mode::Full, true),
            ]
            .into_iter()
            .filter_map(|(mode, offered)| offered.then_some(mode))
            .collect()
        }
        AgentId::Codex => [(Mode::Ask, true), (Mode::Auto, true), (Mode::Full, true), (Mode::Plan, plan)]
            .into_iter()
            .filter_map(|(mode, offered)| offered.then_some(mode))
            .collect(),
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn note(text: Option<&str>, max: usize) -> Option<String> {
    text.map(|t| api::clean_cut(t.trim(), max).0).filter(|t| !t.is_empty())
}

/// A share as a whole percent, 0 to 100.
fn percent(value: f64) -> u8 {
    if value.is_nan() {
        return 0;
    }
    // In range after the clamp, so the cast is exact.
    value.round().clamp(0.0, 100.0) as u8
}

/// A Unix time in seconds (or already in milliseconds) as milliseconds.
fn seconds_to_ms(value: &Value) -> Option<u64> {
    let t =
        value.as_u64().or_else(|| value.as_f64().filter(|f| *f >= 0.0 && f.is_finite()).map(|f| f as u64))?;
    Some(if t < 100_000_000_000 { t.saturating_mul(1000) } else { t })
}

#[cfg(test)]
mod tests;
