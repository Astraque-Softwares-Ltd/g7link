// SPDX-License-Identifier: MPL-2.0
//! A branch's pull request, opening one, the lists of them, and what `gh` on
//! the PC can do.

use std::ops::Not;

use serde::{Deserialize, Serialize};

use super::{git, is_branch_name, is_host, is_https_url, is_one_line, pr, status::AgentGitHub};
use crate::messages::{clean_line, fits_word, is_valid_agent_id, known_word};

/// One check of a pull request.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCheck {
    pub name: String,
    /// One of [`pr::check`]; one this build doesn't know reads as `pending`.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Never prints the name or the link.
impl std::fmt::Debug for AgentCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCheck").field("state", &self.state).finish_non_exhaustive()
    }
}

impl AgentCheck {
    fn sanitized(mut self) -> Self {
        clean_line(&mut self.name, pr::MAX_CHECK_NAME_BYTES);
        if !pr::check::ALL.contains(&self.state.as_str()) {
            self.state = pr::check::PENDING.to_owned();
        }
        self.url = self.url.filter(|u| is_https_url(u));
        self
    }
}

/// The branch's pull request.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrInfo {
    pub number: u32,
    pub title: String,
    /// One of [`pr::state`].
    pub state: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub draft: bool,
    /// `https` on a host the GitHub CLI is signed in to; empty otherwise.
    #[serde(default)]
    pub url: String,
    /// The branch it goes into ("into %1"), and its own.
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub head: String,
    /// One of [`pr::review`]; absent: none, or a word not known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// One of [`pr::mergeable`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mergeable: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub blocked: bool,
    /// Unix milliseconds.
    #[serde(default)]
    pub updated_ms: u64,
    /// Failing first, at most [`pr::MAX_CHECKS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<AgentCheck>,
    /// Checks passed, failed and still running; skipped and cancelled ones
    /// are in none of them.
    #[serde(default)]
    pub pass: u32,
    #[serde(default)]
    pub fail: u32,
    #[serde(default)]
    pub pending: u32,
    /// When the PC read it from GitHub, Unix milliseconds ("Read %1").
    #[serde(default)]
    pub read_ms: u64,
}

/// Never prints the title or a link.
impl std::fmt::Debug for AgentPrInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrInfo")
            .field("number", &self.number)
            .field("state", &self.state)
            .field("draft", &self.draft)
            .field("checks", &self.checks.len())
            .field("pass", &self.pass)
            .field("fail", &self.fail)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl AgentPrInfo {
    pub fn is_valid(&self) -> bool {
        self.number >= 1
            && self.title.len() <= pr::MAX_TITLE_BYTES
            && pr::state::ALL.contains(&self.state.as_str())
            && (self.url.is_empty() || is_https_url(&self.url))
            && self.base.len() <= git::MAX_BRANCH_BYTES
            && self.head.len() <= git::MAX_BRANCH_BYTES
            && fits_word(&self.review)
            && fits_word(&self.mergeable)
            && self.checks.len() <= pr::MAX_CHECKS
    }

    /// Within its limits, or `None` for number 0 or a state this build
    /// doesn't know.
    pub fn sanitized(mut self) -> Option<Self> {
        if self.number == 0 || !pr::state::ALL.contains(&self.state.as_str()) {
            return None;
        }
        clean_line(&mut self.title, pr::MAX_TITLE_BYTES);
        if !is_https_url(&self.url) {
            self.url = String::new();
        }
        clean_line(&mut self.base, git::MAX_BRANCH_BYTES);
        clean_line(&mut self.head, git::MAX_BRANCH_BYTES);
        known_word(&mut self.review, pr::review::ALL);
        known_word(&mut self.mergeable, pr::mergeable::ALL);
        self.checks = std::mem::take(&mut self.checks).into_iter().map(AgentCheck::sanitized).collect();
        self.checks.truncate(pr::MAX_CHECKS);
        Some(self)
    }
}

/// A pull request in brief, as a thread's strip shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrBrief {
    pub number: u32,
    /// One of [`pr::state`].
    pub state: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub draft: bool,
    #[serde(default)]
    pub pass: u32,
    #[serde(default)]
    pub fail: u32,
    #[serde(default)]
    pub pending: u32,
}

impl AgentPrBrief {
    pub(super) fn is_valid(&self) -> bool {
        self.number >= 1 && pr::state::ALL.contains(&self.state.as_str())
    }
}

/// The GitHub CLI on the PC.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentGhState {
    /// One of [`pr::gh`].
    pub gh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The hosts it's signed in to; a link opens only on one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// Unix milliseconds.
    #[serde(default)]
    pub checked_ms: u64,
}

impl AgentGhState {
    pub fn is_valid(&self) -> bool {
        pr::gh::ALL.contains(&self.gh.as_str())
            && fits_opt_line(&self.version, pr::MAX_VERSION_BYTES)
            && self.hosts.len() <= pr::MAX_HOSTS
            && self.hosts.iter().all(|h| is_host(h))
    }

    /// Within its limits, or `None` for a word this build doesn't know.
    pub fn sanitized(mut self) -> Option<Self> {
        if !pr::gh::ALL.contains(&self.gh.as_str()) {
            return None;
        }
        if let Some(version) = &mut self.version {
            clean_line(version, pr::MAX_VERSION_BYTES);
        }
        self.hosts.retain(|h| is_host(h));
        self.hosts.truncate(pr::MAX_HOSTS);
        Some(self)
    }
}

fn fits_opt_line(text: &Option<String>, max: usize) -> bool {
    text.as_deref().is_none_or(|t| t.len() <= max && is_one_line(t))
}

