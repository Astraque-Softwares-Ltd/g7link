// SPDX-License-Identifier: MPL-2.0
//! Coding-agent threads on a PC, followed, started and answered from a phone
//! (`docs/protocol/agents.md`).
//!
//! PC side: the platform (G7 Link desktop, through the agent host) answers
//! requests in [`Platform::agent_request`](crate::Platform::agent_request)
//! and pushes the catalog, thread events and asks through the node. This
//! module checks the `agents` toggle, the limits and the mode before anything
//! reaches the platform, keeps each phone's watched thread, and paces text
//! deltas. Phone side: it sends requests and turns what arrives into
//! [`NodeEvent`]s.
//!
//! Sessions started on the PC outside G7 Link (§3) follow the same path
//! behind a second toggle, `agent_sessions`: the core keeps each phone's
//! watched session and sends a session's changes at most once per 2 s.
//!
//! An export (§4) is larger than a control message, so it travels on a
//! stream of its own, checked the same way.
//!
//! The control messages (§5) need `agent.control` on both sides. To a phone
//! without it the PC sends what phase 1 sent: no models, modes, queue or
//! questions, a mode in the old words, a plan as an answer and a question
//! as a tool step. Images travel on streams of their own, one upload at a
//! time per phone, refused when more bytes come than were announced.
//!
//! Presence (§7) is [`crate::agent_presence`]'s; its state lives here, in
//! `Agents`, so it ends with the session and the toggle. Reply on the PC
//! (§9) is [`crate::agent_reply`]'s, hand-off (§10) [`crate::agent_handoff`]'s,
//! the phone beside the PC (§11) [`crate::agent_beside`]'s.

mod phone;
mod platform_reply;
mod platform_request;
mod pushes;
mod serve;
mod streams;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub use g7link_protocol::messages::{
    AgentAnswer, AgentAsk, AgentAsked, AgentCancel, AgentCatalog, AgentCatalogAgent, AgentCatalogFolder,
    AgentCommand, AgentCommands, AgentCommandsRequest, AgentConfigure, AgentContext, AgentDraft,
    AgentDraftChanged, AgentDraftReply, AgentDraftRequest, AgentDraftSaved, AgentDraftSet, AgentEvent,
    AgentExportMeta, AgentExportRequest, AgentFileHit, AgentFiles, AgentFilesRequest, AgentImage,
    AgentImageMeta, AgentImageThumb, AgentImageThumbMeta, AgentImplement, AgentItem, AgentItemQuestion,
    AgentItems, AgentLeftFile, AgentLeftOut, AgentLimit, AgentMcp, AgentModel, AgentPlanStep, AgentQuestion,
    AgentQuestionAnswer, AgentQuestionAsk, AgentQuestionOption, AgentQuestionReply, AgentQuestioned,
    AgentQueueChange, AgentQueued, AgentRead, AgentSend, AgentSession, AgentSessionContinue,
    AgentSessionEvent, AgentSessionItem, AgentSessionItems, AgentSessionLimit, AgentSessionRead,
    AgentSessionWatch, AgentSessions, AgentStart, AgentThread, AgentThreads, AgentTool, AgentToolReview,
    AgentWatch, agent, clean_deny_message, is_valid_agent_id,
};
use g7link_protocol::{DeviceId, Envelope, messages::types};

use crate::{
    Result, agent_cache::AgentCache, dispatch::Responder, events::NodeEvent, node::Shared, session::Session,
};

use phone::peer_offers_now;
pub(crate) use phone::{
    answer_ask, can_control, can_say_why, cancel, commands, configure, draft_get, draft_set, export,
    export_unchecked, files, image_send, image_send_unchecked, image_thumb, implement, invalid,
    peer_caps_changed, queue, raw, read, reply, reply_error, request_of, request_paged_of, send, send_keyed,
    session_continue, session_offering, session_read, session_watch, sessions, start, threads, watch,
};
pub use platform_reply::{AgentExport, AgentFailure, AgentReply};
pub use platform_request::{AgentRequest, QueueAction};
pub(crate) use pushes::{
    refresh_catalogs, send_ask, send_asked, send_catalog, send_draft, send_event, send_question,
    send_questioned, send_session, send_session_item, sessions_toggled, set_catalog, thread_for, toggled,
    unwatch_on_platform,
};
use serve::{PcAnswer, answer};
pub(crate) use serve::{ask_platform, ask_platform_within, decode, failure_message, refusal};
pub(crate) use streams::{serve_export, serve_image, serve_thumb};

