// SPDX-License-Identifier: MPL-2.0
//! A branch's pull request, the lists of them, and one in detail.

use g7link_core as core;

use super::{
    status::AgentGitHub,
    words::{AgentCheckState, AgentGhUse, AgentMergeable, AgentPrReview, AgentPrState, AgentPrWhy},
};
use crate::ms;

/// One check of a pull request.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentCheck {
    pub name: String,
    pub state: AgentCheckState,
    /// `https`; open it only on a host of `AgentGhState.hosts`.
    pub url: Option<String>,
}

quiet_debug!(AgentCheck { state });

/// The branch's pull request.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrInfo {
    pub number: u32,
    pub title: String,
    pub state: AgentPrState,
    pub draft: bool,
    /// `https` ("Open on GitHub"), empty when the PC had none to give.
    pub url: String,
    /// "into %1".
    pub base: String,
    pub head: String,
    pub review: Option<AgentPrReview>,
    pub mergeable: Option<AgentMergeable>,
    pub blocked: bool,
    pub updated_ms: i64,
    /// Failing first, at most 100.
    pub checks: Vec<AgentCheck>,
    /// "7 checks passed", "2 of 7 failed", "3 of 7 running"; skipped and
    /// cancelled ones are in none of these.
    pub pass: u32,
    pub fail: u32,
    pub pending: u32,
    /// "Read %1".
    pub read_ms: i64,
}

quiet_debug!(AgentPrInfo { number, state, draft, pass, fail, pending });

impl AgentPrInfo {
    pub(super) fn from_core(p: core::AgentPrInfo) -> Option<Self> {
        use core::pr::{mergeable, review};
        Some(Self {
            state: AgentPrState::from_wire(&p.state)?,
            number: p.number,
            title: p.title,
            draft: p.draft,
            url: p.url,
            base: p.base,
            head: p.head,
            review: p.review.as_deref().and_then(|w| match w {
                review::APPROVED => Some(AgentPrReview::Approved),
                review::CHANGES_REQUESTED => Some(AgentPrReview::ChangesRequested),
                review::REVIEW_REQUIRED => Some(AgentPrReview::ReviewRequired),
                _ => None,
            }),
            mergeable: p.mergeable.as_deref().and_then(|w| match w {
                mergeable::YES => Some(AgentMergeable::Yes),
                mergeable::CONFLICTS => Some(AgentMergeable::Conflicts),
                mergeable::UNKNOWN => Some(AgentMergeable::Unknown),
                _ => None,
            }),
            blocked: p.blocked,
            updated_ms: ms(p.updated_ms),
            checks: p
                .checks
                .into_iter()
                .map(|c| AgentCheck { state: AgentCheckState::from_wire(&c.state), name: c.name, url: c.url })
                .collect(),
            pass: p.pass,
            fail: p.fail,
            pending: p.pending,
            read_ms: ms(p.read_ms),
        })
    }
}

/// A pull request in brief, as a thread's strip shows it ("#212" and its checks).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrBrief {
    pub number: u32,
    pub state: AgentPrState,
    pub draft: bool,
    pub pass: u32,
    pub fail: u32,
    pub pending: u32,
}

impl AgentPrBrief {
    pub(super) fn from_core(p: core::AgentPrBrief) -> Option<Self> {
        Some(Self {
            state: AgentPrState::from_wire(&p.state)?,
            number: p.number,
            draft: p.draft,
            pass: p.pass,
            fail: p.fail,
            pending: p.pending,
        })
    }
}

/// The GitHub CLI on the PC: open a link only on one of `hosts`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentGhState {
    pub gh: AgentGhUse,
    /// "GitHub CLI %1, signed in".
    pub version: Option<String>,
    pub hosts: Vec<String>,
    pub checked_ms: i64,
}

impl AgentGhState {
    fn from_core(g: core::AgentGhState) -> Option<Self> {
        use core::pr::gh;
        Some(Self {
            gh: match g.gh.as_str() {
                gh::OK => AgentGhUse::Ok,
                gh::MISSING => AgentGhUse::Missing,
                gh::SIGNED_OUT => AgentGhUse::SignedOut,
                gh::OLD => AgentGhUse::Old,
                _ => return None,
            },
            version: g.version,
            hosts: g.hosts,
            checked_ms: ms(g.checked_ms),
        })
    }
}

/// The thread's branch's pull request, or why there's none.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrView {
    pub pr: Option<AgentPrInfo>,
    pub gh: AgentGhState,
    pub github: Option<AgentGitHub>,
    pub why: Option<AgentPrWhy>,
}

impl AgentPrView {
    pub(super) fn from_core(v: core::AgentPrView) -> Option<Self> {
        Some(Self {
            gh: AgentGhState::from_core(v.gh)?,
            pr: v.pr.and_then(AgentPrInfo::from_core),
            github: v.github.map(|h| AgentGitHub { repo: h.repo, host: h.host }),
            why: v.why.as_deref().and_then(AgentPrWhy::from_wire),
        })
    }
}

/// Check counts of a pull request row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentCheckCounts {
    pub pass: u32,
    pub fail: u32,
    pub pending: u32,
}

