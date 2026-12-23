// SPDX-License-Identifier: MPL-2.0
//! Pull requests: the branch's own, the lists, and one in detail (`cap::PR_DETAIL`).

use serde::{Deserialize, Serialize};

use super::fields::{is_false, is_zero, lenient};
use super::{GitHub, Origin};

/// A pull request's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mergeable {
    Yes,
    Conflicts,
    Unknown,
}

/// One check's state (§SC4.1). Failing sorts first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Fail,
    Pending,
    Pass,
    Skipped,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// At most 120 characters.
    pub name: String,
    pub state: CheckState,
    /// `https` on a host the GitHub CLI is signed in to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// The branch's pull request (§SC7.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrInfo {
    pub number: u32,
    pub title: String,
    pub state: PrState,
    pub draft: bool,
    pub url: String,
    pub base: String,
    pub head: String,
    /// 40 hex digits: what a merge is pinned to.
    pub head_oid: String,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewState>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub mergeable: Option<Mergeable>,
    #[serde(default)]
    pub blocked: bool,
    pub updated_ms: u64,
    /// At most [`MAX_CHECKS`], failing first.
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub pass: u32,
    #[serde(default)]
    pub fail: u32,
    #[serde(default)]
    pub pending: u32,
    /// When G7 read it from GitHub.
    pub read_ms: u64,
}

impl PrInfo {
    /// What `git.changed` carries of it.
    pub fn brief(&self) -> PrBrief {
        PrBrief {
            number: self.number,
            state: self.state,
            draft: self.draft,
            pass: self.pass,
            fail: self.fail,
            pending: self.pending,
        }
    }
}

/// A pull request in a `git.changed` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrBrief {
    pub number: u32,
    pub state: PrState,
    pub draft: bool,
    pub pass: u32,
    pub fail: u32,
    pub pending: u32,
}

/// Check counts of a pull request row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckCounts {
    pub pass: u32,
    pub fail: u32,
    pub pending: u32,
}

/// A pull request as the GitHub CLI lists it (§SC4.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrRow {
    pub number: u32,
    pub title: String,
    /// `owner/name`, at most 140 characters.
    pub repo: String,
    pub state: PrState,
    pub draft: bool,
    pub updated_ms: u64,
    pub url: String,
    /// Its head branch, when the list says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<CheckCounts>,
}

/// A row of `pr.list`: the pull request, and the G7 thread working on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrListRow {
    #[serde(flatten)]
    pub row: PrRow,
    /// A thread whose folder is on that repository and whose branch is its head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
}

/// Whether the GitHub CLI can be used (§SC4.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GhUse {
    Ok,
    #[default]
    Missing,
    SignedOut,
    Old,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhState {
    pub gh: GhUse,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Hosts the CLI is signed in to (at most 8).
    #[serde(default)]
    pub hosts: Vec<String>,
    pub checked_ms: u64,
}

/// Why `pr.view` has no pull request to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrWhy {
    /// The push remote isn't on a host the GitHub CLI is signed in to.
    NotGithub,
    /// The branch isn't pushed.
    NoUpstream,
    Detached,
    /// GitHub couldn't be reached; `pr` is the last one read, if any.
    Network,
    /// The folder isn't a repository G7 works in.
    NotRepo,
    /// The pull request is too large for GitHub to give its diff (`pr.diff`).
    TooLarge,
    /// The thread's branch has no pull request (`pr.detail`).
    NoPr,
}

/// How a pull request is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMethod {
    Squash,
    Merge,
    Rebase,
}

/// Which Pull Requests list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrShow {
    /// Open ones you opened.
    Mine,
    /// Open ones waiting for your review.
    Review,
    /// Open ones of a folder's repository.
    Folder,
}

// ---- Pull request detail records (phase 6, §X6.3): only from a host that offers `cap::PR_DETAIL` ----

/// A file a pull request changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrFile {
    /// Relative, at most [`MAX_DIFF_PATH`] bytes.
    pub path: String,
    /// `added`, `deleted`, `renamed`, `copied`, `modified` or `changed`.
    pub change: String,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
}

