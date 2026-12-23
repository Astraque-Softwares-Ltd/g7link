// SPDX-License-Identifier: MPL-2.0
//! What a PC tells its phones without being asked: the catalog, thread and
//! session changes at the pace each phone takes, asks, questions and drafts.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{
        AgentAsk, AgentAsked, AgentCatalog, AgentDraftChanged, AgentEvent, AgentItem, AgentQuestion,
        AgentQuestioned, AgentSessionEvent, AgentSessionItem, AgentThread, agent, types,
    },
};

use super::{Inner, PLATFORM_LIMIT, Recipient, platform_request::AgentRequest};
use crate::{Error, Result, events::NodeEvent, node::Shared, session::Session};

/// The least time between two `delta` events to one phone.
const DELTA_INTERVAL: Duration = Duration::from_millis(1000 / agent::MAX_DELTAS_PER_SEC as u64);
/// The least time between two `agent.session` changes of one session.
const SESSION_INTERVAL: Duration = Duration::from_secs(2);
/// Session gates kept before the idle ones are dropped.
const SESSION_GATES_KEPT: usize = 128;

/// PC: tells the platform that `peer` watches no session any more (its
/// connection ended, a toggle went off, or the session left).
pub(crate) fn unwatch_on_platform(shared: &Shared, peer: DeviceId) {
    let platform = shared.platform.clone();
    shared.runtime.spawn(async move {
        let request = AgentRequest::SessionWatch { session: None };
        let task = tokio::task::spawn_blocking(move || platform.agent_request(&peer, request));
        let _ = tokio::time::timeout(PLATFORM_LIMIT, task).await;
    });
}

/// The catalog as a phone takes it: in full with `agent.control`, its
/// legacy form otherwise; an empty one when there's none. `push`: that
/// phone's `agent_push` (§8); `add_folders`: its `agent_folders` (§15).
fn catalog_env(
    catalog: Option<&AgentCatalog>,
    control: bool,
    push: bool,
    add_folders: bool,
) -> Option<Envelope> {
    let mut catalog = catalog.cloned().unwrap_or_default();
    catalog.push = push && !catalog.agents.is_empty();
    catalog.add_folders = add_folders && !catalog.agents.is_empty();
    let catalog = if control { catalog } else { catalog.for_legacy() };
    Envelope::new(types::AGENT_CATALOG, &catalog).ok()
}

/// PC: sends this PC's catalog to `session` when it may have it (on connect,
/// and when the toggle is turned on).
pub(crate) async fn send_catalog(shared: &Arc<Shared>, session: &Arc<Session>) {
    if !shared.offers_agents() || !shared.agents_reach(&session.peer) {
        return;
    }
    let control = shared.control_with(&session.peer);
    let push = crate::agent_git::may_push(shared, &session.peer);
    let add_folders = crate::agent_folders::may_add(shared, &session.peer);
    let env = {
        let mut inner = shared.agents.lock();
        inner.catalog_forms.insert(session.peer, control);
        catalog_env(inner.catalog.as_ref(), control, push, add_folders)
    };
    if let Some(env) = env {
        let _ = session.send(env).await;
    }
    crate::agent_presence::send_last(shared, session).await;
}

/// PC: sends the catalog again to the phones (all, or `only`) whose form of
/// it, with §5 or without, changed since they got it: after this PC's or a
/// phone's capabilities changed.
pub(crate) async fn refresh_catalogs(shared: &Arc<Shared>, only: Option<DeviceId>) {
    if !shared.offers_agents() {
        return;
    }
    for recipient in shared.agent_recipient_caps() {
        let peer = recipient.session.peer;
        if only.is_some_and(|only| only != peer) {
            continue;
        }
        let sent = shared.agents.lock().catalog_forms.get(&peer).copied();
        if sent.is_some_and(|sent| sent != recipient.control) {
            send_catalog(shared, &recipient.session).await;
        }
    }
}

/// PC: the `agents` toggle for `peer` was turned on or off.
pub(crate) fn toggled(shared: &Arc<Shared>, peer: DeviceId, on: bool) {
    if !on {
        shared.agents.git.forget(&peer);
    }
    if !on && shared.agents.presence.forget_view(&peer) {
        shared.emit(NodeEvent::AgentViewing { device: peer, view: None });
    }
    let Some(session) = shared.session(&peer) else {
        if !on && shared.agents.session_ended(&peer) {
            unwatch_on_platform(shared, peer);
        }
        return;
    };
    let shared = shared.clone();
    shared.runtime.clone().spawn(async move {
        if on {
            send_catalog(&shared, &session).await;
        } else {
            {
                let mut inner = shared.agents.lock();
                inner.watching.remove(&peer);
                inner.gates.remove(&peer);
            }
            if shared.agents.unwatch_session(&peer) {
                unwatch_on_platform(&shared, peer);
            }
            // The last word: nothing can be started or followed from here now.
            if shared.offers_agents()
                && shared.peer_offers(&peer, agent::REMOTE)
                && let Some(env) = catalog_env(None, false, false, false)
            {
                let _ = session.send(env).await;
            }
        }
    });
}

