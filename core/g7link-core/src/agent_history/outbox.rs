// SPDX-License-Identifier: MPL-2.0
//! Messages written while the PC can't be reached: held, then sent once and in
//! order.

use std::sync::Arc;

use g7link_protocol::{
    DeviceId,
    messages::{AgentSend, agent},
};

use super::{
    arrived::{cache_call, with_cache},
    now_ms,
};
use crate::{
    Error, Result,
    agent_cache::{AgentHeld, HeldState, HeldWhy},
    agents,
    events::NodeEvent,
    node::Shared,
};

/// Phone: tells the app how `peer`'s held messages stand.
pub(super) async fn emit_outbox(shared: &Arc<Shared>, peer: DeviceId) {
    if let Some(held) = with_cache(shared, move |cache| cache.held(&peer)).await {
        shared.emit(NodeEvent::AgentOutbox { device: peer, held });
    }
}

/// A fresh key for a message: 16 lowercase hex digits.
fn fresh_key() -> String {
    format!("{:016x}", rand::random::<u64>())
}

/// Whether `err` means the message didn't reach the PC (or its answer didn't
/// come back): then it's held, and sent again with the same key.
fn unreachable(err: &Error) -> bool {
    matches!(err, Error::Offline | Error::Timeout | Error::Network(_))
}

/// Phone: sends a message, holding it when the PC can't be reached (`hold`).
/// A held message is sent once, in order, when the PC is back: `Some` says
/// it's waiting. A message with images is never held: it fails offline. A
/// message for a thread with messages already held waits behind them.
pub(crate) async fn send_held(
    shared: &Arc<Shared>,
    peer: DeviceId,
    mut body: AgentSend,
    hold: bool,
) -> Result<Option<AgentHeld>> {
    if !hold || !body.images.is_empty() {
        agents::send(shared, peer, body).await?;
        return Ok(None);
    }
    if !body.is_valid() {
        return Err(agents::invalid("agent.send"));
    }
    let key = fresh_key();
    body.key = Some(key.clone());
    let thread = body.thread.clone();
    let queued_behind = with_cache(shared, {
        let thread = thread.clone();
        move |cache| cache.holds_for(&peer, &thread)
    })
    .await
    .unwrap_or(false);
    if !queued_behind && shared.session(&peer).is_some() {
        match agents::send_keyed(shared, peer, body.clone()).await {
            Ok(_) => return Ok(None),
            Err(e) if unreachable(&e) => {}
            Err(e) => return Err(e),
        }
    }
    let (text, now) = (body.text.clone(), now_ms());
    let held = cache_call(shared, move |cache| cache.hold(&peer, &key, &thread, &text, now)).await?;
    emit_outbox(shared, peer).await;
    if queued_behind {
        kick_flush(shared, peer);
    }
    Ok(Some(held))
}

/// Phone: starts sending `peer`'s held messages, or, while that runs, has it
/// look once more when it's done.
pub(crate) fn kick_flush(shared: &Arc<Shared>, peer: DeviceId) {
    if !shared.we_offer(agent::REMOTE) || !shared.agents.begin_flush(peer) {
        return;
    }
    let shared = shared.clone();
    shared.runtime.clone().spawn(async move {
        loop {
            flush(&shared, peer).await;
            if !shared.agents.end_flush(peer) {
                break;
            }
        }
    });
}

/// How a held message's thread stands now.
enum Standing {
    /// It can take a message: as a turn (`false`), or queued behind the one
    /// that runs (`true`).
    Takes(bool),
    Blocked(HeldWhy),
    NotSent(HeldWhy),
    /// The PC can't be reached, or answered otherwise: try later.
    Later,
}

/// What `thread` takes now, read from the PC.
async fn standing(shared: &Arc<Shared>, peer: DeviceId, thread: &str) -> Standing {
    match agents::read(shared, peer, thread.to_owned(), None, 1, false).await {
        Ok(page) => {
            let t = &page.thread;
            if t.readonly.is_some() {
                Standing::NotSent(HeldWhy::ReadOnly)
            } else if t.state == agent::state::WAITING || t.asks > 0 || t.asking > 0 {
                Standing::Blocked(HeldWhy::AnswerFirst)
            } else {
                Standing::Takes(t.is_running())
            }
        }
        Err(Error::NotFound) => Standing::NotSent(HeldWhy::Gone),
        Err(_) => Standing::Later,
    }
}

