// SPDX-License-Identifier: MPL-2.0
//! Agents: agents, folders and the catalog.

use g7link_core as core;

use crate::agent_enums::AgentMode;
use crate::{AgentCan, AgentLimit, AgentModel, AgentScript};

/// What this build offers on top of what the app passes: it shows PCs'
/// screens, its agent records carry turns and thinking (`agent.items2`), and
/// it controls agents (`agent.control`: models, plan mode, the queue,
/// questions, images, files, commands, drafts).
pub(crate) fn with_built_in_capabilities(caps: &mut Vec<String>) {
    for cap in [core::MIRROR_VIEW, core::agent::ITEMS2, core::agent::CONTROL] {
        if !caps.iter().any(|c| c == cap) {
            caps.push(cap.into());
        }
    }
}

/// An agent a PC can run. `login_hint` is the command that signs it in, to
/// run on the PC.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub signed_in: bool,
    pub login_hint: String,
    /// How it's signed in: `subscription`, `api_key` ("Using an API key")
    /// or `other`; null when the PC doesn't say. Added after contract §6.3.
    #[uniffi(default = None)]
    pub auth: Option<String>,
    /// The models its CLI reports on the PC; empty until it has said (offer
    /// "Default" and "Other…" then). Added with `agent.control`.
    #[uniffi(default = [])]
    pub models: Vec<AgentModel>,
    /// What it can do. Added with `agent.control`.
    #[uniffi(default = [])]
    pub can: Vec<AgentCan>,
    /// Its usage windows as its CLI last reported them. Added with `agent.control`.
    #[uniffi(default = [])]
    pub limits: Vec<AgentLimit>,
    /// It forks a thread from its latest message ("Fork from here" on the last turn).
    #[uniffi(default = false)]
    pub can_fork: bool,
    /// It forks, rewinds and edits from an earlier message too.
    #[uniffi(default = false)]
    pub can_fork_at: bool,
    /// The modes a thread of it may use, in its CLI's own order; a phone may
    /// choose any of them. A mode this build doesn't know is left out.
    /// Empty: none (an older PC, or the agent wasn't probed).
    #[uniffi(default = [])]
    pub modes: Vec<AgentMode>,
}

impl std::fmt::Debug for AgentInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentInfo")
            .field("id", &self.id)
            .field("installed", &self.installed)
            .field("signed_in", &self.signed_in)
            .finish_non_exhaustive()
    }
}

/// A folder an agent may work in on a PC: its label only, never its path.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentFolder {
    pub id: String,
    pub label: String,
    /// The PC keeps a restore point for each turn in it.
    #[uniffi(default = false)]
    pub checkpoints: bool,
    /// The PC fetches its remote every few minutes while one of its threads
    /// is shown ("Keep in step with the remote", set on the PC).
    #[uniffi(default = false)]
    pub follow_remote: bool,
    /// "Phones can run these", set on the PC: this phone may start and stop
    /// the folder's scripts. Off: "To run this folder's scripts here, turn
    /// on “Phones can run these” for the folder in G7 Link on %1."
    #[uniffi(default = false)]
    pub phone_scripts: bool,
    /// How many scripts the folder has, whether or not they're listed:
    /// offer Scripts in a thread's menu when it isn't 0.
    #[uniffi(default = 0)]
    pub script_count: u8,
    /// Its scripts, in order: only with `phone_scripts`.
    #[uniffi(default = [])]
    pub scripts: Vec<AgentScript>,
    /// When a thread there was last started, else when it was added (Unix
    /// ms); 0 from a PC that doesn't say. Recent folders come first.
    #[uniffi(default = 0)]
    pub used: u64,
    /// It holds a git repository of its own.
    #[uniffi(default = false)]
    pub repo: bool,
    /// What its newest thread ran with, its title and branch: the first
    /// quick pick for a new thread there, and the folder's card.
    #[uniffi(default = None)]
    pub last: Option<AgentFolderLast>,
    /// The mode each agent last used here (never `Plan`), at most one per
    /// agent: a new thread there starts in it while the agent still offers
    /// it, else in `Ask`.
    #[uniffi(default = [])]
    pub modes: Vec<AgentFolderMode>,
}

/// A folder's remembered mode for one agent.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentFolderMode {
    /// The agent's id (`claude`, `codex`).
    pub agent: String,
    pub mode: AgentMode,
}