/// PC: the `agent_sessions` toggle for `peer` was turned on or off. Off, its
/// watched session goes; nothing is sent (the phone asks again).
pub(crate) fn sessions_toggled(shared: &Arc<Shared>, peer: DeviceId, on: bool) {
    if !on && shared.agents.unwatch_session(&peer) {
        unwatch_on_platform(shared, peer);
    }
    if !on && shared.agents.presence.forget_session_view(&peer) {
        shared.emit(NodeEvent::AgentViewing { device: peer, view: None });
    }
}

/// PC: passes a session's change or removal to the phones that get §3
/// (`docs/protocol/agents.md` §3): a change at most once per 2 s per
/// session (the newest waits for its turn), a removal at once. A phone
/// watching a removed session stops.
pub(crate) fn send_session(shared: &Arc<Shared>, event: AgentSessionEvent) -> Result<()> {
    let event = event.sanitized().ok_or_else(|| Error::Protocol("invalid agent session".into()))?;
    let Some(id) = event.id().map(str::to_owned) else {
        return Err(Error::Protocol("invalid agent session".into()));
    };
    let recipients = shared.session_recipients();
    let now = Instant::now();
    let mut inner = shared.agents.lock();
    if event.removed.is_some() {
        inner.session_gates.remove(&id);
        let watchers: Vec<DeviceId> = inner
            .session_watching
            .iter()
            .filter(|(_, watched)| **watched == id)
            .map(|(peer, _)| *peer)
            .collect();
        for peer in &watchers {
            inner.session_watching.remove(peer);
        }
        broadcast_session(&recipients, &event);
        drop(inner);
        for peer in watchers {
            unwatch_on_platform(shared, peer);
        }
        return Ok(());
    }
    if inner.session_gates.len() > SESSION_GATES_KEPT {
        inner.session_gates.retain(|_, gate| {
            gate.pending.is_some()
                || gate.last.is_some_and(|last| now.duration_since(last) < SESSION_INTERVAL)
        });
    }
    let gate = inner.session_gates.entry(id.clone()).or_default();
    if gate.pending.is_none() && gate.last.is_none_or(|last| now.duration_since(last) >= SESSION_INTERVAL) {
        gate.last = Some(now);
        broadcast_session(&recipients, &event);
        return Ok(());
    }
    gate.pending = Some(event);
    if gate.scheduled {
        return Ok(());
    }
    gate.scheduled = true;
    let wait = (gate.last.unwrap_or(now) + SESSION_INTERVAL).saturating_duration_since(now);
    drop(inner);
    let shared = shared.clone();
    shared.runtime.clone().spawn(async move {
        tokio::time::sleep(wait).await;
        let recipients = shared.session_recipients();
        let mut inner = shared.agents.lock();
        let Some(gate) = inner.session_gates.get_mut(&id) else { return };
        gate.scheduled = false;
        let Some(pending) = gate.pending.take() else { return };
        gate.last = Some(Instant::now());
        broadcast_session(&recipients, &pending);
    });
    Ok(())
}

fn broadcast_session(recipients: &[Arc<Session>], event: &AgentSessionEvent) {
    if let Ok(env) = Envelope::new(types::AGENT_SESSION, event) {
        for session in recipients {
            let _ = session.send_now(env.clone());
        }
    }
}

/// PC: passes an item of a session to the phones watching it.
pub(crate) fn send_session_item(shared: &Arc<Shared>, session: String, item: AgentItem) -> Result<()> {
    let body = AgentSessionItem { session, item }
        .sanitized()
        .ok_or_else(|| Error::Protocol("invalid agent session item".into()))?;
    let recipients = shared.session_recipient_caps();
    if recipients.is_empty() {
        return Ok(());
    }
    let inner = shared.agents.lock();
    for recipient in recipients {
        if inner.session_watching.get(&recipient.session.peer) == Some(&body.session) {
            let item = body.item.clone().for_phone(recipient.items2, recipient.control);
            let env = Envelope::new(
                types::AGENT_SESSION_ITEM,
                &AgentSessionItem { session: body.session.clone(), item },
            )?;
            let _ = recipient.session.send_now(env);
        }
    }
    Ok(())
}

