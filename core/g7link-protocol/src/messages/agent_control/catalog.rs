// SPDX-License-Identifier: MPL-2.0
//! The catalog's part: an agent's models and effort, and what is left of its
//! limits.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::line_or_none;
use crate::messages::{agent, clean_line, fits_opt, is_effort, is_model_id};

/// A model an agent's CLI reports on the PC (`AgentCatalogAgent.models`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentModel {
    /// What the CLI takes (`--model <id>`): no white space, not starting with `-`.
    pub id: String,
    pub name: String,
    /// The CLI's description of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The CLI's default.
    #[serde(rename = "default", default, skip_serializing_if = "Not::not")]
    pub is_default: bool,
    /// Its effort levels, as the CLI names them; empty: no effort choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// It takes images.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub images: bool,
    /// A short name that follows the newest model (`opus`): listed first.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub short: bool,
    /// The exact model it stands for ("Opus 5"), when the agent's CLI says:
    /// shown in place of `name`, which for an alias is only "Opus" or
    /// "Default". Absent: show `name`, never a guessed version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<String>,
}

/// Never prints the description.
impl std::fmt::Debug for AgentModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentModel")
            .field("id", &self.id)
            .field("default", &self.is_default)
            .field("efforts", &self.efforts)
            .field("images", &self.images)
            .finish_non_exhaustive()
    }
}

impl AgentModel {
    pub fn is_valid(&self) -> bool {
        is_model_id(&self.id)
            && self.name.len() <= agent::MAX_MODEL_NAME_BYTES
            && fits_opt(&self.note, agent::MAX_MODEL_NOTE_BYTES)
            && self.efforts.len() <= agent::MAX_EFFORTS
            && self.efforts.iter().all(|e| is_effort(e))
            && self.default_effort.as_deref().is_none_or(is_effort)
            && fits_opt(&self.exact, agent::MAX_MODEL_NAME_BYTES)
    }

    /// The model within its limits: its name and note cleaned and cut, its
    /// efforts the well-formed ones; `None` when its id isn't one.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_model_id(&self.id) {
            return None;
        }
        clean_line(&mut self.name, agent::MAX_MODEL_NAME_BYTES);
        if self.name.trim().is_empty() {
            self.name = self.id.clone();
        }
        self.note = line_or_none(self.note, agent::MAX_MODEL_NOTE_BYTES);
        self.exact = line_or_none(self.exact, agent::MAX_MODEL_NAME_BYTES);
        self.efforts.retain(|e| is_effort(e));
        self.efforts.truncate(agent::MAX_EFFORTS);
        if !self.default_effort.as_deref().is_none_or(is_effort) {
            self.default_effort = None;
        }
        Some(self)
    }
}

/// A usage window as the agent's CLI reported it (`AgentCatalogAgent.limits`).
/// Nothing else about the account crosses.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentLimit {
    /// As the CLI names it: `five_hour`, `seven_day`, or minutes (`300`).
    pub window: String,
    /// How much of it is used, 0 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_pct: Option<u8>,
    /// When it resets, Unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets: Option<u64>,
    /// One of [`agent::limit_state`].
    pub state: String,
}

impl AgentLimit {
    pub fn is_valid(&self) -> bool {
        (1..=agent::MAX_LIMIT_WINDOW_BYTES).contains(&self.window.len())
            && !self.state.is_empty()
            && self.state.len() <= agent::MAX_WORD_BYTES
    }

    /// The window within its limits: its name cleaned and cut, `used_pct`
    /// at most 100, a state this build doesn't know as `ok`; `None` without
    /// a name.
    pub fn sanitized(mut self) -> Option<Self> {
        clean_line(&mut self.window, agent::MAX_LIMIT_WINDOW_BYTES);
        if self.window.trim().is_empty() {
            return None;
        }
        self.used_pct = self.used_pct.map(|p| p.min(100));
        if !agent::limit_state::ALL.contains(&self.state.as_str()) {
            self.state = agent::limit_state::OK.to_owned();
        }
        Some(self)
    }
}