impl AgentFolderMode {
    /// `None` for a mode this build doesn't know.
    pub(crate) fn from_core(m: core::AgentFolderMode) -> Option<Self> {
        Some(AgentFolderMode { agent: m.agent, mode: AgentMode::from_wire(&m.mode)? })
    }
}

/// A folder's newest thread: the agent, model and effort it ran with (null
/// model: the agent's default; null effort: the model's), its title, and
/// the branch it was on.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentFolderLast {
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub title: String,
    pub branch: Option<String>,
}

impl std::fmt::Debug for AgentFolderLast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFolderLast")
            .field("agent", &self.agent)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish_non_exhaustive()
    }
}

impl From<core::AgentFolderLast> for AgentFolderLast {
    fn from(l: core::AgentFolderLast) -> Self {
        AgentFolderLast { agent: l.agent, model: l.model, effort: l.effort, title: l.title, branch: l.branch }
    }
}

impl From<core::AgentCatalogFolder> for AgentFolder {
    fn from(f: core::AgentCatalogFolder) -> Self {
        AgentFolder {
            id: f.id,
            label: f.label,
            checkpoints: f.checkpoints,
            follow_remote: f.follow_remote,
            phone_scripts: f.phone_scripts,
            script_count: f.script_count,
            scripts: f.scripts.into_iter().map(Into::into).collect(),
            used: f.used,
            repo: f.repo,
            last: f.last.map(Into::into),
            modes: f.modes.into_iter().filter_map(AgentFolderMode::from_core).collect(),
        }
    }
}

impl std::fmt::Debug for AgentFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFolder").field("id", &self.id).finish_non_exhaustive()
    }
}

/// What a PC lets this phone start (`agent.catalog`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentCatalog {
    pub agents: Vec<AgentInfo>,
    pub folders: Vec<AgentFolder>,
    /// The PC takes a denial with the user's words (`agent_answer`'s
    /// `message`): offer "deny and say why" only then. Comes again in
    /// `Event.AgentCatalog` when only this changes.
    #[uniffi(default = false)]
    pub can_say_why: bool,
    /// The PC takes what `agent.control` adds: models and effort, plan
    /// mode, steering and the queue, questions, images, `@` files, `/`
    /// commands and drafts. Without it, offer what 0.1.16 did.
    #[uniffi(default = false)]
    pub can_control: bool,
    /// This phone may push and open pull requests: the PC's "Push and open
    /// pull requests" switch for it. Off: those rows read "Turn on “Push and
    /// open pull requests” for this phone in G7 Link on %1."
    #[uniffi(default = false)]
    pub push: bool,
    /// This phone adds folders without the PC asking first (its "Add
    /// folders without asking" switch there). Off: say "<PC> asks you the
    /// first time" before the user picks a new folder.
    #[uniffi(default = false)]
    pub add_folders: bool,
}

impl AgentCatalog {
    pub(crate) fn from_core(c: core::AgentCatalog, can_say_why: bool, can_control: bool) -> Self {
        AgentCatalog { can_say_why, can_control, ..c.into() }
    }
}

impl From<core::AgentCatalog> for AgentCatalog {
    fn from(c: core::AgentCatalog) -> Self {
        AgentCatalog {
            agents: c
                .agents
                .into_iter()
                .map(|a| AgentInfo {
                    id: a.id,
                    name: a.name,
                    installed: a.installed,
                    signed_in: a.signed_in,
                    login_hint: a.login_hint,
                    auth: a.auth,
                    models: a.models.into_iter().map(Into::into).collect(),
                    can: a.can.iter().filter_map(|c| AgentCan::from_wire(c)).collect(),
                    can_fork: a.can.iter().any(|c| c == core::agent::can::FORK),
                    can_fork_at: a.can.iter().any(|c| c == core::agent::can::FORK_AT),
                    limits: a.limits.into_iter().map(Into::into).collect(),
                    // A mode this build doesn't know can't be chosen from here.
                    modes: a.modes.iter().filter_map(|m| AgentMode::from_wire(m)).collect(),
                })
                .collect(),
            folders: c.folders.into_iter().map(Into::into).collect(),
            can_say_why: false,
            can_control: false,
            push: c.push,
            add_folders: c.add_folders,
        }
    }
}