/// The per-device toggle on the PC that governs the service (off by default).
pub const TOGGLE: &str = agent::TOGGLE;
/// The per-device toggle on the PC for sessions started outside G7 Link
/// (off by default; counts only while [`TOGGLE`] is on).
pub const SESSIONS_TOGGLE: &str = agent::SESSIONS_TOGGLE;

/// How long the platform has to answer one request.
pub(crate) const PLATFORM_LIMIT: Duration = Duration::from_secs(15);
/// How long an export stream waits for the request, or for the PC's answer.
const EXPORT_WAIT: Duration = Duration::from_secs(20);
/// How long an export's text may take to cross.
const EXPORT_SEND: Duration = Duration::from_secs(60);
/// Reasoning items remembered (thread, item id), so their deltas can be
/// kept from phones without `agent.items2`. The oldest go first.
const REASONING_KEPT: usize = 256;
/// Secret questions remembered (their tokens), so a phone's reply to one is
/// refused here. The oldest go first.
const SECRETS_KEPT: usize = 64;
/// How long an image stream waits for its meta, or for the PC's answer.
const IMAGE_WAIT: Duration = Duration::from_secs(20);
/// How long an image's bytes may take to cross (contract: an upload not
/// ended in 60 s is dropped).
const IMAGE_SEND: Duration = Duration::from_secs(60);

/// A phone's delta pacing: when the last one went, and the one waiting for its turn.
#[derive(Debug, Default)]
struct Gate {
    last: Option<Instant>,
    pending: Option<AgentEvent>,
    scheduled: bool,
}

/// One session's pacing: when its last change went, and the newest one
/// waiting for its turn.
#[derive(Debug, Default)]
struct SessionGate {
    last: Option<Instant>,
    pending: Option<AgentSessionEvent>,
    scheduled: bool,
}

#[derive(Debug, Default)]
struct Inner {
    /// PC: what phones may start here; `None` while the host is gone.
    catalog: Option<AgentCatalog>,
    /// PC: the thread each phone shows, for this session.
    watching: HashMap<DeviceId, String>,
    /// PC: phones that already caused the one-time prompt.
    prompted: HashSet<DeviceId>,
    /// PC: delta pacing per phone.
    gates: HashMap<DeviceId, Gate>,
    /// PC: the session each phone shows, for this connection.
    session_watching: HashMap<DeviceId, String>,
    /// PC: phones that already caused the one-time sessions prompt.
    prompted_sessions: HashSet<DeviceId>,
    /// PC: `agent.session` pacing per session id.
    session_gates: HashMap<String, SessionGate>,
    /// Phone: the last catalog each PC sent, if it had agents, and what that
    /// PC offered when it was last told.
    peer_catalogs: HashMap<DeviceId, (AgentCatalog, PeerOffers)>,
    /// PC: reasoning items seen lately, as (thread, item id).
    reasoning: VecDeque<(String, String)>,
    /// PC: tokens of secret questions sent lately (a phone may not answer them).
    secrets: VecDeque<String>,
    /// PC: phones with an image upload running (one at a time each).
    uploading: HashSet<DeviceId>,
    /// PC: the form of the catalog each phone got last: with §5 or not.
    catalog_forms: HashMap<DeviceId, bool>,
    /// Phone: PCs whose held messages are being sent, and whether to look
    /// once more when that's done.
    flushing: HashMap<DeviceId, bool>,
}

/// Phone: what a PC offers on top of `agent.host`, as it last said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PeerOffers {
    /// `agent.say_why`.
    pub say_why: bool,
    /// `agent.control`.
    pub control: bool,
}

impl Inner {
    /// Remembers that `item` of `thread` is a reasoning item.
    fn note_reasoning(&mut self, thread: &str, item: &AgentItem) {
        if !item.is_reasoning() || self.is_reasoning(thread, &item.id) {
            return;
        }
        if self.reasoning.len() == REASONING_KEPT {
            self.reasoning.pop_front();
        }
        self.reasoning.push_back((thread.to_owned(), item.id.clone()));
    }

