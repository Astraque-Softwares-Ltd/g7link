// SPDX-License-Identifier: MPL-2.0
//! The PC's side: a phone's requests checked and passed on, and the events it
//! sends.

use std::{sync::Arc, time::Instant};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        AgentBranches, AgentGit, AgentGitBranchesRequest, AgentGitChanged, AgentGitCommitRequest,
        AgentGitJobRequest, AgentGitPatch, AgentGitPatchRequest, AgentGitProgress, AgentGitPushRequest,
        AgentGitReview, AgentGitReviewRequest, AgentGitSwitchRequest, AgentGitThread, AgentJob,
        AgentJobError, AgentPrCreateRequest, AgentPrDetail, AgentPrDetailRequest, AgentPrDiffRequest,
        AgentPrListRequest, AgentPrRows, AgentPrViewRequest, AgentWriteRequest, clean_typed_text, cut_text,
        git, is_commit_message, one_line, types,
    },
};

use super::{
    now_ms,
    reviews::{fresh_id, review_for},
};
use crate::{
    Error, Result,
    agents::{self, AgentFailure, AgentReply, AgentRequest},
    dispatch::Responder,
    node::Shared,
};

/// Host pages of one patch the core follows at most.
const MAX_PATCH_PAGES: usize = 64;

/// Whether `peer` may push and open pull requests from here: its
/// `agent_push` toggle, read for each request.
pub(crate) fn may_push(shared: &Shared, peer: &DeviceId) -> bool {
    shared.toggle_on(peer, git::PUSH_TOGGLE)
}

/// PC: `agent_push` was turned on or off for `peer`: its catalog says so again.
pub(crate) fn push_toggled(shared: &Arc<Shared>, peer: DeviceId) {
    let Some(session) = shared.session(&peer) else { return };
    let task = shared.clone();
    shared.runtime.spawn(async move { agents::send_catalog(&task, &session).await });
}

/// Whether `t` is one of §8's requests.
pub(crate) fn is_request(t: &str) -> bool {
    matches!(
        t,
        types::AGENT_GIT_STATUS
            | types::AGENT_GIT_PATCH
            | types::AGENT_GIT_REVIEW
            | types::AGENT_GIT_COMMIT
            | types::AGENT_GIT_PUSH
            | types::AGENT_GIT_FETCH
            | types::AGENT_GIT_BRANCHES
            | types::AGENT_GIT_SWITCH
            | types::AGENT_GIT_JOB
            | types::AGENT_PR_VIEW
            | types::AGENT_PR_CREATE
            | types::AGENT_PR_LIST
            | types::AGENT_WRITE
            | types::AGENT_PR_DETAIL
            | types::AGENT_PR_DIFF
    )
}

/// Whether `t` is one of §8's events (PC → phone).
pub(crate) fn is_event(t: &str) -> bool {
    matches!(t, types::AGENT_GIT | types::AGENT_GIT_PROGRESS)
}

/// A PC's answer to one of §8's requests: one envelope, or a list that may
/// go in parts.
pub(super) enum Answer {
    Plain(Envelope),
    Git(Box<AgentGit>),
    /// A patch; `read` names the review and the file it counts for once
    /// all of it was written, when it was whole.
    Patch {
        body: AgentGitPatch,
        read: Option<(String, String)>,
    },
    Review(AgentGitReview),
    Branches(AgentBranches),
    Prs(AgentPrRows),
    Detail(Box<AgentPrDetail>),
}

pub(super) fn plain(env: Envelope) -> Answer {
    Answer::Plain(env)
}

fn ok_with<T: serde::Serialize>(body: &T) -> Answer {
    plain(Envelope::new(types::OK, body).unwrap_or_else(|_| AgentFailure::Internal.reply("failed")))
}

fn bad() -> Envelope {
    Envelope::error(ErrorCode::BadMessage, "invalid agent request")
}

pub(super) fn malformed() -> Answer {
    plain(AgentFailure::Internal.reply("the host's answer was malformed"))
}

fn something_else() -> Answer {
    plain(AgentFailure::Internal.reply("the host answered something else"))
}

