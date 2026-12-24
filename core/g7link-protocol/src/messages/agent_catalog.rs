// SPDX-License-Identifier: MPL-2.0
//! Agents: the catalog of agents and folders.

use serde::{Deserialize, Serialize};

use super::agent_text::{clean_line, is_agent_word, is_effort, is_model_id, is_valid_agent_id};
use super::phone_storage::is_zero_u64;
use super::{AgentLimit, AgentModel, AgentScript, agent, agent_scripts, is_branch_name};

/// One agent in an [`AgentCatalog`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCatalogAgent {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub signed_in: bool,
    /// The command that signs it in, run on the PC (`claude auth login`).
    pub login_hint: String,
    /// How it's signed in: `subscription`, `api_key` or `other`. Nothing
    /// else about the account ever crosses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    /// The models its CLI reports on the PC, at most [`agent::MAX_MODELS`];
    /// empty until it has said (offer "Default" and a typed model then).
    /// [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<AgentModel>,
    /// What it can do: words of [`agent::can`]. [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub can: Vec<String>,
    /// Its usage windows as its CLI last reported them. [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<AgentLimit>,
    /// The modes a thread of it may use, words of [`agent::mode`] in its
    /// CLI's own order, at most [`agent::MAX_MODES`]; a phone may choose any
    /// of them. A word the phone doesn't know is shown as is. Empty: none
    /// may be chosen (the PC hasn't probed it). [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<String>,
}

impl std::fmt::Debug for AgentCatalogAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCatalogAgent")
            .field("id", &self.id)
            .field("installed", &self.installed)
            .field("signed_in", &self.signed_in)
            .field("models", &self.models.len())
            .field("can", &self.can)
            .field("limits", &self.limits)
            .field("modes", &self.modes)
            .finish_non_exhaustive()
    }
}

impl AgentCatalogAgent {
    pub(super) fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && self.name.len() <= agent::MAX_LABEL_BYTES
            && self.login_hint.len() <= agent::MAX_LABEL_BYTES
            && self.auth.as_deref().is_none_or(is_agent_word)
            && self.models.len() <= agent::MAX_MODELS
            && self.models.iter().all(AgentModel::is_valid)
            && self.can.len() <= agent::MAX_CAN
            && self.can.iter().all(|c| c.len() <= agent::MAX_WORD_BYTES)
            && self.limits.len() <= agent::MAX_LIMITS
            && self.limits.iter().all(AgentLimit::is_valid)
            && self.modes.len() <= agent::MAX_MODES
            && self.modes.iter().all(|m| is_agent_word(m))
    }

    pub(super) fn clean(&mut self) {
        clean_line(&mut self.name, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.login_hint, agent::MAX_LABEL_BYTES);
        if !self.auth.as_deref().is_none_or(is_agent_word) {
            self.auth = None;
        }
        self.models =
            std::mem::take(&mut self.models).into_iter().filter_map(AgentModel::sanitized).collect();
        self.models.truncate(agent::MAX_MODELS);
        let mut seen = Vec::new();
        self.can.retain(|c| {
            let keep = agent::can::ALL.contains(&c.as_str()) && !seen.contains(c);
            if keep {
                seen.push(c.clone());
            }
            keep
        });
        self.limits =
            std::mem::take(&mut self.limits).into_iter().filter_map(AgentLimit::sanitized).collect();
        self.limits.truncate(agent::MAX_LIMITS);
        let mut modes: Vec<String> = Vec::new();
        for word in std::mem::take(&mut self.modes) {
            let word = agent::mode::canonical(&word);
            if is_agent_word(word) && !modes.iter().any(|m| m == word) {
                modes.push(word.to_owned());
            }
        }
        modes.truncate(agent::MAX_MODES);
        self.modes = modes;
    }

    /// The agent as a phone without [`agent::CONTROL`] takes it: no models,
    /// `can`, limits or modes.
    pub fn for_legacy(mut self) -> Self {
        self.models = Vec::new();
        self.can = Vec::new();
        self.limits = Vec::new();
        self.modes = Vec::new();
        self
    }

    /// Whether it can do `what` (one of [`agent::can`]).
    pub fn can(&self, what: &str) -> bool {
        self.can.iter().any(|c| c == what)
    }

    /// Whether a thread of it may use `mode` (one of [`agent::mode`]).
    pub fn offers(&self, mode: &str) -> bool {
        self.modes.iter().any(|m| m == mode)
    }
}

/// One folder in an [`AgentCatalog`]: its id and label, never its path.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCatalogFolder {
    pub id: String,
    pub label: String,
    /// The PC keeps a restore point for each turn in it (§6); false from a
    /// PC that doesn't say.
    #[serde(default)]
    pub checkpoints: bool,
    /// The PC fetches its remote every few minutes while a thread of it is
    /// shown ("Keep in step with the remote", §8). Set on the PC only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_remote: bool,
    // ---- Project scripts (`docs/protocol/agents.md` §12) ----
    /// "Phones can run these": a phone may start and stop its scripts. Set
    /// on the PC only; off unless the PC says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone_scripts: bool,
    /// How many scripts the folder has, at most [`scripts::MAX_SCRIPTS`],
    /// whether or not they're listed.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub script_count: u8,
    /// Its scripts, in order: only with `phone_scripts`, empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<AgentScript>,
    // ---- New thread in any folder (`docs/protocol/agents.md` §15) ----
    /// When a thread there was last started or moved, else when it was
    /// added (Unix ms); 0 from a PC that doesn't say.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub used: u64,
    /// It holds a git repository of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repo: bool,
    /// What its newest thread ran with, its title and branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<AgentFolderLast>,
    // ---- Modes (`docs/protocol/agents.md` §5.1) ----
    /// The mode each agent last started or ran with here, at most one per
    /// agent and [`agent::MAX_AGENTS`], never `plan`: a new thread there
    /// starts in it while the agent still offers it, else in `ask`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<AgentFolderMode>,
}