    fn is_reasoning(&self, thread: &str, item_id: &str) -> bool {
        self.reasoning.iter().any(|(t, i)| t == thread && i == item_id)
    }

    /// Remembers that the question `token` is secret.
    fn note_secret(&mut self, token: &str) {
        if self.secrets.iter().any(|t| t == token) {
            return;
        }
        if self.secrets.len() == SECRETS_KEPT {
            self.secrets.pop_front();
        }
        self.secrets.push_back(token.to_owned());
    }

    fn is_secret(&self, token: &str) -> bool {
        self.secrets.iter().any(|t| t == token)
    }
}

/// Phone: the saved threads, opened the first time they're needed.
#[derive(Default)]
enum CacheSlot {
    #[default]
    Unopened,
    Open(Arc<AgentCache>),
    /// It couldn't be opened; not tried again this run.
    Failed,
}

impl std::fmt::Debug for CacheSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unopened => "Unopened",
            Self::Open(_) => "Open",
            Self::Failed => "Failed",
        })
    }
}

/// Per-node agents state, on both sides.
#[derive(Debug, Default)]
pub(crate) struct Agents {
    inner: Mutex<Inner>,
    cache: Mutex<CacheSlot>,
    /// §7: the PC's presence, phones' views.
    pub(crate) presence: crate::agent_presence::Presence,
    /// §8: the reviews phones read before they commit.
    pub(crate) git: crate::agent_git::Reviews,
    /// §9: the phones that saw the `agent_reply` prompt.
    pub(crate) reply: crate::agent_reply::Replies,
}

impl Agents {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A session with `peer` ended: its watches and pending text go, its
    /// presence and view (§7), and on a phone the PC's catalog (it may come
    /// back different). True when it
    /// watched a session the platform should stop sending
    /// ([`unwatch_on_platform`]).
    #[must_use]
    pub fn session_ended(&self, peer: &DeviceId) -> bool {
        self.presence.session_ended(peer);
        let mut inner = self.lock();
        inner.watching.remove(peer);
        inner.gates.remove(peer);
        inner.peer_catalogs.remove(peer);
        inner.catalog_forms.remove(peer);
        inner.session_watching.remove(peer).is_some()
    }

    /// `peer` was unpaired: on a phone nothing of it stays saved. True as
    /// for [`session_ended`](Self::session_ended).
    #[must_use]
    pub fn remove_peer(&self, peer: &DeviceId) -> bool {
        let watched = self.session_ended(peer);
        self.presence.remove_peer(peer);
        self.git.forget(peer);
        self.reply.forget(peer);
        {
            let mut inner = self.lock();
            inner.prompted.remove(peer);
            inner.prompted_sessions.remove(peer);
            inner.flushing.remove(peer);
        }
        let cache = match &*self.cache.lock().unwrap_or_else(|e| e.into_inner()) {
            CacheSlot::Open(cache) => Some(cache.clone()),
            _ => None,
        };
        if let Some(cache) = cache
            && let Err(e) = cache.drop_pc(peer)
        {
            tracing::warn!(error = %e, "an unpaired PC's saved threads stayed");
        }
        watched
    }

    /// Phone: the saved threads, opened with `open` the first time.
    pub(crate) fn cache_or_open(&self, open: impl FnOnce() -> Result<AgentCache>) -> Option<Arc<AgentCache>> {
        let mut slot = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match &*slot {
            CacheSlot::Open(cache) => return Some(cache.clone()),
            CacheSlot::Failed => return None,
            CacheSlot::Unopened => {}
        }
        match open() {
            Ok(cache) => {
                let cache = Arc::new(cache);
                *slot = CacheSlot::Open(cache.clone());
                Some(cache)
            }
            Err(e) => {
                tracing::warn!(error = %e, "the saved agent threads can't be opened");
                *slot = CacheSlot::Failed;
                None
            }
        }
    }

    /// Phone: whether a flush of `peer`'s held messages may start now; while
    /// one runs, it's asked to look once more instead.
    pub(crate) fn begin_flush(&self, peer: DeviceId) -> bool {
        let mut inner = self.lock();
        match inner.flushing.get_mut(&peer) {
            Some(again) => {
                *again = true;
                false
            }
            None => {
                inner.flushing.insert(peer, false);
                true
            }
        }
    }

