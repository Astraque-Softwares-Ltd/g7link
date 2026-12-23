// SPDX-License-Identifier: GPL-3.0-or-later
//! What the page asks of the host: a new thread, a message, stop, and answers
//! to requests.

use g7_agents::{
    api::{
        self, AgentId, ApprovalAnswerParams, Can, Decision, ErrorCode, Mode, Origin, SessionSource,
        ThreadInfo, ThreadSendParams, ThreadStartParams,
    },
    client::{Client, ClientError},
};
use g7_agents_render::GuardEvent;

use super::*;
use crate::{core_host, i18n::tr};

/// What the page asked for, to say what went wrong in its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Request {
    Start,
    Send,
    Stop,
    Answer,
    Delete,
    Read,
    Export,
    Continue(SessionSource, AgentId),
    /// A model, effort or mode for the next turn.
    Configure,
    /// Send now, change or remove a queued message.
    Queue,
    /// Answer or dismiss a question.
    Question,
    Implement,
    /// A folder's MCP switch, keeping the PC awake.
    Setting,
    /// Pin, archive, mark read or unread, snooze, rename.
    Mark,
    /// Rewind, edit from here, undo.
    Rewind,
    Fork,
    /// Bring in sessions found on this PC.
    Import,
}

/// What an older host that hasn't been replaced yet can't do.
pub(super) fn outdated_host() -> String {
    tr!("Agents", "The agent host is out of date. Restart agents to finish the update.")
}

pub(super) fn request_error(e: &ClientError, request: Request) -> String {
    if e.is_unreachable() {
        return tr!("Agents", "Couldn't reach the agent host");
    }
    if e.is_unknown_method() {
        return outdated_host();
    }
    match (e.code(), request) {
        (Some(ErrorCode::Busy | ErrorCode::Limit), Request::Start) => {
            tr!("Agents", "Too many threads are running. Wait for one to finish.")
        }
        (Some(ErrorCode::Busy), Request::Send) => {
            tr!("Agents", "Still open in a terminal. Close it there to reply here.")
        }
        (Some(ErrorCode::Busy), Request::Continue(source, agent)) => match (source, agent) {
            (SessionSource::Terminal, _) => {
                tr!("Agents", "Still open in a terminal. Close it there to continue here.")
            }
            (SessionSource::DesktopApp, AgentId::Claude) => {
                tr!("Agents", "Still open in the Claude app. Close it there to continue here.")
            }
            (SessionSource::DesktopApp, AgentId::Codex) => {
                tr!("Agents", "Still open in the Codex app. Close it there to continue here.")
            }
            (SessionSource::Other, _) => {
                tr!("Agents", "Still open in another app. Close it there to continue here.")
            }
        },
        (Some(ErrorCode::Denied), Request::Continue(..)) => {
            tr!("Agents", "Add its folder to your agent folders first.")
        }
        (Some(ErrorCode::Denied), Request::Start) => {
            tr!("Agents", "That folder isn't one of your agent folders.")
        }
        (Some(ErrorCode::Unavailable), Request::Start | Request::Send | Request::Continue(..)) => {
            tr!("Agents", "That agent isn't ready. Check it in Setup.")
        }
        (Some(ErrorCode::NotFound), Request::Start) => tr!("Agents", "That folder is no longer in the list."),
        (Some(ErrorCode::Limit), Request::Send) => tr!("Agents", "Five messages are waiting already."),
        (Some(ErrorCode::Busy), Request::Configure | Request::Implement) => {
            tr!("Agents", "You can change it when the agent stops.")
        }
        (Some(ErrorCode::BadRequest | ErrorCode::Unavailable), Request::Configure) => {
            tr!("Agents", "That isn't available with this agent.")
        }
        (Some(ErrorCode::NotFound | ErrorCode::AlreadyAnswered), Request::Question) => {
            tr!("Agents", "That question was already answered.")
        }
        (Some(ErrorCode::BadRequest), Request::Question) => tr!("Agents", "Answer every question first."),
        (Some(ErrorCode::NotFound), Request::Queue) => tr!("Agents", "It was already sent."),
        (Some(ErrorCode::NotFound), Request::Implement) => tr!("Agents", "A newer plan took its place."),
        (Some(ErrorCode::Busy), Request::Mark) => tr!("Agents", "You can change it when the agent stops."),
        (Some(ErrorCode::Busy), Request::Rewind | Request::Fork) => tr!("Agents", "Wait until it finishes."),
        (Some(ErrorCode::Conflict), Request::Rewind) => {
            tr!("Agents", "The files changed while you were looking.")
        }
        (Some(ErrorCode::Unavailable), Request::Rewind | Request::Fork) => {
            tr!("Agents", "That isn't available with this agent.")
        }
        (Some(ErrorCode::Unavailable), _) => outdated_host(),
        (Some(ErrorCode::NotFound | ErrorCode::AlreadyAnswered), Request::Answer) => {
            tr!("Agents", "That request was already answered.")
        }
        (Some(ErrorCode::NotFound), _) => tr!("Agents", "It's no longer there."),
        (_, Request::Stop) => tr!("Agents", "Couldn't stop it"),
        (_, Request::Delete) => tr!("Agents", "Couldn't delete it"),
        (_, Request::Export) => tr!("Agents", "Couldn't export it"),
        _ => tr!("Agents", "Something went wrong. Try again."),
    }
}

