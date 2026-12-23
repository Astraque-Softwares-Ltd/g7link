// SPDX-License-Identifier: MPL-2.0
//! A pull request's detail and diff (§13): its files, its comments, and the
//! parts it goes in.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{
    git, is_https_url, is_one_line, pr,
    pull_request::{AgentGhState, AgentPrInfo},
};
use crate::messages::{
    clean_agent_text, clean_line, fits_word, is_agent_word, is_bidi_control, is_relative_path,
    is_valid_agent_id, known_word,
};

/// Whether `repo` names a repository as `gh --repo` takes it: `owner/name`,
/// or `host/owner/name`; each part 1 to 100 of `[A-Za-z0-9._-]`, not
/// starting with `-` or `.`; at most [`git::MAX_REPO_BYTES`] in all.
pub fn is_pr_repo(repo: &str) -> bool {
    let parts: Vec<&str> = repo.split('/').collect();
    repo.len() <= git::MAX_REPO_BYTES
        && (2..=3).contains(&parts.len())
        && parts.iter().all(|part| {
            (1..=pr::MAX_REPO_PART_BYTES).contains(&part.len())
                && !part.starts_with(['-', '.'])
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

/// Body of `agent.pr.detail`: the thread's branch's pull request (`thread`),
/// or one `agent.pr.list` listed (`repo` and `number`); `refresh` reads it
/// from GitHub now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrDetailRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub refresh: bool,
}

impl AgentPrDetailRequest {
    /// A thread, or a repository and a number (both, the number not 0), or
    /// all three.
    pub fn is_valid(&self) -> bool {
        self.thread.as_deref().is_none_or(is_valid_agent_id)
            && match (&self.repo, self.number) {
                (Some(repo), Some(number)) => is_pr_repo(repo) && number >= 1,
                (None, None) => self.thread.is_some(),
                _ => false,
            }
    }
}

/// A file a pull request changes.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrFile {
    /// Relative to the repository.
    pub path: String,
    /// One of [`pr::change`]; one this build doesn't know reads as `changed`.
    pub change: String,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
}

/// Never prints the path.
impl std::fmt::Debug for AgentPrFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrFile")
            .field("change", &self.change)
            .field("adds", &self.adds)
            .field("dels", &self.dels)
            .finish_non_exhaustive()
    }
}

impl AgentPrFile {
    fn is_valid(&self) -> bool {
        is_relative_path(&self.path) && is_agent_word(&self.change)
    }

    /// Within its limits, or `None` when its path isn't one that stays in
    /// the repository (never cut: a cut path would name another file).
    fn sanitized(mut self) -> Option<Self> {
        if !is_relative_path(&self.path) {
            return None;
        }
        if !pr::change::ALL.contains(&self.change.as_str()) {
            self.change = pr::change::CHANGED.to_owned();
        }
        Some(self)
    }
}

/// A comment on a pull request's conversation, or a review's summary
/// (`review` set). Comments made on lines of code aren't among them.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrComment {
    /// Its author's login.
    pub author: String,
    /// Unix milliseconds.
    #[serde(default)]
    pub at_ms: u64,
    /// Markdown, at most [`pr::MAX_COMMENT_BYTES`].
    #[serde(default)]
    pub body: String,
    /// `body` was cut to fit.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub cut: bool,
    /// One of [`pr::verdict`]: a review's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// `https` on a host the GitHub CLI is signed in to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Never prints the author, the body or the link.
impl std::fmt::Debug for AgentPrComment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrComment")
            .field("at_ms", &self.at_ms)
            .field("bytes", &self.body.len())
            .field("cut", &self.cut)
            .field("review", &self.review)
            .finish_non_exhaustive()
    }
}

impl AgentPrComment {
    fn is_valid(&self) -> bool {
        self.author.len() <= pr::MAX_AUTHOR_BYTES
            && is_one_line(&self.author)
            && self.body.len() <= pr::MAX_COMMENT_BYTES
            && is_typed_text(&self.body)
            && fits_word(&self.review)
            && self.url.as_deref().is_none_or(is_https_url)
    }

