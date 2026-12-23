// SPDX-License-Identifier: MPL-2.0
//! Images of a message: what a thread says of one, and the streams that carry
//! them.

use serde::{Deserialize, Serialize};

use crate::messages::{agent, clean_agent_text, cut_text_front, folder_name, is_agent_image_id};

/// An image of a message, a queued message or a draft. The bytes stay on
/// the PC; a phone fetches a thumbnail with `agent.image.thumb`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImage {
    /// 32 lowercase hex digits.
    pub id: String,
    /// A file name, never a path.
    pub name: String,
    /// Its size as the agent gets it.
    pub bytes: u32,
    pub w: u16,
    pub h: u16,
}

/// Never prints the name.
impl std::fmt::Debug for AgentImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentImage")
            .field("bytes", &self.bytes)
            .field("w", &self.w)
            .field("h", &self.h)
            .finish_non_exhaustive()
    }
}

/// `name` as an image's name: one line, its last path component, at most
/// [`agent::MAX_IMAGE_NAME_BYTES`] keeping its end (the extension).
pub fn clean_image_name(name: &str) -> String {
    let clean = clean_agent_text(name, false, name.len()).0;
    let last = folder_name(&clean);
    cut_text_front(last, agent::MAX_IMAGE_NAME_BYTES).0.to_owned()
}

impl AgentImage {
    pub fn is_valid(&self) -> bool {
        is_agent_image_id(&self.id) && self.name.len() <= agent::MAX_IMAGE_NAME_BYTES
    }

    /// The image with its name a file name; `None` when its id isn't one.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_agent_image_id(&self.id) {
            return None;
        }
        self.name = clean_image_name(&self.name);
        Some(self)
    }
}

/// Body of `agent.image.meta`, first on an `agent/image` stream: what
/// follows (§5.3).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImageMeta {
    /// The picture's file name on the phone (the PC keeps its last component).
    pub name: String,
    /// The bytes that follow, 1 to [`agent::MAX_IMAGE_BYTES`].
    pub bytes: u64,
}

impl std::fmt::Debug for AgentImageMeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentImageMeta").field("bytes", &self.bytes).finish_non_exhaustive()
    }
}

impl AgentImageMeta {
    pub fn is_valid(&self) -> bool {
        self.name.len() <= agent::MAX_IMAGE_NAME_BYTES
            && (1..=agent::MAX_IMAGE_BYTES as u64).contains(&self.bytes)
    }
}

/// Body of `agent.image.thumb`, first on an `agent/thumb` stream.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImageThumb {
    pub id: String,
    /// Its longest side, [`agent::MIN_THUMB_PX`] to [`agent::MAX_THUMB_PX`];
    /// default [`agent::THUMB_DEFAULT_PX`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
}

impl AgentImageThumb {
    pub fn is_valid(&self) -> bool {
        is_agent_image_id(&self.id)
            && self.max.is_none_or(|m| (agent::MIN_THUMB_PX..=agent::MAX_THUMB_PX).contains(&m))
    }

    pub fn max(&self) -> u32 {
        self.max.unwrap_or(agent::THUMB_DEFAULT_PX).clamp(agent::MIN_THUMB_PX, agent::MAX_THUMB_PX)
    }
}

/// Body of `agent.image.thumb.meta`: how many bytes of JPEG follow.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentImageThumbMeta {
    pub length: u64,
}

impl AgentImageThumbMeta {
    pub fn is_valid(&self) -> bool {
        (1..=agent::MAX_THUMB_BYTES as u64).contains(&self.length)
    }
}
