// SPDX-License-Identifier: MPL-2.0
//! Agents: what an installed CLI offers, its models, usage limits and commands.

use serde::{Deserialize, Serialize};

use super::fields::{is_false, lenient_list, lenient_or_default};
use super::{
    AgentId, AuthKind, Can, CommandKind, LimitState, MAX_EFFORT, MAX_EFFORTS, MAX_MODEL_ID, MAX_MODEL_NAME,
    MAX_MODEL_NOTE, Mode, clean_cut,
};

// ---- Records ----

/// A model an agent's CLI reports (§Q4.1). G7 has no list of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    /// What is passed to the CLI.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The CLI's default.
    #[serde(default)]
    pub default: bool,
    /// The effort levels it takes, as the CLI names them; empty: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// It reads images.
    #[serde(default)]
    pub images: bool,
    /// A short name (Claude's `opus`, `sonnet`): listed first.
    #[serde(default)]
    pub short: bool,
    /// The exact model it stands for ("Opus 5"), when the CLI says: shown in
    /// place of `name`, which for an alias is only "Opus" or "Default".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<String>,
    /// Mode `auto` may run with it (Claude's `supportsAutoMode`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto: bool,
}

impl ModelInfo {
    /// Cleaned, cut and bounded; `None` without an id.
    pub fn sanitized(&self) -> Option<ModelInfo> {
        let id = clean_cut(self.id.trim(), MAX_MODEL_ID).0;
        if id.is_empty() {
            return None;
        }
        let name = match clean_cut(self.name.trim(), MAX_MODEL_NAME).0 {
            name if name.is_empty() => id.clone(),
            name => name,
        };
        let effort = |e: &String| Some(clean_cut(e.trim(), MAX_EFFORT).0).filter(|e| !e.is_empty());
        Some(ModelInfo {
            id,
            name,
            note: self.note.as_ref().map(|n| clean_cut(n.trim(), MAX_MODEL_NOTE).0).filter(|n| !n.is_empty()),
            default: self.default,
            efforts: self.efforts.iter().filter_map(effort).take(MAX_EFFORTS).collect(),
            default_effort: self.default_effort.as_ref().and_then(effort),
            images: self.images,
            short: self.short,
            exact: self
                .exact
                .as_ref()
                .map(|e| clean_cut(e.trim(), MAX_MODEL_NAME).0)
                .filter(|e| !e.is_empty()),
            auto: self.auto,
        })
    }
}

/// One usage window, as the CLI reports it (§Q4.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    /// As the CLI names it: `"five_hour"`, `"seven_day"`, or minutes (`"300"`).
    pub window: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_ms: Option<u64>,
    #[serde(default, deserialize_with = "lenient_or_default")]
    pub state: LimitState,
}

/// What a thread's context holds, after its last model call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextUse {
    pub used: u64,
    pub max: u64,
}

/// The user's MCP servers in a thread, as the CLI reported them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMcp {
    /// The folder's switch when the process started.
    pub on: bool,
    pub connected: u16,
    pub need_login: u16,
    /// Never sent to a phone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// The MCP servers an agent last reported in a folder (kept by the host).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMcp {
    pub agent: AgentId,
    pub names: Vec<String>,
}

/// A slash command or skill an agent has (§Q4.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Placeholder text for its arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub kind: CommandKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: AgentId,
    /// "Claude" or "Codex".
    pub name: String,
    pub installed: bool,
    pub signed_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthKind>,
    /// The plan as the CLI reports it ("max", "plus"). Shown only in G7 Link
    /// desktop Settings; never sent to the phone or the launcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// "claude auth login" or "codex login".
    pub login_hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The models the CLI reports; empty until it has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelInfo>,
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "Vec::is_empty")]
    pub can: Vec<Can>,
    /// Usage windows, as the CLI last reported them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<Limit>,
    /// The modes a thread of it may use, in the CLI's own order (Claude
    /// `auto, ask, accept_edits, plan, full`; Codex `ask, auto, full, plan`);
    /// empty until it was probed.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<Mode>,
}

impl AgentInfo {
    /// An agent that is not installed.
    pub fn missing(id: AgentId) -> Self {
        Self {
            id,
            name: id.display_name().to_owned(),
            installed: false,
            signed_in: false,
            version: None,
            auth: None,
            plan: None,
            login_hint: id.login_hint().to_owned(),
            problem: None,
            models: Vec::new(),
            can: Vec::new(),
            limits: Vec::new(),
            modes: Vec::new(),
        }
    }

    /// Installed and signed in: a thread can start.
    pub fn ready(&self) -> bool {
        self.installed && self.signed_in
    }

    pub fn can(&self, can: Can) -> bool {
        self.can.contains(&can)
    }

    /// A thread of it may use `mode`.
    pub fn offers(&self, mode: Mode) -> bool {
        self.modes.contains(&mode)
    }

    /// The model `id` names in the list.
    pub fn model(&self, id: &str) -> Option<&ModelInfo> {
        self.models.iter().find(|m| m.id == id)
    }

    /// The CLI's default model, when the list says which.
    pub fn default_model(&self) -> Option<&ModelInfo> {
        self.models.iter().find(|m| m.default)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsListParams {
    #[serde(default, skip_serializing_if = "is_false")]
    pub refresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsListResult {
    pub agents: Vec<AgentInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandsListParams {
    pub agent: AgentId,
    pub folder_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandsListResult {
    pub commands: Vec<Command>,
}
