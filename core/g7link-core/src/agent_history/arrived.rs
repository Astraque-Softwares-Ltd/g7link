// SPDX-License-Identifier: MPL-2.0
//! What the phone keeps of what arrives: events, lists and pages go into the
//! saved threads.

use std::sync::Arc;

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{
        AgentCut, AgentEvent, AgentImportProgress, AgentItems, AgentThread, AgentTurnEvent, agent, types,
    },
};

use super::{
    now_ms,
    outbox::{emit_outbox, kick_flush},
};
use crate::{Error, Result, agent_cache::AgentCache, events::NodeEvent, node::Shared};

/// Phone: one of §6's events from `peer`.
pub(crate) async fn handle_event(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) {
    if !shared.we_offer(agent::REMOTE) {
        return;
    }
    match env.t.as_str() {
        types::AGENT_TURN => {
            if let Ok(event) = env.body::<AgentTurnEvent>()
                && event.is_valid()
                && let Some(event) = event.sanitized()
            {
                shared.emit(NodeEvent::AgentTurn { device: peer, thread: event.thread, turn: event.turn });
            }
        }
        types::AGENT_CUT => {
            if let Ok(cut) = env.body::<AgentCut>()
                && cut.is_valid()
            {
                if !cut.restored {
                    let (thread, from, to) = (cut.thread.clone(), cut.from_seq, cut.to_seq);
                    with_cache(shared, move |cache| cache.cut(&peer, &thread, from, to)).await;
                }
                shared.emit(NodeEvent::AgentCut { device: peer, cut });
            }
        }
        types::AGENT_IMPORT_PROGRESS => {
            if let Ok(progress) = env.body::<AgentImportProgress>()
                && progress.is_valid()
            {
                shared.emit(NodeEvent::AgentImport { device: peer, progress });
            }
        }
        _ => {}
    }
}

/// Phone: a PC's catalog arrived; with agents in it, its held messages go.
pub(crate) fn catalog_arrived(shared: &Arc<Shared>, peer: DeviceId, has_agents: bool) {
    if has_agents {
        kick_flush(shared, peer);
    }
}

/// Phone: keeps what an `agent.event` says in the saved threads, and tries
/// held messages again when their thread changed.
pub(crate) async fn event_arrived(shared: &Arc<Shared>, peer: DeviceId, event: &AgentEvent) {
    let thread = event.thread.clone();
    match event.kind.as_str() {
        agent::event::STATE | agent::event::DONE => {
            let Some(state) = event.state.clone() else { return };
            let now = now_ms();
            let held = with_cache(shared, move |cache| {
                cache.save_thread(&peer, &state, now)?;
                cache.holds_for(&peer, &thread)
            })
            .await;
            if held == Some(true) {
                kick_flush(shared, peer);
            }
        }
        agent::event::ITEM => {
            if let Some(item) = event.item.clone() {
                with_cache(shared, move |cache| cache.save_item(&peer, &thread, &item)).await;
            }
        }
        agent::event::REMOVED => {
            with_cache(shared, move |cache| cache.remove_thread(&peer, &thread)).await;
        }
        _ => {}
    }
}

// ---- The saved threads ----

/// The cache, opened the first time it's needed on a phone; `None` on a PC
/// or when it can't be opened.
fn cache(shared: &Shared) -> Option<Arc<AgentCache>> {
    if !shared.we_offer(agent::REMOTE) {
        return None;
    }
    shared.agents.cache_or_open(|| {
        let cache = AgentCache::open(&shared.data_dir)?;
        let paired: Vec<DeviceId> = shared.store.list_peers()?.into_iter().map(|p| p.id).collect();
        cache.keep_only(&paired)?;
        Ok(cache)
    })
}

/// Runs `work` on the saved threads on a blocking thread; `None` when there
/// are none here or it failed (which is logged: a cache that fails costs
/// only what it would have saved).
pub(crate) async fn with_cache<T: Send + 'static>(
    shared: &Arc<Shared>,
    work: impl FnOnce(&AgentCache) -> Result<T> + Send + 'static,
) -> Option<T> {
    let shared = shared.clone();
    let done = tokio::task::spawn_blocking(move || cache(&shared).map(|cache| work(&cache))).await;
    match done {
        Ok(Some(Ok(value))) => Some(value),
        Ok(Some(Err(e))) => {
            tracing::warn!(error = %e, "the saved agent threads failed");
            None
        }
        Ok(None) | Err(_) => None,
    }
}

/// Like [`with_cache`], for the app's own calls: an error when the cache
/// can't be used.
pub(crate) async fn cache_call<T: Send + 'static>(
    shared: &Arc<Shared>,
    work: impl FnOnce(&AgentCache) -> Result<T> + Send + 'static,
) -> Result<T> {
    let shared = shared.clone();
    tokio::task::spawn_blocking(move || match cache(&shared) {
        Some(cache) => work(&cache),
        None => Err(Error::Unsupported),
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))?
}

/// Phone: a PC's list arrived: it's saved. Refused (`Denied`): that PC
/// turned agents off for this phone, so nothing of it is kept.
pub(crate) async fn threads_arrived(
    shared: &Arc<Shared>,
    peer: DeviceId,
    threads: &Result<Vec<AgentThread>>,
) {
    match threads {
        Ok(threads) => {
            let (threads, now) = (threads.clone(), now_ms());
            with_cache(shared, move |cache| cache.save_threads(&peer, &threads, now)).await;
        }
        Err(Error::Denied) => {
            with_cache(shared, move |cache| cache.drop_pc(&peer)).await;
            emit_outbox(shared, peer).await;
        }
        Err(_) => {}
    }
}

/// Phone: a page of a thread arrived; the first page means it was opened.
pub(crate) async fn page_arrived(shared: &Arc<Shared>, peer: DeviceId, page: &AgentItems, opened: bool) {
    let (page, now) = (page.clone(), now_ms());
    with_cache(shared, move |cache| cache.save_page(&peer, &page, now, opened)).await;
}

/// Phone: a thread came back from a request (start, configure, mark…).
pub(crate) async fn thread_arrived(shared: &Arc<Shared>, peer: DeviceId, thread: &AgentThread) {
    let (thread, now) = (thread.clone(), now_ms());
    with_cache(shared, move |cache| cache.save_thread(&peer, &thread, now)).await;
}
