// SPDX-License-Identifier: MPL-2.0
//! The PC's side: a phone's requests checked and passed on, and the events it
//! sends.

use std::{sync::Arc, time::Instant};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        AgentCut, AgentDiffRequest, AgentForkRequest, AgentFoundItems, AgentFoundList, AgentFoundPreview,
        AgentFoundRequest, AgentHits, AgentImportProgress, AgentImportRequest, AgentMark, AgentPatch,
        AgentPatchRequest, AgentRename, AgentRewindApply, AgentRewindPreview, AgentRewindUndo,
        AgentSearchRequest, AgentThreads, AgentTurnEvent, AgentTurnFiles, AgentTurns, AgentTurnsRequest,
        agent, cut_text, history, one_line, types,
    },
};

use super::{TurnRange, now_ms};
use crate::{
    Error, Result,
    agents::{self, AgentFailure, AgentReply, AgentRequest},
    dispatch::Responder,
    node::Shared,
};

/// Host pages of one patch the core follows at most.
const MAX_PATCH_PAGES: usize = 64;

/// Whether `t` is one of §6's requests.
pub(crate) fn is_request(t: &str) -> bool {
    matches!(
        t,
        types::AGENT_TURNS
            | types::AGENT_DIFF_FILES
            | types::AGENT_DIFF_PATCH
            | types::AGENT_SEARCH
            | types::AGENT_MARK
            | types::AGENT_RENAME
            | types::AGENT_FORK
            | types::AGENT_REWIND_PREVIEW
            | types::AGENT_REWIND_APPLY
            | types::AGENT_REWIND_UNDO
            | types::AGENT_FOUND
            | types::AGENT_FOUND_PREVIEW
            | types::AGENT_IMPORT
    )
}

/// Whether `t` is one of §6's events (PC → phone).
pub(crate) fn is_event(t: &str) -> bool {
    matches!(t, types::AGENT_TURN | types::AGENT_CUT | types::AGENT_IMPORT_PROGRESS)
}

/// Whether `t` needs `agent_sessions` on too: what was found on the PC.
pub(super) fn needs_sessions(t: &str) -> bool {
    matches!(t, types::AGENT_FOUND | types::AGENT_FOUND_PREVIEW | types::AGENT_IMPORT)
}

/// A PC's answer to one of §6's requests: one envelope, or a list that may
/// go in parts.
pub(super) enum Answer {
    Plain(Envelope),
    Threads(AgentThreads),
    Turns(AgentTurns),
    Files(AgentTurnFiles),
    Patch(AgentPatch),
    Hits(AgentHits),
    Found(AgentFoundList),
    Items(AgentFoundItems),
}

/// What the platform must answer a request with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expects {
    Ok,
    Turns,
    Files,
    Hits,
    Threads,
    Thread,
    Plan,
    Found,
    Items,
    Job,
}

impl Expects {
    fn of(request: &AgentRequest) -> Self {
        match request {
            AgentRequest::Turns { .. } => Self::Turns,
            AgentRequest::DiffFiles { .. } => Self::Files,
            AgentRequest::Search { .. } => Self::Hits,
            AgentRequest::Mark { .. } | AgentRequest::ThreadsPage { .. } => Self::Threads,
            AgentRequest::Rename { .. }
            | AgentRequest::Fork { .. }
            | AgentRequest::RewindApply { .. }
            | AgentRequest::RewindUndo { .. } => Self::Thread,
            AgentRequest::RewindPreview { .. } => Self::Plan,
            AgentRequest::Found { .. } => Self::Found,
            AgentRequest::FoundPreview { .. } => Self::Items,
            AgentRequest::Import { .. } => Self::Job,
            _ => Self::Ok,
        }
    }
}

fn plain(env: Envelope) -> Answer {
    Answer::Plain(env)
}

fn ok_with<T: serde::Serialize>(body: &T) -> Answer {
    plain(Envelope::new(types::OK, body).unwrap_or_else(|_| AgentFailure::Internal.reply("failed")))
}

fn bad() -> Answer {
    plain(Envelope::error(ErrorCode::BadMessage, "invalid agent request"))
}

/// The refusal of a rewind from a phone that names files: files go back on
/// the PC only.
fn files_refused() -> Answer {
    plain(Envelope::error(ErrorCode::Denied, "files are put back on the PC only"))
}

