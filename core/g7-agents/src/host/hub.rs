// SPDX-License-Identifier: MPL-2.0
//! Connected clients: their outbound queues, and what each wants to hear.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

use super::presence;
use crate::api::*;

// ---- Outbound queues ----

pub(super) struct OutLine {
    pub(super) text: String,
    delta: bool,
}

/// One client's outbound queue: at most [`CLIENT_QUEUE`] lines; when full,
/// deltas go first, and a client still full is closed.
pub(super) struct Outbox {
    pub(super) queue: Mutex<VecDeque<OutLine>>,
    /// Wakes the writer.
    pub(super) notify: Notify,
    closed: std::sync::atomic::AtomicBool,
    /// Tells the reader the connection is closing.
    pub(super) closing: tokio::sync::watch::Sender<bool>,
}

impl Outbox {
    pub(super) fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            notify: Notify::new(),
            closed: Default::default(),
            closing: tokio::sync::watch::Sender::new(false),
        }
    }

    pub(super) fn push(&self, text: String, delta: bool) {
        if self.is_closed() {
            return;
        }
        {
            let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if queue.len() >= CLIENT_QUEUE {
                if delta {
                    return;
                }
                match queue.iter().position(|l| l.delta) {
                    Some(pos) => {
                        queue.remove(pos);
                    }
                    None => {
                        drop(queue);
                        self.close();
                        return;
                    }
                }
            }
            queue.push_back(OutLine { text, delta });
        }
        self.notify.notify_one();
    }

    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.closing.send_replace(true);
        self.notify.notify_one();
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub(super) fn pop(&self) -> Option<OutLine> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }
}

pub(super) async fn write_loop(outbox: Arc<Outbox>, mut writer: tokio::net::unix::OwnedWriteHalf) {
    loop {
        while let Some(line) = outbox.pop() {
            let mut bytes = line.text.into_bytes();
            bytes.push(b'\n');
            if writer.write_all(&bytes).await.is_err() {
                outbox.close();
                return;
            }
        }
        if outbox.is_closed() {
            let _ = writer.shutdown().await;
            return;
        }
        outbox.notify.notified().await;
    }
}

// ---- Subscribers ----

#[derive(Debug, Clone)]
pub(super) struct Subscription {
    pub(super) threads: ThreadSelection,
    pub(super) deltas: bool,
    pub(super) sessions: bool,
}

/// What a client said it understands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Caps {
    /// Thinking items as they are.
    pub items2: bool,
    /// Plan and question items, and mode `plan`, as they are.
    pub items3: bool,
}

impl Caps {
    pub(super) fn of(hello: &HelloParams) -> Caps {
        Caps { items2: hello.has(cap::ITEMS2), items3: hello.has(cap::ITEMS3) }
    }
}

pub(super) struct ClientSlot {
    kind: ClientKind,
    /// It said `items2`: it gets thinking items as they are.
    pub(super) items2: bool,
    /// It said `items3`: it gets plan and question items as they are.
    pub(super) items3: bool,
    pub(super) outbox: Arc<Outbox>,
    pub(super) subscription: Option<Subscription>,
    pub(super) viewing: Option<String>,
    pub(super) viewing_session: Option<String>,
    /// When `viewing` and `viewing_session` last changed ([`Hub::next_seq`]).
    pub(super) viewing_since: u64,
    pub(super) session_since: u64,
    /// It said `presence`: it gets the `ui.presence` event (a launcher or G7 Link).
    pub(super) presence: bool,
    /// G7 Link that said `handoff`: it gets the `ui.handoff` event.
    pub(super) handoff: bool,
    /// G7 Link that said `photo`: it may get the `ui.photo` event.
    pub(super) photo: bool,
    /// G7 Link that said `phone_use`: it may get the `ui.phone` event.
    pub(super) phone_use: bool,
    /// G7 Link that said `beside`: it gets the `ui.beside` event.
    pub(super) beside: bool,
    /// It said `scripts`: it gets the `script.progress` event.
    pub(super) scripts: bool,
    /// The one session whose items this connection gets.
    watching: Option<String>,
    /// It called `sessions.scan`: it gets `sessions.scanned`.
    pub(super) scans: bool,
}

