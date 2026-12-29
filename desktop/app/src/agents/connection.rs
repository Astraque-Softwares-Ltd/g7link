// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection to the host: reaching it, following its events, and
//! connecting again.

use std::{sync::Arc, time::Duration};

use g7_agents::{
    api::{self, ClientKind, Event, HelloParams, SubscribeParams, ThreadSelection, UiViewingParams, cap},
    client::{Client, ClientError, Events, Launch, When},
};
use g7link_core::{
    AgentAsk, AgentAsked, AgentCatalog, AgentCut, AgentEvent, AgentImportProgress, AgentPresence,
    AgentQuestion, AgentQuestioned, AgentSession, AgentTurn, DeviceId, Node, agent,
};

use super::*;
use crate::{core_host, i18n::tr};

// ---- The connection ----

/// What the host is wanted for right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    /// Connect if it runs, but don't start it.
    Look,
    /// The page, the user or a phone needs it: start it if needed.
    Run,
}

/// Where the host's news goes, and what decides whether it's wanted: the
/// node, or a test.
pub(super) trait Relay {
    fn want(&self) -> Want;
    async fn catalog(&self, catalog: Option<AgentCatalog>);
    async fn event(&self, event: AgentEvent, started_by: Option<DeviceId>);
    async fn ask(&self, ask: AgentAsk);
    async fn asked(&self, asked: AgentAsked);
    async fn session(&self, session: Option<AgentSession>, removed: Option<String>);
    /// An agent asks: phones that get it are told (a secret one without its asks).
    async fn question(&self, question: AgentQuestion);
    async fn questioned(&self, questioned: AgentQuestioned);
    /// A draft changed: phones but `except` are told to read it again.
    async fn draft(&self, key: String, rev: u64, except: Option<DeviceId>);
    /// A turn started or ended, or its restore point settled.
    async fn turn(&self, thread: String, turn: AgentTurn);
    /// Items left a thread (a rewind), or came back (its undo).
    async fn cut(&self, cut: AgentCut);
    /// How bringing in sessions goes.
    async fn import(&self, progress: AgentImportProgress);
    /// Who is at this PC and what it shows, for phones (never another
    /// phone's view).
    async fn presence(&self, told: AgentPresence);
    /// A thread's folder changed (`git.changed`): the phones' strip.
    async fn git_changed(&self, change: g7link_core::AgentGitChanged);
    /// A source-control job's new lines (`git.progress`); `by`: the device that asked.
    async fn git_progress(&self, job: g7link_core::AgentJob, by: Option<DeviceId>);
    /// A run's new lines (`script.progress`), to phones as `agent.script`.
    async fn script_progress(&self, run: g7link_core::AgentScriptRun, by: Option<DeviceId>);
}

/// The node: phones get the host's news through the core.
struct NodeRelay(Node);

impl Relay for NodeRelay {
    fn want(&self) -> Want {
        let node = &self.0;
        let (user_started, page_open) = {
            let s = lock();
            (s.user_started, s.page_open)
        };
        let phones = || {
            node.paired_devices().unwrap_or_default().iter().any(|d| {
                node.device_toggles(d.id)
                    .unwrap_or_default()
                    .iter()
                    .any(|(name, on)| *on && *name == agent::TOGGLE)
            })
        };
        if user_started || page_open || phones() { Want::Run } else { Want::Look }
    }

    async fn catalog(&self, catalog: Option<AgentCatalog>) {
        let _ = self.0.set_agent_catalog(catalog).await;
    }

    async fn event(&self, event: AgentEvent, started_by: Option<DeviceId>) {
        if let Err(e) = self.0.agent_event(event, started_by).await {
            tracing::debug!(error = %e, "an agent event wasn't passed on");
        }
    }

    async fn ask(&self, ask: AgentAsk) {
        if let Err(e) = self.0.agent_ask(ask).await {
            tracing::debug!(error = %e, "an agent ask wasn't passed on");
        }
    }

    async fn asked(&self, asked: AgentAsked) {
        let _ = self.0.agent_asked(asked).await;
    }

    async fn session(&self, session: Option<AgentSession>, removed: Option<String>) {
        if let Err(e) = self.0.agent_session(session, removed).await {
            tracing::debug!(error = %e, "a session change wasn't passed on");
        }
    }

    async fn question(&self, question: AgentQuestion) {
        if let Err(e) = self.0.agent_question(question).await {
            tracing::debug!(error = %e, "a question wasn't passed on");
        }
    }