/// PC: replaces this PC's catalog (`None`: the host is gone) and sends it to
/// the phones that may have it when it changed. Each agent's `modes` go as
/// the host offers them: a phone may choose any of them. What §5 added
/// goes only to a phone with `agent.control`.
pub(crate) fn set_catalog(shared: &Arc<Shared>, catalog: Option<AgentCatalog>) {
    let catalog = catalog.map(AgentCatalog::sanitized);
    let recipients = shared.agent_recipient_caps();
    let mut inner = shared.agents.lock();
    if inner.catalog == catalog {
        return;
    }
    inner.catalog = catalog;
    for recipient in recipients {
        inner.catalog_forms.insert(recipient.session.peer, recipient.control);
        let push = crate::agent_git::may_push(shared, &recipient.session.peer);
        let add_folders = crate::agent_folders::may_add(shared, &recipient.session.peer);
        if let Some(env) = catalog_env(inner.catalog.as_ref(), recipient.control, push, add_folders) {
            let _ = recipient.session.send_now(env);
        }
    }
}

/// `thread` as a phone takes it: its legacy form without `agent.control`.
pub(crate) fn thread_for(thread: AgentThread, control: bool) -> AgentThread {
    if control { thread } else { thread.for_legacy() }
}

/// `event` for one phone: `from_phone` says whether that phone started the
/// thread; the thread and the item as [`thread_for`] and
/// [`AgentItem::for_phone`] make them.
fn for_phone(
    event: &AgentEvent,
    peer: &DeviceId,
    started_by: Option<&DeviceId>,
    recipient: &Recipient,
) -> AgentEvent {
    let mut event = event.clone();
    if let Some(mut state) = event.state.take() {
        state.from_phone = started_by == Some(peer);
        event.state = Some(thread_for(state, recipient.control));
    }
    event.item = event.item.map(|item| item.for_phone(recipient.items2, recipient.control));
    event
}

fn event_env(event: &AgentEvent) -> Option<Envelope> {
    Envelope::new(types::AGENT_EVENT, event).ok()
}

/// Whether `next` continues `pending`'s text, and the two still fit in one delta.
pub(super) fn joins(pending: &AgentEvent, next: &AgentEvent) -> bool {
    let (Some(text), Some(next_text)) = (&pending.text, &next.text) else { return false };
    pending.thread == next.thread
        && pending.seq == next.seq
        && pending.item_id == next.item_id
        && pending
            .offset
            .zip(next.offset)
            .is_some_and(|(at, next_at)| u64::from(at) + text.len() as u64 == u64::from(next_at))
        && text.len() + next_text.len() <= agent::MAX_DELTA_BYTES
}

/// Sends `peer`'s waiting delta now (to keep it ahead of what follows) if
/// it belongs to `thread`.
fn flush_for(inner: &mut Inner, session: &Session, thread: &str) {
    if let Some(gate) = inner.gates.get_mut(&session.peer)
        && gate.pending.as_ref().is_some_and(|p| p.thread == thread)
        && let Some(env) = gate.pending.take().as_ref().and_then(event_env)
    {
        gate.last = Some(Instant::now());
        let _ = session.send_lossy(env);
    }
}

