// SPDX-License-Identifier: MPL-2.0
//! Pings that measure the round trip and notice a peer that stopped answering.

use std::{
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_protocol::Envelope;
use g7link_protocol::messages::*;
use tokio::sync::Notify;

use super::{
    CLOSE_NORMAL, HEARTBEAT_INTERVAL, HEARTBEAT_RETRY_TIMEOUT, HEARTBEAT_TIMEOUT,
    INTERACTIVE_HEARTBEAT_INTERVAL, Session,
};
use crate::{
    node::Shared,
    wire_stats::{self, Counters},
};

/// How long the heartbeat waits between pings.
pub(super) fn heartbeat_period(interactive: bool) -> Duration {
    if interactive { INTERACTIVE_HEARTBEAT_INTERVAL } else { HEARTBEAT_INTERVAL }
}

/// Whether the user has the app open (`Node::set_interactive`): heartbeats
/// then ping every 5 s instead of every 15 s.
#[derive(Debug, Default)]
pub(crate) struct Interactive {
    pub(super) on: AtomicBool,
    /// Wakes heartbeats waiting out a background period when the app opens.
    opened: Notify,
}

impl Interactive {
    pub(crate) fn set(&self, on: bool) {
        if !self.on.swap(on, Ordering::SeqCst) && on {
            self.opened.notify_waiters();
        }
    }

    pub(crate) fn get(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    /// Waits until the next ping is due: one period for the current mode, or
    /// until the app opens, so opening it checks the link right away.
    pub(super) async fn wait_for_next_ping(&self) {
        // Created before reading the mode, so an opening in between isn't missed.
        let opened = self.opened.notified();
        tokio::select! {
            _ = tokio::time::sleep(heartbeat_period(self.get())) => {}
            _ = opened => {}
        }
    }
}

/// The heartbeat's view of whether the session still has a direct path this
/// device allows (`plans/disconnects.md` cause 2). Paths come and go while
/// QUIC moves between them, so one look without one is no reason to close:
/// it takes two heartbeats and at least [`PathWatch::CLOSE_AFTER`].
#[derive(Debug, Default)]
pub(crate) struct PathWatch {
    missing_since: Option<Instant>,
    misses: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathVerdict {
    Allowed,
    /// The first look without an allowed path: worth asking QUIC to look again.
    FirstMiss,
    Missing,
    Close,
}

impl PathWatch {
    pub(crate) const CLOSE_AFTER: Duration = Duration::from_secs(10);

    pub(crate) fn observe(&mut self, allowed: bool, now: Instant) -> PathVerdict {
        if allowed {
            *self = PathWatch::default();
            return PathVerdict::Allowed;
        }
        self.misses += 1;
        let since = *self.missing_since.get_or_insert(now);
        if self.misses >= 2 && now.saturating_duration_since(since) >= Self::CLOSE_AFTER {
            PathVerdict::Close
        } else if self.misses == 1 {
            PathVerdict::FirstMiss
        } else {
            PathVerdict::Missing
        }
    }

    fn missing(&self) -> bool {
        self.missing_since.is_some()
    }
}

/// The heartbeat's two strikes (`plans/disconnects.md` cause 3): a round
/// with no answer and nothing received is a strike, and the session closes
/// only when the next round also gets nothing, with no bytes in between.
#[derive(Debug, Default)]
pub(crate) struct Strikes {
    /// The bytes received when the strike was given.
    struck_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Liveness {
    Alive,
    Strike,
    Dead,
}

impl Strikes {
    /// After a round of pings: whether anything answered, and the bytes
    /// received on the connection so far.
    pub(crate) fn round(&mut self, answered: bool, received: u64) -> Liveness {
        if answered {
            self.struck_at = None;
            return Liveness::Alive;
        }
        match self.struck_at {
            Some(before) if received <= before => Liveness::Dead,
            _ => {
                self.struck_at = Some(received);
                Liveness::Strike
            }
        }
    }

    fn struck(&self) -> bool {
        self.struck_at.is_some()
    }
}

/// How soon the heartbeat pings again after a strike.
const STRIKE_RETRY: Duration = Duration::from_secs(2);
/// How soon it looks again while no allowed path is left.
const PATH_RECHECK: Duration = Duration::from_secs(5);

impl Session {
    /// The node registered the session: what the peer sends may be handled.
    pub(crate) fn mark_ready(&self) {
        self.ready.store(true, Ordering::Release);
        self.ready_notify.notify_waiters();
    }

    /// Waits until [`Session::mark_ready`], so the apps hear the peer is
    /// online before they hear anything from it.
    pub(super) async fn wait_ready(&self) {
        loop {
            let notified = self.ready_notify.notified();
            if self.ready.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    /// Has the heartbeat ping now (a network change here). A wake while a
    /// ping is out is absorbed, and wakes come at most once per
    /// [`WAKE_EVERY`] per session, so a burst of changes costs one ping.
    pub(crate) fn wake_heartbeat(&self) {
        let now = Instant::now();
        let mut last = self.heartbeat_woken.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| now.saturating_duration_since(at) < WAKE_EVERY) {
            return;
        }
        *last = Some(now);
        drop(last);
        self.ping_now.notify_waiters();
    }
}

/// How often a network change may wake one session's heartbeat, at most.
const WAKE_EVERY: Duration = Duration::from_secs(5);

/// One round of pings: whether the peer answered, or anything at all came
/// from it while it ran. The pong's round trip, when one came.
async fn ping_round(session: &Session, started: Instant) -> (bool, Option<Duration>) {
    let sent_at = Instant::now();
    let received = received_bytes(session);
    let ts = sent_at.duration_since(started).as_millis() as u64;
    let Ok(ping) = Envelope::new(types::PING, &Ping { ts }) else { return (true, None) };
    Counters::add(&session.counters.heartbeat_pings, 1);
    match session.request(ping, HEARTBEAT_TIMEOUT).await {
        Ok(reply) if reply.t == types::PONG => return (true, Some(sent_at.elapsed())),
        Ok(_) => return (true, None),
        Err(_) => {}
    }
    // No answer, but the peer's packets arriving still count: a slow link is
    // full of what's being sent, and the answer is queued behind it.
    if session.rx_since(sent_at) || received_bytes(session) > received {
        return (true, None);
    }
    let retry_ts = started.elapsed().as_millis() as u64;
    Counters::add(&session.counters.heartbeat_pings, 1);
    if let Ok(retry) = Envelope::new(types::PING, &Ping { ts: retry_ts })
        && matches!(session.request(retry, HEARTBEAT_RETRY_TIMEOUT).await, Ok(r) if r.t == types::PONG)
    {
        return (true, None);
    }
    (session.rx_since(sent_at) || received_bytes(session) > received, None)
}

pub(super) async fn heartbeat(session: Arc<Session>, shared: Weak<Shared>) {
    let (session, shared) = (&session, &shared);
    let started = Instant::now();
    let interactive = shared.upgrade().map(|s| s.interactive.clone()).unwrap_or_default();
    let mut paths = PathWatch::default();
    let mut strikes = Strikes::default();
    // The first ping goes out right away, for the round-trip time.
    let mut first = true;
    loop {
        if !first {
            let woken = session.ping_now.notified();
            if strikes.struck() {
                tokio::time::sleep(STRIKE_RETRY).await;
            } else if paths.missing() {
                tokio::time::sleep(PATH_RECHECK.min(heartbeat_period(interactive.get()))).await;
            } else {
                tokio::select! {
                    () = interactive.wait_for_next_ping() => {}
                    () = woken => {}
                }
            }
        }
        first = false;
        if let Some(shared) = shared.upgrade() {
            let allowed = shared.session_path_allowed(session) && !shared.debug_paths_refused();
            if allowed == paths.missing() {
                let all = session.conn.paths();
                let selected = match all.iter().find(|p| p.is_selected()) {
                    Some(p) if p.is_relay() => "relay",
                    Some(_) => "direct",
                    None => "none",
                };
                wire_stats::path_policy(allowed, all.len(), selected);
            }
            match paths.observe(allowed, Instant::now()) {
                PathVerdict::Allowed | PathVerdict::Missing => {}
                PathVerdict::FirstMiss => {
                    tracing::debug!(peer = %session.peer.short(), "no allowed path for now; looking again");
                    shared.endpoint.network_change().await;
                }
                PathVerdict::Close => {
                    tracing::info!(peer = %session.peer.short(), "closing session on disallowed non-LAN path");
                    wire_stats::liveness("path", session.started.elapsed());
                    session.close(CLOSE_NORMAL, b"away mode disabled");
                    return;
                }
            }
        }
        let (answered, rtt) = ping_round(session, started).await;
        if let Some(shared) = shared.upgrade() {
            let mut moved = false;
            if let Some(rtt) = rtt {
                let rtt_ms = rtt.as_millis().min(u128::from(u32::MAX)) as u32;
                let path = session.path_rtt();
                wire_stats::rtt(rtt, path);
                let previous = session.rtt_ms.swap(rtt_ms, Ordering::Relaxed);
                moved = previous.abs_diff(rtt_ms) >= 5;
            }
            // A move between paths (Wi-Fi to the tailnet) is published by the
            // next heartbeat even when the round trip stays about the same.
            if moved || shared.path_moved(session) {
                shared.publish_online(session);
            }
        }
        match strikes.round(answered, received_bytes(session)) {
            Liveness::Alive => {}
            Liveness::Strike => {
                tracing::debug!(peer = %session.peer.short(), "no answer to a heartbeat; one more try");
            }
            Liveness::Dead => {
                tracing::info!(peer = %session.peer.short(), "heartbeat timed out; closing dead session");
                wire_stats::liveness("heartbeat", session.started.elapsed());
                session.close(CLOSE_NORMAL, b"heartbeat timeout");
                return;
            }
        }
    }
}

/// All that has arrived on this connection, acknowledgements included:
/// nothing does from a peer that's gone.
fn received_bytes(session: &Session) -> u64 {
    session.conn.stats().udp_rx.bytes
}