/// The refusal of a push or a pull request while `agent_push` is off.
fn push_refused() -> Envelope {
    Envelope::error(ErrorCode::Denied, "agent_push is off for this phone")
}

/// PC: answers one of §8's requests from `peer`.
pub(crate) async fn handle_request(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<()> {
    match answer(shared, peer, env).await {
        Answer::Plain(reply) => rsp.send(reply).await,
        Answer::Git(body) => rsp.paged(*body).await,
        Answer::Review(body) => rsp.paged(body).await,
        Answer::Branches(body) => rsp.paged(body).await,
        Answer::Prs(body) => rsp.paged(body).await,
        Answer::Detail(body) => rsp.paged(*body).await,
        Answer::Patch { body, read } => {
            let whole = !body.truncated;
            let sent = rsp.paged_sent(body).await?;
            if let Some((token, path)) = read
                && sent
                && whole
            {
                shared.agents.git.served(&peer, &token, &path);
            }
            Ok(())
        }
    }
}

/// What the platform must answer a request with (or `Refused`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expects {
    Git,
    Review,
    Job,
    Branches,
    Pr,
    Prs,
    Thread,
    Detail,
}

impl Expects {
    fn of(request: &AgentRequest) -> Self {
        match request {
            AgentRequest::GitStatus { .. } => Self::Git,
            AgentRequest::GitReview { .. } => Self::Review,
            AgentRequest::GitBranches { .. } => Self::Branches,
            AgentRequest::PrView { .. } => Self::Pr,
            AgentRequest::PrList { .. } => Self::Prs,
            AgentRequest::Ask { .. } | AgentRequest::AskReview { .. } => Self::Thread,
            AgentRequest::PrDetail { .. } => Self::Detail,
            _ => Self::Job,
        }
    }
}

/// What a request starting a job is, as its job's `kind`.
fn job_kind(request: &AgentRequest) -> Option<&'static str> {
    Some(match request {
        AgentRequest::GitCommit { .. } => git::kind::COMMIT,
        AgentRequest::GitPush { .. } => git::kind::PUSH,
        AgentRequest::GitFetch { .. } => git::kind::FETCH,
        AgentRequest::GitSwitch { .. } => git::kind::SWITCH,
        AgentRequest::PrCreate { .. } => git::kind::PR_CREATE,
        _ => return None,
    })
}

/// The thread a request is about, if it names one.
fn thread_of(request: &AgentRequest) -> &str {
    match request {
        AgentRequest::GitCommit { thread, .. }
        | AgentRequest::GitPush { thread, .. }
        | AgentRequest::GitFetch { thread }
        | AgentRequest::GitSwitch { thread, .. }
        | AgentRequest::PrCreate { thread, .. } => thread,
        _ => "",
    }
}