    fn sanitized(mut self) -> Self {
        clean_line(&mut self.author, pr::MAX_AUTHOR_BYTES);
        let (body, cut) = clean_agent_text(&self.body.replace("\r\n", "\n"), true, pr::MAX_COMMENT_BYTES);
        self.body = body;
        self.cut |= cut;
        known_word(&mut self.review, pr::verdict::ALL);
        self.url = self.url.filter(|u| is_https_url(u));
        self
    }
}

/// Whether `text` holds no control character but newline and tab, and no
/// bidi control.
fn is_typed_text(text: &str) -> bool {
    !text.chars().any(|c| is_bidi_control(c) || (c.is_control() && !matches!(c, '\n' | '\t')))
}

/// Body of the `agent.pr.detail` answer (paged: `files` and `comments` are
/// split across the parts, the rest repeats): a pull request's description,
/// changed files, checks and conversation. GitHub that can't be reached is
/// `why: "network"` with the last detail read, if any.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<AgentPrInfo>,
    pub gh: AgentGhState,
    /// One of [`pr::why`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// `owner/name`, or `host/owner/name`; empty with no pull request.
    #[serde(default)]
    pub repo: String,
    /// Who opened it: "opened by %1".
    #[serde(default)]
    pub author: String,
    /// Its description, Markdown, at most [`pr::MAX_BODY_BYTES`].
    #[serde(default)]
    pub body: String,
    /// `body` was cut to fit: "Shortened to fit."
    #[serde(default, skip_serializing_if = "Not::not")]
    pub body_cut: bool,
    /// Lines added and deleted, and files changed, in all.
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    #[serde(default)]
    pub changed: u32,
    /// At most [`pr::MAX_FILES`]; `files_more` past that.
    #[serde(default)]
    pub files: Vec<AgentPrFile>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub files_more: bool,
    /// Oldest first, the newest [`pr::MAX_COMMENTS`].
    #[serde(default)]
    pub comments: Vec<AgentPrComment>,
    /// Older ones not sent: "%n older comments aren't shown."
    #[serde(default)]
    pub comments_older: u32,
    /// A thread on the PC on that repository and head branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// When the PC read it from GitHub, Unix milliseconds.
    #[serde(default)]
    pub read_ms: u64,
}

/// Never prints the description, an author, a path or a comment.
impl std::fmt::Debug for AgentPrDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrDetail")
            .field("pr", &self.pr)
            .field("why", &self.why)
            .field("bytes", &self.body.len())
            .field("files", &self.files.len())
            .field("files_more", &self.files_more)
            .field("comments", &self.comments.len())
            .field("comments_older", &self.comments_older)
            .field("thread", &self.thread)
            .finish_non_exhaustive()
    }
}

impl AgentPrDetail {
    pub fn is_valid(&self) -> bool {
        self.pr.as_ref().is_none_or(AgentPrInfo::is_valid)
            && self.gh.is_valid()
            && fits_word(&self.why)
            && (self.repo.is_empty() || is_pr_repo(&self.repo))
            && self.author.len() <= pr::MAX_AUTHOR_BYTES
            && is_one_line(&self.author)
            && self.body.len() <= pr::MAX_BODY_BYTES
            && is_typed_text(&self.body)
            && self.files.len() <= pr::MAX_FILES
            && self.files.iter().all(AgentPrFile::is_valid)
            && self.comments.len() <= pr::MAX_COMMENTS
            && self.comments.iter().all(AgentPrComment::is_valid)
            && self.thread.as_deref().is_none_or(is_valid_agent_id)
    }

