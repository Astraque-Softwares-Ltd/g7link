// SPDX-License-Identifier: MPL-2.0
//! The uncommitted diff, a review of the files a phone read, and the commit
//! made from it.

use serde::{Deserialize, Serialize};

use super::{are_distinct_paths, git, is_review_token};
use crate::messages::{
    clean_agent_text, cut_text, fits_word, is_bidi_control, is_relative_path, is_valid_agent_id, known_word,
};

// ---- The uncommitted diff ----

/// Body of `agent.git.patch`: one listed file's uncommitted change. With
/// `review`, the PC counts it read for that review once all of it went.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitPatchRequest {
    pub thread: String,
    /// As the status listed it; the PC looks it up, never passes it on trust.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

/// Never prints the path.
impl std::fmt::Debug for AgentGitPatchRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitPatchRequest")
            .field("thread", &self.thread)
            .field("review", &self.review.is_some())
            .finish_non_exhaustive()
    }
}

impl AgentGitPatchRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && is_relative_path(&self.path)
            && self.review.as_deref().is_none_or(is_review_token)
    }
}

/// Body of the `agent.git.patch` answer (paged): the file's whole patch, at
/// most [`git::MAX_PATCH_BYTES`], its parts each carrying a piece of
/// `patch` in order; an untracked folder has no patch but the first names
/// inside it (in the first part).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitPatch {
    #[serde(default)]
    pub patch: String,
    /// The patch was cut: this file can't be committed from a phone.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub binary: bool,
    /// An untracked folder: the first names inside, relative to the thread's folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// An untracked folder: names past `names`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_names: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Never prints the patch or a name.
impl std::fmt::Debug for AgentGitPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitPatch")
            .field("bytes", &self.patch.len())
            .field("truncated", &self.truncated)
            .field("binary", &self.binary)
            .field("names", &self.names.len())
            .field("more_names", &self.more_names)
            .finish()
    }
}

impl AgentGitPatch {
    pub fn is_valid(&self) -> bool {
        self.patch.len() <= git::MAX_PATCH_BYTES
            && !self
                .patch
                .chars()
                .any(|c| is_bidi_control(c) || (c.is_control() && !matches!(c, '\n' | '\t')))
            && self.names.len() <= git::MAX_FOLDER_NAMES
            && self.names.iter().all(|n| is_relative_path(n))
    }

    /// Without control characters other than newline and tab and without
    /// bidi controls, cut to [`git::MAX_PATCH_BYTES`] (then `truncated`); a
    /// name out of the folder left out, at most [`git::MAX_FOLDER_NAMES`].
    pub fn sanitized(mut self) -> Self {
        if !self.is_valid() {
            let (patch, cut) = clean_agent_text(&self.patch, true, git::MAX_PATCH_BYTES);
            self.patch = patch;
            self.truncated |= cut;
        }
        let listed = self.names.len();
        self.names.retain(|n| is_relative_path(n));
        self.names.truncate(git::MAX_FOLDER_NAMES);
        let gone = u32::try_from(listed - self.names.len()).unwrap_or(u32::MAX);
        self.more_names = self.more_names.saturating_add(gone);
        self
    }

    /// `patch` in pieces of at most [`super::super::history::PATCH_PIECE_BYTES`],
    /// each ending at a line end when one is in its second half.
    fn pieces(patch: &str) -> Vec<String> {
        let size = super::super::history::PATCH_PIECE_BYTES;
        let mut pieces = Vec::with_capacity(patch.len() / size + 1);
        let mut rest = patch;
        while !rest.is_empty() {
            let mut end = cut_text(rest, size).len();
            if end < rest.len()
                && let Some(line) = rest[..end].rfind('\n').filter(|&at| at + 1 > end / 2)
            {
                end = line + 1;
            }
            if end == 0 {
                end = rest.chars().next().map_or(rest.len(), char::len_utf8);
            }
            pieces.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        pieces
    }
}

impl crate::lanes::Paged for AgentGitPatch {
    type Item = String;

