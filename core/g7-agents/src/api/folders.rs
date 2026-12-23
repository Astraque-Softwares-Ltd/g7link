// SPDX-License-Identifier: MPL-2.0
//! Folders, places on a disk, and the host's settings.

use serde::{Deserialize, Serialize};

use super::fields::{is_false, lenient_list, yes};
use super::{AgentId, FolderMcp, Mode, Origin, Script, ScriptWanted};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// "f" and 12 lowercase hex digits, issued by the host.
    pub id: String,
    pub label: String,
    /// Absolute. Never leaves the PC.
    pub path: String,
    #[serde(default)]
    pub exists: bool,
    pub added_ms: u64,
    /// When a thread here was last started or last moved, else `added_ms`.
    /// Computed when the list is read; never stored.
    #[serde(default)]
    pub used_ms: u64,
    /// The folder holds a `.git` of its own. Computed when the list is read.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repo: bool,
    /// Threads here load the user's own MCP servers (from their next process).
    #[serde(default = "yes")]
    pub mcp: bool,
    /// The servers each agent last reported here; names only. Never sent to a phone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_seen: Vec<FolderMcp>,
    /// A restore point is kept for each turn here (from the next turn).
    #[serde(default = "yes")]
    pub checkpoints: bool,
    /// "Keep in step with the remote" (phase 4, off): a fetch every few
    /// minutes while a client shows one of its threads.
    #[serde(default, skip_serializing_if = "is_false")]
    pub follow_remote: bool,
    /// The user's own commands for this folder (phase 6), in order, at most
    /// [`MAX_SCRIPTS`]; edited from G7 Link only, never read from the folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<Script>,
    /// "Phones can run these" (off): a phone may start and stop its scripts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub phone_scripts: bool,
    /// The mode each agent last started or ran with here, at most one per
    /// agent, never `plan`: a new thread there starts in it while the agent
    /// still offers it, else in `ask`.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "Vec::is_empty")]
    pub last_modes: Vec<FolderMode>,
}

impl Folder {
    /// The mode `agent` last used here, if any.
    pub fn last_mode(&self, agent: AgentId) -> Option<Mode> {
        self.last_modes.iter().find(|m| m.agent == agent).map(|m| m.mode)
    }

    /// Remembers `mode` for `agent` (never `plan`); whether that changed anything.
    pub fn remember_mode(&mut self, agent: AgentId, mode: Mode) -> bool {
        if !mode.remembered() || self.last_mode(agent) == Some(mode) {
            return false;
        }
        self.last_modes.retain(|m| m.agent != agent);
        self.last_modes.push(FolderMode { agent, mode });
        true
    }
}

/// A folder's remembered mode for one agent ([`Folder::last_modes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMode {
    pub agent: AgentId,
    pub mode: Mode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersListResult {
    pub folders: Vec<Folder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersAddParams {
    /// Absolute: a PC client's choice. Exactly one of `path` and `place`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A place from `places.list` (a phone's choice): never a root itself,
    /// never hidden, never inside G7's own directories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// Who chose it; a phone's add is shown on the PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `places.list`: the roots for an empty `place`, else the folders in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacesListParams {
    #[serde(default)]
    pub place: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
}

/// One folder in a place: its name only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    /// It holds a `.git` of its own.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repo: bool,
    /// It is already one of the agent folders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacesListResult {
    pub place: String,
    pub entries: Vec<Place>,
    /// More folders than this answer holds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderResult {
    pub folder: Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersRemoveParams {
    pub id: String,
}

/// `folders.set`: what is absent is unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersSetParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<bool>,
    /// Only to a host that offers [`cap::UNDO`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoints: Option<bool>,
    /// "Keep in step with the remote". Only to a host that offers [`cap::GIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_remote: Option<bool>,
    /// The folder's whole script list, in order (G7 Link only). Only to a
    /// host that offers [`cap::SCRIPTS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripts: Option<Vec<ScriptWanted>>,
    /// "Phones can run these" (G7 Link only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone_scripts: Option<bool>,
}

/// `settings.set`: what is absent is unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsSetParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_awake: Option<bool>,
    /// Only to a host that offers `cap::PRESENCE`; an older one ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_alarm: Option<bool>,
}

/// Host-wide settings (`settings.get`, `settings.changed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSettings {
    /// Follow sessions started outside G7 (on by default).
    pub follow_sessions: bool,
    /// Keep this PC from sleeping while an agent works (on by default).
    #[serde(default = "yes")]
    pub keep_awake: bool,
    /// Tell me when a limit resets: a PC notification at the CLI's reset
    /// time (on by default; only from a host that offers `cap::PRESENCE`).
    #[serde(default = "yes")]
    pub limit_alarm: bool,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self { follow_sessions: true, keep_awake: true, limit_alarm: true }
    }
}
