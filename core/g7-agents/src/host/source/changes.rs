// SPDX-License-Identifier: MPL-2.0
//! The folder's changes: patches, reviews, commits, pushes, fetches and branches.

use std::sync::Arc;

use super::rules::{Ask, check_may};
use super::{THREAD_BUSY, Where, Work, name_ok, read_only, reason_of, refusal, scm_refusal};
use crate::api::*;
use crate::host::Host;
use crate::host::scm::{self, Picks, Reason, ScmError, Spot, SwitchTo};
use crate::host::threads::err;

impl Host {
    pub(super) async fn folder_status(&self, folder_id: &str) -> Result<GitStatus, RpcError> {
        if self.scm.is_none() {
            return Ok(GitStatus::without(RepoState::NoGit));
        }
        match self.folder_spot(folder_id).await {
            Ok(spot) => self.scm()?.status(&spot).await.map_err(scm_refusal),
            Err(e) => match reason_of(&e) {
                Some("not_repo") => Ok(GitStatus::without(RepoState::None)),
                Some("refused") => Ok(GitStatus::without(RepoState::Refused)),
                Some("no_git") => Ok(GitStatus::without(RepoState::NoGit)),
                _ => Err(e),
            },
        }
    }

    pub(super) async fn git_patch(self: &Arc<Self>, p: GitPatchParams) -> Result<GitPatchResult, RpcError> {
        if p.path.is_empty() || p.path.len() > MAX_GIT_PATH {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        let (spot, known) = self.git_known(&p.thread_id).await?;
        let patch = self.scm()?.patch(&spot, &known, &p.path, p.offset.unwrap_or(0)).await.map_err(|e| {
            if e.reason == Reason::NotFound {
                let mut refused = refusal(ErrorCode::BadRequest, "not_found");
                refused.message = "That file isn't in the last status.".to_owned();
                refused
            } else {
                scm_refusal(e)
            }
        })?;
        Ok(GitPatchResult {
            patch: patch.text,
            next: patch.next,
            truncated: patch.truncated,
            binary: patch.binary,
            names: patch.names,
            more_names: patch.more_names,
        })
    }

    fn picks(paths: Vec<String>, all: bool) -> Result<Picks, RpcError> {
        if all {
            return Ok(Picks::All);
        }
        if paths.is_empty() {
            return Err(refusal(ErrorCode::BadRequest, "nothing"));
        }
        if paths.len() > MAX_COMMIT_PATHS || paths.iter().any(|p| p.is_empty() || p.len() > MAX_GIT_PATH) {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        Ok(Picks::Paths(paths))
    }

    pub(super) async fn git_review(
        self: &Arc<Self>,
        p: GitReviewParams,
    ) -> Result<GitReviewResult, RpcError> {
        let picks = Self::picks(p.paths, p.all)?;
        let (spot, known) = self.git_known(&p.thread_id).await?;
        let review = self.scm()?.review(&spot, &known, &picks).await.map_err(scm_refusal)?;
        Ok(GitReviewResult {
            review: review.id,
            fingerprint: review.fingerprint,
            files: review
                .files
                .into_iter()
                .map(|f| ReviewedFile { path: f.path, bytes: f.bytes, folder: f.folder, entries: f.entries })
                .collect(),
            pc_only: review.pc_only,
        })
    }

    /// The thread may change its folder now: it exists, can be continued,
    /// doesn't work or wait, and no other thread or session works in the
    /// same work tree.
    async fn may_change(self: &Arc<Self>, thread_id: &str, w: &Where, spot: &Spot) -> Result<(), RpcError> {
        if w.readonly {
            return Err(read_only());
        }
        if w.running {
            return Err(refusal(ErrorCode::Busy, THREAD_BUSY));
        }
        self.check_shared(thread_id, spot).await
    }

    pub(super) async fn git_commit(
        self: &Arc<Self>,
        kind: ClientKind,
        p: GitCommitParams,
    ) -> Result<Job, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Commit)?;
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        if by.kind == OriginKind::Phone && p.review.is_none() {
            return Err(err(ErrorCode::Denied, "A phone commits what it has read: review the files first."));
        }
        let message = p.message.trim().to_owned();
        if message.is_empty() || message.len() > MAX_COMMIT_MESSAGE || message.contains('\0') {
            return Err(refusal(ErrorCode::BadRequest, "bad_message"));
        }
        if p.review.as_deref().is_some_and(|r| r.len() != 16 || !is_valid_id(r)) {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        let picks = Self::picks(p.paths, p.all)?;
        let w = self.git_where(&p.thread_id)?;
        if w.readonly {
            return Err(read_only());
        }
        if w.running {
            return Err(refusal(ErrorCode::Busy, THREAD_BUSY));
        }
        let (spot, status) = self.git_fresh(&p.thread_id).await?;
        self.may_change(&p.thread_id, &w, &spot).await?;
        let refused = if status.locked {
            Some(Reason::GitBusy)
        } else if status.doing.is_some() {
            Some(Reason::Doing)
        } else if status.detached.is_some() {
            Some(Reason::Detached)
        } else if status.conflicts > 0 {
            Some(Reason::Conflicts)
        } else if status.total == 0 {
            Some(Reason::Nothing)
        } else {
            None
        };
        if let Some(reason) = refused {
            return Err(scm_refusal(ScmError::new(reason)));
        }
        let (id, lines, stop) = self.open_job(&p.thread_id, JobKind::Commit, by, spot.top())?;
        let scm = self.scm()?.clone();
        let branch = status.branch.clone();
        let review = p.review;
        let work: Work = Box::pin(async move {
            let made = scm.commit(&spot, &status, &picks, &message, review.as_deref(), &lines, &stop).await?;
            Ok(JobResult {
                oid7: Some(made.oid7),
                subject: Some(clean_cut(&made.subject, 200).0),
                files: Some(made.files),
                branch,
                ..JobResult::default()
            })
        });
        Ok(self.run_job(id, work).0)
    }

    pub(super) async fn git_push(
        self: &Arc<Self>,
        kind: ClientKind,
        p: GitPushParams,
    ) -> Result<Job, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Push)?;
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        if p.remote.as_deref().is_some_and(|r| !name_ok(r, MAX_REMOTE_NAME)) {
            return Err(refusal(ErrorCode::BadRequest, "not_found"));
        }
        // A push changes no file: it may go while a thread works.
        let (spot, status) = self.git_fresh(&p.thread_id).await?;
        let refused = if status.locked {
            Some(ScmError::new(Reason::GitBusy))
        } else if status.unborn {
            Some(ScmError::new(Reason::NoCommits))
        } else if status.detached.is_some() || status.branch.is_none() {
            Some(ScmError::new(Reason::Detached))
        } else if status.remotes.is_empty() {
            Some(ScmError::new(Reason::NoRemote))
        } else if let Some(asked) = &p.remote {
            (!status.remotes.iter().any(|r| &r.name == asked)).then(|| ScmError::new(Reason::NotFound))
        } else if status.remote.is_none() {
            let names = status.remotes.iter().map(|r| r.name.clone()).collect();
            Some(ScmError::with_lines(Reason::PickRemote, names))
        } else {
            None
        };
        if let Some(e) = refused {
            return Err(scm_refusal(e));
        }
        let (id, lines, stop) = self.open_job(&p.thread_id, JobKind::Push, by, spot.top())?;
        let scm = self.scm()?.clone();
        let remote = p.remote;
        let work: Work = Box::pin(async move {
            let pushed = scm.push(&spot, remote.as_deref(), &lines, &stop).await?;
            Ok(JobResult {
                branch: Some(pushed.branch),
                remote: Some(pushed.remote),
                up_to_date: pushed.up_to_date,
                ..JobResult::default()
            })
        });
        Ok(self.run_job(id, work).0)
    }

    pub(super) async fn git_fetch(
        self: &Arc<Self>,
        kind: ClientKind,
        p: GitFetchParams,
    ) -> Result<Job, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Fetch)?;
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        let (spot, status) = self.git_fresh(&p.thread_id).await?;
        if status.remotes.is_empty() {
            return Err(scm_refusal(ScmError::new(Reason::NoRemote)));
        }
        if status.remote.is_none() {
            let names = status.remotes.iter().map(|r| r.name.clone()).collect();
            return Err(scm_refusal(ScmError::with_lines(Reason::PickRemote, names)));
        }
        let (id, lines, _stop) = self.open_job(&p.thread_id, JobKind::Fetch, by, spot.top())?;
        let scm = self.scm()?.clone();
        let remote = status.remote.clone();
        let work: Work = Box::pin(async move {
            scm.fetch(&spot, &lines).await?;
            Ok(JobResult { remote, ..JobResult::default() })
        });
        Ok(self.run_job(id, work).0)
    }

    pub(super) async fn git_branches(
        self: &Arc<Self>,
        p: GitBranchesParams,
    ) -> Result<GitBranchesResult, RpcError> {
        if p.query.as_ref().is_some_and(|q| q.len() > MAX_BRANCH_QUERY) {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        let spot = match (p.thread_id, p.folder_id) {
            (Some(thread), None) => self.git_known(&thread).await?.0,
            (None, Some(folder)) => self.folder_spot(&folder).await?,
            _ => return Err(err(ErrorCode::BadRequest, "Name a thread or a folder.")),
        };
        let found = self.scm()?.branches(&spot, p.query.as_deref()).await.map_err(scm_refusal)?;
        Ok(GitBranchesResult { branches: found.branches, more: found.more, current: found.current })
    }

    pub(super) async fn git_switch(
        self: &Arc<Self>,
        kind: ClientKind,
        p: GitSwitchParams,
    ) -> Result<Job, RpcError> {
        check_may(kind, p.by.as_ref(), Ask::Branch)?;
        if p.carry {
            check_may(kind, p.by.as_ref(), Ask::Carry)?;
        }
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        if p.create && p.track {
            return Err(refusal(ErrorCode::BadRequest, "bad_request"));
        }
        if !name_ok(&p.branch, MAX_BRANCH_NAME) {
            return Err(refusal(ErrorCode::BadRequest, if p.create { "bad_name" } else { "not_found" }));
        }
        let w = self.git_where(&p.thread_id)?;
        if w.worktree.is_some() {
            return Err(scm_refusal(ScmError::new(Reason::InWorktree)));
        }
        if w.readonly {
            return Err(read_only());
        }
        if w.running {
            return Err(refusal(ErrorCode::Busy, THREAD_BUSY));
        }
        let (spot, status) = self.git_fresh(&p.thread_id).await?;
        self.may_change(&p.thread_id, &w, &spot).await?;
        let refused = if status.locked {
            Some(Reason::GitBusy)
        } else if status.doing.is_some() {
            Some(Reason::Doing)
        } else if p.create && !scm::new_name_ok(&p.branch) {
            Some(Reason::BadName)
        } else if status.total > 0 && !p.carry {
            Some(Reason::Dirty)
        } else {
            None
        };
        if let Some(reason) = refused {
            return Err(scm_refusal(ScmError::new(reason)));
        }
        let to = if p.create {
            SwitchTo::New(p.branch.clone())
        } else if p.track {
            SwitchTo::Track(p.branch.clone())
        } else {
            SwitchTo::Local(p.branch.clone())
        };
        let (id, lines, _stop) = self.open_job(&p.thread_id, JobKind::Switch, by, spot.top())?;
        let scm = self.scm()?.clone();
        let (carry, created) = (p.carry, p.create);
        let work: Work = Box::pin(async move {
            let branch = scm.switch(&spot, &to, carry, &lines).await?;
            Ok(JobResult { branch: Some(branch), created, ..JobResult::default() })
        });
        Ok(self.run_job(id, work).0)
    }
}