impl ClientSlot {
    pub(super) fn new(kind: ClientKind, caps: Caps, outbox: Arc<Outbox>) -> Self {
        Self {
            kind,
            items2: caps.items2,
            items3: caps.items3,
            outbox,
            subscription: None,
            viewing: None,
            viewing_session: None,
            viewing_since: 0,
            session_since: 0,
            presence: false,
            handoff: false,
            photo: false,
            phone_use: false,
            beside: false,
            scripts: false,
            watching: None,
            scans: false,
        }
    }

    /// A launcher or G7 Link: a client that shows threads to a person.
    pub(super) fn shows_threads(&self) -> bool {
        matches!(self.kind, ClientKind::Launcher | ClientKind::Link)
    }
}

/// Connected clients and what each wants to hear, and what G7 Link said of
/// presence. The presence lock is never taken while the clients' is held.
#[derive(Default)]
pub struct Hub {
    pub(super) clients: Mutex<HashMap<u64, ClientSlot>>,
    pub(super) presence: Mutex<presence::Presence>,
    /// Orders what connections view, newest first.
    pub(super) seq: AtomicU64,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub").field("clients", &self.lock().len()).finish()
    }
}

impl Hub {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, ClientSlot>> {
        self.clients.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sends `event` to every subscribed client it concerns. Session events
    /// go only to clients that asked for them: `session.state` and
    /// `session.removed` to subscriptions with `sessions`, `session.item` to
    /// the connections watching that session. A thinking item reaches a
    /// client without `items2` as [`Item::legacy`].
    pub fn broadcast(&self, event: &Event) {
        self.send(event, false);
    }

    /// [`Hub::broadcast`] to the clients that said `items2` only: a delta of
    /// thinking, which the others never see.
    pub fn broadcast_items2(&self, event: &Event) {
        self.send(event, true);
    }

    pub(super) fn send(&self, event: &Event, items2_only: bool) {
        let line = event.to_line();
        if matches!(event, Event::SessionsScanned(_)) {
            for slot in self.lock().values().filter(|s| s.scans) {
                slot.outbox.push(line.clone(), false);
            }
            return;
        }
        if let Some(session) = event.session_id() {
            let item = matches!(event, Event::SessionItem(_));
            for slot in self.lock().values() {
                let wants = if item {
                    slot.watching.as_deref() == Some(session)
                } else {
                    slot.subscription.as_ref().is_some_and(|s| s.sessions)
                };
                if wants {
                    slot.outbox.push(line.clone(), false);
                }
            }
            return;
        }
        if matches!(event, Event::ThreadItem(e) if e.item.kind == ItemKind::Unknown) {
            return;
        }
        // The forms clients that didn't say `items2` or `items3` get, made
        // once each, when they differ.
        let mut forms: HashMap<Caps, Option<String>> = HashMap::new();
        let delta = matches!(event, Event::ThreadDelta(_));
        let script = matches!(event, Event::ScriptProgress(_));
        let thread = event.thread_id();
        for slot in self.lock().values() {
            let Some(sub) = &slot.subscription else { continue };
            if (delta && !sub.deltas) || (script && !slot.scripts) {
                continue;
            }
            if items2_only && !slot.items2 {
                continue;
            }
            if let Some(thread) = thread
                && !sub.threads.contains(thread)
            {
                continue;
            }
            let caps = Caps { items2: slot.items2, items3: slot.items3 };
            let form = forms.entry(caps).or_insert_with(|| event_for(event, caps).map(|e| e.to_line()));
            slot.outbox.push(form.as_deref().unwrap_or(&line).to_owned(), delta);
        }
    }

    /// Sends `event` to every subscribed connection but `except`.
    pub fn broadcast_except(&self, event: &Event, except: u64) {
        let line = event.to_line();
        for (id, slot) in self.lock().iter() {
            if *id != except && slot.subscription.is_some() {
                slot.outbox.push(line.clone(), false);
            }
        }
    }