    async fn questioned(&self, questioned: AgentQuestioned) {
        let _ = self.0.agent_questioned(questioned).await;
    }

    async fn draft(&self, key: String, rev: u64, except: Option<DeviceId>) {
        let _ = self.0.agent_draft(key, rev, except).await;
    }

    async fn turn(&self, thread: String, turn: AgentTurn) {
        if let Err(e) = self.0.agent_turn(thread, turn).await {
            tracing::debug!(error = %e, "a turn wasn't passed on");
        }
    }

    async fn cut(&self, cut: AgentCut) {
        if let Err(e) = self.0.agent_cut(cut).await {
            tracing::debug!(error = %e, "a cut wasn't passed on");
        }
    }

    async fn import(&self, progress: AgentImportProgress) {
        if let Err(e) = self.0.agent_import_progress(progress).await {
            tracing::debug!(error = %e, "an import's progress wasn't passed on");
        }
    }

    async fn presence(&self, told: AgentPresence) {
        presence::tell_phones(&self.0, told);
    }
    async fn git_changed(&self, change: g7link_core::AgentGitChanged) {
        if let Err(e) = self.0.agent_git_changed(change).await {
            tracing::debug!(error = %e, "a folder's change wasn't relayed");
        }
    }
    async fn git_progress(&self, job: g7link_core::AgentJob, by: Option<DeviceId>) {
        if let Err(e) = self.0.agent_git_progress(job, by).await {
            tracing::debug!(error = %e, "a job's lines weren't relayed");
        }
    }
    async fn script_progress(&self, run: g7link_core::AgentScriptRun, by: Option<DeviceId>) {
        if let Err(e) = self.0.agent_script_progress(run, by).await {
            tracing::debug!(error = %e, "a run's lines weren't relayed");
        }
    }
}

/// What G7 Link says to the host: it understands reasoning items, plans and
/// questions, and the fields added with them (phones that don't get them as
/// the core makes them), it sets and hears presence, it takes the
/// launcher's hand-offs and photo requests, and it sends the pane a phone
/// beside the PC shows.
pub(super) fn hello() -> HelloParams {
    HelloParams::new(
        ClientKind::Link,
        &[
            cap::ITEMS2,
            cap::ITEMS3,
            cap::PRESENCE,
            cap::HANDOFF,
            cap::PHOTO,
            cap::BESIDE,
            cap::SCRIPTS,
            cap::PHONE_USE,
        ],
    )
}

/// A connection that follows a session for a phone: as [`hello`], but it
/// doesn't hear presence (the page's connection relays it).
pub(super) fn watch_hello() -> HelloParams {
    HelloParams::new(ClientKind::Link, &[cap::ITEMS2, cap::ITEMS3])
}

pub(super) async fn run() {
    let Some(node) = core_host::wait_for_node().await else { return };
    let launch = Launch::current();
    follow(bridge(), &NodeRelay(node), &launch, |want| {
        let launch = launch.clone();
        async move { connect(&launch, want).await }
    })
    .await;
}

/// Connects to the host, starting it when it's wanted. An outdated host
/// (older than this build, or its program replaced by an upgrade) that runs
/// no thread is replaced by the current one either way.
async fn connect(launch: &Launch, want: Want) -> Result<(Client, Events), ClientError> {
    if want == Want::Run {
        return Client::connect_or_spawn_as(launch, hello()).await;
    }
    let (client, events) = Client::connect(&launch.socket, hello()).await?;
    match client.replace(launch, When::Idle).await {
        Ok(Some(replaced)) => Ok(replaced),
        Ok(None) => Ok((client, events)),
        Err(e) => {
            tracing::warn!(error = %e, "the outdated agent host wasn't replaced");
            Ok((client, events))
        }
    }
}

