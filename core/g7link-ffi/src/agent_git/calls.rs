// SPDX-License-Identifier: MPL-2.0
//! The phone's calls to a PC, each answered in these records.

use g7link_core as core;

use super::{
    AgentCachedGit,
    job::{AgentJob, job_or_internal},
    malformed,
    pull_request::{AgentPrDetail, AgentPrRows, AgentPrView},
    status::{AgentBranches, AgentGit, AgentGitPatch, AgentGitReview},
    words::{AgentPrShow, AgentWritePurpose},
};
use crate::{AgentThread, G7LinkNode, Result, ms, parse_id};

// Errors as the other agent methods: `Denied` when the PC's `agents` toggle
// is off for this phone, and for a push or a pull request while its
// `agent_push` is off, or a commit of a review not read whole here;
// `NotFound` an unknown thread or job, or a review the PC no longer keeps
// (read the files again); `Internal` for the rest (a reason starting `BUSY`
// while git or the thread is busy).
#[uniffi::export]
impl G7LinkNode {
    /// The thread's folder's git status.
    pub async fn agent_git_status(&self, id: String, thread: String) -> Result<AgentGit> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let status = self.run(async move { node.agent_git_status(id, thread).await }).await?;
        AgentGit::from_core(status).ok_or_else(|| malformed("agent.git.status"))
    }

    /// One listed file's uncommitted patch. With `review`, the PC counts the
    /// file read once all of it reached this phone (show it to its end).
    #[uniffi::method(default(review = None))]
    pub async fn agent_git_patch(
        &self,
        id: String,
        thread: String,
        path: String,
        review: Option<String>,
    ) -> Result<AgentGitPatch> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let p = self.run(async move { node.agent_git_patch(id, thread, path, review).await }).await?;
        Ok(AgentGitPatch {
            patch: p.patch,
            truncated: p.truncated,
            binary: p.binary,
            names: p.names,
            more_names: p.more_names,
        })
    }

    /// Pins 1 to 200 listed files as they are now, before they're read and committed.
    pub async fn agent_git_review(
        &self,
        id: String,
        thread: String,
        paths: Vec<String>,
    ) -> Result<AgentGitReview> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        Ok(self.run(async move { node.agent_git_review(id, thread, paths).await }).await?.into())
    }

    /// Commits the files of `review` with `message` (1 to 8,192 bytes). A
    /// job that couldn't start comes back already `Failed`, with its reason.
    pub async fn agent_git_commit(
        &self,
        id: String,
        thread: String,
        review: String,
        message: String,
    ) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        job_or_internal(
            self.run(async move { node.agent_git_commit(id, thread, review, message).await }).await?,
        )
    }

    /// Pushes the thread's branch; `remote` after a `pick_remote`.
    #[uniffi::method(default(remote = None))]
    pub async fn agent_git_push(
        &self,
        id: String,
        thread: String,
        remote: Option<String>,
    ) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        job_or_internal(self.run(async move { node.agent_git_push(id, thread, remote).await }).await?)
    }

    /// Fetches the branch's remote (Refresh).
    pub async fn agent_git_fetch(&self, id: String, thread: String) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        job_or_internal(self.run(async move { node.agent_git_fetch(id, thread).await }).await?)
    }

    /// The branches whose names hold `query`.
    #[uniffi::method(default(query = None))]
    pub async fn agent_git_branches(
        &self,
        id: String,
        thread: String,
        query: Option<String>,
    ) -> Result<AgentBranches> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        Ok(self.run(async move { node.agent_git_branches(id, thread, query).await }).await?.into())
    }

    /// Switches to a listed branch, one only on a remote (`track`), or a new
    /// one (`create`); only while nothing is changed (else `dirty`).
    #[uniffi::method(default(create = false, track = false))]
    pub async fn agent_git_switch(
        &self,
        id: String,
        thread: String,
        branch: String,
        create: bool,
        track: bool,
    ) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        job_or_internal(
            self.run(async move { node.agent_git_switch(id, thread, branch, create, track).await }).await?,
        )
    }

    /// A job as it stands now.
    pub async fn agent_git_job(&self, id: String, job: String) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        job_or_internal(self.run(async move { node.agent_git_job(id, job).await }).await?)
    }

    /// Stops a job this phone started (`mine`).
    pub async fn agent_git_stop(&self, id: String, job: String) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        job_or_internal(self.run(async move { node.agent_git_stop(id, job).await }).await?)
    }

    /// The thread's branch's pull request; `refresh` reads GitHub now.
    #[uniffi::method(default(refresh = false))]
    pub async fn agent_pr_view(&self, id: String, thread: String, refresh: bool) -> Result<AgentPrView> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let view = self.run(async move { node.agent_pr_view(id, thread, refresh).await }).await?;
        AgentPrView::from_core(view).ok_or_else(|| malformed("agent.pr.view"))
    }

    /// Opens a pull request from the thread's pushed branch into `base` (null:
    /// the repository's default).
    #[uniffi::method(default(base = None, draft = false))]
    pub async fn agent_pr_create(
        &self,
        id: String,
        thread: String,
        title: String,
        body: String,
        base: Option<String>,
        draft: bool,
    ) -> Result<AgentJob> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let request = core::AgentPrCreateRequest { thread, title, body, base, draft };
        job_or_internal(self.run(async move { node.agent_pr_create(id, request).await }).await?)
    }

    /// The open pull requests: mine, waiting for my review, or a folder's
    /// (`Folder` with `folder`, its id from the catalog; only then).
    #[uniffi::method(default(folder = None, refresh = false))]
    pub async fn agent_pr_list(
        &self,
        id: String,
        show: AgentPrShow,
        folder: Option<String>,
        refresh: bool,
    ) -> Result<AgentPrRows> {
        use core::pr::show as words;
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let show = match show {
            AgentPrShow::Mine => words::MINE,
            AgentPrShow::Review => words::REVIEW,
            AgentPrShow::Folder => words::FOLDER,
        };
        let request = core::AgentPrListRequest { show: show.to_owned(), folder, refresh };
        let rows = self.run(async move { node.agent_pr_list(id, request).await }).await?;
        AgentPrRows::from_core(rows).ok_or_else(|| malformed("agent.pr.list"))
    }

    /// "Ask <agent> to write it": the PC sends its fixed message in the
    /// thread; the answer comes as the thread's `wrote`.
    pub async fn agent_ask(
        &self,
        id: String,
        thread: String,
        purpose: AgentWritePurpose,
    ) -> Result<AgentThread> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let purpose = purpose.wire().to_owned();
        let thread = self.run(async move { node.agent_write(id, thread, purpose).await }).await?;
        AgentThread::from_core(thread).ok_or_else(|| malformed("agent.write"))
    }

    /// A pull request's detail: the thread's branch's (`thread`), or one
    /// `agent_pr_list` listed (`repo` and `number`, both or neither). Read
    /// only; GitHub that can't be reached is `why` `Network` with the last
    /// detail read, never an error.
    #[uniffi::method(default(thread = None, repo = None, number = None, refresh = false))]
    pub async fn agent_pr_detail(
        &self,
        id: String,
        thread: Option<String>,
        repo: Option<String>,
        number: Option<u32>,
        refresh: bool,
    ) -> Result<AgentPrDetail> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let request = core::AgentPrDetailRequest { thread, repo, number, refresh };
        let detail = self.run(async move { node.agent_pr_detail(id, request).await }).await?;
        AgentPrDetail::from_core(detail).ok_or_else(|| malformed("agent.pr.detail"))
    }

    /// One listed file's diff in a pull request ("Pull request" scope of the
    /// diff view), at most 1 MiB (`truncated`: "Only the first part of this
    /// diff is shown.").
    pub async fn agent_pr_diff(
        &self,
        id: String,
        repo: String,
        number: u32,
        path: String,
    ) -> Result<AgentGitPatch> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let p = self.run(async move { node.agent_pr_diff(id, repo, number, path).await }).await?;
        Ok(AgentGitPatch {
            patch: p.patch,
            truncated: p.truncated,
            binary: p.binary,
            names: p.names,
            more_names: p.more_names,
        })
    }

    /// "Ask <agent> to review it", after the user confirmed: the PC sends
    /// one fixed message in the thread naming pull request `number` by
    /// number and link. Nothing is posted to GitHub.
    pub async fn agent_pr_ask(&self, id: String, thread: String, number: u32) -> Result<AgentThread> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let thread = self.run(async move { node.agent_ask_review(id, thread, number).await }).await?;
        AgentThread::from_core(thread).ok_or_else(|| malformed("agent.write"))
    }

    /// A thread's strip as saved on this phone, at once and offline.
    pub async fn agent_cached_git(&self, id: String, thread: String) -> Result<AgentCachedGit> {
        let id = parse_id(&id)?;
        let node = self.node.clone();
        let cached = self.run(async move { node.agent_cached_git(id, thread).await }).await?;
        Ok(AgentCachedGit { strip: cached.value.map(Into::into), saved_ms: cached.saved_ms.map(ms) })
    }
}