    /// The detail a phone may have: text cleaned and cut (then flagged),
    /// files out of the repository left out, at most [`pr::MAX_FILES`]
    /// (`files_more` past that), the newest [`pr::MAX_COMMENTS`] comments
    /// (the rest counted in `comments_older`); `None` for a `gh` this build
    /// doesn't know.
    pub fn sanitized(mut self) -> Option<Self> {
        self.gh = self.gh.sanitized()?;
        self.pr = self.pr.and_then(AgentPrInfo::sanitized);
        known_word(&mut self.why, pr::why::ALL);
        if !is_pr_repo(&self.repo) {
            self.repo = String::new();
        }
        clean_line(&mut self.author, pr::MAX_AUTHOR_BYTES);
        let (body, cut) = clean_agent_text(&self.body.replace("\r\n", "\n"), true, pr::MAX_BODY_BYTES);
        self.body = body;
        self.body_cut |= cut;
        self.files = std::mem::take(&mut self.files).into_iter().filter_map(AgentPrFile::sanitized).collect();
        if self.files.len() > pr::MAX_FILES {
            self.files.truncate(pr::MAX_FILES);
            self.files_more = true;
        }
        let older = self.comments.len().saturating_sub(pr::MAX_COMMENTS);
        self.comments.drain(..older);
        self.comments_older = self.comments_older.saturating_add(u32::try_from(older).unwrap_or(u32::MAX));
        self.comments =
            std::mem::take(&mut self.comments).into_iter().map(AgentPrComment::sanitized).collect();
        self.thread = self.thread.filter(|t| is_valid_agent_id(t));
        Some(self)
    }

    fn clone_without_lists(&self) -> Self {
        Self {
            pr: self.pr.clone(),
            gh: self.gh.clone(),
            why: self.why.clone(),
            repo: self.repo.clone(),
            author: self.author.clone(),
            body: String::new(),
            body_cut: self.body_cut,
            adds: self.adds,
            dels: self.dels,
            changed: self.changed,
            files: Vec::new(),
            files_more: self.files_more,
            comments: Vec::new(),
            comments_older: self.comments_older,
            thread: self.thread.clone(),
            read_ms: self.read_ms,
        }
    }
}

/// One piece of an [`AgentPrDetail`]'s parts: a file or a comment.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum AgentPrDetailItem {
    File(AgentPrFile),
    Comment(AgentPrComment),
}

impl crate::lanes::Paged for AgentPrDetail {
    type Item = AgentPrDetailItem;

    /// The files, then the comments.
    fn take_items(&mut self) -> Vec<AgentPrDetailItem> {
        let files = std::mem::take(&mut self.files).into_iter().map(AgentPrDetailItem::File);
        let comments = std::mem::take(&mut self.comments).into_iter().map(AgentPrDetailItem::Comment);
        files.chain(comments).collect()
    }

    fn set_items(&mut self, items: Vec<AgentPrDetailItem>) {
        self.files.clear();
        self.comments.clear();
        for item in items {
            match item {
                AgentPrDetailItem::File(file) => self.files.push(file),
                AgentPrDetailItem::Comment(comment) => self.comments.push(comment),
            }
        }
    }

    /// Everything but the lists and the description repeats; the
    /// description goes in the first part only.
    fn continued(&self, items: Vec<AgentPrDetailItem>) -> Self {
        let mut part = self.clone_without_lists();
        <Self as crate::lanes::Paged>::set_items(&mut part, items);
        part
    }

    fn append(&mut self, more: Self) {
        self.files.extend(more.files);
        self.comments.extend(more.comments);
        self.files_more |= more.files_more;
        self.body_cut |= more.body_cut;
    }
}

/// Body of `agent.pr.diff`: one file's diff in a pull request
/// `agent.pr.detail` listed. The answer is an [`AgentGitPatch`] of at most
/// [`git::MAX_PATCH_BYTES`] (`truncated` past that), in parts.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrDiffRequest {
    pub repo: String,
    pub number: u32,
    /// As the detail listed it; the PC looks it up, never passes it on trust.
    pub path: String,
}

/// Never prints the path.
impl std::fmt::Debug for AgentPrDiffRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrDiffRequest").field("number", &self.number).finish_non_exhaustive()
    }
}

impl AgentPrDiffRequest {
    pub fn is_valid(&self) -> bool {
        is_pr_repo(&self.repo) && self.number >= 1 && is_relative_path(&self.path)
    }
}