/// One row of the pull requests list.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrRow {
    pub number: u32,
    pub title: String,
    /// `owner/name`.
    pub repo: String,
    pub state: AgentPrState,
    pub draft: bool,
    pub updated_ms: i64,
    /// `https`, empty when the PC had none to give.
    pub url: String,
    pub branch: Option<String>,
    pub checks: Option<AgentCheckCounts>,
    /// "Open thread": a thread on the PC on that branch.
    pub thread: Option<String>,
}

quiet_debug!(AgentPrRow { number, state, draft, checks, thread });

/// The pull requests list: at most 50.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrRows {
    pub prs: Vec<AgentPrRow>,
    pub more: bool,
    pub gh: AgentGhState,
}

impl AgentPrRows {
    pub(super) fn from_core(r: core::AgentPrRows) -> Option<Self> {
        Some(Self {
            gh: AgentGhState::from_core(r.gh)?,
            prs: r
                .prs
                .into_iter()
                .filter_map(|p| {
                    Some(AgentPrRow {
                        state: AgentPrState::from_wire(&p.state)?,
                        number: p.number,
                        title: p.title,
                        repo: p.repo,
                        draft: p.draft,
                        updated_ms: ms(p.updated_ms),
                        url: p.url,
                        branch: p.branch,
                        checks: p.checks.map(|c| AgentCheckCounts {
                            pass: c.pass,
                            fail: c.fail,
                            pending: c.pending,
                        }),
                        thread: p.thread,
                    })
                })
                .collect(),
            more: r.more,
        })
    }
}

// ---- Pull request detail (§13) ----

/// A file a pull request changes: its letter from `change` (`added`,
/// `deleted`, `renamed`, `copied`, `modified`, or `changed` for anything
/// else), its path relative to the repository, "+%1 −%2".
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrFile {
    pub path: String,
    pub change: String,
    pub adds: u32,
    pub dels: u32,
}

quiet_debug!(AgentPrFile { change, adds, dels });

/// A comment on the pull request's conversation, or a review's summary
/// (`review`: `approved`, `changes_requested`, `commented` or `dismissed`).
/// Render `body` as Markdown under the render crate's bounds.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrComment {
    pub author: String,
    pub at_ms: i64,
    pub body: String,
    /// "Shortened to fit."
    pub cut: bool,
    pub review: Option<String>,
    /// `https`; open it only on a host of `AgentGhState.hosts`.
    pub url: Option<String>,
}

quiet_debug!(AgentPrComment { at_ms, cut, review });

/// A pull request's description, changed files, checks and conversation.
/// Read-only: nothing here posts to GitHub. Below the comments, always:
/// "Comments made on lines of code aren't shown here. Read them on GitHub."
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentPrDetail {
    /// The card on top (state, title, "into", checks, review line).
    pub pr: Option<AgentPrInfo>,
    pub gh: AgentGhState,
    /// `Network`: "GitHub couldn't be reached", the rest is what was read
    /// last; `TooLarge`: "This pull request is too large to show here."
    pub why: Option<AgentPrWhy>,
    /// `owner/name`: pass it to `agent_pr_diff`.
    pub repo: String,
    /// "opened by %1".
    pub author: String,
    /// The description, Markdown ("No description." when empty).
    pub body: String,
    /// "Shortened to fit."
    pub body_cut: bool,
    pub adds: u32,
    pub dels: u32,
    /// "%n files changed".
    pub changed: u32,
    /// At most 300.
    pub files: Vec<AgentPrFile>,
    /// "%1 more files aren't listed." (`changed` minus `files`).
    pub files_more: bool,
    /// Oldest first, the newest 50.
    pub comments: Vec<AgentPrComment>,
    /// "%n older comments aren't shown."
    pub comments_older: u32,
    /// A thread on the PC on that repository and branch: "Ask %1 to review
    /// it" goes there; null: "To ask an agent, open a thread in this
    /// repository, or ask on %1."
    pub thread: Option<String>,
    /// "Read %1".
    pub read_ms: i64,
}

quiet_debug!(AgentPrDetail { why, files_more, comments_older, thread });

impl AgentPrDetail {
    pub(super) fn from_core(d: core::AgentPrDetail) -> Option<Self> {
        use core::pr::change;
        Some(Self {
            gh: AgentGhState::from_core(d.gh)?,
            pr: d.pr.and_then(AgentPrInfo::from_core),
            why: d.why.as_deref().and_then(AgentPrWhy::from_wire),
            repo: d.repo,
            author: d.author,
            body: d.body,
            body_cut: d.body_cut,
            adds: d.adds,
            dels: d.dels,
            changed: d.changed,
            files: d
                .files
                .into_iter()
                .map(|f| AgentPrFile {
                    change: if change::ALL.contains(&f.change.as_str()) {
                        f.change
                    } else {
                        change::CHANGED.into()
                    },
                    path: f.path,
                    adds: f.adds,
                    dels: f.dels,
                })
                .collect(),
            files_more: d.files_more,
            comments: d
                .comments
                .into_iter()
                .map(|c| AgentPrComment {
                    author: c.author,
                    at_ms: ms(c.at_ms),
                    body: c.body,
                    cut: c.cut,
                    review: c.review,
                    url: c.url,
                })
                .collect(),
            comments_older: d.comments_older,
            thread: d.thread,
            read_ms: ms(d.read_ms),
        })
    }
}
