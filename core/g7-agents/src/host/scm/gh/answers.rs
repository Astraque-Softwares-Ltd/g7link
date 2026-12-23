// SPDX-License-Identifier: MPL-2.0
//! What `gh` prints, read into G7's own types.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::diff::offered;
use super::{MAX_HOSTS, MAX_PR_BODY, MAX_PR_TITLE, MAX_URL, checks};
use crate::api::{
    MAX_PR_AUTHOR, MAX_PR_COMMENT, MAX_PR_COMMENTS, MAX_PR_FILES, PrComment, PrDetail, PrFile, clean_cut,
};
use crate::host::scm::{
    GitHub, Mergeable, PrInfo, PrRow, PrState, ReviewState, clean, now_ms, url_host_path,
};

// ---- What gh prints ----

#[derive(Debug, Deserialize)]
struct GhAuth {
    #[serde(default)]
    hosts: BTreeMap<String, Vec<GhAuthEntry>>,
}

/// Only what G7 reads of an account entry: anything else in it is never parsed.
#[derive(Debug, Deserialize)]
struct GhAuthEntry {
    #[serde(default)]
    state: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GhPr {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) state: String,
    pub(super) is_draft: bool,
    pub(super) url: String,
    pub(super) review_decision: Option<String>,
    pub(super) mergeable: Option<String>,
    pub(super) merge_state_status: Option<String>,
    pub(super) base_ref_name: String,
    pub(super) head_ref_name: String,
    pub(super) head_ref_oid: String,
    pub(super) updated_at: String,
    pub(super) status_check_rollup: Option<Vec<Value>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GhFound {
    pub(super) number: u32,
    pub(super) title: String,
    repository: GhRepoName,
    pub(super) state: String,
    is_draft: bool,
    updated_at: String,
    pub(super) url: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GhRepoName {
    name_with_owner: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GhRepo {
    pub(super) merge_commit_allowed: bool,
    pub(super) squash_merge_allowed: bool,
    pub(super) rebase_merge_allowed: bool,
}

/// What a detail adds to [`GhPr`], read from the same answer. Every field
/// may be missing or null; anything else in the answer is never parsed.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GhDetail {
    author: Option<GhAuthor>,
    pub(super) body: Option<String>,
    additions: Option<u64>,
    deletions: Option<u64>,
    changed_files: Option<u64>,
    files: Option<Vec<GhFile>>,
    comments: Option<Vec<GhComment>>,
    reviews: Option<Vec<GhReview>>,
}

/// Only the login of an author.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct GhAuthor {
    pub(super) login: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct GhFile {
    path: Option<String>,
    additions: Option<u64>,
    deletions: Option<u64>,
    change_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GhComment {
    pub(super) author: Option<GhAuthor>,
    pub(super) body: Option<String>,
    pub(super) created_at: Option<String>,
    pub(super) url: Option<String>,
    /// GitHub hides it (off-topic, spam, outdated...).
    pub(super) is_minimized: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GhReview {
    pub(super) author: Option<GhAuthor>,
    pub(super) body: Option<String>,
    pub(super) state: Option<String>,
    pub(super) submitted_at: Option<String>,
}

pub(super) fn version(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let first = text.lines().next()?;
    let v = first.strip_prefix("gh version ")?.split_whitespace().next()?;
    let ok = !v.is_empty()
        && v.len() <= 32
        && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    ok.then(|| v.to_owned())
}

/// Hosts with an entry whose `state` is `success` (§SC12.1 row 4).
pub(super) fn signed_in_hosts(stdout: &[u8]) -> Vec<String> {
    let Ok(auth) = serde_json::from_slice::<GhAuth>(stdout) else { return Vec::new() };
    auth.hosts
        .into_iter()
        .filter(|(host, entries)| host_ok(host) && entries.iter().any(|e| e.state == "success"))
        .map(|(host, _)| host.to_ascii_lowercase())
        .take(MAX_HOSTS)
        .collect()
}

fn host_ok(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}

/// An `https` URL on a host `gh` is signed in to.
pub(super) fn https_on(url: &str, hosts: &[String]) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split('/').next().unwrap_or("");
    url.len() <= MAX_URL
        && !authority.contains(['@', ':'])
        && !url.contains(char::is_whitespace)
        && hosts.iter().any(|h| h.eq_ignore_ascii_case(authority))
}

/// `owner/name` of a remote URL on a signed-in host.
pub(super) fn github_repo(url: &str, hosts: &[String]) -> Option<GitHub> {
    let (host, path) = url_host_path(url)?;
    if !hosts.contains(&host) {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let part = |s: &str| {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    let repo = format!("{owner}/{name}");
    (part(owner) && part(name) && repo.len() <= 140).then_some(GitHub { repo, host })
}

fn pr_state(word: &str) -> Option<PrState> {
    match word.to_ascii_lowercase().as_str() {
        "open" => Some(PrState::Open),
        "merged" => Some(PrState::Merged),
        "closed" => Some(PrState::Closed),
        _ => None,
    }
}

pub(super) fn pr_info(pr: GhPr, hosts: &[String]) -> Option<PrInfo> {
    let state = pr_state(&pr.state)?;
    if pr.number == 0 {
        return None;
    }
    let (checks, counts) = checks(pr.status_check_rollup.as_deref().unwrap_or(&[]), hosts);
    let review = match pr.review_decision.as_deref() {
        Some("APPROVED") => Some(ReviewState::Approved),
        Some("CHANGES_REQUESTED") => Some(ReviewState::ChangesRequested),
        Some("REVIEW_REQUIRED") => Some(ReviewState::ReviewRequired),
        _ => None,
    };
    let mergeable = pr.mergeable.as_deref().map(|m| match m {
        "MERGEABLE" => Mergeable::Yes,
        "CONFLICTING" => Mergeable::Conflicts,
        _ => Mergeable::Unknown,
    });
    Some(PrInfo {
        number: pr.number,
        title: clean::text(&pr.title, MAX_PR_TITLE),
        state,
        draft: pr.is_draft,
        url: if https_on(&pr.url, hosts) { pr.url } else { String::new() },
        base: clean::text(&pr.base_ref_name, 255),
        head: clean::text(&pr.head_ref_name, 255),
        head_oid: if crate::host::git::oid_ok(&pr.head_ref_oid) { pr.head_ref_oid } else { String::new() },
        review,
        mergeable,
        blocked: pr.merge_state_status.as_deref() == Some("BLOCKED"),
        updated_ms: iso_ms(&pr.updated_at).unwrap_or(0),
        checks,
        pass: counts.pass,
        fail: counts.fail,
        pending: counts.pending,
        read_ms: now_ms(),
    })
}

/// The newest open pull request, else the newest.
pub(super) fn choose(mut prs: Vec<PrInfo>) -> Option<PrInfo> {
    prs.sort_by_key(|p| std::cmp::Reverse((p.state == PrState::Open, p.updated_ms, p.number)));
    prs.into_iter().next()
}

pub(super) fn found_row(found: GhFound, hosts: &[String]) -> Option<PrRow> {
    let state = pr_state(&found.state)?;
    (found.number > 0).then(|| PrRow {
        number: found.number,
        title: clean::text(&found.title, MAX_PR_TITLE),
        repo: clean::text(&found.repository.name_with_owner, 140),
        state,
        draft: found.is_draft,
        updated_ms: iso_ms(&found.updated_at).unwrap_or(0),
        url: if https_on(&found.url, hosts) { found.url } else { String::new() },
        branch: None,
        checks: None,
    })
}

pub(super) fn here_row(pr: GhPr, repo: &str, hosts: &[String]) -> Option<PrRow> {
    let state = pr_state(&pr.state)?;
    let (_, counts) = checks(pr.status_check_rollup.as_deref().unwrap_or(&[]), hosts);
    (pr.number > 0).then(|| PrRow {
        number: pr.number,
        title: clean::text(&pr.title, MAX_PR_TITLE),
        repo: clean::text(repo, 140),
        state,
        draft: pr.is_draft,
        updated_ms: iso_ms(&pr.updated_at).unwrap_or(0),
        url: if https_on(&pr.url, hosts) { pr.url } else { String::new() },
        branch: Some(clean::text(&pr.head_ref_name, 255)).filter(|b| !b.is_empty()),
        checks: Some(counts),
    })
}

/// A pull request's detail (§X6.1): `None` when `gh` answered with no pull
/// request or another one.
pub(super) fn detail_of(
    pr: GhPr,
    more: GhDetail,
    repo: &str,
    number: u32,
    hosts: &[String],
) -> Option<PrDetail> {
    let info = pr_info(pr, hosts).filter(|p| p.number == number)?;
    let count = |n: Option<u64>| n.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));
    let changed = count(more.changed_files);
    let raw_files = more.files.unwrap_or_default();
    let listed = raw_files.len();
    let files: Vec<PrFile> = raw_files.into_iter().filter_map(pr_file).take(MAX_PR_FILES).collect();
    let files_more = listed > MAX_PR_FILES || usize::try_from(changed).is_ok_and(|c| c > files.len());
    let (body, body_cut) = clean_cut(more.body.as_deref().unwrap_or(""), MAX_PR_BODY);
    let mut comments: Vec<PrComment> = more
        .comments
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| comment(c, hosts))
        .chain(more.reviews.unwrap_or_default().into_iter().filter_map(review))
        .collect();
    comments.sort_by_key(|c| c.at_ms);
    let older = comments.len().saturating_sub(MAX_PR_COMMENTS);
    let comments = comments.split_off(older);
    Some(PrDetail {
        pr: info,
        repo: repo.to_owned(),
        author: login(more.author).unwrap_or_default(),
        body,
        body_cut,
        adds: count(more.additions),
        dels: count(more.deletions),
        changed,
        files,
        files_more,
        comments,
        comments_older: u32::try_from(older).unwrap_or(u32::MAX),
        thread_id: None,
        folder_id: None,
        read_ms: now_ms(),
    })
}

/// An author's login, cleaned and cut; `None` when there is none.
fn login(author: Option<GhAuthor>) -> Option<String> {
    let login = clean::text(&author?.login?, MAX_PR_AUTHOR);
    (!login.is_empty()).then_some(login)
}

fn pr_file(file: GhFile) -> Option<PrFile> {
    let path = file.path.filter(|p| offered(p.as_bytes()))?;
    let change = match file.change_type.as_deref() {
        Some("ADDED") => "added",
        Some("DELETED") => "deleted",
        Some("RENAMED") => "renamed",
        Some("COPIED") => "copied",
        Some("MODIFIED") => "modified",
        _ => "changed",
    };
    let count = |n: Option<u64>| n.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));
    Some(PrFile { path, change: change.to_owned(), adds: count(file.additions), dels: count(file.deletions) })
}

