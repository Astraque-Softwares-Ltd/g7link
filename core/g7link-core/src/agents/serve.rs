// SPDX-License-Identifier: MPL-2.0
//! The PC's answers to a phone's requests: the toggles, the limits, then the
//! platform.

use std::{sync::Arc, time::Duration};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        AgentAnswer, AgentCancel, AgentCommands, AgentCommandsRequest, AgentConfigure, AgentDraft,
        AgentDraftReply, AgentDraftRequest, AgentDraftSet, AgentFiles, AgentFilesRequest, AgentImplement,
        AgentItems, AgentQuestionReply, AgentQueueChange, AgentRead, AgentSend, AgentSent,
        AgentSessionContinue, AgentSessionItems, AgentSessionRead, AgentSessionWatch, AgentSessions,
        AgentStart, AgentThreads, AgentWatch, agent, clean_deny_message, types,
    },
};

use super::{
    PLATFORM_LIMIT, SESSIONS_TOGGLE, TOGGLE,
    platform_reply::{AgentFailure, AgentReply},
    platform_request::{AgentRequest, QueueAction},
    pushes::thread_for,
};
use crate::{agent_history::AgentThreadsRequest, events::NodeEvent, node::Shared};

/// Text typed on the phone without control characters other than newline and tab.
pub(super) fn clean_typed(text: String) -> String {
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
        text.chars().filter(|&c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
    } else {
        text
    }
}

/// A request's body if it decodes and is within its limits.
pub(crate) fn decode<T: serde::de::DeserializeOwned>(
    env: &Envelope,
    valid: impl Fn(&T) -> bool,
) -> Option<T> {
    env.body::<T>().ok().filter(|body| valid(body))
}

/// Whether `t` is one of §3's requests.
fn is_session_request(t: &str) -> bool {
    matches!(
        t,
        types::AGENT_SESSIONS
            | types::AGENT_SESSION_READ
            | types::AGENT_SESSION_WATCH
            | types::AGENT_SESSION_CONTINUE
    )
}

/// PC: the refusal for a request from `peer` (of §3 when `sessions`) while
/// this PC doesn't offer it or a toggle is off; the first refusal of each
/// kind shows the PC's user a prompt.
pub(crate) fn refusal(shared: &Arc<Shared>, peer: DeviceId, sessions: bool) -> Option<Envelope> {
    let offered = if sessions { shared.we_offer(agent::SESSIONS) } else { shared.offers_agents() };
    if !offered {
        return Some(Envelope::error(ErrorCode::Unsupported, "agents are not available here"));
    }
    if !shared.toggle_on(&peer, TOGGLE) {
        let first_time = shared.agents.lock().prompted.insert(peer);
        if first_time {
            shared.emit(NodeEvent::AgentsRequested { device: peer });
        }
        return Some(Envelope::error(ErrorCode::Denied, "agents are turned off for this device"));
    }
    if sessions && !shared.toggle_on(&peer, SESSIONS_TOGGLE) {
        let first_time = shared.agents.lock().prompted_sessions.insert(peer);
        if first_time {
            shared.emit(NodeEvent::AgentSessionsRequested { device: peer });
        }
        return Some(Envelope::error(ErrorCode::Denied, "sessions are turned off for this device"));
    }
    None
}

/// Whether `t` is one of §5's requests (they need `agent.control` on both sides).
fn is_control_request(t: &str) -> bool {
    matches!(
        t,
        types::AGENT_CONFIGURE
            | types::AGENT_QUEUE
            | types::AGENT_REPLY
            | types::AGENT_IMPLEMENT
            | types::AGENT_FILES
            | types::AGENT_COMMANDS
            | types::AGENT_DRAFT_GET
            | types::AGENT_DRAFT_SET
    )
}

/// The refusal of §5 from `peer` when this PC or the phone doesn't offer
/// `agent.control`.
pub(super) fn control_refusal(shared: &Shared, peer: &DeviceId) -> Option<Envelope> {
    (!shared.control_with(peer))
        .then(|| Envelope::error(ErrorCode::Unsupported, "this PC or phone can't do that yet"))
}

/// PC: what to answer a phone's `agent.*` request, checked in the order of
/// `docs/protocol/agents.md` and contract §6.2 (0.1.14 contract §A4.2 for
/// §3; phase 2 contract §Q5 for §5).
/// A PC's answer to a phone's request: a list that may go in parts, or one envelope.
pub(super) enum PcAnswer {
    Plain(Envelope),
    Threads(AgentThreads),
    Items(Box<AgentItems>),
    Sessions(AgentSessions),
    SessionItems(Box<AgentSessionItems>),
    Files(AgentFiles),
    Commands(AgentCommands),
}

