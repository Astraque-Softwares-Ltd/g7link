// SPDX-License-Identifier: MPL-2.0
//! One pull request, read-only (§X6.1).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use super::answers::{GhDetail, GhPr, detail_of};
use super::cache::KeptDiff;
use super::diff::{offered, split_diff};
use super::{Ask, DETAIL_FOR, MAX_REPO_PART};
use crate::api::PrDetail;
use crate::host::scm::patch::{Patch, shape};
use crate::host::scm::{Reason, Scm, ScmError};

impl Scm {
    // ---- One pull request, read-only (§X6.1) ----

    /// Pull request `number` of `repo` (`owner/name`, or `host/owner/name` off
    /// `github.com`) with its description, changed files and conversation.
    /// `cwd`: the thread's folder, else the home folder is used. Kept a
    /// minute; `refresh` reads it again and drops its kept diff. The host
    /// checks first that the pair is the thread's own or one it listed.
    pub async fn pr_detail(
        &self,
        cwd: &Path,
        repo: &str,
        number: u32,
        refresh: bool,
    ) -> Result<PrDetail, ScmError> {
        let repo = self.named_repo(repo, number).await?;
        if refresh {
            self.gh.forget_diffs(&repo, number);
        } else if let Some((at, detail)) = self.gh.kept_detail(&repo, number)
            && at.elapsed() < DETAIL_FOR
        {
            return Ok(detail);
        }
        let ask = Ask::View { repo: repo.clone(), number };
        let said = self.gh_call(&ask, &self.gh.cwd_or_home(cwd), None, None).await?;
        let pr: GhPr = serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
        let more: GhDetail =
            serde_json::from_slice(&said.stdout).map_err(|_| ScmError::new(Reason::Failed))?;
        let detail =
            detail_of(pr, more, &repo, number, &self.gh.hosts()).ok_or(ScmError::new(Reason::Failed))?;
        self.gh.keep_detail(detail.clone());
        Ok(detail)
    }

    /// The last detail read of the pull request, however old (shown with
    /// `why: "network"` when GitHub can't be reached).
    pub fn cached_pr_detail(&self, repo: &str, number: u32) -> Option<PrDetail> {
        let repo = canonical_repo(repo)?;
        self.gh.kept_detail(&repo, number).map(|(_, detail)| detail)
    }

    /// The page at `offset` of `path`'s part of pull request `number`'s diff,
    /// with the paging and caps of `git.patch`. The diff is read once per
    /// head commit (`head_oid`, from the detail) and kept 10 minutes. A diff
    /// past [`MAX_PR_DIFF`] is cut there: a file past the cut is `truncated`.
    /// GitHub refusing a diff as too large is [`Reason::Large`]. The host
    /// checks first that `path` is one of the detail's files.
    pub async fn pr_diff(
        &self,
        cwd: &Path,
        repo: &str,
        number: u32,
        head_oid: &str,
        path: &str,
        offset: u64,
    ) -> Result<Patch, ScmError> {
        if !crate::host::git::oid_ok(head_oid) || !offered(path.as_bytes()) {
            return Err(ScmError::new(Reason::BadRequest));
        }
        let repo = canonical_repo(repo).ok_or(ScmError::new(Reason::BadRequest))?;
        let kept = match self.gh.kept_diff(&repo, number, head_oid) {
            Some(kept) => kept,
            None => {
                let repo = self.named_repo(&repo, number).await?;
                let ask = Ask::Diff { repo: repo.clone(), number };
                let said = self.gh_raw(&ask, &self.gh.cwd_or_home(cwd), None, None).await?;
                if !said.over && said.code != Some(0) {
                    return Err(ScmError::new(if said.too_large { Reason::Large } else { Reason::Network }));
                }
                let sections = split_diff(&said.stdout);
                let kept = Arc::new(KeptDiff {
                    repo,
                    number,
                    head: head_oid.to_owned(),
                    at: Instant::now(),
                    bytes: said.stdout,
                    cut: said.over,
                    sections,
                });
                self.gh.keep_diff(kept.clone());
                kept
            }
        };
        let Some((_, range)) = kept.sections.iter().find(|(p, _)| p == path) else {
            return if kept.cut {
                Ok(Patch { truncated: true, ..Patch::default() })
            } else {
                Err(ScmError::new(Reason::NotFound))
            };
        };
        let at_cut = kept.cut && range.end == kept.bytes.len();
        let whole = shape(&kept.bytes[range.clone()], at_cut);
        let (text, next) = whole.page(offset).ok_or(ScmError::new(Reason::BadRequest))?;
        Ok(Patch {
            text: text.to_owned(),
            next,
            truncated: whole.truncated,
            binary: whole.binary,
            ..Patch::default()
        })
    }

    /// `repo` as `gh` is given it, refused unless it is [`repo_ok`], `number`
    /// is not 0, `gh` is signed in, and the repository's host is one of its.
    async fn named_repo(&self, repo: &str, number: u32) -> Result<String, ScmError> {
        let repo = canonical_repo(repo).filter(|_| number > 0).ok_or(ScmError::new(Reason::BadRequest))?;
        let state = self.usable().await?;
        if !state.hosts.iter().any(|h| *h == repo_host(&repo)) {
            return Err(ScmError::new(Reason::NotGithub));
        }
        Ok(repo)
    }
}

/// GitHub's refusal to send a diff, by the words its error carries.
pub(super) fn says_too_large(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    ["too large", "too_large", "exceeded the maximum"].iter().any(|w| lower.contains(w))
}

/// `owner/name`, or `host/owner/name`: each part 1 to 100 of
/// `[A-Za-z0-9._-]`, not starting with `-` or `.`.
pub(crate) fn repo_ok(repo: &str) -> bool {
    let part = |p: &str| {
        (1..=MAX_REPO_PART).contains(&p.len())
            && !p.starts_with(['-', '.'])
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    let parts = repo.split('/').count();
    (2..=3).contains(&parts) && repo.split('/').all(part)
}

/// A [`repo_ok`] repository as it is kept and passed: the host lower case,
/// and `github.com/` left out.
pub(super) fn canonical_repo(repo: &str) -> Option<String> {
    if !repo_ok(repo) {
        return None;
    }
    match repo.split_once('/') {
        Some((host, rest)) if rest.contains('/') => {
            let host = host.to_ascii_lowercase();
            Some(if host == "github.com" { rest.to_owned() } else { format!("{host}/{rest}") })
        }
        _ => Some(repo.to_owned()),
    }
}

/// The host of a [`canonical_repo`].
pub(super) fn repo_host(repo: &str) -> &str {
    match repo.split_once('/') {
        Some((host, rest)) if rest.contains('/') => host,
        _ => "github.com",
    }
}