/// A conversation comment: left out without an author or a body, and when
/// GitHub hides it.
pub(super) fn comment(c: GhComment, hosts: &[String]) -> Option<PrComment> {
    if c.is_minimized == Some(true) {
        return None;
    }
    let (body, cut) = clean_cut(c.body?.trim_end(), MAX_PR_COMMENT);
    if body.trim().is_empty() {
        return None;
    }
    Some(PrComment {
        author: login(c.author)?,
        at_ms: c.created_at.as_deref().and_then(iso_ms).unwrap_or(0),
        body,
        cut,
        review: None,
        url: c.url.filter(|u| https_on(u, hosts)),
    })
}

/// A review's summary: left out without an author or a body, and when it
/// is only a comment with nothing written (its line comments aren't read).
pub(super) fn review(r: GhReview) -> Option<PrComment> {
    let (body, cut) = clean_cut(r.body?.trim_end(), MAX_PR_COMMENT);
    let word = match r.state.as_deref() {
        Some("APPROVED") => Some("approved"),
        Some("CHANGES_REQUESTED") => Some("changes_requested"),
        Some("COMMENTED") => Some("commented"),
        Some("DISMISSED") => Some("dismissed"),
        _ => None,
    };
    if body.trim().is_empty() && matches!(word, Some("commented") | None) {
        return None;
    }
    Some(PrComment {
        author: login(r.author)?,
        at_ms: r.submitted_at.as_deref().and_then(iso_ms).unwrap_or(0),
        body,
        cut,
        review: word.map(str::to_owned),
        url: None,
    })
}

/// `YYYY-MM-DDTHH:MM:SS[.fff]Z` as milliseconds since the epoch.
pub(super) fn iso_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    if !s.ends_with('Z') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hh * 3600 + mm * 60 + ss;
    u64::try_from(secs).ok().map(|s| s * 1000)
}