/// A comment on a pull request's conversation, or a review's summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrComment {
    /// The login, at most [`MAX_PR_AUTHOR`] bytes.
    pub author: String,
    pub at_ms: u64,
    /// Cleaned, at most [`MAX_PR_COMMENT`] bytes.
    #[serde(default)]
    pub body: String,
    /// `body` was cut.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cut: bool,
    /// A review's: `approved`, `changes_requested`, `commented` or `dismissed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// `https` on a host the GitHub CLI is signed in to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A pull request as `pr.detail` shows it: read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDetail {
    pub pr: PrInfo,
    /// `owner/name`, or `host/owner/name` off `github.com`.
    pub repo: String,
    /// Who opened it, at most [`MAX_PR_AUTHOR`] bytes.
    pub author: String,
    /// The description, cleaned, at most [`MAX_PR_BODY`] bytes.
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub body_cut: bool,
    #[serde(default)]
    pub adds: u32,
    #[serde(default)]
    pub dels: u32,
    /// Files changed, of which `files` lists at most [`MAX_PR_FILES`].
    #[serde(default)]
    pub changed: u32,
    #[serde(default)]
    pub files: Vec<PrFile>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub files_more: bool,
    /// Oldest first, the newest [`MAX_PR_COMMENTS`].
    #[serde(default)]
    pub comments: Vec<PrComment>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub comments_older: u32,
    /// A thread on that repository and head branch, as `pr.list`'s rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// The folder of a thread the host has read on that repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    /// When G7 read it from GitHub.
    pub read_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhStatusParams {
    #[serde(default, skip_serializing_if = "is_false")]
    pub refresh: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrViewParams {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub refresh: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrViewResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrInfo>,
    pub gh: GhState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<GitHub>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub why: Option<PrWhy>,
}

/// `pr.create`: for the pushed branch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCreateParams {
    pub thread_id: String,
    /// 1 to [`MAX_PR_TITLE`] bytes, one line.
    pub title: String,
    /// At most [`MAX_PR_BODY`] bytes.
    #[serde(default)]
    pub body: String,
    /// A remote branch `git.branches` listed; absent: the repository's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `pr.merge` (G7 Link on this PC only): pinned to `head`, the commit the
/// person was shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrMergeParams {
    pub thread_id: String,
    pub number: u32,
    pub method: MergeMethod,
    /// 40 hex digits: `PrInfo.head_oid` as shown.
    pub head: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// `pr.ready` (G7 Link on this PC only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReadyParams {
    pub thread_id: String,
    pub number: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReadyResult {
    /// The pull request read again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrInfo>,
}

/// The merge methods the repository allows (`pr.methods`, G7 Link only).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrMethodsResult {
    pub squash: bool,
    pub merge: bool,
    pub rebase: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrListParams {
    pub show: PrShow,
    /// The folder, for `show: folder` (needed there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub refresh: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrListResult {
    /// At most [`MAX_PR_ROWS`].
    pub prs: Vec<PrListRow>,
    #[serde(default)]
    pub more: bool,
    pub gh: GhState,
}

// ---- Pull request detail (phase 6, §X6.3): only to a host that offers `cap::PR_DETAIL` ----

/// `pr.detail`: the thread's branch's pull request (`thread_id`), or one
/// `pr.list` returned in the last [`PR_LISTED_MS`] (`repo` and `number`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDetailParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub refresh: bool,
}

/// Never an error for GitHub out of reach: `why: network` with the last
/// detail read, if any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDetailResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<PrDetail>,
    pub gh: GhState,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub why: Option<PrWhy>,
}

/// `pr.diff`: one page of a file's section of a pull request's diff; it
/// answers [`GitPatchResult`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDiffParams {
    pub repo: String,
    pub number: u32,
    /// One of the detail's `files` as the host last read them.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    /// The thread the detail was opened from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
}