impl From<Envelope> for PcAnswer {
    fn from(env: Envelope) -> Self {
        PcAnswer::Plain(env)
    }
}

pub(super) async fn answer(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) -> PcAnswer {
    answer_envelope(shared, peer, env).await
}

async fn answer_envelope(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) -> PcAnswer {
    if let Some(refused) = refusal(shared, peer, is_session_request(&env.t)) {
        return refused.into();
    }
    if is_control_request(&env.t)
        && let Some(refused) = control_refusal(shared, &peer)
    {
        return refused.into();
    }
    let bad = || Envelope::error(ErrorCode::BadMessage, "invalid agent request");
    let request = match env.t.as_str() {
        types::AGENT_THREADS => {
            let Some(list) = decode::<AgentThreadsRequest>(env, AgentThreadsRequest::is_valid) else {
                return bad().into();
            };
            if list.is_paged() {
                AgentRequest::ThreadsPage { show: list.show, before_ms: list.before_ms }
            } else {
                AgentRequest::Threads
            }
        }
        types::AGENT_START => {
            let Some(start) = decode::<AgentStart>(env, AgentStart::is_valid) else { return bad().into() };
            // Any mode the agent offers: the PC's host says when it doesn't.
            if start.uses_control()
                && let Some(refused) = control_refusal(shared, &peer)
            {
                return refused.into();
            }
            AgentRequest::Start {
                agent: start.agent,
                folder: start.folder,
                prompt: clean_typed(start.prompt),
                mode: agent::mode::canonical(&start.mode).to_owned(),
                model: start.model,
                effort: start.effort,
                images: start.images,
                custom_model: start.custom_model,
                key: start.key,
            }
        }
        types::AGENT_SEND => {
            let Some(send) = decode::<AgentSend>(env, AgentSend::is_valid) else { return bad().into() };
            if send.uses_control()
                && let Some(refused) = control_refusal(shared, &peer)
            {
                return refused.into();
            }
            AgentRequest::Send {
                thread: send.thread,
                text: clean_typed(send.text),
                dispatch: send.dispatch,
                images: send.images,
                key: send.key,
            }
        }
        types::AGENT_CANCEL => {
            let Some(cancel) = decode::<AgentCancel>(env, AgentCancel::is_valid) else { return bad().into() };
            AgentRequest::Cancel { thread: cancel.thread }
        }
        types::AGENT_READ => {
            let Some(read) = decode::<AgentRead>(env, AgentRead::is_valid) else { return bad().into() };
            let limit = read.limit();
            AgentRequest::Read { thread: read.thread, before: read.before, limit, whole: read.whole }
        }
        types::AGENT_ANSWER => {
            let Some(answer) = decode::<AgentAnswer>(env, AgentAnswer::is_valid) else { return bad().into() };
            if answer.scope.as_deref().is_some_and(|s| s != agent::scope::ONCE) {
                return Envelope::error(ErrorCode::Denied, "only this request can be answered from a phone")
                    .into();
            }
            let message = match answer.message.as_deref() {
                None => None,
                Some(_) if !shared.we_offer(agent::SAY_WHY) => {
                    return Envelope::error(ErrorCode::Unsupported, "this PC can't pass a message on").into();
                }
                Some(message) => match clean_deny_message(message) {
                    Some(message) => Some(message),
                    None => return bad().into(),
                },
            };
            let allow = answer.allow();
            AgentRequest::Answer { token: answer.token, allow, message }
        }
        types::AGENT_WATCH => {
            let Some(watch) = decode::<AgentWatch>(env, AgentWatch::is_valid) else { return bad().into() };
            shared.agents.watch(peer, watch.thread);
            return Envelope::empty(types::OK).into();
        }
        types::AGENT_SESSIONS => AgentRequest::Sessions,
        types::AGENT_SESSION_READ => {
            let Some(read) = decode::<AgentSessionRead>(env, AgentSessionRead::is_valid) else {
                return bad().into();
            };
            let limit = read.limit();
            AgentRequest::SessionRead { session: read.session, before: read.before, limit, whole: read.whole }
        }
        types::AGENT_SESSION_WATCH => {
            let Some(watch) = decode::<AgentSessionWatch>(env, AgentSessionWatch::is_valid) else {
                return bad().into();
            };
            AgentRequest::SessionWatch { session: watch.session }
        }
        types::AGENT_SESSION_CONTINUE => {
            let Some(cont) = decode::<AgentSessionContinue>(env, AgentSessionContinue::is_valid) else {
                return bad().into();
            };
            AgentRequest::SessionContinue { session: cont.session }
        }
        types::AGENT_CONFIGURE => {
            let Some(c) = decode::<AgentConfigure>(env, AgentConfigure::is_valid) else {
                return bad().into();
            };
            AgentRequest::Configure {
                thread: c.thread,
                model: c.model,
                effort: c.effort,
                mode: c.mode.as_deref().map(|m| agent::mode::canonical(m).to_owned()),
                custom_model: c.custom_model,
            }
        }
        types::AGENT_QUEUE => {
            let Some(change) = decode::<AgentQueueChange>(env, AgentQueueChange::is_valid) else {
                return bad().into();
            };
            let action = match (change.op.as_str(), change.text) {
                (agent::queue_op::EDIT, Some(text)) => QueueAction::Edit(clean_typed(text)),
                (agent::queue_op::REMOVE, None) => QueueAction::Remove,
                (agent::queue_op::SEND_NOW, None) => QueueAction::SendNow,
                _ => return bad().into(),
            };
            AgentRequest::Queue { thread: change.thread, id: change.id, action }
        }
        types::AGENT_REPLY => {
            let Some(reply) = decode::<AgentQuestionReply>(env, AgentQuestionReply::is_valid) else {
                return bad().into();
            };
            if shared.agents.is_secret(&reply.token) {
                return Envelope::error(ErrorCode::Denied, "answer this one on the PC").into();
            }
            if reply.dismiss {
                AgentRequest::QuestionDismiss { token: reply.token }
            } else {
                AgentRequest::QuestionAnswer { token: reply.token, answers: reply.answers }
            }
        }
        types::AGENT_IMPLEMENT => {
            let Some(implement) = decode::<AgentImplement>(env, AgentImplement::is_valid) else {
                return bad().into();
            };
            AgentRequest::Implement {
                thread: implement.thread,
                item: implement.item,
                mode: implement.mode.as_deref().map(|m| agent::mode::canonical(m).to_owned()),
            }
        }
        types::AGENT_FILES => {
            let Some(files) = decode::<AgentFilesRequest>(env, AgentFilesRequest::is_valid) else {
                return bad().into();
            };
            let limit = files.limit();
            AgentRequest::Files { thread: files.thread, folder: files.folder, query: files.query, limit }
        }
        types::AGENT_COMMANDS => {
            let Some(c) = decode::<AgentCommandsRequest>(env, AgentCommandsRequest::is_valid) else {
                return bad().into();
            };
            AgentRequest::Commands { agent: c.agent, folder: c.folder }
        }
        types::AGENT_DRAFT_GET => {
            let Some(get) = decode::<AgentDraftRequest>(env, AgentDraftRequest::is_valid) else {
                return bad().into();
            };
            AgentRequest::DraftGet { key: get.key }
        }
        types::AGENT_DRAFT_SET => {
            let Some(set) = decode::<AgentDraftSet>(env, AgentDraftSet::is_valid) else {
                return bad().into();
            };
            AgentRequest::DraftSet {
                key: set.key,
                text: clean_typed(set.text),
                images: set.images,
                rev: set.rev,
            }
        }
        _ => return Envelope::error(ErrorCode::Unsupported, "unknown agent request").into(),
    };
    let expects = match &request {
        AgentRequest::Threads | AgentRequest::ThreadsPage { .. } => types::AGENT_THREADS,
        AgentRequest::Start { .. }
        | AgentRequest::SessionContinue { .. }
        | AgentRequest::Configure { .. } => types::AGENT_THREAD,
        AgentRequest::Read { .. } => types::OK,
        AgentRequest::Sessions => types::AGENT_SESSIONS,
        AgentRequest::SessionRead { .. } => types::OK,
        AgentRequest::Files { .. } => types::AGENT_FILES,
        AgentRequest::Commands { .. } => types::AGENT_COMMANDS,
        AgentRequest::DraftGet { .. } => types::AGENT_DRAFT_GET,
        AgentRequest::DraftSet { .. } => types::AGENT_DRAFT_SET,
        _ => types::OK,
    };
    let watching = match &request {
        AgentRequest::SessionWatch { session } => Some(session.clone()),
        _ => None,
    };
    let items2 = shared.peer_offers(&peer, agent::ITEMS2);
    let control = shared.control_with(&peer);
    let reply = ask_platform(shared, peer, request).await;
    let built = match reply {
        Ok(AgentReply::Ok) if expects == types::OK => Ok(Envelope::empty(types::OK).into()),
        Ok(AgentReply::Duplicate) if env.t == types::AGENT_SEND => {
            Envelope::new(types::OK, &AgentSent { duplicate: true }).map(PcAnswer::from)
        }
        Ok(AgentReply::Threads(threads)) if expects == types::AGENT_THREADS => {
            let threads = threads.into_iter().map(|t| thread_for(t, control)).collect();
            Ok(PcAnswer::Threads(AgentThreads { threads }.sanitized()))
        }
        Ok(AgentReply::Thread(thread)) if expects == types::AGENT_THREAD => {
            match thread.sanitized().map(|t| thread_for(t, control)) {
                Some(thread) => Envelope::new(types::OK, &thread).map(PcAnswer::from),
                None => return AgentFailure::Internal.reply("the host's answer was malformed").into(),
            }
        }
        Ok(AgentReply::Items(items)) if expects == types::OK => {
            {
                let mut inner = shared.agents.lock();
                for item in &items.items {
                    inner.note_reasoning(&items.thread.id, item);
                }
                for question in items.questions.iter().filter(|q| q.secret) {
                    inner.note_secret(&question.token);
                }
            }
            match items.sanitized() {
                Some(items) => Ok(PcAnswer::Items(Box::new(items.for_phone(items2, control)))),
                None => return AgentFailure::Internal.reply("the host's answer was malformed").into(),
            }
        }
        Ok(AgentReply::Sessions(sessions)) if expects == types::AGENT_SESSIONS => {
            Ok(PcAnswer::Sessions(AgentSessions { sessions }.sanitized()))
        }
        Ok(AgentReply::SessionItems(mut items)) if expects == types::OK => {
            items.items = items.items.into_iter().map(|item| item.for_phone(items2, control)).collect();
            match items.sanitized() {
                Some(items) => Ok(PcAnswer::SessionItems(Box::new(items))),
                None => return AgentFailure::Internal.reply("the host's answer was malformed").into(),
            }
        }
        Ok(AgentReply::Files(files)) if expects == types::AGENT_FILES => {
            Ok(PcAnswer::Files(files.sanitized()))
        }
        Ok(AgentReply::Commands(commands)) if expects == types::AGENT_COMMANDS => {
            Ok(PcAnswer::Commands(AgentCommands { commands }.sanitized()))
        }
        Ok(AgentReply::Draft(draft)) if expects == types::AGENT_DRAFT_GET => {
            Envelope::new(types::OK, &AgentDraftReply { draft: draft.and_then(AgentDraft::sanitized) })
                .map(PcAnswer::from)
        }
        Ok(AgentReply::DraftSaved(saved)) if expects == types::AGENT_DRAFT_SET => {
            Envelope::new(types::OK, &saved.sanitized()).map(PcAnswer::from)
        }
        Ok(_) => return AgentFailure::Internal.reply("the host answered something else").into(),
        Err(failure) => {
            if watching.is_some() {
                // Refused (a third phone, say): this phone watches nothing now.
                shared.agents.unwatch_session(&peer);
            }
            return failure.reply(failure_message(failure)).into();
        }
    };
    if let Some(session) = watching {
        let mut inner = shared.agents.lock();
        match session {
            Some(session) => inner.session_watching.insert(peer, session),
            None => inner.session_watching.remove(&peer),
        };
    }
    built.unwrap_or_else(|_| AgentFailure::Internal.reply("failed").into())
}