/// The request `env` asks for after the checks a phone's request gets
/// before the platform hears of it; the answer to send instead when it's
/// refused. A commit's review is checked in [`answer`].
fn request_of(
    shared: &Shared,
    peer: &DeviceId,
    env: &Envelope,
) -> std::result::Result<AgentRequest, Envelope> {
    let request = match env.t.as_str() {
        types::AGENT_GIT_STATUS => {
            let r = agents::decode::<AgentGitThread>(env, AgentGitThread::is_valid).ok_or_else(bad)?;
            AgentRequest::GitStatus { thread: r.thread }
        }
        types::AGENT_GIT_PATCH => {
            let r = agents::decode::<AgentGitPatchRequest>(env, AgentGitPatchRequest::is_valid)
                .ok_or_else(bad)?;
            AgentRequest::GitPatch { thread: r.thread, path: r.path, offset: None }
        }
        types::AGENT_GIT_REVIEW => {
            let r = agents::decode::<AgentGitReviewRequest>(env, AgentGitReviewRequest::is_valid)
                .ok_or_else(bad)?;
            AgentRequest::GitReview { thread: r.thread, paths: r.paths }
        }
        types::AGENT_GIT_COMMIT => {
            let r = agents::decode::<AgentGitCommitRequest>(env, AgentGitCommitRequest::is_valid)
                .ok_or_else(bad)?;
            let message = clean_typed_text(&r.message).trim().to_owned();
            if !is_commit_message(&message) {
                return Err(bad());
            }
            AgentRequest::GitCommit { thread: r.thread, paths: Vec::new(), message, review: r.review }
        }
        types::AGENT_GIT_PUSH => {
            let r =
                agents::decode::<AgentGitPushRequest>(env, AgentGitPushRequest::is_valid).ok_or_else(bad)?;
            if !may_push(shared, peer) {
                return Err(push_refused());
            }
            AgentRequest::GitPush { thread: r.thread, remote: r.remote }
        }
        types::AGENT_GIT_FETCH => {
            let r = agents::decode::<AgentGitThread>(env, AgentGitThread::is_valid).ok_or_else(bad)?;
            AgentRequest::GitFetch { thread: r.thread }
        }
        types::AGENT_GIT_BRANCHES => {
            let r = agents::decode::<AgentGitBranchesRequest>(env, AgentGitBranchesRequest::is_valid)
                .ok_or_else(bad)?;
            let query = r.query.map(|q| one_line(&q).trim().to_owned()).filter(|q| !q.is_empty());
            AgentRequest::GitBranches { thread: r.thread, query }
        }
        types::AGENT_GIT_SWITCH => {
            let r = agents::decode::<AgentGitSwitchRequest>(env, AgentGitSwitchRequest::is_valid)
                .ok_or_else(bad)?;
            if r.carry {
                return Err(Envelope::error(
                    ErrorCode::Denied,
                    "a switch that takes changes along is done from G7 Link on the PC",
                ));
            }
            AgentRequest::GitSwitch { thread: r.thread, branch: r.branch, create: r.create, track: r.track }
        }
        types::AGENT_GIT_JOB => {
            let r =
                agents::decode::<AgentGitJobRequest>(env, AgentGitJobRequest::is_valid).ok_or_else(bad)?;
            if r.stop { AgentRequest::GitStop { job: r.job } } else { AgentRequest::GitJob { job: r.job } }
        }
        types::AGENT_PR_VIEW => {
            let r =
                agents::decode::<AgentPrViewRequest>(env, AgentPrViewRequest::is_valid).ok_or_else(bad)?;
            AgentRequest::PrView { thread: r.thread, refresh: r.refresh }
        }
        types::AGENT_PR_CREATE => {
            let r = agents::decode::<AgentPrCreateRequest>(env, AgentPrCreateRequest::is_valid)
                .ok_or_else(bad)?;
            if !may_push(shared, peer) {
                return Err(push_refused());
            }
            let title = one_line(&r.title).trim().to_owned();
            if title.is_empty() {
                return Err(bad());
            }
            let body = clean_typed_text(&r.body);
            AgentRequest::PrCreate { thread: r.thread, title, body, base: r.base, draft: r.draft }
        }
        types::AGENT_PR_LIST => {
            let r =
                agents::decode::<AgentPrListRequest>(env, AgentPrListRequest::is_valid).ok_or_else(bad)?;
            AgentRequest::PrList { show: r.show, folder: r.folder, refresh: r.refresh }
        }
        types::AGENT_WRITE => {
            let r = agents::decode::<AgentWriteRequest>(env, AgentWriteRequest::is_valid).ok_or_else(bad)?;
            match r.pr {
                // `is_valid`: a number comes with a review and only then.
                Some(pr) => AgentRequest::AskReview { thread: r.thread, pr },
                None => AgentRequest::Ask { thread: r.thread, purpose: r.purpose },
            }
        }
        types::AGENT_PR_DETAIL => {
            let r = agents::decode::<AgentPrDetailRequest>(env, AgentPrDetailRequest::is_valid)
                .ok_or_else(bad)?;
            AgentRequest::PrDetail { thread: r.thread, repo: r.repo, number: r.number, refresh: r.refresh }
        }
        types::AGENT_PR_DIFF => {
            let r =
                agents::decode::<AgentPrDiffRequest>(env, AgentPrDiffRequest::is_valid).ok_or_else(bad)?;
            AgentRequest::PrDiff { repo: r.repo, number: r.number, path: r.path, offset: None }
        }
        _ => return Err(Envelope::error(ErrorCode::Unsupported, "unknown agent request")),
    };
    Ok(request)
}