/// Runs a page request on the host, with `busy` set while it runs.
pub(super) fn page_request<T, Fut>(
    request: Request,
    call: impl FnOnce(Client) -> Fut + Send + 'static,
    done: impl FnOnce(T) + Send + 'static,
) where
    Fut: Future<Output = Result<T, ClientError>> + Send,
    T: Send + 'static,
{
    busy(1);
    core_host::spawn(async move {
        let result = match connected_client().await {
            Some(client) => call(client).await.map_err(Some),
            None => Err(None),
        };
        busy(-1);
        match result {
            Ok(value) => done(value),
            Err(Some(e)) => crate::bridge::app::show_message(request_error(&e, request)),
            Err(None) => crate::bridge::app::show_message(tr!("Agents", "Couldn't reach the agent host")),
        }
    });
}

/// Starts a thread from the page and opens it, with the model and effort
/// the new-thread form shows for this agent and folder.
/// `worktree`: a new worktree's branch and what it starts from ("" for the
/// folder's current commit).
pub fn start_thread(
    agent: String,
    folder_id: String,
    prompt: String,
    mode: String,
    worktree: Option<(String, String)>,
) {
    let Some(agent) = AgentId::parse(&agent) else { return };
    let params = new_thread_params(agent, folder_id, prompt, &mode);
    if let Some((branch, base)) = worktree {
        source::start_in_worktree(params, branch, base);
        return;
    }
    page_request(
        Request::Start,
        move |client| async move { client.thread_start(params).await },
        |info: ThreadInfo| {
            bridge().remember(&info);
            lists_changed();
            open_thread(info.id);
        },
    );
}

/// `thread.start` as the new-thread form sets it: its mode, and its model
/// and effort for this agent and folder.
pub(crate) fn new_thread_params(
    agent: AgentId,
    folder_id: String,
    prompt: String,
    mode: &str,
) -> ThreadStartParams {
    let s = lock();
    let info = s.agents.iter().find(|a| a.id == agent);
    // A mode the agent offers (Plan with a host that plans), else ask first.
    let mode = info
        .and_then(|a| control::mode_of(mode, a))
        .filter(|m| s.control || *m != Mode::Plan)
        .unwrap_or(Mode::ask_first());
    let mut params = ThreadStartParams::new(agent, folder_id, prompt, mode, Origin::launcher());
    if s.control {
        let setting = new_form_setting(&s, agent, &params.folder_id);
        params.custom_model =
            setting.model.as_deref().is_some_and(|m| info.is_none_or(|a| a.model(m).is_none()));
        params.model = setting.model;
        params.effort = setting.effort;
    }
    params
}

pub(super) fn open_id(kind: OpenKind) -> Option<String> {
    lock().open.as_ref().filter(|o| o.kind == kind).map(|o| o.id.clone())
}

