// SPDX-License-Identifier: MPL-2.0
//! Source control on a PC's agent threads, from a phone
//! (`docs/protocol/agents.md` §8): the folder's status and uncommitted diff,
//! reviewing files and committing them, push and fetch, branches, the
//! branch's pull request and the lists of them, and "Ask <agent> to write
//! it"; and (§13) a pull request's detail and diff, read-only, and "Ask
//! <agent> to review it".
//!
//! PC side: the core checks the toggles and every limit before anything
//! reaches the platform, and enforces what a phone may do. A commit goes
//! only after the PC gave this phone every file of its review whole: the
//! core keeps each phone's reviews (4, 10 minutes each), counts a file read
//! when the last part of its patch was written to the phone, passes the
//! host the review's own paths, never the phone's, and lets a review commit
//! once. Push and opening a pull request need the phone's `agent_push`
//! toggle, read again for each request. A switch that takes changes along,
//! a merge, a worktree and "keep in step" have no message at all. Every
//! answer is made to fit the phone: no URL, no absolute path, no worktree
//! path, no folder on the PC by its path. Phone side: it sends the
//! requests, keeps each thread's last strip for reading offline, and turns
//! what arrives into [`NodeEvent`]s.

mod requests;
mod reviews;
mod serve;

use std::sync::Arc;

pub use g7link_protocol::messages::{
    AgentBranch, AgentBranches, AgentCheck, AgentCheckCounts, AgentGhState, AgentGit,
    AgentGitBranchesRequest, AgentGitChanged, AgentGitCommitRequest, AgentGitFile, AgentGitHub,
    AgentGitJobRequest, AgentGitLast, AgentGitPatch, AgentGitPatchRequest, AgentGitProgress,
    AgentGitPushRequest, AgentGitRemote, AgentGitReview, AgentGitReviewFile, AgentGitReviewRequest,
    AgentGitSwitchRequest, AgentGitThread, AgentGitWorktree, AgentJob, AgentJobError, AgentJobResult,
    AgentPrBrief, AgentPrComment, AgentPrCreateRequest, AgentPrDetail, AgentPrDetailRequest,
    AgentPrDiffRequest, AgentPrFile, AgentPrInfo, AgentPrListRequest, AgentPrRow, AgentPrRows, AgentPrView,
    AgentPrViewRequest, AgentWriteRequest, AgentWrote, clean_typed_text, git, is_branch_name,
    is_commit_message, is_git_job_id, is_https_url, is_pr_repo, is_remote_name, is_review_token, pr,
};
use g7link_protocol::{
    DeviceId, Envelope,
    messages::{agent, types},
};

use crate::{agent_history::with_cache, events::NodeEvent, node::Shared};

pub(crate) use reviews::Reviews;
pub(crate) use serve::{handle_request, is_event, is_request, may_push, push_toggled};

/// One page of a file's uncommitted patch as the host gives it
/// (`git.patch`): ask again from `next` for the rest. An untracked folder
/// has no patch but the first names inside it.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct AgentGitPatchPage {
    pub patch: String,
    pub next: Option<u64>,
    pub truncated: bool,
    pub binary: bool,
    pub names: Vec<String>,
    pub more_names: u32,
}

/// Never prints the patch or a name.
impl std::fmt::Debug for AgentGitPatchPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitPatchPage")
            .field("bytes", &self.patch.len())
            .field("next", &self.next)
            .field("truncated", &self.truncated)
            .field("binary", &self.binary)
            .field("names", &self.names.len())
            .field("more_names", &self.more_names)
            .finish()
    }
}

/// One file of the host's review (`git.review`): its size on disk, and an
/// untracked folder's entries.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct AgentGitReviewedFile {
    pub path: String,
    pub bytes: u64,
    pub folder: bool,
    pub entries: u32,
}

/// Never prints the path.
impl std::fmt::Debug for AgentGitReviewedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentGitReviewedFile")
            .field("bytes", &self.bytes)
            .field("folder", &self.folder)
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

/// The host's review (`git.review`): `review` is its id, passed back as
/// `git.commit`'s `review`; `pc_only` when a folder is too large for anyone
/// but the PC to commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentGitReviewed {
    pub review: String,
    pub files: Vec<AgentGitReviewedFile>,
    pub pc_only: bool,
}

fn now_ms() -> u64 {
    u64::try_from(crate::now_unix_ms()).unwrap_or(0)
}

// ---- Phone side: what arrives ----

/// Phone: one of §8's events from `peer`.
pub(crate) async fn handle_event(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) {
    if !shared.we_offer(agent::REMOTE) {
        return;
    }
    match env.t.as_str() {
        types::AGENT_GIT => {
            if let Ok(change) = env.body::<AgentGitChanged>()
                && change.is_valid()
                && let Some(change) = change.sanitized()
            {
                let (saved, now) = (change.clone(), now_ms());
                with_cache(shared, move |cache| cache.save_git(&peer, &saved, now)).await;
                shared.emit(NodeEvent::AgentGit { device: peer, change });
            }
        }
        types::AGENT_GIT_PROGRESS => {
            if let Ok(progress) = env.body::<AgentGitProgress>()
                && progress.is_valid()
                && let Some(job) = progress.job.sanitized()
            {
                shared.emit(NodeEvent::AgentGitJob { device: peer, job });
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