    /// Sends `ui.open` to every launcher and G7 Link; how many got it.
    pub fn ui_open(&self, thread_id: &str) -> usize {
        let line = Event::UiOpen(ThreadIdParams { thread_id: thread_id.to_owned() }).to_line();
        let mut sent = 0;
        for slot in self.lock().values().filter(|s| s.shows_threads()) {
            slot.outbox.push(line.clone(), false);
            sent += 1;
        }
        sent
    }

    /// Sends `ui.open` to G7 Link's connections but `except`; how many got it.
    pub fn ui_open_in_link(&self, thread_id: &str, except: u64) -> usize {
        let line = Event::UiOpen(ThreadIdParams { thread_id: thread_id.to_owned() }).to_line();
        let mut sent = 0;
        for (_, slot) in self.lock().iter().filter(|(id, s)| **id != except && s.kind == ClientKind::Link) {
            slot.outbox.push(line.clone(), false);
            sent += 1;
        }
        sent
    }

    /// Sends `ui.handoff` to G7 Link's connections that said `handoff`; how many got it.
    pub(crate) fn send_handoff(&self, event: &HandoffEvent) -> usize {
        let line = Event::UiHandoff(event.clone()).to_line();
        let mut sent = 0;
        for slot in self.lock().values().filter(|s| s.handoff) {
            slot.outbox.push(line.clone(), false);
            sent += 1;
        }
        sent
    }

    /// Sends `ui.beside` to G7 Link's connections that said `beside`; how many got it.
    pub(crate) fn send_beside(&self, event: &BesideEvent) -> usize {
        let line = Event::UiBeside(event.clone()).to_line();
        let mut sent = 0;
        for slot in self.lock().values().filter(|s| s.beside) {
            slot.outbox.push(line.clone(), false);
            sent += 1;
        }
        sent
    }

    /// The G7 Link connection a photo request goes to: the newest that said `photo`.
    pub(crate) fn photo_link(&self) -> Option<u64> {
        self.lock().iter().filter(|(_, s)| s.photo).map(|(id, _)| *id).max()
    }

    /// The G7 Link connection a phone request goes to: the newest that said `phone_use`.
    pub(crate) fn phone_use_link(&self) -> Option<u64> {
        self.lock().iter().filter(|(_, s)| s.phone_use).map(|(id, _)| *id).max()
    }

    /// Sends `event` to connection `client` alone; whether it is still connected.
    pub(crate) fn send_to(&self, client: u64, event: &Event) -> bool {
        let clients = self.lock();
        let Some(slot) = clients.get(&client) else { return false };
        slot.outbox.push(event.to_line(), false);
        true
    }

    /// A launcher or G7 Link says its window shows this thread to the user
    /// right now (`ui.viewing`), or a phone does (a fresh `ui.presence`).
    pub fn viewed(&self, thread_id: &str) -> bool {
        self.viewed_at(thread_id, Instant::now())
    }

    pub(crate) fn viewed_at(&self, thread_id: &str, now: Instant) -> bool {
        let on_pc =
            self.lock().values().any(|s| s.shows_threads() && s.viewing.as_deref() == Some(thread_id));
        on_pc || self.lock_presence().views(thread_id, now)
    }

    pub(crate) fn lock_presence(&self) -> std::sync::MutexGuard<'_, presence::Presence> {
        self.presence.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The `ui.presence` event as things are at `now`.
    pub(crate) fn presence_event(&self, now: Instant) -> PresenceEvent {
        let (viewing, sessions) = {
            let clients = self.lock();
            let shown = || clients.values().filter(|s| s.shows_threads());
            let threads = shown().filter_map(|s| Some((s.viewing_since, s.viewing.clone()?)));
            let sessions = shown().filter_map(|s| Some((s.session_since, s.viewing_session.clone()?)));
            (
                newest(threads.filter(|(_, id)| is_valid_thread_id(id))),
                newest(sessions.filter(|(_, id)| is_valid_session_id(id))),
            )
        };
        self.lock_presence().event(viewing, sessions, now)
    }