/// Phone: sends `peer`'s held messages that may go: per thread, in the
/// order written, one at a time, each with its key. One older than a day
/// isn't sent by itself.
async fn flush(shared: &Arc<Shared>, peer: DeviceId) {
    if shared.session(&peer).is_none() {
        return;
    }
    let now = now_ms();
    let Some((expired, held)) =
        with_cache(shared, move |cache| Ok((cache.expire(&peer, now)?, cache.held(&peer)?))).await
    else {
        return;
    };
    let mut threads: Vec<String> = Vec::new();
    for h in held.iter().filter(|h| h.state != HeldState::NotSent) {
        if !threads.contains(&h.thread) {
            threads.push(h.thread.clone());
        }
    }
    if threads.is_empty() {
        // Nothing to send: the app hears only of messages that just stopped waiting.
        if expired {
            emit_outbox(shared, peer).await;
        }
        return;
    }
    'threads: for thread in threads {
        let rows: Vec<&AgentHeld> =
            held.iter().filter(|h| h.thread == thread && h.state != HeldState::NotSent).collect();
        let mut running = match standing(shared, peer, &thread).await {
            Standing::Takes(running) => running,
            Standing::Blocked(why) => {
                set_all(shared, peer, &rows, HeldState::Blocked, Some(why)).await;
                continue;
            }
            Standing::NotSent(why) => {
                set_all(shared, peer, &rows, HeldState::NotSent, Some(why)).await;
                continue;
            }
            Standing::Later => {
                if shared.session(&peer).is_none() {
                    break;
                }
                continue;
            }
        };
        for row in rows {
            if running && !agents::can_control(shared, &peer) {
                // Only a PC with §5 queues behind a running turn: this waits for the turn to end.
                set_one(shared, peer, &row.key, HeldState::Waiting, None).await;
                continue 'threads;
            }
            set_one(shared, peer, &row.key, HeldState::Sending, None).await;
            let body = AgentSend {
                thread: row.thread.clone(),
                text: row.text.clone(),
                dispatch: running.then(|| agent::dispatch::QUEUE.to_owned()),
                images: Vec::new(),
                key: Some(row.key.clone()),
            };
            match agents::send_keyed(shared, peer, body).await {
                Ok(_) => {
                    let key = row.key.clone();
                    with_cache(shared, move |cache| cache.take(&peer, &key)).await;
                    emit_outbox(shared, peer).await;
                    running = true;
                }
                Err(e) if unreachable(&e) => {
                    set_one(shared, peer, &row.key, HeldState::Waiting, None).await;
                    break 'threads;
                }
                Err(Error::Protocol(msg)) if msg.starts_with("BUSY") => {
                    let why = match standing(shared, peer, &thread).await {
                        Standing::Blocked(why) => why,
                        _ => HeldWhy::QueueFull,
                    };
                    set_one(shared, peer, &row.key, HeldState::Blocked, Some(why)).await;
                    continue 'threads;
                }
                Err(Error::NotFound) => {
                    set_one(shared, peer, &row.key, HeldState::NotSent, Some(HeldWhy::Gone)).await;
                }
                Err(e) => {
                    tracing::debug!(peer = %peer.short(), error = %e, "a held message was refused");
                    set_one(shared, peer, &row.key, HeldState::NotSent, Some(HeldWhy::Refused)).await;
                }
            }
        }
    }
    emit_outbox(shared, peer).await;
}

async fn set_one(shared: &Arc<Shared>, peer: DeviceId, key: &str, state: HeldState, why: Option<HeldWhy>) {
    let key = key.to_owned();
    with_cache(shared, move |cache| cache.set_held(&peer, &key, state, why)).await;
}

async fn set_all(
    shared: &Arc<Shared>,
    peer: DeviceId,
    rows: &[&AgentHeld],
    state: HeldState,
    why: Option<HeldWhy>,
) {
    let keys: Vec<String> = rows.iter().map(|h| h.key.clone()).collect();
    with_cache(shared, move |cache| {
        for key in &keys {
            cache.set_held(&peer, key, state, why)?;
        }
        Ok(())
    })
    .await;
    emit_outbox(shared, peer).await;
}