/// Sends the composer's message to the open thread, with its images. While
/// the agent works it steers the turn or waits its turn: the user's default,
/// or the other one with Alt+Enter (`other`). Never while a question waits:
/// the dock answers it.
pub fn send(text: String, other: bool) {
    let sending = {
        let mut s = lock();
        let quoted =
            s.open.as_ref().is_some_and(|o| s.source.quotes.get(&o.id).is_some_and(|q| !q.is_empty()));
        if text.trim().is_empty() && !quoted {
            return;
        }
        let follow_up = s.prefs.follow_up;
        let control = s.control;
        let running = |id: &str| s.threads.get(id).is_some_and(|t| t.state.is_running());
        let can_steer = |id: &str| {
            let agent = s.threads.get(id).map(|t| t.agent);
            s.agents.iter().find(|a| Some(a.id) == agent).is_some_and(|a| a.can(Can::Steer))
        };
        let Some(open) = s.open.as_ref().filter(|o| may_send(o)) else { return };
        let id = open.id.clone();
        let dispatch = running(&id).then(|| control::dispatch(follow_up, other, can_steer(&id)));
        if dispatch.is_some() && !control {
            return;
        }
        let generation = open.generation;
        let images: Vec<String> = open.composer.images.iter().map(|i| i.id.clone()).collect();
        if let Some(open) = s.open.as_mut() {
            // The host drops the draft once its text is sent; nothing saved waits.
            open.composer.draft_edit += 1;
            open.composer.draft_rev = 0;
            open.composer.draft_saved.clear();
            open.composer.offer = None;
            open.composer.history_at = None;
        }
        // Quote chips go before the words (§SC9.1).
        let text = source::take_quotes(&mut s, &id, &text);
        (id, dispatch, images, control, generation, text)
    };
    let (id, dispatch, images, control, generation, text) = sending;
    guard_event(GuardEvent::Sent);
    page_request(
        Request::Send,
        move |client| async move {
            if !control {
                return client.thread_send(id, text, Origin::launcher()).await.map(|()| None);
            }
            let mut params = ThreadSendParams::new(id, text, Origin::launcher());
            params.dispatch = dispatch;
            params.images = images;
            client.thread_send_with(params).await.map(|r| r.queued)
        },
        move |_queued| {
            {
                let mut s = lock();
                let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
                open.composer.images.clear();
                open.composer.image_error = "";
                open.composer.history = None;
            }
            changed();
        },
    );
}

/// Stops the open thread's turn.
pub fn stop_thread() {
    let Some(id) = open_id(OpenKind::Thread) else { return };
    page_request(Request::Stop, move |client| async move { client.thread_interrupt(id).await }, |()| {});
}

/// Answers one of the open thread's approvals: `allow`, `deny` or `allow_thread`.
pub fn answer(token: String, decision: &str) {
    let decision = match decision {
        "allow" => Decision::Allow,
        "allow_thread" => Decision::AllowThread,
        _ => Decision::Deny,
    };
    let answered = token.clone();
    page_request(
        Request::Answer,
        move |client| async move { client.approval_answer(token, decision, Origin::launcher()).await },
        move |()| answered_here(&answered),
    );
}

/// This PC answered a request: it leaves the dock (with no line under its
/// tool: the tool's own line says it).
fn answered_here(token: &str) {
    {
        let mut s = lock();
        if let Some(open) = s.open.as_mut() {
            open.asks.retain(|a| a.token != token);
            open.guard_requests(now_ms());
        }
    }
    changed();
    rerender();
}

/// Denies the shown request with the user's words for the agent (§P8.3):
/// only while the host takes them, never with empty words.
pub fn deny_with_message(token: String, text: String) {
    let text = text.trim().to_owned();
    if text.is_empty() || token.is_empty() || !lock().says_why {
        return;
    }
    let message = api::cut(&text, api::MAX_DENY_MESSAGE).to_owned();
    guard_event(GuardEvent::Sent);
    let answered = token.clone();
    page_request(
        Request::Answer,
        move |client| async move {
            let params = ApprovalAnswerParams {
                token,
                decision: Decision::Deny,
                by: Origin::launcher(),
                message: Some(message),
            };
            client.approval_answer_with(params).await
        },
        move |()| answered_here(&answered),
    );
}

/// The open view's typing guard heard `event`.
pub(super) fn guard_event(event: GuardEvent<'_>) {
    let (before, after, followup) = {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        let before = open.held();
        open.guard.on(event);
        open.follow_question();
        (before, open.held(), guard_followup(open))
    };
    followup.run();
    if before != after {
        changed();
        rerender();
    }
}

/// The composer gained or lost the keyboard. Each time it gains it, its
/// `/` list is read again; losing it saves the draft now.
pub fn composer_focus(focused: bool) {
    let generation = {
        let mut s = lock();
        let control = s.control;
        let Some(open) = s.open.as_mut().filter(|o| o.kind == OpenKind::Thread) else { return };
        open.composer.focused = focused;
        if focused {
            open.composer.commands = None;
            open.composer.commands_asked = false;
        } else {
            open.composer.popup = None;
        }
        control.then_some(open.generation)
    };
    guard_event(if focused { GuardEvent::Focus } else { GuardEvent::Blur });
    if let Some(generation) = generation {
        if focused {
            core_host::spawn(read_history(generation));
        } else {
            core_host::spawn(save_draft(generation, None));
        }
    }
    changed();
}