/// Keeps a connection to the host: a running one is always followed; one
/// that isn't running is looked for every 15 s, or started (retrying after
/// 1, 2, 4 … 30 s) while something needs it. Phones hear there's nothing
/// while it's away.
pub(super) async fn follow<R, F, Fut>(bridge: &Bridge, relay: &R, launch: &Launch, connect: F)
where
    R: Relay,
    F: Fn(Want) -> Fut,
    Fut: Future<Output = Result<(Client, Events), ClientError>>,
{
    let mut backoff = Duration::from_secs(1);
    let mut told_none = false;
    loop {
        let wanted = relay.want();
        if wanted == Want::Run {
            bridge.set_status(Status::Connecting);
        }
        match connect(wanted).await {
            Ok((client, events)) => {
                backoff = Duration::from_secs(1);
                // An outdated host replaced while followed hands over its successor.
                let (mut next, mut fresh) = (Some((client, events)), false);
                while let Some((client, events)) = next.take() {
                    next = serve(bridge, relay, launch, client, events, fresh).await;
                    fresh = true;
                }
                told_none = true;
            }
            Err(e) => {
                let status = match &e {
                    ClientError::NotInstalled => Status::NotInstalled,
                    ClientError::Io(_) if wanted == Want::Look => Status::NotRunning,
                    _ => Status::Failed,
                };
                if wanted == Want::Run {
                    tracing::info!(error = %e, "can't reach the agent host");
                }
                bridge.set_status(status);
                if !std::mem::replace(&mut told_none, true) {
                    relay.catalog(None).await;
                }
                let wait = if wanted == Want::Look || status == Status::NotInstalled {
                    LOOK_EVERY
                } else {
                    let wait = backoff;
                    backoff = (backoff * 2).min(BACKOFF_MAX);
                    wait
                };
                let _ = tokio::time::timeout(wait, bridge.wake.notified()).await;
            }
        }
    }
}

/// Follows the host until the connection closes, or until an outdated host
/// was replaced: then the connection to its successor, to follow next. A
/// `fresh` host (that successor) isn't replaced on its own again, so a binary
/// older than this build can't make it restart after every turn.
async fn serve<R: Relay>(
    bridge: &Bridge,
    relay: &R,
    launch: &Launch,
    client: Client,
    mut events: Events,
    fresh: bool,
) -> Option<(Client, Events)> {
    let seeded = async {
        let subscribe = SubscribeParams { threads: ThreadSelection::All, deltas: true, sessions: true };
        client.subscribe_with(subscribe).await?;
        let agents = client.agents_list(false).await?;
        let folders = client.folders_list().await?;
        let threads = client.threads_list(Some(LISTED_THREADS as u32), None).await.unwrap_or_default();
        let sessions = client.sessions_list(Some(api::MAX_SESSIONS as u32)).await;
        let settings = following::read(&client).await;
        Ok::<_, ClientError>((agents, folders, threads, sessions, settings))
    };
    let (agents, folders, threads, sessions, settings) = match seeded.await {
        Ok(seeded) => seeded,
        Err(e) => {
            tracing::warn!(error = %e, "the agent host didn't answer");
            bridge.set_status(Status::Failed);
            return None;
        }
    };
    let outdated = client.outdated(&launch.version).is_some();
    let says_why = client.host().has(cap::DENY_MESSAGE);
    let control = client.host().has(cap::CONTROL);
    let moves = client.host().has(cap::MOVE) && client.host().has(cap::PLACE);
    let history = client.host().has(cap::HISTORY);
    let undo = client.host().has(cap::UNDO);
    let presence = client.host().has(cap::PRESENCE);
    let git = client.host().has(cap::GIT);
    let has_scripts = client.host().has(cap::SCRIPTS);
    let pr_detail = client.host().has(cap::PR_DETAIL);
    if outdated {
        tracing::info!(
            host = %client.host().host_version,
            "the agent host is out of date; it's replaced once no thread runs on it"
        );
    }
    let (reopen, conn) = {
        let mut s = bridge.lock();
        s.client = Some(client.clone());
        s.conn += 1;
        // A new connection views nothing until told.
        s.viewing_sent = Some((s.conn, UiViewingParams::default()));
        s.status = Status::Connected;
        s.outdated = outdated;
        s.says_why = says_why;
        s.sessions_unsupported = matches!(&sessions, Err(e) if e.is_unknown_method());
        s.agents = agents;
        s.folders = folders;
        s.threads = threads.into_iter().map(|t| (t.id.clone(), t)).collect();
        s.sessions = sessions.unwrap_or_default();
        s.following = settings.map(|x| x.follow_sessions);
        s.keep_awake = settings.filter(|_| control).map(|x| x.keep_awake);
        s.limit_alarm = settings.filter(|_| presence).map(|x| x.limit_alarm);
        s.control = control;
        s.moves = moves;
        s.history = history;
        s.undo = undo;
        (s.open.as_ref().map(|o| (o.generation, o.kind, o.id.clone())), s.conn)
    };
    presence::connected(conn, presence);
    bridge.connected.send_replace(true);
    source::connected(git);
    scripts::connected(has_scripts);
    review::connected(pr_detail);
    changed();
    core_host::refresh_capabilities();
    relay.catalog(Some(bridge.catalog())).await;
    if let Some((generation, kind, id)) = reopen
        && core_host::try_host().is_some()
    {
        core_host::spawn(load(client.clone(), generation, kind, id, false));
    }
    sync_viewing();
    // Replaced on its own once its threads finish; given up after a failed try
    // (the user can still restart it).
    let mut may_swap = outdated && !fresh;
    let successor = loop {
        tokio::select! {
            event = events.recv() => {
                let Some(event) = event else { break None };
                let settles =
                    matches!(event, Event::ThreadState(_) | Event::ThreadDone(_) | Event::ThreadRemoved(_));
                relay_event(bridge, relay, &client, event).await;
                if may_swap && settles && !bridge.any_running() {
                    match swap(bridge, &client, launch, When::Idle).await {
                        Ok(Some(successor)) => break Some(successor),
                        Ok(None) => {}
                        Err(_) => may_swap = false,
                    }
                }
            }
            () = bridge.restart.notified() => {
                if !bridge.lock().outdated {
                    continue;
                }
                match swap(bridge, &client, launch, When::Now).await {
                    Ok(Some(successor)) => break Some(successor),
                    Ok(None) => {}
                    Err(_) => crate::bridge::app::show_message(tr!("Agents", "Couldn't restart agents")),
                }
            }
        }
    };
    let generation = {
        let mut s = bridge.lock();
        s.client = None;
        s.outdated = false;
        s.says_why = false;
        s.sessions_unsupported = false;
        s.threads.clear();
        s.questions.clear();
        s.control = false;
        s.moves = false;
        s.sessions.clear();
        s.following = None;
        s.keep_awake = None;
        s.limit_alarm = None;
        s.history = false;
        s.undo = false;
        s.shelf = None;
        s.search = history::Search::default();
        s.diff = None;
        s.rewind = None;
        s.store = None;
        s.scripts.cap = false;
        s.scripts.panel = scripts::Panel::default();
        s.review.cap = false;
        if let Some(import) = s.import.as_mut() {
            *import = history::Import::default();
        }
        s.open.as_mut().map(|open| {
            open.entries.clear();
            open.left_out.clear();
            open.reading.clear();
            open.asks.clear();
            open.resolved.clear();
            open.questions.clear();
            open.answering.reset();
            open.loading = true;
            open.gate = DeltaGate::default();
            open.turns = Arc::default();
            open.turn_paths = Arc::default();
            open.paths_asked.clear();
            open.left.clear();
            open.generation
        })
    };
    presence::disconnected(conn);
    photo::disconnected();
    phone_use::disconnected();
    if let Some(generation) = generation {
        reset_rows(bridge, generation);
    }
    core_host::refresh_capabilities();
    bridge.connected.send_replace(false);
    if successor.is_none() {
        bridge.set_status(Status::NotRunning);
        changed();
        relay.catalog(None).await;
    }
    successor
}