/// PC: answers one of §6's requests from `peer`.
pub(crate) async fn handle_request(
    shared: &Arc<Shared>,
    peer: DeviceId,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<()> {
    match answer(shared, peer, env).await {
        Answer::Plain(reply) => rsp.send(reply).await,
        Answer::Threads(body) => rsp.paged(body).await,
        Answer::Turns(body) => rsp.paged(body).await,
        Answer::Files(body) => rsp.paged(body).await,
        Answer::Patch(body) => rsp.paged(body).await,
        Answer::Hits(body) => rsp.paged(body).await,
        Answer::Found(body) => rsp.paged(body).await,
        Answer::Items(body) => rsp.paged(body).await,
    }
}

/// The request `env` asks for, after the checks of §6; the answer to send
/// instead when it's refused.
pub(super) fn request_of(env: &Envelope) -> std::result::Result<AgentRequest, Answer> {
    let request = match env.t.as_str() {
        types::AGENT_TURNS => {
            let r = agents::decode::<AgentTurnsRequest>(env, AgentTurnsRequest::is_valid).ok_or_else(bad)?;
            let limit = r.limit();
            AgentRequest::Turns { thread: r.thread, before: r.before, limit }
        }
        types::AGENT_DIFF_FILES => {
            let r = agents::decode::<AgentDiffRequest>(env, AgentDiffRequest::is_valid).ok_or_else(bad)?;
            let range = TurnRange::of(r.turn, r.from, r.to).ok_or_else(bad)?;
            AgentRequest::DiffFiles { thread: r.thread, range }
        }
        types::AGENT_DIFF_PATCH => {
            let r = agents::decode::<AgentPatchRequest>(env, AgentPatchRequest::is_valid).ok_or_else(bad)?;
            let range = TurnRange::of(r.turn, r.from, r.to).ok_or_else(bad)?;
            AgentRequest::DiffPatch { thread: r.thread, range, path: r.path, offset: None }
        }
        types::AGENT_SEARCH => {
            let r =
                agents::decode::<AgentSearchRequest>(env, AgentSearchRequest::is_valid).ok_or_else(bad)?;
            let limit = r.limit();
            let query = one_line(&r.query).trim().to_owned();
            AgentRequest::Search { query, limit, cursor: r.cursor, archived: r.archived }
        }
        types::AGENT_MARK => {
            let m = agents::decode::<AgentMark>(env, AgentMark::is_valid).ok_or_else(bad)?;
            if !m.is_snooze_in_range(now_ms()) {
                return Err(bad());
            }
            AgentRequest::Mark {
                threads: m.threads,
                pinned: m.pinned,
                archived: m.archived,
                unread: m.unread,
                snooze: m.snooze,
            }
        }
        types::AGENT_RENAME => {
            let r = agents::decode::<AgentRename>(env, AgentRename::is_valid).ok_or_else(bad)?;
            let title = one_line(&r.title).trim().to_owned();
            if title.is_empty() {
                return Err(bad());
            }
            AgentRequest::Rename { thread: r.thread, title }
        }
        types::AGENT_FORK => {
            let r = agents::decode::<AgentForkRequest>(env, AgentForkRequest::is_valid).ok_or_else(bad)?;
            AgentRequest::Fork { thread: r.thread, turn: r.turn }
        }
        types::AGENT_REWIND_PREVIEW => {
            let r =
                agents::decode::<AgentRewindPreview>(env, AgentRewindPreview::is_valid).ok_or_else(bad)?;
            if r.files {
                return Err(files_refused());
            }
            AgentRequest::RewindPreview { thread: r.thread, turn: r.turn }
        }
        types::AGENT_REWIND_APPLY => {
            let r = agents::decode::<AgentRewindApply>(env, AgentRewindApply::is_valid).ok_or_else(bad)?;
            if r.include_later {
                return Err(files_refused());
            }
            AgentRequest::RewindApply { token: r.token, refill: r.refill }
        }
        types::AGENT_REWIND_UNDO => {
            let r = agents::decode::<AgentRewindUndo>(env, AgentRewindUndo::is_valid).ok_or_else(bad)?;
            AgentRequest::RewindUndo { thread: r.thread }
        }
        types::AGENT_FOUND => {
            let r = agents::decode::<AgentFoundRequest>(env, AgentFoundRequest::is_valid).ok_or_else(bad)?;
            let limit = r.limit();
            let query = r.query.map(|q| one_line(&q).trim().to_owned()).filter(|q| !q.is_empty());
            AgentRequest::Found { query, agent: r.agent, show: r.show, before_ms: r.before_ms, limit }
        }
        types::AGENT_FOUND_PREVIEW => {
            let r = agents::decode::<AgentFoundPreview>(env, AgentFoundPreview::is_valid).ok_or_else(bad)?;
            let limit = r.limit();
            AgentRequest::FoundPreview { id: r.id, limit }
        }
        types::AGENT_IMPORT => {
            let r =
                agents::decode::<AgentImportRequest>(env, AgentImportRequest::is_valid).ok_or_else(bad)?;
            match r.cancel {
                Some(job) => AgentRequest::ImportCancel { job },
                None => AgentRequest::Import { ids: r.ids },
            }
        }
        _ => return Err(plain(Envelope::error(ErrorCode::Unsupported, "unknown agent request"))),
    };
    Ok(request)
}

async fn answer(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) -> Answer {
    if let Some(refused) = agents::refusal(shared, peer, needs_sessions(&env.t)) {
        return plain(refused);
    }
    let request = match request_of(env) {
        Ok(request) => request,
        Err(answer) => return answer,
    };
    if let AgentRequest::DiffPatch { thread, range, path, .. } = request {
        return patch(shared, peer, thread, range, path).await;
    }
    let expects = Expects::of(&request);
    let items2 = shared.peer_offers(&peer, agent::ITEMS2);
    let control = shared.control_with(&peer);
    let reply = match agents::ask_platform(shared, peer, request).await {
        Ok(reply) => reply,
        Err(failure) => return plain(failure.reply(agents::failure_message(failure))),
    };
    let malformed = || plain(AgentFailure::Internal.reply("the host's answer was malformed"));
    match (expects, reply) {
        (Expects::Ok, AgentReply::Ok) => plain(Envelope::empty(types::OK)),
        (Expects::Turns, AgentReply::Turns(turns)) => Answer::Turns(AgentTurns { turns }.sanitized()),
        (Expects::Files, AgentReply::TurnFiles(files)) => Answer::Files(files.sanitized()),
        (Expects::Hits, AgentReply::Hits(hits)) => Answer::Hits(hits.sanitized()),
        (Expects::Threads, AgentReply::Threads(threads)) => {
            let threads = threads.into_iter().map(|t| agents::thread_for(t, control)).collect();
            Answer::Threads(AgentThreads { threads }.sanitized())
        }
        (Expects::Thread, AgentReply::Thread(thread)) => match thread.sanitized() {
            Some(thread) => ok_with(&agents::thread_for(thread, control)),
            None => malformed(),
        },
        (Expects::Plan, AgentReply::RewindPlan(plan)) => match plan.sanitized() {
            Some(plan) => ok_with(&plan),
            None => malformed(),
        },
        (Expects::Found, AgentReply::Found(found)) => Answer::Found(found.sanitized()),
        (Expects::Items, AgentReply::Items(page)) => {
            let items = page.items.into_iter().map(|item| item.for_phone(items2, control)).collect();
            Answer::Items(AgentFoundItems { items }.sanitized())
        }
        (Expects::Job, AgentReply::Job(job)) if job.is_valid() => ok_with(&job),
        (Expects::Job, AgentReply::Job(_)) => malformed(),
        _ => plain(AgentFailure::Internal.reply("the host answered something else")),
    }
}

/// PC: one file's patch, following the host's pages up to
/// [`history::MAX_PATCH_BYTES`]; a later page that fails ends it, cut.
async fn patch(
    shared: &Arc<Shared>,
    peer: DeviceId,
    thread: String,
    range: TurnRange,
    path: String,
) -> Answer {
    let started = Instant::now();
    let mut whole = AgentPatch::default();
    let mut offset = None;
    let mut ended = false;
    for _ in 0..MAX_PATCH_PAGES {
        let request = AgentRequest::DiffPatch { thread: thread.clone(), range, path: path.clone(), offset };
        let page = match agents::ask_platform(shared, peer, request).await {
            Ok(AgentReply::Patch(page)) => page,
            Ok(_) if offset.is_none() => {
                return plain(AgentFailure::Internal.reply("the host answered something else"));
            }
            Err(failure) if offset.is_none() => {
                return plain(failure.reply(agents::failure_message(failure)));
            }
            Ok(_) | Err(_) => break,
        };
        whole.binary |= page.binary;
        whole.truncated |= page.truncated;
        let room = history::MAX_PATCH_BYTES - whole.patch.len();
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
            // A page that doesn't move on, or the time it may take is up: what came is sent, cut.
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
    Answer::Patch(whole.sanitized())
}

/// PC: tells every phone that gets agent events that a turn started, ended,
/// or its restore point settled (`agent.turn`).
pub(crate) fn send_turn(shared: &Arc<Shared>, event: AgentTurnEvent) -> Result<()> {
    let event = event.sanitized().ok_or_else(|| Error::Protocol("invalid agent.turn".into()))?;
    let env = Envelope::new(types::AGENT_TURN, &event)?;
    for session in shared.agent_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: tells every phone that gets agent events that items left a thread,
/// or came back (`agent.cut`).
pub(crate) fn send_cut(shared: &Arc<Shared>, cut: AgentCut) -> Result<()> {
    if !cut.is_valid() {
        return Err(Error::Protocol("invalid agent.cut".into()));
    }
    let env = Envelope::new(types::AGENT_CUT, &cut)?;
    for session in shared.agent_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: tells the phones that may see sessions found here how an import goes
/// (`agent.import.progress`).
pub(crate) fn send_import(shared: &Arc<Shared>, progress: AgentImportProgress) -> Result<()> {
    if !progress.is_valid() {
        return Err(Error::Protocol("invalid agent.import.progress".into()));
    }
    let env = Envelope::new(types::AGENT_IMPORT_PROGRESS, &progress)?;
    for session in shared.session_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}