    fn take_items(&mut self) -> Vec<String> {
        let patch = std::mem::take(&mut self.patch);
        Self::pieces(&patch)
    }

    fn set_items(&mut self, items: Vec<String>) {
        self.patch = items.concat();
    }

    /// The flags repeat; the names go in the first part only.
    fn continued(&self, items: Vec<String>) -> Self {
        Self {
            patch: items.concat(),
            truncated: self.truncated,
            binary: self.binary,
            names: Vec::new(),
            more_names: 0,
        }
    }

    fn append(&mut self, more: Self) {
        self.patch.push_str(&more.patch);
        self.truncated |= more.truncated;
        self.binary |= more.binary;
        self.names.extend(more.names);
        self.more_names = self.more_names.max(more.more_names);
    }
}

// ---- Review, then commit ----

/// Body of `agent.git.review`: pins the files a phone is about to read and
/// commit, as they are now.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitReviewRequest {
    pub thread: String,
    /// 1 to [`git::MAX_REVIEW_PATHS`] paths the status listed, none twice.
    pub paths: Vec<String>,
}

/// Never prints a path.
impl std::fmt::Debug for AgentGitReviewRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitReviewRequest")
            .field("thread", &self.thread)
            .field("paths", &self.paths.len())
            .finish()
    }
}

impl AgentGitReviewRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && (1..=git::MAX_REVIEW_PATHS).contains(&self.paths.len())
            && are_distinct_paths(&self.paths)
    }
}

/// One file of a review: whether a phone can read all of it (`why` says
/// why not, one of [`git::unreadable`]).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitReviewFile {
    pub path: String,
    pub readable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Never prints the path.
impl std::fmt::Debug for AgentGitReviewFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitReviewFile")
            .field("readable", &self.readable)
            .field("why", &self.why)
            .finish_non_exhaustive()
    }
}

/// Body of the `agent.git.review` answer (paged): the review's token, which
/// `agent.git.patch` and `agent.git.commit` name, and its files.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitReview {
    pub review: String,
    #[serde(default)]
    pub files: Vec<AgentGitReviewFile>,
}

impl AgentGitReview {
    pub fn is_valid(&self) -> bool {
        is_review_token(&self.review)
            && self.files.len() <= git::MAX_REVIEW_PATHS
            && self.files.iter().all(|f| is_relative_path(&f.path) && fits_word(&f.why))
    }

    /// Files out of the folder left out; a `why` this build doesn't know
    /// still leaves the file unreadable.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_review_token(&self.review) {
            return None;
        }
        self.files.retain(|f| is_relative_path(&f.path));
        self.files.truncate(git::MAX_REVIEW_PATHS);
        for file in &mut self.files {
            if file.readable {
                file.why = None;
            } else {
                known_word(&mut file.why, git::unreadable::ALL);
            }
        }
        Some(self)
    }
}

/// Body of `agent.git.commit`: commits the files of a review this phone
/// read whole, with `message`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGitCommitRequest {
    pub thread: String,
    pub review: String,
    /// 1 to [`git::MAX_MESSAGE_BYTES`] bytes: the subject, a blank line, the body.
    pub message: String,
}

/// Never prints the message.
impl std::fmt::Debug for AgentGitCommitRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitCommitRequest")
            .field("thread", &self.thread)
            .field("review", &self.review)
            .field("bytes", &self.message.len())
            .finish()
    }
}

impl AgentGitCommitRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && is_review_token(&self.review) && is_commit_message(&self.message)
    }
}

/// Whether `message` can be a commit's: 1 to [`git::MAX_MESSAGE_BYTES`]
/// bytes, not blank, no NUL.
pub fn is_commit_message(message: &str) -> bool {
    message.len() <= git::MAX_MESSAGE_BYTES && !message.trim().is_empty() && !message.contains('\0')
}