/// The refusal a request that starts no job gets for a host's reason.
pub(super) fn refusal_of(error: &AgentJobError) -> Envelope {
    let error = error.clone().sanitized();
    let code = match error.reason.as_str() {
        git::reason::GIT_BUSY | git::reason::THREAD_BUSY | git::reason::SHARED_BUSY => ErrorCode::Busy,
        "not_found" => ErrorCode::NotFound,
        _ => ErrorCode::BadMessage,
    };
    Envelope::error(code, error.reason)
}

/// A job the host refused to start: it failed at once, with its reason.
pub(super) fn refused_job(thread: &str, kind: &str, error: AgentJobError) -> AgentJob {
    let now = now_ms();
    AgentJob {
        id: fresh_id(),
        thread: thread.to_owned(),
        kind: kind.to_owned(),
        phase: git::phase::FAILED.to_owned(),
        started_ms: now,
        ended_ms: Some(now),
        mine: true,
        error: Some(error.sanitized()),
        ..Default::default()
    }
}

/// `job` for `peer`: within a phone's limits, `mine` when it asked.
fn job_for(job: AgentJob, by: Option<DeviceId>, peer: &DeviceId) -> Option<AgentJob> {
    let mut job = job.sanitized()?;
    job.mine = by.as_ref() == Some(peer);
    Some(job)
}

async fn answer(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) -> Answer {
    if let Some(refused) = agents::refusal(shared, peer, false) {
        return plain(refused);
    }
    let mut request = match request_of(shared, &peer, env) {
        Ok(request) => request,
        Err(refused) => return plain(refused),
    };
    if let AgentRequest::GitPatch { thread, path, .. } = request {
        let review = agents::decode::<AgentGitPatchRequest>(env, |_| true).and_then(|r| r.review);
        if let Some(token) = &review
            && let Some(refused) = shared.agents.git.check_patch(&peer, token, &thread, &path)
        {
            return plain(refused);
        }
        let read = review.clone().map(|token| (token, path.clone()));
        let pages = |offset| AgentRequest::GitPatch { thread: thread.clone(), path: path.clone(), offset };
        return patch(shared, peer, pages, read).await;
    }
    if let AgentRequest::PrDiff { repo, number, path, .. } = request {
        let pages = |offset| AgentRequest::PrDiff { repo: repo.clone(), number, path: path.clone(), offset };
        return patch(shared, peer, pages, None).await;
    }
    let mut taken = None;
    if let AgentRequest::GitCommit { thread, paths, review, .. } = &mut request {
        match shared.agents.git.take(&peer, review, thread) {
            Ok(kept) => {
                *paths = kept.files.iter().map(|f| f.path.clone()).collect();
                review.clone_from(&kept.host);
                taken = Some(kept);
            }
            Err(refused) => return plain(refused),
        }
    }
    let asked = match &request {
        AgentRequest::GitReview { thread, paths } => Some((thread.clone(), paths.clone())),
        _ => None,
    };
    let kind = job_kind(&request);
    let expects = Expects::of(&request);
    let thread = thread_of(&request).to_owned();
    let control = shared.control_with(&peer);
    let reply = agents::ask_platform(shared, peer, request).await;
    if let Some(kept) = taken
        && !matches!(reply, Ok(AgentReply::GitJob { .. }))
    {
        shared.agents.git.put_back(peer, kept);
    }
    let reply = match reply {
        Ok(reply) => reply,
        Err(failure) => return plain(failure.reply(agents::failure_message(failure))),
    };
    match (expects, reply) {
        (_, AgentReply::Refused(error)) => match kind {
            Some(kind) => ok_with(&refused_job(&thread, kind, error)),
            None => plain(refusal_of(&error)),
        },
        (Expects::Git, AgentReply::Git(status)) => match status.sanitized() {
            Some(status) => Answer::Git(Box::new(status)),
            None => malformed(),
        },
        (Expects::Review, AgentReply::Review(host)) => match asked {
            Some((thread, paths)) => review_for(shared, peer, thread, &paths, host),
            None => something_else(),
        },
        (Expects::Job, AgentReply::GitJob { job, by }) => match job_for(job, by, &peer) {
            Some(job) => ok_with(&job),
            None => malformed(),
        },
        (Expects::Branches, AgentReply::Branches(branches)) => Answer::Branches(branches.sanitized()),
        (Expects::Pr, AgentReply::Pr(view)) => match view.sanitized() {
            Some(view) => ok_with(&view),
            None => malformed(),
        },
        (Expects::Prs, AgentReply::PrRows(rows)) => match rows.sanitized() {
            Some(rows) => Answer::Prs(rows),
            None => malformed(),
        },
        (Expects::Thread, AgentReply::Thread(thread)) => match thread.sanitized() {
            Some(thread) => ok_with(&agents::thread_for(thread, control)),
            None => malformed(),
        },
        (Expects::Detail, AgentReply::PrDetail(detail)) => match detail.sanitized() {
            Some(detail) => Answer::Detail(Box::new(detail)),
            None => malformed(),
        },
        _ => something_else(),
    }
}

