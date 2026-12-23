// SPDX-License-Identifier: MPL-2.0
//! The [`Node`]'s calls: what a PC's platform reports, and what a phone asks
//! for.

use std::{sync::Arc, time::Duration};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{
        AgentBranches, AgentGit, AgentGitBranchesRequest, AgentGitChanged, AgentGitCommitRequest,
        AgentGitJobRequest, AgentGitPatch, AgentGitPatchRequest, AgentGitPushRequest, AgentGitReview,
        AgentGitReviewRequest, AgentGitSwitchRequest, AgentGitThread, AgentJob, AgentPrCreateRequest,
        AgentPrDetail, AgentPrDetailRequest, AgentPrDiffRequest, AgentPrListRequest, AgentPrRows,
        AgentPrView, AgentPrViewRequest, AgentThread, AgentWriteRequest, agent, clean_typed_text, git,
        one_line, types,
    },
};

use super::{
    now_ms,
    serve::{send_changed, send_progress},
};
use crate::{
    Error, Node, Result,
    agent_history::{Cached, with_cache},
    agents,
    node::Shared,
};

fn invalid(what: &str) -> Error {
    agents::invalid(what)
}

async fn paged<T>(shared: &Arc<Shared>, peer: DeviceId, t: &str, body: &impl serde::Serialize) -> Result<T>
where
    T: g7link_protocol::lanes::Paged + serde::de::DeserializeOwned + Send + 'static,
{
    agents::request_paged_of(shared, peer, Envelope::new(t, body)?, agent::HOST).await
}

async fn single<T: serde::de::DeserializeOwned>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    t: &str,
    body: &impl serde::Serialize,
) -> Result<T> {
    agents::request_of(shared, peer, Envelope::new(t, body)?, agent::HOST).await
}

/// A job a PC answered with, checked.
async fn job(
    shared: &Arc<Shared>,
    peer: DeviceId,
    t: &str,
    body: &impl serde::Serialize,
) -> Result<AgentJob> {
    let job: AgentJob = single(shared, peer, t, body).await?;
    job.sanitized().ok_or_else(|| invalid(&format!("{t} reply")))
}

/// The node's §8 methods. PC: what the platform pushes. Phone: requests to
/// a PC (`peer`) and each thread's last strip.
impl Node {
    /// PC: a thread's folder changed (the host's `git.changed`): every phone
    /// with the `agents` toggle on gets its strip (`agent.git`).
    pub async fn agent_git_changed(&self, change: AgentGitChanged) -> Result<()> {
        send_changed(self.shared(), change)
    }

    /// PC: a job's new lines and where it stands (the host's
    /// `git.progress`), at most 4 a second; `by` is the device that asked
    /// for it (`None`: this PC). Each phone gets its newest 40 lines.
    pub async fn agent_git_progress(&self, job: AgentJob, by: Option<DeviceId>) -> Result<()> {
        send_progress(self.shared(), job, by)
    }

    /// Test hook: makes the reviews phones made `by` older.
    #[doc(hidden)]
    pub fn debug_age_agent_reviews(&self, by: Duration) {
        self.shared().agents.git.age(by);
    }

    /// Phone: a thread's folder's status: at most 500 files, relative paths,
    /// no remote's URL. Its strip is kept for reading offline.
    pub async fn agent_git_status(&self, peer: DeviceId, thread: String) -> Result<AgentGit> {
        let body = AgentGitThread { thread };
        if !body.is_valid() {
            return Err(invalid("agent.git.status"));
        }
        let shared = self.shared();
        let reply: AgentGit = paged(shared, peer, types::AGENT_GIT_STATUS, &body).await?;
        let status = reply.sanitized().ok_or_else(|| invalid("agent.git.status reply"))?;
        let (strip, now) = (AgentGitChanged::of(body.thread, &status), now_ms());
        with_cache(shared, move |cache| cache.save_git_status(&peer, &strip, now)).await;
        Ok(status)
    }

    /// Phone: one listed file's uncommitted patch, at most 1 MiB
    /// (`truncated` past that); an untracked folder's first names instead.
    /// With `review`, the PC counts the file read once all of it went.
    pub async fn agent_git_patch(
        &self,
        peer: DeviceId,
        thread: String,
        path: String,
        review: Option<String>,
    ) -> Result<AgentGitPatch> {
        let body = AgentGitPatchRequest { thread, path, review };
        if !body.is_valid() {
            return Err(invalid("agent.git.patch"));
        }
        let reply: AgentGitPatch = paged(self.shared(), peer, types::AGENT_GIT_PATCH, &body).await?;
        Ok(reply.sanitized())
    }