/// Hands `request` to the platform on a blocking thread, giving up after
/// [`PLATFORM_LIMIT`].
pub(crate) async fn ask_platform(
    shared: &Arc<Shared>,
    peer: DeviceId,
    request: AgentRequest,
) -> std::result::Result<AgentReply, AgentFailure> {
    ask_platform_within(shared, peer, request, PLATFORM_LIMIT).await
}

/// [`ask_platform`], giving the platform `limit` instead of [`PLATFORM_LIMIT`]
/// (someone at the PC may be asked first).
pub(crate) async fn ask_platform_within(
    shared: &Arc<Shared>,
    peer: DeviceId,
    request: AgentRequest,
    limit: Duration,
) -> std::result::Result<AgentReply, AgentFailure> {
    let platform = shared.platform.clone();
    let task = tokio::task::spawn_blocking(move || platform.agent_request(&peer, request));
    match tokio::time::timeout(limit, task).await {
        Ok(Ok(reply)) => reply,
        Ok(Err(_)) | Err(_) => {
            tracing::warn!(peer = %peer.short(), "the agent host didn't answer");
            Err(AgentFailure::Internal)
        }
    }
}

pub(crate) fn failure_message(failure: AgentFailure) -> &'static str {
    match failure {
        AgentFailure::Unsupported => "the agent can't run here now",
        AgentFailure::Denied => "refused",
        AgentFailure::BadMessage => "invalid agent request",
        AgentFailure::NotFound => "not found",
        AgentFailure::Busy => "busy",
        AgentFailure::Internal => "the agent host failed",
    }
}