    /// Phone: a flush of `peer` ended; whether it should run once more.
    pub(crate) fn end_flush(&self, peer: DeviceId) -> bool {
        let mut inner = self.lock();
        match inner.flushing.get_mut(&peer) {
            Some(again) if *again => {
                *again = false;
                true
            }
            _ => {
                inner.flushing.remove(&peer);
                false
            }
        }
    }

    /// PC: `peer` stops watching its session; true when it watched one.
    fn unwatch_session(&self, peer: &DeviceId) -> bool {
        self.lock().session_watching.remove(peer).is_some()
    }

    /// PC: `peer` now shows `thread` (or none). Text waiting for another thread goes.
    fn watch(&self, peer: DeviceId, thread: Option<String>) {
        let mut inner = self.lock();
        match thread {
            Some(thread) => {
                if inner.watching.get(&peer) != Some(&thread) {
                    inner.gates.remove(&peer);
                }
                inner.watching.insert(peer, thread);
            }
            None => {
                inner.watching.remove(&peer);
                inner.gates.remove(&peer);
            }
        }
    }

    /// The last catalog `peer` sent, if it had agents.
    pub fn peer_catalog(&self, peer: &DeviceId) -> Option<AgentCatalog> {
        self.lock().peer_catalogs.get(peer).map(|(catalog, _)| catalog.clone())
    }

    /// PC: whether the question `token` is secret, as far as it was told.
    fn is_secret(&self, token: &str) -> bool {
        self.lock().is_secret(token)
    }
}

impl Shared {
    fn offers_agents(&self) -> bool {
        self.we_offer(agent::HOST)
    }

    /// Whether this PC sends `peer` anything from the service.
    fn agents_reach(&self, peer: &DeviceId) -> bool {
        self.toggle_on(peer, TOGGLE) && self.peer_offers(peer, agent::REMOTE)
    }

    /// Whether the paired `peer` offers `cap`, as it last said.
    pub(crate) fn peer_offers(&self, peer: &DeviceId, cap: &str) -> bool {
        self.store.get_peer(peer).ok().flatten().is_some_and(|p| p.caps.contains(cap))
    }

    /// Whether this PC offers §5 (`agent.control`).
    fn offers_control(&self) -> bool {
        self.we_offer(agent::CONTROL)
    }

    /// Whether this PC and `peer` both offer `agent.control`: only then does
    /// either side use §5.
    pub(crate) fn control_with(&self, peer: &DeviceId) -> bool {
        self.offers_control() && self.peer_offers(peer, agent::CONTROL)
    }

    /// The live sessions this PC sends agent pushes to.
    pub(crate) fn agent_recipients(&self) -> Vec<Arc<Session>> {
        self.agent_recipient_caps().into_iter().map(|r| r.session).collect()
    }

    /// [`agent_recipients`](Self::agent_recipients), each with what that phone takes.
    fn agent_recipient_caps(&self) -> Vec<Recipient> {
        if !self.offers_agents() {
            return Vec::new();
        }
        let sessions = self.live_sessions().into_iter().filter(|s| self.toggle_on(&s.peer, TOGGLE)).collect();
        self.with_caps(sessions, agent::REMOTE)
    }

    /// The phones that get §5's pushes (questions, drafts).
    fn control_recipients(&self) -> Vec<Arc<Session>> {
        self.agent_recipient_caps().into_iter().filter(|r| r.control).map(|r| r.session).collect()
    }

    /// `sessions` whose phone offers `cap`, each with what it takes.
    fn with_caps(&self, sessions: Vec<Arc<Session>>, cap: &str) -> Vec<Recipient> {
        let control = self.offers_control();
        sessions
            .into_iter()
            .filter_map(|s| {
                let caps = self.store.get_peer(&s.peer).ok().flatten()?.caps;
                caps.contains(cap).then(|| Recipient {
                    items2: caps.contains(agent::ITEMS2),
                    control: control && caps.contains(agent::CONTROL),
                    session: s,
                })
            })
            .collect()
    }

    /// The live sessions this PC sends §3's pushes to: both toggles on, and
    /// the phone shows sessions.
    pub(crate) fn session_recipients(&self) -> Vec<Arc<Session>> {
        self.session_recipient_caps().into_iter().map(|r| r.session).collect()
    }