    /// Phone: pins 1 to 200 listed files before reading and committing them.
    pub async fn agent_git_review(
        &self,
        peer: DeviceId,
        thread: String,
        paths: Vec<String>,
    ) -> Result<AgentGitReview> {
        let body = AgentGitReviewRequest { thread, paths };
        if !body.is_valid() {
            return Err(invalid("agent.git.review"));
        }
        let reply: AgentGitReview = paged(self.shared(), peer, types::AGENT_GIT_REVIEW, &body).await?;
        reply.sanitized().ok_or_else(|| invalid("agent.git.review reply"))
    }

    /// Phone: commits the files of `review`, every one read whole on this
    /// phone, with `message` (cleaned here: 1 to 8,192 bytes).
    pub async fn agent_git_commit(
        &self,
        peer: DeviceId,
        thread: String,
        review: String,
        message: String,
    ) -> Result<AgentJob> {
        let message = clean_typed_text(&message).trim().to_owned();
        let body = AgentGitCommitRequest { thread, review, message };
        if !body.is_valid() {
            return Err(invalid("agent.git.commit"));
        }
        job(self.shared(), peer, types::AGENT_GIT_COMMIT, &body).await
    }

    /// Phone: pushes the thread's branch (`remote` after a `pick_remote`).
    /// `Denied` while the PC's `agent_push` is off for this phone.
    pub async fn agent_git_push(
        &self,
        peer: DeviceId,
        thread: String,
        remote: Option<String>,
    ) -> Result<AgentJob> {
        let body = AgentGitPushRequest { thread, remote };
        if !body.is_valid() {
            return Err(invalid("agent.git.push"));
        }
        job(self.shared(), peer, types::AGENT_GIT_PUSH, &body).await
    }

    /// Phone: fetches the thread's branch's remote.
    pub async fn agent_git_fetch(&self, peer: DeviceId, thread: String) -> Result<AgentJob> {
        let body = AgentGitThread { thread };
        if !body.is_valid() {
            return Err(invalid("agent.git.fetch"));
        }
        job(self.shared(), peer, types::AGENT_GIT_FETCH, &body).await
    }

    /// Phone: the branches, local first, matching `query` (one line, 100 bytes).
    pub async fn agent_git_branches(
        &self,
        peer: DeviceId,
        thread: String,
        query: Option<String>,
    ) -> Result<AgentBranches> {
        let query = query.map(|q| one_line(&q).trim().to_owned()).filter(|q| !q.is_empty());
        let body = AgentGitBranchesRequest { thread, query };
        if !body.is_valid() {
            return Err(invalid("agent.git.branches"));
        }
        let reply: AgentBranches = paged(self.shared(), peer, types::AGENT_GIT_BRANCHES, &body).await?;
        Ok(reply.sanitized())
    }

    /// Phone: switches to a listed branch, one only on a remote (`track`),
    /// or a new one (`create`). Only while nothing is changed: the PC
    /// refuses with `dirty` otherwise.
    pub async fn agent_git_switch(
        &self,
        peer: DeviceId,
        thread: String,
        branch: String,
        create: bool,
        track: bool,
    ) -> Result<AgentJob> {
        let body = AgentGitSwitchRequest { thread, branch, create, track, carry: false };
        if !body.is_valid() {
            return Err(invalid("agent.git.switch"));
        }
        job(self.shared(), peer, types::AGENT_GIT_SWITCH, &body).await
    }

    /// Phone: a job as it stands, with its newest 40 lines.
    pub async fn agent_git_job(&self, peer: DeviceId, job_id: String) -> Result<AgentJob> {
        let body = AgentGitJobRequest { job: job_id, stop: false };
        if !body.is_valid() {
            return Err(invalid("agent.git.job"));
        }
        job(self.shared(), peer, types::AGENT_GIT_JOB, &body).await
    }

    /// Phone: stops a job this phone started (a commit's hooks, a push).
    pub async fn agent_git_stop(&self, peer: DeviceId, job_id: String) -> Result<AgentJob> {
        let body = AgentGitJobRequest { job: job_id, stop: true };
        if !body.is_valid() {
            return Err(invalid("agent.git.job"));
        }
        job(self.shared(), peer, types::AGENT_GIT_JOB, &body).await
    }

    /// Phone: the thread's branch's pull request; `refresh` reads GitHub now.
    pub async fn agent_pr_view(&self, peer: DeviceId, thread: String, refresh: bool) -> Result<AgentPrView> {
        let body = AgentPrViewRequest { thread, refresh };
        if !body.is_valid() {
            return Err(invalid("agent.pr.view"));
        }
        let view: AgentPrView = single(self.shared(), peer, types::AGENT_PR_VIEW, &body).await?;
        view.sanitized().ok_or_else(|| invalid("agent.pr.view reply"))
    }