/// Replaces the outdated host (see [`Client::replace`]); while the user's
/// restart runs the page says it's connecting.
async fn swap(
    bridge: &Bridge,
    client: &Client,
    launch: &Launch,
    when: When,
) -> Result<Option<(Client, Events)>, ClientError> {
    if when == When::Now {
        bridge.set_status(Status::Connecting);
    }
    let result = client.replace(launch, when).await;
    match &result {
        Ok(Some((new, _))) => {
            tracing::info!(version = %new.host().host_version, "the agent host was updated")
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "the agent host couldn't be updated"),
    }
    if when == When::Now && !matches!(result, Ok(Some(_))) {
        bridge.set_status(Status::Connected);
    }
    result
}

/// The connected client, waiting a little for one when a request needs it.
pub(super) async fn connected_client() -> Option<Client> {
    if let Some(client) = lock().client.clone() {
        return Some(client);
    }
    wake();
    let mut connected = bridge().connected.subscribe();
    let _ = tokio::time::timeout(CONNECT_WAIT, connected.wait_for(|on| *on)).await;
    lock().client.clone()
}

pub(super) fn device_name(device: &DeviceId) -> String {
    core_host::node()
        .and_then(|node| node.paired_devices().ok())
        .and_then(|devices| devices.into_iter().find(|d| d.id == *device))
        .map(|d| d.info.name)
        .unwrap_or_else(|| device.short())
}