/// PC: one file's uncommitted patch (`GitPatch`), or its diff in a pull
/// request (`PrDiff`), following the host's pages (`pages` asks for the one
/// at an offset) up to [`git::MAX_PATCH_BYTES`]; a later page that fails
/// ends it, cut. With `read` (a review's token and the file), it counts as
/// read only when it came whole.
async fn patch(
    shared: &Arc<Shared>,
    peer: DeviceId,
    pages: impl Fn(Option<u64>) -> AgentRequest,
    read: Option<(String, String)>,
) -> Answer {
    let started = Instant::now();
    let mut whole = AgentGitPatch::default();
    let mut offset = None;
    let mut ended = false;
    for _ in 0..MAX_PATCH_PAGES {
        let page = match agents::ask_platform(shared, peer, pages(offset)).await {
            Ok(AgentReply::GitPatch(page)) => page,
            Ok(AgentReply::Refused(error)) if offset.is_none() => return plain(refusal_of(&error)),
            Ok(_) if offset.is_none() => return something_else(),
            Err(failure) if offset.is_none() => {
                return plain(failure.reply(agents::failure_message(failure)));
            }
            Ok(_) | Err(_) => break,
        };
        if offset.is_none() {
            whole.names = page.names;
            whole.more_names = page.more_names;
        }
        whole.binary |= page.binary;
        whole.truncated |= page.truncated;
        let room = git::MAX_PATCH_BYTES - whole.patch.len();
        if page.patch.len() > room {
            whole.patch.push_str(cut_text(&page.patch, room));
            whole.truncated = true;
            ended = true;
            break;
        }
        whole.patch.push_str(&page.patch);
        match page.next {
            None => {
                ended = true;
                break;
            }
            Some(next)
                if offset.is_some_and(|at| next <= at) || started.elapsed() >= agents::PLATFORM_LIMIT =>
            {
                break;
            }
            Some(next) => offset = Some(next),
        }
    }
    if !ended {
        whole.truncated = true;
    }
    let body = whole.sanitized();
    Answer::Patch { read, body }
}

/// PC: a thread's folder changed; every phone that gets agent events hears
/// its strip (`agent.git`).
pub(crate) fn send_changed(shared: &Arc<Shared>, change: AgentGitChanged) -> Result<()> {
    let change = change.sanitized().ok_or_else(|| Error::Protocol("invalid agent.git".into()))?;
    let env = Envelope::new(types::AGENT_GIT, &change)?;
    for session in shared.agent_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: a job's new lines and where it stands, to every phone that gets
/// agent events (`agent.git.progress`); `mine` for the one that asked.
pub(crate) fn send_progress(shared: &Arc<Shared>, job: AgentJob, by: Option<DeviceId>) -> Result<()> {
    let job = job.sanitized().ok_or_else(|| Error::Protocol("invalid agent.git.progress".into()))?;
    for session in shared.agent_recipients() {
        let mut job = job.clone();
        job.mine = by == Some(session.peer);
        let env = Envelope::new(types::AGENT_GIT_PROGRESS, &AgentGitProgress { job })?;
        let _ = session.send_now(env);
    }
    Ok(())
}