    /// Phone: opens a pull request from the thread's pushed branch.
    /// `Denied` while the PC's `agent_push` is off for this phone.
    pub async fn agent_pr_create(&self, peer: DeviceId, request: AgentPrCreateRequest) -> Result<AgentJob> {
        let mut body = request;
        body.title = one_line(&body.title).trim().to_owned();
        body.body = clean_typed_text(&body.body);
        if !body.is_valid() {
            return Err(invalid("agent.pr.create"));
        }
        job(self.shared(), peer, types::AGENT_PR_CREATE, &body).await
    }

    /// Phone: the open pull requests that are mine, wait for my review, or
    /// are of one folder's repository.
    pub async fn agent_pr_list(&self, peer: DeviceId, request: AgentPrListRequest) -> Result<AgentPrRows> {
        if !request.is_valid() {
            return Err(invalid("agent.pr.list"));
        }
        let rows: AgentPrRows = paged(self.shared(), peer, types::AGENT_PR_LIST, &request).await?;
        rows.sanitized().ok_or_else(|| invalid("agent.pr.list reply"))
    }

    /// Phone: asks the thread's agent to write a commit message or a pull
    /// request (`purpose`, one of [`git::purpose`]); its answer comes as the
    /// thread's `wrote`.
    pub async fn agent_write(&self, peer: DeviceId, thread: String, purpose: String) -> Result<AgentThread> {
        let body = AgentWriteRequest { thread, purpose, pr: None };
        if !body.is_valid() {
            return Err(invalid("agent.write"));
        }
        let shared = self.shared();
        let thread: AgentThread = single(shared, peer, types::AGENT_WRITE, &body).await?;
        let thread = thread.sanitized().ok_or_else(|| invalid("agent.write reply"))?;
        crate::agent_history::thread_arrived(shared, peer, &thread).await;
        Ok(thread)
    }

    /// Phone: a pull request's description, changed files (300), checks and
    /// conversation (the newest 50): the thread's branch's (`thread`), or
    /// one `agent_pr_list` listed (`repo` and `number`). GitHub that can't
    /// be reached is `why: "network"` with the last detail read.
    pub async fn agent_pr_detail(
        &self,
        peer: DeviceId,
        request: AgentPrDetailRequest,
    ) -> Result<AgentPrDetail> {
        if !request.is_valid() {
            return Err(invalid(types::AGENT_PR_DETAIL));
        }
        let detail: AgentPrDetail = paged(self.shared(), peer, types::AGENT_PR_DETAIL, &request).await?;
        detail.sanitized().ok_or_else(|| invalid("agent.pr.detail reply"))
    }

    /// Phone: one listed file's diff in a pull request, at most 1 MiB
    /// (`truncated` past that).
    pub async fn agent_pr_diff(
        &self,
        peer: DeviceId,
        repo: String,
        number: u32,
        path: String,
    ) -> Result<AgentGitPatch> {
        let body = AgentPrDiffRequest { repo, number, path };
        if !body.is_valid() {
            return Err(invalid(types::AGENT_PR_DIFF));
        }
        let reply: AgentGitPatch = paged(self.shared(), peer, types::AGENT_PR_DIFF, &body).await?;
        Ok(AgentGitPatch { names: Vec::new(), more_names: 0, ..reply.sanitized() })
    }

    /// Phone: "Ask <agent> to review it": the PC sends its fixed message,
    /// naming pull request `pr` by number and link, in the thread. `BUSY`
    /// unless the thread is idle with nothing queued.
    pub async fn agent_ask_review(&self, peer: DeviceId, thread: String, pr: u32) -> Result<AgentThread> {
        let body = AgentWriteRequest { thread, purpose: git::purpose::REVIEW.to_owned(), pr: Some(pr) };
        if !body.is_valid() {
            return Err(invalid(types::AGENT_WRITE));
        }
        let shared = self.shared();
        let thread: AgentThread = single(shared, peer, types::AGENT_WRITE, &body).await?;
        let thread = thread.sanitized().ok_or_else(|| invalid("agent.write reply"))?;
        crate::agent_history::thread_arrived(shared, peer, &thread).await;
        Ok(thread)
    }

    /// Phone: a thread's strip as last seen, at once and offline.
    pub async fn agent_cached_git(
        &self,
        pc: DeviceId,
        thread: String,
    ) -> Result<Cached<Option<AgentGitChanged>>> {
        crate::agent_history::cache_call(self.shared(), move |cache| cache.git(&pc, &thread)).await
    }
}