/// Body of `agent.pr.view`: the thread's branch's pull request; `refresh`
/// reads it from GitHub now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrViewRequest {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub refresh: bool,
}

impl AgentPrViewRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
    }
}

/// Body of the `agent.pr.view` answer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<AgentPrInfo>,
    pub gh: AgentGhState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<AgentGitHub>,
    /// One of [`pr::why`]; absent when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl AgentPrView {
    pub fn is_valid(&self) -> bool {
        self.pr.as_ref().is_none_or(AgentPrInfo::is_valid)
            && self.gh.is_valid()
            && self.github.as_ref().is_none_or(AgentGitHub::is_valid)
            && fits_word(&self.why)
    }

    pub fn sanitized(mut self) -> Option<Self> {
        self.gh = self.gh.sanitized()?;
        self.pr = self.pr.and_then(AgentPrInfo::sanitized);
        self.github = self.github.filter(AgentGitHub::is_valid);
        known_word(&mut self.why, pr::why::ALL);
        Some(self)
    }
}

/// Body of `agent.pr.create`: opens a pull request from the thread's
/// branch, already pushed. Needs `agent_push`.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrCreateRequest {
    pub thread: String,
    /// 1 to [`pr::MAX_TITLE_BYTES`], one line.
    pub title: String,
    /// At most [`pr::MAX_BODY_BYTES`], Markdown.
    #[serde(default)]
    pub body: String,
    /// A remote branch `agent.git.branches` listed; absent: the repository's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub draft: bool,
}

/// Never prints the title or the body.
impl std::fmt::Debug for AgentPrCreateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrCreateRequest")
            .field("thread", &self.thread)
            .field("body", &self.body.len())
            .field("draft", &self.draft)
            .finish_non_exhaustive()
    }
}

impl AgentPrCreateRequest {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
            && self.title.len() <= pr::MAX_TITLE_BYTES
            && !self.title.trim().is_empty()
            && is_one_line(&self.title)
            && self.body.len() <= pr::MAX_BODY_BYTES
            && !self.body.contains('\0')
            && self.base.as_deref().is_none_or(is_branch_name)
    }
}

/// Body of `agent.pr.list`: the open pull requests that are this account's
/// (`mine`), waiting for its review (`review`), or of one folder's
/// repository (`folder`, with its id).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrListRequest {
    /// One of [`pr::show`].
    pub show: String,
    /// With `show: "folder"`: the folder's id from the catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub refresh: bool,
}

impl AgentPrListRequest {
    pub fn is_valid(&self) -> bool {
        pr::show::ALL.contains(&self.show.as_str())
            && self.folder.as_deref().is_none_or(is_valid_agent_id)
            && (self.show == pr::show::FOLDER) == self.folder.is_some()
    }
}

/// Check counts of a pull request row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCheckCounts {
    #[serde(default)]
    pub pass: u32,
    #[serde(default)]
    pub fail: u32,
    #[serde(default)]
    pub pending: u32,
}

/// One row of the pull requests list.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrRow {
    pub number: u32,
    pub title: String,
    /// `owner/name`.
    pub repo: String,
    /// One of [`pr::state`].
    pub state: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub draft: bool,
    /// Unix milliseconds.
    #[serde(default)]
    pub updated_ms: u64,
    /// `https` on a host the GitHub CLI is signed in to; empty otherwise.
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<AgentCheckCounts>,
    /// A thread on the PC whose folder is that repository and whose branch
    /// is the pull request's: "Open thread".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

/// Never prints the title or the link.
impl std::fmt::Debug for AgentPrRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPrRow")
            .field("number", &self.number)
            .field("state", &self.state)
            .field("draft", &self.draft)
            .field("checks", &self.checks)
            .field("thread", &self.thread)
            .finish_non_exhaustive()
    }
}

impl AgentPrRow {
    fn is_valid(&self) -> bool {
        self.number >= 1
            && self.title.len() <= pr::MAX_TITLE_BYTES
            && self.repo.len() <= git::MAX_REPO_BYTES
            && pr::state::ALL.contains(&self.state.as_str())
            && (self.url.is_empty() || is_https_url(&self.url))
            && self.branch.as_deref().is_none_or(is_branch_name)
            && self.thread.as_deref().is_none_or(is_valid_agent_id)
    }

    fn sanitized(mut self) -> Option<Self> {
        if self.number == 0 || !pr::state::ALL.contains(&self.state.as_str()) {
            return None;
        }
        clean_line(&mut self.title, pr::MAX_TITLE_BYTES);
        clean_line(&mut self.repo, git::MAX_REPO_BYTES);
        if !is_https_url(&self.url) {
            self.url = String::new();
        }
        self.branch = self.branch.filter(|b| is_branch_name(b));
        self.thread = self.thread.filter(|t| is_valid_agent_id(t));
        Some(self)
    }
}

/// Body of the `agent.pr.list` answer (paged): at most [`pr::MAX_ROWS`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPrRows {
    #[serde(default)]
    pub prs: Vec<AgentPrRow>,
    #[serde(default)]
    pub more: bool,
    pub gh: AgentGhState,
}

impl AgentPrRows {
    pub fn is_valid(&self) -> bool {
        self.prs.len() <= pr::MAX_ROWS && self.prs.iter().all(AgentPrRow::is_valid) && self.gh.is_valid()
    }

    pub fn sanitized(mut self) -> Option<Self> {
        self.gh = self.gh.sanitized()?;
        self.prs = std::mem::take(&mut self.prs).into_iter().filter_map(AgentPrRow::sanitized).collect();
        if self.prs.len() > pr::MAX_ROWS {
            self.prs.truncate(pr::MAX_ROWS);
            self.more = true;
        }
        Some(self)
    }
}
