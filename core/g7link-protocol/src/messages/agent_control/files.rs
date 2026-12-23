// SPDX-License-Identifier: MPL-2.0
//! Files to mention in a message, and the agent's slash commands.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{is_whole_line, line_or_none};
use crate::messages::{agent, fits_opt, is_bidi_control, is_valid_agent_id};

/// Body of `agent.files`: phone to PC, files of a folder for `@`. Exactly
/// one of `thread` (its folder) and `folder`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFilesRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// What follows the `@`; empty: the folder's top level and recent files.
    #[serde(default)]
    pub query: String,
    /// Default [`agent::DEFAULT_FILE_HITS`], at most [`agent::MAX_FILE_HITS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Never prints the query.
impl std::fmt::Debug for AgentFilesRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFilesRequest")
            .field("thread", &self.thread)
            .field("folder", &self.folder)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl AgentFilesRequest {
    pub fn is_valid(&self) -> bool {
        let one = match (&self.thread, &self.folder) {
            (Some(id), None) | (None, Some(id)) => is_valid_agent_id(id),
            _ => false,
        };
        one && self.query.len() <= agent::MAX_FILE_QUERY_BYTES
            && !self.query.chars().any(|c| c.is_control() || is_bidi_control(c))
            && self.limit.is_none_or(|l| (1..=agent::MAX_FILE_HITS as u32).contains(&l))
    }

    /// How many hits to ask for.
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(agent::DEFAULT_FILE_HITS).clamp(1, agent::MAX_FILE_HITS as u32)
    }
}

/// A file or directory of a folder, by its path relative to the folder.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFileHit {
    /// Relative to the folder, `/` between components.
    pub path: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub dir: bool,
}

/// Never prints the path.
impl std::fmt::Debug for AgentFileHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFileHit").field("dir", &self.dir).finish_non_exhaustive()
    }
}

/// Whether `path` is relative and stays inside its folder: no leading `/`,
/// `\` or `~`, no drive letter, no `..`, `.` or empty component (a
/// directory may end with `/`), no control or bidi characters.
pub fn is_relative_path(path: &str) -> bool {
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    let bytes = trimmed.as_bytes();
    (1..=agent::MAX_FILE_PATH_BYTES).contains(&path.len())
        && !trimmed.is_empty()
        && !trimmed.starts_with(['/', '\\', '~'])
        && !(bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        && !trimmed.contains('\\')
        && trimmed.split('/').all(|part| !part.is_empty() && part != ".." && part != ".")
        && !path.chars().any(|c| c.is_control() || is_bidi_control(c))
}

impl AgentFileHit {
    pub fn is_valid(&self) -> bool {
        is_relative_path(&self.path)
    }
}

/// Body of the `agent.files` reply.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFiles {
    #[serde(default)]
    pub files: Vec<AgentFileHit>,
    /// There are more than these (or the folder was too large to list whole).
    #[serde(default)]
    pub more: bool,
}

impl AgentFiles {
    pub fn is_valid(&self) -> bool {
        self.files.len() <= agent::MAX_FILE_HITS && self.files.iter().all(AgentFileHit::is_valid)
    }

    /// The hits that stay inside the folder, at most [`agent::MAX_FILE_HITS`]
    /// (`more` set when some were left out for that). A hit is never cut:
    /// one that isn't a relative path is left out.
    pub fn sanitized(mut self) -> Self {
        self.files.retain(AgentFileHit::is_valid);
        if self.files.len() > agent::MAX_FILE_HITS {
            self.files.truncate(agent::MAX_FILE_HITS);
            self.more = true;
        }
        self
    }
}

/// Body of `agent.commands`: phone to PC, the slash commands an agent offers in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCommandsRequest {
    pub agent: String,
    pub folder: String,
}

impl AgentCommandsRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent) && is_valid_agent_id(&self.folder)
    }
}

/// A slash command or skill an agent offers.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCommand {
    /// Without the `/`; one word.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Its arguments, shown after it as placeholder text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// One of [`agent::command_kind`].
    pub kind: String,
}

impl std::fmt::Debug for AgentCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCommand").field("kind", &self.kind).finish_non_exhaustive()
    }
}

fn is_command_name(name: &str) -> bool {
    is_whole_line(name, agent::MAX_COMMAND_NAME_BYTES)
        && !name.starts_with('/')
        && !name.chars().any(char::is_whitespace)
}

impl AgentCommand {
    pub fn is_valid(&self) -> bool {
        is_command_name(&self.name)
            && fits_opt(&self.note, agent::MAX_COMMAND_NOTE_BYTES)
            && fits_opt(&self.hint, agent::MAX_COMMAND_HINT_BYTES)
            && !self.kind.is_empty()
            && self.kind.len() <= agent::MAX_WORD_BYTES
    }

    /// The command within its limits (a leading `/` dropped, a kind this
    /// build doesn't know as `command`); `None` when its name isn't one word.
    pub fn sanitized(mut self) -> Option<Self> {
        if let Some(name) = self.name.strip_prefix('/') {
            self.name = name.to_owned();
        }
        if !is_command_name(&self.name) {
            return None;
        }
        self.note = line_or_none(self.note, agent::MAX_COMMAND_NOTE_BYTES);
        self.hint = line_or_none(self.hint, agent::MAX_COMMAND_HINT_BYTES);
        if !agent::command_kind::ALL.contains(&self.kind.as_str()) {
            self.kind = agent::command_kind::COMMAND.to_owned();
        }
        Some(self)
    }
}

/// Body of the `agent.commands` reply.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCommands {
    #[serde(default)]
    pub commands: Vec<AgentCommand>,
}

impl AgentCommands {
    pub fn is_valid(&self) -> bool {
        self.commands.len() <= agent::MAX_COMMANDS && self.commands.iter().all(AgentCommand::is_valid)
    }

    pub fn sanitized(mut self) -> Self {
        self.commands = self.commands.into_iter().filter_map(AgentCommand::sanitized).collect();
        self.commands.truncate(agent::MAX_COMMANDS);
        self
    }
}
