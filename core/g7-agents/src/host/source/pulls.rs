// SPDX-License-Identifier: MPL-2.0
//! Pull requests: the branch's own, the lists, and one in detail (§X6).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use super::ask::base_ref;
use super::rules::{Ask, check_may};
use super::wording::{repo_key, repo_of};
use super::{Known, Work, merge_method, name_ok, no_thread, refusal, scm_refusal, show_of};
use crate::api::*;
use crate::host::Host;
use crate::host::scm::{self, NewPr, Reason, ScmError};
use crate::host::store::now_ms;
use crate::host::threads::err;

impl Host {
    pub(crate) async fn gh_status(&self, refresh: bool) -> GhState {
        match &self.scm {
            Some(scm) => scm.gh_state(refresh).await,
            None => GhState { checked_ms: now_ms(), ..GhState::default() },
        }
    }

    pub(super) async fn pr_view(self: &Arc<Self>, p: PrViewParams) -> Result<PrViewResult, RpcError> {
        // The CLI's hosts first: whether the folder is on GitHub depends on them.
        let gh = self.gh_status(false).await;
        let (spot, status) = self.git_refresh(&p.thread_id).await?;
        let github = status.github.clone();
        let why = if status.repo != RepoState::Ok {
            Some(PrWhy::NotRepo)
        } else if status.detached.is_some() || status.branch.is_none() {
            Some(PrWhy::Detached)
        } else if github.is_none() {
            Some(PrWhy::NotGithub)
        } else if status.upstream.is_none() {
            Some(PrWhy::NoUpstream)
        } else {
            None
        };
        let (Some(spot), None, GhUse::Ok) = (spot, why, gh.gh) else {
            return Ok(PrViewResult { pr: None, gh, github, why });
        };
        let scm = self.scm()?;
        match scm.pr_for_branch(&spot, &status, p.refresh).await {
            Ok(pr) => {
                self.git_set_pr(&p.thread_id, pr.as_ref());
                Ok(PrViewResult { pr, gh, github, why: None })
            }
            Err(e) if matches!(e.reason, Reason::NoGh | Reason::SignedOut | Reason::OldGh) => {
                Ok(PrViewResult { pr: None, gh: self.gh_status(false).await, github, why: None })
            }
            Err(_) => {
                let pr = status.branch.as_deref().and_then(|b| scm.cached_pr(&spot, b));
                Ok(PrViewResult { pr, gh, github, why: Some(PrWhy::Network) })
            }
        }
    }

    async fn gh_usable(&self) -> Result<(), RpcError> {
        match self.gh_status(false).await.gh {
            GhUse::Ok => Ok(()),
            GhUse::Missing => Err(refusal(ErrorCode::Unavailable, "no_gh")),
            GhUse::SignedOut => Err(refusal(ErrorCode::Unavailable, "signed_out")),
            GhUse::Old => Err(refusal(ErrorCode::Unavailable, "old_gh")),
        }
    }