    /// [`session_recipients`](Self::session_recipients), each with what that phone takes.
    fn session_recipient_caps(&self) -> Vec<Recipient> {
        if !self.we_offer(agent::SESSIONS) {
            return Vec::new();
        }
        let sessions = self
            .live_sessions()
            .into_iter()
            .filter(|s| self.toggle_on(&s.peer, TOGGLE) && self.toggle_on(&s.peer, SESSIONS_TOGGLE))
            .collect();
        self.with_caps(sessions, agent::FOLLOW)
    }
}

/// A phone the PC sends agent pushes to, and what it takes.
struct Recipient {
    session: Arc<Session>,
    /// `agent.items2`.
    items2: bool,
    /// `agent.control`, while this PC offers it too.
    control: bool,
}

/// Handles `agent.*` messages: requests on a PC, pushes on a phone.
pub(crate) async fn handle(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<bool> {
    let peer = session.peer;
    match env.t.as_str() {
        types::AGENT_THREADS
        | types::AGENT_START
        | types::AGENT_SEND
        | types::AGENT_CANCEL
        | types::AGENT_READ
        | types::AGENT_WATCH
        | types::AGENT_ANSWER
        | types::AGENT_SESSIONS
        | types::AGENT_SESSION_READ
        | types::AGENT_SESSION_WATCH
        | types::AGENT_SESSION_CONTINUE
        | types::AGENT_CONFIGURE
        | types::AGENT_QUEUE
        | types::AGENT_REPLY
        | types::AGENT_IMPLEMENT
        | types::AGENT_FILES
        | types::AGENT_COMMANDS
        | types::AGENT_DRAFT_GET
        | types::AGENT_DRAFT_SET => match answer(shared, peer, env).await {
            PcAnswer::Plain(reply) => rsp.send(reply).await?,
            PcAnswer::Threads(body) => rsp.paged(body).await?,
            PcAnswer::Items(body) => rsp.paged(*body).await?,
            PcAnswer::Sessions(body) => rsp.paged(body).await?,
            PcAnswer::SessionItems(body) => rsp.paged(*body).await?,
            PcAnswer::Files(body) => rsp.paged(body).await?,
            PcAnswer::Commands(body) => rsp.paged(body).await?,
        },
        t if crate::agent_history::is_request(t) => {
            crate::agent_history::handle_request(shared, peer, env, rsp).await?;
        }
        t if crate::agent_history::is_event(t) => crate::agent_history::handle_event(shared, peer, env).await,
        t if crate::agent_presence::is_message(t) => {
            crate::agent_presence::handle(shared, peer, env, rsp).await?;
        }
        t if crate::agent_git::is_request(t) => {
            crate::agent_git::handle_request(shared, peer, env, rsp).await?
        }
        t if crate::agent_git::is_event(t) => crate::agent_git::handle_event(shared, peer, env).await,
        t if crate::agent_reply::is_request(t) => {
            crate::agent_reply::handle_request(shared, peer, env, rsp).await?;
        }
        t if crate::agent_move::is_request(t) => {
            crate::agent_move::handle_request(shared, peer, env, rsp).await?;
        }
        t if crate::agent_folders::is_request(t) => {
            crate::agent_folders::handle_request(shared, peer, env, rsp).await?;
        }
        types::AGENT_FOLDER_PROMPT if shared.we_offer(agent::REMOTE) => {
            crate::agent_folders::prompt_arrived(shared, peer, env);
        }
        t if crate::agent_handoff::is_message(t) => {
            crate::agent_handoff::handle(shared, peer, env, rsp).await?;
        }
        t if crate::agent_beside::is_message(t) => {
            crate::agent_beside::handle(shared, peer, env, rsp).await?;
        }
        t if crate::agent_scripts::is_request(t) => {
            crate::agent_scripts::handle_request(shared, peer, env, rsp).await?;
        }
        t if crate::agent_scripts::is_event(t) => crate::agent_scripts::handle_event(shared, peer, env),
        types::AGENT_CATALOG if shared.we_offer(agent::REMOTE) => {
            let Ok(catalog) = env.body::<AgentCatalog>() else { return Ok(true) };
            if !catalog.is_valid() {
                return Ok(true);
            }
            let catalog = catalog.sanitized();
            let catalog = (!catalog.agents.is_empty()).then_some(catalog);
            crate::agent_history::catalog_arrived(shared, peer, catalog.is_some());
            if catalog.is_none() {
                shared.agents.presence.forget_pc(&peer);
            }
            let offers = peer_offers_now(shared, &peer);
            {
                let mut inner = shared.agents.lock();
                match &catalog {
                    Some(c) => inner.peer_catalogs.insert(peer, (c.clone(), offers)),
                    None => inner.peer_catalogs.remove(&peer),
                };
            }
            shared.emit(NodeEvent::AgentCatalog {
                device: peer,
                catalog,
                can_say_why: offers.say_why,
                can_control: offers.control,
            });
        }
        types::AGENT_EVENT if shared.we_offer(agent::REMOTE) => {
            if let Ok(event) = env.body::<AgentEvent>()
                && event.is_valid()
                && let Some(event) = event.sanitized()
            {
                crate::agent_history::event_arrived(shared, peer, &event).await;
                shared.emit(NodeEvent::AgentEvent { device: peer, event: Box::new(event) });
            }
        }
        types::AGENT_ASK if shared.we_offer(agent::REMOTE) => {
            if let Ok(ask) = env.body::<AgentAsk>()
                && ask.is_valid()
                && let Some(ask) = ask.sanitized()
            {
                shared.emit(NodeEvent::AgentAsk { device: peer, ask });
            }
        }
        types::AGENT_ASKED if shared.we_offer(agent::REMOTE) => {
            if let Ok(asked) = env.body::<AgentAsked>()
                && asked.is_valid()
                && let Some(asked) = asked.sanitized()
            {
                shared.emit(NodeEvent::AgentAsked {
                    device: peer,
                    token: asked.token,
                    thread: asked.thread,
                    outcome: asked.outcome,
                    by_name: asked.by_name,
                    message: asked.message,
                });
            }
        }
        types::AGENT_SESSION if shared.we_offer(agent::FOLLOW) => {
            if let Ok(event) = env.body::<AgentSessionEvent>()
                && event.is_valid()
                && let Some(event) = event.sanitized()
            {
                shared.emit(NodeEvent::AgentSession {
                    device: peer,
                    session: event.session,
                    removed: event.removed,
                });
            }
        }
        types::AGENT_SESSION_ITEM if shared.we_offer(agent::FOLLOW) => {
            if let Ok(item) = env.body::<AgentSessionItem>()
                && item.is_valid()
                && let Some(item) = item.sanitized()
            {
                shared.emit(NodeEvent::AgentSessionItem {
                    device: peer,
                    session: item.session,
                    item: item.item,
                });
            }
        }
        types::AGENT_QUESTION if shared.we_offer(agent::REMOTE) => {
            if let Ok(question) = env.body::<AgentQuestion>()
                && question.is_valid()
                && let Some(question) = question.sanitized()
            {
                shared.emit(NodeEvent::AgentQuestion { device: peer, question: question.for_phone() });
            }
        }
        types::AGENT_QUESTIONED if shared.we_offer(agent::REMOTE) => {
            if let Ok(done) = env.body::<AgentQuestioned>()
                && done.is_valid()
                && let Some(done) = done.sanitized()
            {
                shared.emit(NodeEvent::AgentQuestioned {
                    device: peer,
                    token: done.token,
                    thread: done.thread,
                    outcome: done.outcome,
                    by_name: done.by_name,
                });
            }
        }
        types::AGENT_DRAFT if shared.we_offer(agent::REMOTE) => {
            if let Ok(changed) = env.body::<AgentDraftChanged>()
                && changed.is_valid()
            {
                shared.emit(NodeEvent::AgentDraft { device: peer, key: changed.key, rev: changed.rev });
            }
        }
        types::AGENT_CATALOG
        | types::AGENT_EVENT
        | types::AGENT_ASK
        | types::AGENT_ASKED
        | types::AGENT_SESSION
        | types::AGENT_SESSION_ITEM
        | types::AGENT_QUESTION
        | types::AGENT_QUESTIONED
        | types::AGENT_DRAFT
        | types::AGENT_FOLDER_PROMPT => {}
        _ => return Ok(false),
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