    /// Sends the `ui.presence` event to the launchers and G7 Links that said
    /// `presence`, or to connection `only`.
    pub(crate) fn send_presence(&self, event: &PresenceEvent, only: Option<u64>) {
        let line = Event::UiPresence(event.clone()).to_line();
        for (id, slot) in self.lock().iter() {
            if slot.presence && slot.shows_threads() && only.is_none_or(|o| o == *id) {
                slot.outbox.push(line.clone(), false);
            }
        }
    }

    /// The threads a launcher or G7 Link shows now, or a phone does.
    pub(crate) fn viewed_threads(&self, now: Instant) -> std::collections::HashSet<String> {
        let mut viewed: std::collections::HashSet<String> =
            self.lock().values().filter(|s| s.shows_threads()).filter_map(|s| s.viewing.clone()).collect();
        if let Some(presence) = self.lock_presence().fresh(now) {
            viewed.extend(presence.remote.iter().filter_map(|r| r.thread_id.clone()));
        }
        viewed.retain(|id| is_valid_thread_id(id));
        viewed
    }

    /// `client` is a launcher or G7 Link: what it views counts as read.
    pub(super) fn viewed_by(&self, client: u64) -> bool {
        self.lock().get(&client).is_some_and(ClientSlot::shows_threads)
    }

    /// Some connection subscribed with `sessions` or watches a session.
    pub fn wants_sessions(&self) -> bool {
        self.lock()
            .values()
            .any(|s| s.watching.is_some() || s.subscription.as_ref().is_some_and(|sub| sub.sessions))
    }

    /// The sessions some connection watches.
    pub fn watched_sessions(&self) -> std::collections::HashSet<String> {
        self.lock().values().filter_map(|s| s.watching.clone()).collect()
    }

    /// No connection watches a session any more.
    pub(super) fn clear_watches(&self) {
        for slot in self.lock().values_mut() {
            slot.watching = None;
        }
    }

    /// Sets what `client` watches, unless that would make more than
    /// [`MAX_WATCHED_SESSIONS`] sessions watched.
    pub(super) fn set_watch(&self, client: u64, session: Option<String>) -> bool {
        let mut clients = self.lock();
        if let Some(wanted) = &session {
            let others: std::collections::HashSet<&String> = clients
                .iter()
                .filter(|(id, _)| **id != client)
                .filter_map(|(_, s)| s.watching.as_ref())
                .collect();
            if !others.contains(wanted) && others.len() >= MAX_WATCHED_SESSIONS {
                return false;
            }
        }
        if let Some(slot) = clients.get_mut(&client) {
            slot.watching = session;
        }
        true
    }

    pub(super) fn set(&self, client: u64, f: impl FnOnce(&mut ClientSlot)) {
        if let Some(slot) = self.lock().get_mut(&client) {
            f(slot);
        }
    }
}

/// Ids by when they were last chosen, newest first, each once, at most
/// [`MAX_PRESENCE_VIEWING`].
fn newest(views: impl Iterator<Item = (u64, String)>) -> Vec<String> {
    let mut views: Vec<(u64, String)> = views.collect();
    views.sort_by_key(|(since, _)| std::cmp::Reverse(*since));
    let mut out: Vec<String> = Vec::with_capacity(MAX_PRESENCE_VIEWING);
    for (_, id) in views {
        if !out.contains(&id) {
            out.push(id);
            if out.len() == MAX_PRESENCE_VIEWING {
                break;
            }
        }
    }
    out
}

/// `event` as a client with `caps` gets it, when that differs from the
/// event itself; `None` when it doesn't.
fn event_for(event: &Event, caps: Caps) -> Option<Event> {
    match event {
        Event::ThreadItem(e) => {
            let item = e.item.for_caps(caps.items2, caps.items3)?;
            (item != e.item)
                .then(|| Event::ThreadItem(ThreadItemEvent { thread_id: e.thread_id.clone(), item }))
        }
        Event::ThreadState(e) if !caps.items3 && e.thread.mode == Mode::Plan => {
            Some(Event::ThreadState(ThreadResult { thread: e.thread.legacy() }))
        }
        _ => None,
    }
}