    pub(super) async fn pr_create(
        self: &Arc<Self>,
        kind: ClientKind,
        p: PrCreateParams,
    ) -> Result<Job, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Push)?;
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        let title = p.title.trim().to_owned();
        if title.is_empty() || title.len() > MAX_PR_TITLE || title.contains(['\0', '\n', '\r']) {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        if p.body.len() > MAX_PR_BODY || p.body.contains('\0') {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        if p.base.as_deref().is_some_and(|b| !name_ok(b, MAX_BRANCH_NAME)) {
            return Err(refusal(ErrorCode::BadRequest, "not_found"));
        }
        self.gh_usable().await?;
        let (spot, status) = self.git_fresh(&p.thread_id).await?;
        let refused = if status.detached.is_some() || status.branch.is_none() {
            Some(Reason::Detached)
        } else if status.github.is_none() {
            Some(Reason::NotGithub)
        } else if status.upstream.is_none() || status.ahead != Some(0) {
            Some(Reason::NotPushed)
        } else {
            None
        };
        if let Some(reason) = refused {
            return Err(scm_refusal(ScmError::new(reason)));
        }
        let (id, lines, _stop) = self.open_job(&p.thread_id, JobKind::PrCreate, by, spot.top())?;
        let scm = self.scm()?.clone();
        // The launcher names the base as `main`: the push remote's branch of that name.
        let push_remote = status.remote.clone().unwrap_or_default();
        let remotes: Vec<&str> = status.remotes.iter().map(|r| r.name.as_str()).collect();
        let base = p.base.as_deref().map(|b| base_ref(b, &push_remote, &remotes));
        let new = NewPr { title, body: p.body, base, draft: p.draft };
        let work: Work = Box::pin(async move {
            let pr = scm.pr_create(&spot, &status, &new, &lines).await?;
            Ok(JobResult {
                branch: Some(pr.head.clone()),
                number: Some(pr.number),
                pr: Some(pr),
                ..JobResult::default()
            })
        });
        Ok(self.run_job(id, work).0)
    }

    pub(super) async fn pr_merge(
        self: &Arc<Self>,
        kind: ClientKind,
        p: PrMergeParams,
    ) -> Result<Job, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Merge)?;
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        if p.number == 0 || p.head.len() != 40 || !is_valid_id(&p.head) {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        self.gh_usable().await?;
        let (spot, _) = self.git_known(&p.thread_id).await?;
        let (id, lines, _stop) = self.open_job(&p.thread_id, JobKind::PrMerge, by, spot.top())?;
        let scm = self.scm()?.clone();
        let (number, method, head) = (p.number, merge_method(p.method), p.head);
        let work: Work = Box::pin(async move {
            scm.pr_merge(&spot, number, method, &head, &lines).await?;
            Ok(JobResult { number: Some(number), ..JobResult::default() })
        });
        Ok(self.run_job(id, work).0)
    }

    pub(super) async fn pr_ready(
        self: &Arc<Self>,
        kind: ClientKind,
        p: PrReadyParams,
    ) -> Result<PrReadyResult, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Merge)?;
        if p.number == 0 {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        self.gh_usable().await?;
        let (spot, _) = self.git_known(&p.thread_id).await?;
        let scm = self.scm()?.clone();
        scm.pr_ready(&spot, p.number).await.map_err(scm_refusal)?;
        let (spot, status) = self.git_fresh(&p.thread_id).await.unwrap_or((spot, GitStatus::default()));
        let pr = scm.pr_for_branch(&spot, &status, true).await.ok().flatten();
        self.git_set_pr(&p.thread_id, pr.as_ref());
        Ok(PrReadyResult { pr })
    }

    pub(super) async fn pr_list(self: &Arc<Self>, p: PrListParams) -> Result<PrListResult, RpcError> {
        let spot = match (p.show, &p.folder_id) {
            (PrShow::Folder, Some(folder)) => Some(self.folder_spot(folder).await?),
            (PrShow::Folder, None) => return Err(err(ErrorCode::BadRequest, "Name the folder.")),
            (_, _) => None,
        };
        let gh = self.gh_status(false).await;
        if gh.gh != GhUse::Ok {
            return Ok(PrListResult { prs: Vec::new(), more: false, gh });
        }
        let rows = match self.scm()?.pr_list(show_of(p.show), spot.as_ref(), p.refresh).await {
            Ok(rows) => rows,
            Err(e) if matches!(e.reason, Reason::NoGh | Reason::SignedOut | Reason::OldGh) => {
                return Ok(PrListResult { prs: Vec::new(), more: false, gh: self.gh_status(false).await });
            }
            Err(e) => return Err(scm_refusal(e)),
        };
        // A thread whose folder is on that repository and whose branch is the head.
        let heads: Vec<(String, String, String)> = self
            .source
            .lock_known()
            .iter()
            .filter_map(|(id, k)| {
                Some((id.clone(), k.status.github.as_ref()?.repo.clone(), k.status.branch.clone()?))
            })
            .collect();
        let more = rows.len() >= MAX_PR_ROWS;
        self.source.list(rows.iter().take(MAX_PR_ROWS).map(|r| (r.repo.clone(), r.number)), Instant::now());
        let prs = rows
            .into_iter()
            .take(MAX_PR_ROWS)
            .map(|row| {
                let thread_id = row.branch.as_ref().and_then(|branch| {
                    heads
                        .iter()
                        .find(|(_, repo, head)| *repo == row.repo && head == branch)
                        .map(|(id, ..)| id.clone())
                });
                PrListRow { row, thread_id }
            })
            .collect();
        Ok(PrListResult { prs, more, gh })
    }

    // ---- Pull request detail and "Ask <agent> to review it" (§X6) ----

    /// Whether `(repo, number)` may be read or named (§X6.1): `thread`'s own
    /// pull request (any thread's when none is named), as the host last read
    /// it, or one `pr.list` returned in the last [`PR_LISTED_MS`]. Never a
    /// client's word alone.
    pub(super) fn pr_known(&self, repo: &str, number: u32, thread: Option<&str>) -> bool {
        let key = repo_key(repo);
        let own = |k: &Known| {
            k.pr.is_some_and(|p| p.number == number)
                && k.status.github.as_ref().is_some_and(|g| repo_key(&repo_of(g)) == key)
        };
        let known = self.source.lock_known();
        let own_pr = match thread {
            Some(thread) => known.get(thread).is_some_and(own),
            None => known.values().any(own),
        };
        drop(known);
        own_pr || self.source.listed(repo, number, Instant::now())
    }

    /// Threads the host has read on `repo`: `(thread, its branch)`.
    fn threads_on(&self, repo: &str) -> Vec<(String, Option<String>)> {
        let key = repo_key(repo);
        self.source
            .lock_known()
            .iter()
            .filter(|(_, k)| k.status.github.as_ref().is_some_and(|g| repo_key(&repo_of(g)) == key))
            .map(|(id, k)| (id.clone(), k.status.branch.clone()))
            .collect()
    }

    /// Where `gh` reads a pull request: `thread`'s folder, else the folder of
    /// a thread on the repository, else (empty) the home folder.
    fn pr_cwd(&self, repo: &str, thread: Option<&str>) -> PathBuf {
        let on = self.threads_on(repo);
        let reg = self.lock_reg();
        let folder_of = |id: &str| {
            let entry = reg.threads.get(id)?;
            let folder = reg.folders.iter().find(|f| f.id == entry.info.folder_id)?;
            Some(PathBuf::from(&folder.path))
        };
        thread.and_then(folder_of).or_else(|| on.iter().find_map(|(id, _)| folder_of(id))).unwrap_or_default()
    }

    /// The detail with what the host knows of it: a thread on its repository
    /// and head branch, and a folder of a thread on its repository.
    fn place_detail(&self, detail: &mut PrDetail) {
        let on = self.threads_on(&detail.repo);
        let reg = self.lock_reg();
        let listed = |id: &String| reg.threads.contains_key(id);
        detail.thread_id = on
            .iter()
            .filter(|(id, _)| listed(id))
            .find(|(_, branch)| branch.as_deref() == Some(detail.pr.head.as_str()))
            .map(|(id, _)| id.clone());
        detail.folder_id =
            on.iter().find_map(|(id, _)| reg.threads.get(id).map(|e| e.info.folder_id.clone()));
    }

    /// `pr.detail` (§X6.3): the thread's branch's pull request, or a listed
    /// one. GitHub out of reach is `why: network` with the last detail read.
    pub(super) async fn pr_detail(self: &Arc<Self>, p: PrDetailParams) -> Result<PrDetailResult, RpcError> {
        if p.thread_id.as_deref().is_some_and(|t| !is_valid_thread_id(t)) {
            return Err(no_thread());
        }
        let gh = self.gh_status(false).await;
        let none = |gh: GhState, why: Option<PrWhy>| PrDetailResult { detail: None, gh, why };
        let (repo, number) = match (p.repo.clone(), p.number, p.thread_id.as_deref()) {
            (Some(repo), Some(number), thread) => {
                if number == 0 || !scm::gh::repo_ok(&repo) {
                    return Err(refusal(ErrorCode::BadRequest, "bad_request"));
                }
                if !self.pr_known(&repo, number, thread) {
                    return Err(refusal(ErrorCode::BadRequest, "not_listed"));
                }
                (repo, number)
            }
            (None, None, Some(thread)) => {
                let (spot, status) = self.git_refresh(thread).await?;
                let why = if status.repo != RepoState::Ok {
                    Some(PrWhy::NotRepo)
                } else if status.detached.is_some() || status.branch.is_none() {
                    Some(PrWhy::Detached)
                } else if status.github.is_none() {
                    Some(PrWhy::NotGithub)
                } else if status.upstream.is_none() {
                    Some(PrWhy::NoUpstream)
                } else {
                    None
                };
                let (Some(spot), Some(github), None) = (spot, status.github.clone(), why) else {
                    return Ok(none(gh, why));
                };
                if gh.gh != GhUse::Ok {
                    return Ok(none(gh, None));
                }
                let scm = self.scm()?;
                let repo = repo_of(&github);
                match scm.pr_for_branch(&spot, &status, p.refresh).await {
                    Ok(Some(pr)) => {
                        self.git_set_pr(thread, Some(&pr));
                        (repo, pr.number)
                    }
                    Ok(None) => {
                        self.git_set_pr(thread, None);
                        return Ok(none(gh, Some(PrWhy::NoPr)));
                    }
                    Err(e) if matches!(e.reason, Reason::NoGh | Reason::SignedOut | Reason::OldGh) => {
                        return Ok(none(self.gh_status(false).await, None));
                    }
                    Err(_) => {
                        let cached = status.branch.as_deref().and_then(|b| scm.cached_pr(&spot, b));
                        let mut detail = cached.and_then(|pr| scm.cached_pr_detail(&repo, pr.number));
                        if let Some(detail) = detail.as_mut() {
                            self.place_detail(detail);
                        }
                        return Ok(PrDetailResult { detail, gh, why: Some(PrWhy::Network) });
                    }
                }
            }
            _ => return Err(err(ErrorCode::BadRequest, "Name a thread or a pull request.")),
        };
        if gh.gh != GhUse::Ok {
            return Ok(none(gh, None));
        }
        let scm = self.scm()?.clone();
        let cwd = self.pr_cwd(&repo, p.thread_id.as_deref());
        match scm.pr_detail(&cwd, &repo, number, p.refresh).await {
            Ok(mut detail) => {
                self.place_detail(&mut detail);
                Ok(PrDetailResult { detail: Some(detail), gh, why: None })
            }
            Err(e) if matches!(e.reason, Reason::NoGh | Reason::SignedOut | Reason::OldGh) => {
                Ok(none(self.gh_status(false).await, None))
            }
            Err(e) if e.reason == Reason::NotGithub => Ok(none(gh, Some(PrWhy::NotGithub))),
            Err(e) if e.reason == Reason::BadRequest => Err(scm_refusal(e)),
            Err(_) => {
                let mut detail = scm.cached_pr_detail(&repo, number);
                if let Some(detail) = detail.as_mut() {
                    self.place_detail(detail);
                }
                Ok(PrDetailResult { detail, gh, why: Some(PrWhy::Network) })
            }
        }
    }

    /// `pr.diff` (§X6.3): a page of one of the detail's files, as the host
    /// last read the detail.
    pub(super) async fn pr_diff(self: &Arc<Self>, p: PrDiffParams) -> Result<GitPatchResult, RpcError> {
        if p.number == 0 || !scm::gh::repo_ok(&p.repo) || p.path.is_empty() || p.path.len() > MAX_DIFF_PATH {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        if p.thread_id.as_deref().is_some_and(|t| !is_valid_thread_id(t)) {
            return Err(no_thread());
        }
        if !self.pr_known(&p.repo, p.number, p.thread_id.as_deref()) {
            return Err(refusal(ErrorCode::BadRequest, "not_listed"));
        }
        let scm = self.scm()?.clone();
        let detail = scm
            .cached_pr_detail(&p.repo, p.number)
            .filter(|d| d.files.iter().any(|f| f.path == p.path))
            .ok_or_else(|| refusal(ErrorCode::BadRequest, "not_found"))?;
        let cwd = self.pr_cwd(&p.repo, p.thread_id.as_deref());
        let offset = p.offset.unwrap_or(0);
        match scm.pr_diff(&cwd, &p.repo, p.number, &detail.pr.head_oid, &p.path, offset).await {
            Ok(patch) => Ok(GitPatchResult {
                patch: patch.text,
                next: patch.next,
                truncated: patch.truncated,
                binary: patch.binary,
                names: Vec::new(),
                more_names: 0,
            }),
            Err(e) if e.reason == Reason::Large => Err(refusal(ErrorCode::Unavailable, "too_large")),
            Err(e) => Err(scm_refusal(e)),
        }
    }
}