/// A folder's remembered mode for one agent.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFolderMode {
    pub agent: String,
    /// A word of [`agent::mode`], never `plan`.
    pub mode: String,
}

impl AgentFolderMode {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent) && is_agent_word(&self.mode) && self.mode != agent::mode::PLAN
    }
}

/// A folder's modes within their limits: in today's words, bad ones and
/// `plan` left out, the first one for each agent kept.
fn clean_folder_modes(modes: &mut Vec<AgentFolderMode>) {
    let mut kept: Vec<AgentFolderMode> = Vec::new();
    for mut m in std::mem::take(modes) {
        m.mode = agent::mode::canonical(&m.mode).to_owned();
        if m.is_valid() && !kept.iter().any(|k| k.agent == m.agent) {
            kept.push(m);
        }
    }
    kept.truncate(agent::MAX_AGENTS);
    *modes = kept;
}

/// A folder's newest thread (§15): what it ran with, its title, the branch
/// it was on. The first quick pick for a new thread there, and the folder's
/// card. `model` absent: the agent's default; `effort` absent: the model's.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFolderLast {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Never prints the title.
impl std::fmt::Debug for AgentFolderLast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFolderLast")
            .field("agent", &self.agent)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish_non_exhaustive()
    }
}

impl AgentFolderLast {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent)
            && self.model.as_deref().is_none_or(is_model_id)
            && self.effort.as_deref().is_none_or(is_effort)
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && self.branch.as_deref().is_none_or(is_branch_name)
    }

    /// Within its limits: the title cleaned and cut, a branch that isn't one
    /// dropped; `None` when the agent, model or effort isn't well formed.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.agent)
            || !self.model.as_deref().is_none_or(is_model_id)
            || !self.effort.as_deref().is_none_or(is_effort)
        {
            return None;
        }
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        if !self.branch.as_deref().is_none_or(is_branch_name) {
            self.branch = None;
        }
        Some(self)
    }
}

fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}

/// Never prints a script.
impl std::fmt::Debug for AgentCatalogFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCatalogFolder")
            .field("id", &self.id)
            .field("phone_scripts", &self.phone_scripts)
            .field("script_count", &self.script_count)
            .finish_non_exhaustive()
    }
}

/// Body of `agent.catalog`: what a phone may start on this PC. No agents
/// means the host isn't running.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCatalog {
    #[serde(default)]
    pub agents: Vec<AgentCatalogAgent>,
    #[serde(default)]
    pub folders: Vec<AgentCatalogFolder>,
    /// This phone may push and open pull requests (§8): the PC's
    /// `agent_push` toggle for it. The PC's core sets it for each phone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub push: bool,
    /// This phone adds agent folders without the PC asking first (§15):
    /// the PC's `agent_folders` toggle for it. The PC's core sets it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub add_folders: bool,
}

impl std::fmt::Debug for AgentCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCatalog")
            .field("agents", &self.agents)
            .field("folders", &self.folders.len())
            .field("push", &self.push)
            .field("add_folders", &self.add_folders)
            .finish()
    }
}

impl AgentCatalog {
    pub fn is_valid(&self) -> bool {
        self.agents.len() <= agent::MAX_AGENTS
            && self.agents.iter().all(AgentCatalogAgent::is_valid)
            && self.folders.len() <= agent::MAX_FOLDERS
            && self.folders.iter().all(|f| {
                is_valid_agent_id(&f.id)
                    && f.label.len() <= agent::MAX_LABEL_BYTES
                    && agent_scripts::is_valid_folder_scripts(f)
                    && f.modes.len() <= agent::MAX_AGENTS
                    && f.modes.iter().all(AgentFolderMode::is_valid)
            })
    }

    /// The catalog within its limits: bad entries and extra ones left out,
    /// text cleaned and cut.
    pub fn sanitized(mut self) -> Self {
        self.agents.retain(|a| is_valid_agent_id(&a.id));
        self.agents.truncate(agent::MAX_AGENTS);
        for a in &mut self.agents {
            a.clean();
        }
        self.folders.retain(|f| is_valid_agent_id(&f.id));
        self.folders.truncate(agent::MAX_FOLDERS);
        for f in &mut self.folders {
            clean_line(&mut f.label, agent::MAX_LABEL_BYTES);
            agent_scripts::clean_folder_scripts(f);
            // A bad `last` or mode is dropped, never the folder.
            f.last = f.last.take().and_then(AgentFolderLast::sanitized);
            clean_folder_modes(&mut f.modes);
        }
        self
    }

    /// The catalog as a phone without [`agent::CONTROL`] takes it: the
    /// agents and folders without what §5 added.
    pub fn for_legacy(mut self) -> Self {
        self.agents = self.agents.into_iter().map(AgentCatalogAgent::for_legacy).collect();
        for f in &mut self.folders {
            f.modes = Vec::new();
        }
        self
    }
}
