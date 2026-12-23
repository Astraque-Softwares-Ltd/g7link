// SPDX-License-Identifier: MPL-2.0
//! Drafts: a message being written, kept by the PC and shared with its phones.

use serde::{Deserialize, Serialize};

use super::{images::AgentImage, line_or_none};
use crate::messages::{agent, clean_agent_text, fits_opt, is_valid_agent_id, is_valid_image_ids};

/// Whether `key` names a draft: a thread id, or `new:` and a folder id.
pub fn is_draft_key(key: &str) -> bool {
    key.len() <= agent::MAX_DRAFT_KEY_BYTES
        && match key.strip_prefix(agent::DRAFT_NEW_PREFIX) {
            Some(folder) => is_valid_agent_id(folder),
            None => is_valid_agent_id(key),
        }
}

/// A message being written, kept on the PC so any device can carry on with it.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDraft {
    /// A thread id, or `new:` and a folder id.
    pub key: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
    /// Grows with every change.
    pub rev: u64,
    /// The device that wrote it last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
}

/// Never prints the text.
impl std::fmt::Debug for AgentDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentDraft")
            .field("rev", &self.rev)
            .field("bytes", &self.text.len())
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl AgentDraft {
    pub fn is_valid(&self) -> bool {
        is_draft_key(&self.key)
            && self.text.len() <= agent::MAX_DRAFT_TEXT_BYTES
            && self.images.len() <= agent::MAX_IMAGES
            && self.images.iter().all(AgentImage::is_valid)
            && fits_opt(&self.by_name, agent::MAX_LABEL_BYTES)
    }

    pub fn sanitized(mut self) -> Option<Self> {
        if !is_draft_key(&self.key) {
            return None;
        }
        self.text = clean_agent_text(&self.text, true, agent::MAX_DRAFT_TEXT_BYTES).0;
        self.images = self.images.into_iter().filter_map(AgentImage::sanitized).collect();
        self.images.truncate(agent::MAX_IMAGES);
        self.by_name = line_or_none(self.by_name, agent::MAX_LABEL_BYTES);
        Some(self)
    }
}

/// Body of `agent.draft.get`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDraftRequest {
    pub key: String,
}

impl AgentDraftRequest {
    pub fn is_valid(&self) -> bool {
        is_draft_key(&self.key)
    }
}

/// Body of the `agent.draft.get` reply: the draft, if there is one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDraftReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<AgentDraft>,
}

/// Body of `agent.draft.set`: phone to PC. `rev` is the draft's `rev` as
/// this phone last saw it (0 for a new one).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDraftSet {
    pub key: String,
    #[serde(default)]
    pub text: String,
    /// Image ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    pub rev: u64,
}

/// Never prints the text.
impl std::fmt::Debug for AgentDraftSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentDraftSet")
            .field("rev", &self.rev)
            .field("bytes", &self.text.len())
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl AgentDraftSet {
    pub fn is_valid(&self) -> bool {
        is_draft_key(&self.key)
            && self.text.len() <= agent::MAX_DRAFT_TEXT_BYTES
            && is_valid_image_ids(&self.images)
    }
}

/// Body of the `agent.draft.set` reply: the draft's new `rev`; or, when
/// another device changed it since `rev`, nothing stored and the draft as
/// it is (`conflict`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDraftSaved {
    pub rev: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<AgentDraft>,
}

impl AgentDraftSaved {
    pub fn is_valid(&self) -> bool {
        self.conflict.as_ref().is_none_or(AgentDraft::is_valid)
    }

    pub fn sanitized(mut self) -> Self {
        self.conflict = self.conflict.and_then(AgentDraft::sanitized);
        self
    }
}

/// Body of `agent.draft`: PC to phone, a draft changed on another device
/// (read it with `agent.draft.get`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentDraftChanged {
    pub key: String,
    pub rev: u64,
}

impl AgentDraftChanged {
    pub fn is_valid(&self) -> bool {
        is_draft_key(&self.key)
    }
}