/// PC: passes a thread event to the phones that get it (`docs/protocol/agents.md`
/// §2.1): `delta` and `item` to the one watching that thread, the rest to all.
pub(crate) fn send_event(
    shared: &Arc<Shared>,
    event: AgentEvent,
    started_by: Option<DeviceId>,
) -> Result<()> {
    let event = event.sanitized().ok_or_else(|| Error::Protocol("invalid agent event".into()))?;
    let recipients = shared.agent_recipient_caps();
    let mut schedule = Vec::new();
    {
        let mut inner = shared.agents.lock();
        if let Some(item) = &event.item {
            inner.note_reasoning(&event.thread, item);
        }
        let reasoning_delta = event.kind == agent::event::DELTA
            && event.item_id.as_deref().is_some_and(|id| inner.is_reasoning(&event.thread, id));
        for recipient in &recipients {
            let (session, peer, items2) = (&recipient.session, recipient.session.peer, recipient.items2);
            let watches = inner.watching.get(&peer).is_some_and(|t| *t == event.thread);
            match event.kind.as_str() {
                agent::event::DELTA => {
                    if !watches || (reasoning_delta && !items2) {
                        continue;
                    }
                    let now = Instant::now();
                    let gate = inner.gates.entry(peer).or_default();
                    if let Some(pending) = &mut gate.pending {
                        if joins(pending, &event) {
                            if let (Some(text), Some(more)) = (&mut pending.text, &event.text) {
                                text.push_str(more);
                            }
                        } else {
                            let earlier = gate.pending.replace(event.clone());
                            if let Some(env) = earlier.as_ref().and_then(event_env) {
                                let _ = session.send_lossy(env);
                            }
                            gate.last = Some(now);
                        }
                    } else if gate.last.is_none_or(|last| now.duration_since(last) >= DELTA_INTERVAL) {
                        gate.last = Some(now);
                        if let Some(env) = event_env(&event) {
                            let _ = session.send_lossy(env);
                        }
                    } else {
                        gate.pending = Some(event.clone());
                        if !gate.scheduled {
                            gate.scheduled = true;
                            let last = gate.last.unwrap_or(now);
                            schedule.push((peer, (last + DELTA_INTERVAL).saturating_duration_since(now)));
                        }
                    }
                }
                agent::event::ITEM => {
                    if !watches {
                        continue;
                    }
                    flush_for(&mut inner, session, &event.thread);
                    if let Some(env) = event_env(&for_phone(&event, &peer, None, recipient)) {
                        let _ = session.send_now(env);
                    }
                }
                _ => {
                    flush_for(&mut inner, session, &event.thread);
                    if let Some(env) = event_env(&for_phone(&event, &peer, started_by.as_ref(), recipient)) {
                        let _ = session.send_now(env);
                    }
                }
            }
        }
    }
    for (peer, wait) in schedule {
        let shared = shared.clone();
        shared.runtime.clone().spawn(async move {
            tokio::time::sleep(wait).await;
            let session = shared.session(&peer);
            let mut inner = shared.agents.lock();
            let Some(gate) = inner.gates.get_mut(&peer) else { return };
            gate.scheduled = false;
            let Some(pending) = gate.pending.take() else { return };
            gate.last = Some(Instant::now());
            let still_watching = inner.watching.get(&peer).is_some_and(|t| *t == pending.thread);
            if let (Some(session), true, Some(env)) = (session, still_watching, event_env(&pending)) {
                let _ = session.send_lossy(env);
            }
        });
    }
    Ok(())
}

/// PC: sends an ask to every phone that gets them.
pub(crate) fn send_ask(shared: &Arc<Shared>, ask: AgentAsk) -> Result<()> {
    let ask = ask.sanitized().ok_or_else(|| Error::Protocol("invalid agent ask".into()))?;
    let env = Envelope::new(types::AGENT_ASK, &ask)?;
    for session in shared.agent_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: tells every phone that gets asks that one ended.
pub(crate) fn send_asked(shared: &Arc<Shared>, asked: AgentAsked) -> Result<()> {
    let asked = asked.sanitized().ok_or_else(|| Error::Protocol("invalid agent.asked".into()))?;
    let env = Envelope::new(types::AGENT_ASKED, &asked)?;
    for session in shared.agent_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: sends a question to every phone that gets §5 (`docs/protocol/agents.md`
/// §5.2). A secret question goes without its asks, and the core refuses a
/// phone's reply to it from then on.
pub(crate) fn send_question(shared: &Arc<Shared>, question: AgentQuestion) -> Result<()> {
    let question = question.sanitized().ok_or_else(|| Error::Protocol("invalid agent question".into()))?;
    if question.secret {
        shared.agents.lock().note_secret(&question.token);
    }
    let env = Envelope::new(types::AGENT_QUESTION, &question.for_phone())?;
    for session in shared.control_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: tells every phone that gets §5 that a question ended.
pub(crate) fn send_questioned(shared: &Arc<Shared>, questioned: AgentQuestioned) -> Result<()> {
    let questioned =
        questioned.sanitized().ok_or_else(|| Error::Protocol("invalid agent.questioned".into()))?;
    let env = Envelope::new(types::AGENT_QUESTIONED, &questioned)?;
    for session in shared.control_recipients() {
        let _ = session.send_now(env.clone());
    }
    Ok(())
}

/// PC: tells every phone that gets §5, but `except` (the one that changed
/// it), that a draft changed.
pub(crate) fn send_draft(
    shared: &Arc<Shared>,
    key: String,
    rev: u64,
    except: Option<DeviceId>,
) -> Result<()> {
    let body = AgentDraftChanged { key, rev };
    if !body.is_valid() {
        return Err(Error::Protocol("invalid agent.draft".into()));
    }
    let env = Envelope::new(types::AGENT_DRAFT, &body)?;
    for session in shared.control_recipients() {
        if Some(session.peer) != except {
            let _ = session.send_now(env.clone());
        }
    }
    Ok(())
}
