// SPDX-License-Identifier: MPL-2.0
//! Follows the paired devices that are offline: how their last session
//! ended, the one timer after which a drop is kept, the reason last judged,
//! and what the other device says of the gap once it is back.
//!
//! Nothing here runs while every device is connected. Work is done when a
//! session ends, when a dial fails or the network changes with a device
//! offline, and when a session registers.

use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_protocol::{DeviceId, messages::LinkReport};
use tokio_util::sync::CancellationToken;

use super::{
    Cause, LocalNet, Why,
    judge::{self, Ended, Evidence, Route},
    report::{self, Local, Merge},
};
use crate::{events::NodeEvent, node::Shared, session::Session, store::Store};

/// How long a device is offline before the drop is kept and its reason judged.
const SETTLE: Duration = Duration::from_secs(10);
/// A change (a failed dial, the network) is judged this often per device, at most.
const JUDGE_EVERY: Duration = Duration::from_secs(5);
/// A drop kept as "stopped answering" may still get a better cause this long.
const REVISE_FOR: Duration = Duration::from_secs(120);
/// How long an mDNS sighting counts.
const SEEN_FOR: Duration = Duration::from_secs(120);
/// Failed incoming handshakes remembered, and for how long they count.
const INBOUND_RING: usize = 8;
const INBOUND_FOR: Duration = Duration::from_secs(120);
/// A `link.bye` counts for a session that ends this soon after it.
const BYE_BEFORE_END: Duration = Duration::from_secs(90);
/// A session that was up before a sleep and ends this soon after the wake was slept through.
const WOKE_BEFORE_END: Duration = Duration::from_secs(120);
/// The report of a session that came right after the last one says the same for this long.
const SAME_GAP_FOR: Duration = Duration::from_secs(60);
/// A report is about the drop this device closed at most this long ago.
const REPORT_ROW_AGE_SECS: i64 = 60;
const MAX_SUBNETS: usize = 16;

/// A network nothing is known of: no rule about this device's own network
/// applies to it.
fn unknown_net() -> LocalNet {
    LocalNet { kind: super::NetKind::Other, subnets: Vec::new(), tailnet: false, allowed: true }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A moment on both clocks: the one that orders things here, and the one
/// that is stored and sent.
#[derive(Debug, Clone, Copy)]
pub(crate) struct When {
    pub at: Instant,
    pub unix: i64,
}

impl When {
    pub(crate) fn now() -> Self {
        When { at: Instant::now(), unix: crate::now_unix() }
    }
}

/// What the node knows of an offline device, read when it is judged.
#[derive(Debug, Clone)]
pub(crate) struct Facts {
    pub reconnects: bool,
    pub away_mode: bool,
    /// When it was last seen on mDNS.
    pub seen: Option<Instant>,
    /// Dials that failed since it was last connected.
    pub dial_failures: u32,
    /// Its last direct addresses.
    pub addrs: Vec<IpAddr>,
}

/// What a session ended with, as the session and QUIC tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closed<'a> {
    /// The other device closed it, with this reason.
    ByPeer(&'a [u8]),
    /// It timed out or was reset.
    Lost,
    /// This device closed it, with this reason if `Session::close` did.
    Here(Option<&'a [u8]>),
    /// Anything else.
    Otherwise,
}

/// What an ended session says about why. `None`: this device chose to end
/// it (reconnecting turned off, unpaired, closing), so there is no drop.
pub(crate) fn ended_from(closed: Closed<'_>) -> Option<Ended> {
    Some(match closed {
        Closed::ByPeer(b"reconnect off") => Ended::PeerDisconnected,
        Closed::ByPeer(b"shutdown") => Ended::PeerClosedApp,
        Closed::ByPeer(b"away mode disabled") => Ended::PathRule { own: false },
        Closed::Lost => Ended::Quiet,
        Closed::Here(Some(b"reconnect off" | b"unpaired" | b"shutdown")) => return None,
        Closed::Here(Some(b"away mode disabled")) => Ended::PathRule { own: true },
        Closed::Here(Some(b"usb disconnected")) => Ended::UsbUnplugged,
        // `test`: the hook that ends a session as a dead link would.
        Closed::Here(Some(b"heartbeat timeout" | b"test")) => Ended::Quiet,
        Closed::ByPeer(_) | Closed::Here(_) | Closed::Otherwise => Ended::Other,
    })
}

fn closed_of(session: &Session) -> Option<Ended> {
    use iroh::endpoint::ConnectionError;
    let reason = session.conn.close_reason();
    ended_from(match &reason {
        Some(ConnectionError::ApplicationClosed(close)) => Closed::ByPeer(&close.reason[..]),
        Some(ConnectionError::TimedOut | ConnectionError::Reset) => Closed::Lost,
        Some(ConnectionError::LocallyClosed) | None => Closed::Here(session.closed_why()),
        Some(_) => Closed::Otherwise,
    })
}

#[derive(Debug, Clone, Copy)]
struct EndedAt {
    how: Ended,
    when: When,
    bye_sleep: bool,
    session_started: Instant,
}

#[derive(Debug, Clone, Copy)]
struct OpenRow {
    id: i64,
    cause: Cause,
}

/// What this device knows of the gap a new session ends, for its `link.report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Gap {
    /// When the last session ended, Unix seconds.
    pub down: Option<i64>,
    pub cause: Option<Cause>,
}

#[derive(Debug, Default)]
struct Peer {
    online: bool,
    /// Counts ups and downs: a judgement begun before one is dropped after it.
    epoch: u64,
    /// How the last session ended, while the device is offline after it.
    ended: Option<EndedAt>,
    timer: Option<CancellationToken>,
    why: Option<Why>,
    judged: Option<Instant>,
    /// The last dial found it on an older protocol.
    needs_update: bool,
    /// The drop kept for this time offline.
    row: Option<OpenRow>,
    /// When the session before the current one began.
    seen_before: Option<i64>,
    /// The drop the current session closed, its cause, and when that was.
    closed: Option<(OpenRow, Instant)>,
    /// The drop the current session closed: the one its report is about.
    closed_id: Option<i64>,
    /// When the current session registered.
    up_at: Option<Instant>,
    /// When this run saw the session before the current one end.
    last_down: Option<i64>,
    last_gap: Option<(Instant, Gap)>,
}

#[derive(Debug, Clone, Copy)]
struct Sleep {
    from: When,
    woke: Option<Instant>,
}

/// What a judgement is asked by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// The timer of the drop that began at this epoch.
    Settle(u64),
    /// A failed dial or a network change, already rate limited ([`Tracker::due`]).
    Poke,
    /// The Connection Doctor.
    Asked,
}

struct Snapshot {
    trigger: Trigger,
    epoch: u64,
    ended: Option<EndedAt>,
    needs_update: bool,
    slept: Option<i64>,
}

/// Counts a timer task while it lives.
struct TimerLive(Arc<AtomicUsize>);

impl Drop for TimerLive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(crate) struct Tracker {
    run_started: i64,
    settle: Mutex<Duration>,
    /// Test hook: behave as a build without `link.why`.
    off: AtomicBool,
    peers: Mutex<HashMap<DeviceId, Peer>>,
    sleep: Mutex<Option<Sleep>>,
    /// Source addresses of incoming handshakes that failed. Memory only.
    inbound: Mutex<VecDeque<(Instant, IpAddr)>>,
    /// The network as the platform last told it (`Node::set_local_net`).
    net: Mutex<Option<LocalNet>>,
    timers: Arc<AtomicUsize>,
}

impl std::fmt::Debug for Tracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tracker").finish_non_exhaustive()
    }
}

impl Tracker {
    pub(crate) fn new(run_started: i64) -> Self {
        Tracker {
            run_started,
            settle: Mutex::new(SETTLE),
            off: AtomicBool::new(false),
            peers: Mutex::default(),
            sleep: Mutex::new(None),
            inbound: Mutex::new(VecDeque::with_capacity(INBOUND_RING)),
            net: Mutex::new(None),
            timers: Arc::default(),
        }
    }

    pub(crate) fn is_off(&self) -> bool {
        self.off.load(Ordering::Relaxed)
    }

    pub(crate) fn turn_off(&self) {
        self.off.store(true, Ordering::Relaxed);
    }

    pub(crate) fn set_settle(&self, settle: Duration) {
        *lock(&self.settle) = settle;
    }

    /// Drop timers running now.
    pub(crate) fn timers(&self) -> usize {
        self.timers.load(Ordering::Relaxed)
    }

    /// The reason last judged for an offline device.
    pub(crate) fn why(&self, peer: &DeviceId) -> Option<Why> {
        lock(&self.peers).get(peer).and_then(|p| p.why)
    }

    /// The device was unpaired: its timer ends and nothing of it stays.
    pub(crate) fn forget(&self, peer: &DeviceId) {
        if let Some(timer) = lock(&self.peers).remove(peer).and_then(|p| p.timer) {
            timer.cancel();
        }
    }

    /// The devices followed that are offline.
    #[cfg(test)]
    fn offline(&self) -> Vec<DeviceId> {
        lock(&self.peers).iter().filter(|(_, p)| !p.online).map(|(id, _)| *id).collect()
    }

    /// A session with `peer` ended. With `ended`, one timer starts: `fire`
    /// runs with the drop's epoch if the device is still offline when the
    /// drop has settled. `cancel` ends the timer with the node.
    ///
    /// A session that lasted less than a drop takes to settle didn't end the
    /// drop before it: that one goes on (a device that turns this one away
    /// on every dial would otherwise fill the list).
    fn down(
        &self,
        peer: DeviceId,
        ended: Option<EndedAt>,
        store: &Store,
        cancel: &CancellationToken,
        fire: impl FnOnce(u64) + Send + 'static,
    ) {
        let settle = *lock(&self.settle);
        let mut peers = lock(&self.peers);
        let state = peers.entry(peer).or_default();
        // A session that ended before it counted as up (`up` never came)
        // leaves the drop that was open as it is.
        if state.online {
            state.row = None;
            let closed = state.closed.take();
            if let (Some(ended), Some((row, up_at))) = (ended, closed)
                && ended.when.at.saturating_duration_since(up_at) < settle
            {
                match store.reopen_drop(&peer, row.id) {
                    Ok(true) => state.row = Some(row),
                    Ok(false) => {}
                    Err(error) => tracing::debug!(peer = %peer.short(), %error, "can't go on with a drop"),
                }
            }
            if state.row.is_none() {
                // The device was connected until now, whatever it says later.
                let at = ended.map_or_else(When::now, |ended| ended.when);
                state.last_down = Some(at.unix);
                // A session that counted: the drop before it is settled.
                if state.up_at.is_none_or(|up| at.at.saturating_duration_since(up) >= settle) {
                    state.closed_id = None;
                }
            }
        }
        state.online = false;
        state.epoch += 1;
        state.judged = None;
        if let Some(timer) = state.timer.take() {
            timer.cancel();
        }
        state.ended = ended;
        if ended.is_none() {
            return;
        }
        let (epoch, stop) = (state.epoch, cancel.child_token());
        state.timer = Some(stop.clone());
        drop(peers);
        self.timers.fetch_add(1, Ordering::Relaxed);
        let live = TimerLive(self.timers.clone());
        tokio::spawn(async move {
            let _live = live;
            tokio::select! {
                () = tokio::time::sleep(settle) => fire(epoch),
                () = stop.cancelled() => {}
            }
        });
    }

    /// A session with `peer` registered: its timer ends, its open drop closes
    /// at `now` (one kept by an earlier run too), and `emit` hears that no
    /// reason stands. Returns what this device knows of the gap.
    pub(crate) fn up(
        &self,
        peer: DeviceId,
        store: &Store,
        now: When,
        seen_before: Option<i64>,
        emit: &dyn Fn(Option<Why>),
    ) -> Gap {
        if self.is_off() {
            return Gap::default();
        }
        let mut peers = lock(&self.peers);
        let state = peers.entry(peer).or_default();
        state.online = true;
        state.epoch += 1;
        state.judged = None;
        state.needs_update = false;
        state.row = None;
        state.seen_before = seen_before;
        if let Some(timer) = state.timer.take() {
            timer.cancel();
        }
        let ended = state.ended.take();
        let closed = match store.close_drop(&peer, now.unix) {
            Ok(row) => row,
            Err(error) => {
                tracing::warn!(peer = %peer.short(), %error, "can't close a drop");
                None
            }
        };
        if state.why.take().is_some() {
            emit(None);
        }
        if ended.is_none() && closed.is_none() {
            // A second session right after the first (both sides dialed): the
            // same gap, and the same drop closed.
            return match state.last_gap {
                Some((at, gap)) if now.at.saturating_duration_since(at) < SAME_GAP_FOR => gap,
                _ => Gap::default(),
            };
        }
        state.closed =
            closed.as_ref().and_then(|row| row.cause.map(|cause| (OpenRow { id: row.id, cause }, now.at)));
        state.closed_id = closed.as_ref().map(|row| row.id);
        state.up_at = Some(now.at);
        let gap = Gap {
            down: ended.map(|e| e.when.unix).or(closed.as_ref().map(|row| row.started)),
            cause: closed.and_then(|row| row.cause),
        };
        state.last_gap = Some((now.at, gap));
        gap
    }

    /// Whether a change may be judged for `peer` now: it is offline, and
    /// wasn't judged in the last five seconds. Counts as that judgement.
    pub(crate) fn due(&self, peer: &DeviceId, now: Instant) -> bool {
        if self.is_off() {
            return false;
        }
        let mut peers = lock(&self.peers);
        let state = peers.entry(*peer).or_default();
        if state.online || state.judged.is_some_and(|at| now.saturating_duration_since(at) < JUDGE_EVERY) {
            return false;
        }
        state.judged = Some(now);
        true
    }

    /// What the last dial of `peer` said about its protocol.
    pub(crate) fn dialed(&self, peer: &DeviceId, needs_update: bool) {
        if self.is_off() {
            return;
        }
        lock(&self.peers).entry(*peer).or_default().needs_update = needs_update;
    }

    /// An incoming handshake from `ip` failed.
    pub(crate) fn inbound_failed(&self, ip: IpAddr, now: Instant) {
        if self.is_off() {
            return;
        }
        let mut ring = lock(&self.inbound);
        if ring.len() == INBOUND_RING {
            ring.pop_front();
        }
        ring.push_back((now, ip.to_canonical()));
    }

    /// Failed incoming handshakes from one of `from` after `since` that still count.
    fn inbound_failures(&self, from: &[IpAddr], since: Option<Instant>, now: Instant) -> usize {
        lock(&self.inbound)
            .iter()
            .filter(|(at, ip)| {
                now.saturating_duration_since(*at) < INBOUND_FOR
                    && since.is_none_or(|since| *at > since)
                    && from.contains(ip)
            })
            .count()
    }

    /// The platform's view of this device's network. Returns whether it changed.
    pub(crate) fn set_net(&self, mut net: LocalNet) -> bool {
        net.subnets.retain(|(_, prefix)| (1..=32).contains(prefix));
        net.subnets.truncate(MAX_SUBNETS);
        let mut last = lock(&self.net);
        if last.as_ref() == Some(&net) {
            return false;
        }
        *last = Some(net);
        true
    }

    pub(crate) fn sleeping(&self, now: When) {
        *lock(&self.sleep) = Some(Sleep { from: now, woke: None });
    }

    pub(crate) fn woke(&self, now: Instant) {
        if let Some(sleep) = lock(&self.sleep).as_mut() {
            sleep.woke = Some(now);
        }
    }

    /// When the sleep began that the session ending as `ended` didn't
    /// outlast: this PC slept and woke, the session was up before, and it
    /// ended within two minutes of the wake.
    fn slept_through(&self, ended: &EndedAt) -> Option<i64> {
        let sleep = (*lock(&self.sleep))?;
        let woke = sleep.woke?;
        (ended.session_started < sleep.from.at
            && ended.when.at >= sleep.from.at
            && ended.when.at.saturating_duration_since(woke) <= WOKE_BEFORE_END)
            .then_some(sleep.from.unix)
    }

    /// This device's network: what the platform said, or on Linux what the
    /// kernel says now. Blocking there.
    fn net_facts(&self, peer_lan: &[Ipv4Addr]) -> (LocalNet, Route, bool) {
        if let Some(net) = lock(&self.net).clone() {
            return (net, Route::NotChecked, false);
        }
        #[cfg(target_os = "linux")]
        {
            use super::linux_net::{RouteCheck, gather};
            let facts = gather(peer_lan);
            let route = match facts.route {
                RouteCheck::NotChecked => Route::NotChecked,
                RouteCheck::Direct => Route::Direct,
                RouteCheck::Missing { wifi } => Route::Missing { wifi },
            };
            let mut net = facts.net;
            net.subnets.truncate(MAX_SUBNETS);
            (net, route, true)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = peer_lan;
            // Not told yet: nothing is known, so nothing is claimed.
            (unknown_net(), Route::NotChecked, false)
        }
    }

    fn begin(&self, peer: &DeviceId, trigger: Trigger, now: Instant) -> Option<Snapshot> {
        if self.is_off() {
            return None;
        }
        let mut peers = lock(&self.peers);
        let state = match trigger {
            // A device that hasn't connected in this run is followed from its first failed dial.
            Trigger::Poke | Trigger::Asked => peers.entry(*peer).or_default(),
            Trigger::Settle(_) => peers.get_mut(peer)?,
        };
        if state.online {
            return None;
        }
        if let Trigger::Settle(epoch) = trigger
            && (state.epoch != epoch || state.ended.is_none())
        {
            return None;
        }
        state.judged = Some(now);
        let ended = state.ended;
        let (epoch, needs_update) = (state.epoch, state.needs_update);
        drop(peers);
        let slept = ended.as_ref().and_then(|ended| self.slept_through(ended));
        Some(Snapshot { trigger, epoch, ended, needs_update, slept })
    }

    fn evidence(&self, snapshot: &Snapshot, facts: &Facts, now: Instant) -> Evidence {
        let ended_at = snapshot.ended.map(|e| e.when.at);
        let lan: Vec<IpAddr> = facts
            .addrs
            .iter()
            .map(IpAddr::to_canonical)
            .filter(|ip| {
                crate::session::is_lan_ip(*ip) && !ip.is_loopback() && !crate::session::is_tailnet_ip(*ip)
            })
            .collect();
        let peer_lan: Vec<Ipv4Addr> = lan
            .iter()
            .filter_map(|ip| match ip {
                IpAddr::V4(v4) if v4.is_private() => Some(*v4),
                _ => None,
            })
            .take(MAX_SUBNETS)
            .collect();
        // Nothing is said of a device this one doesn't reconnect to or that
        // needs an update, so the network isn't asked for it either.
        let (net, route, checks_route) = if facts.reconnects && !snapshot.needs_update {
            self.net_facts(&peer_lan)
        } else {
            (unknown_net(), Route::NotChecked, false)
        };
        Evidence {
            reconnects: facts.reconnects,
            needs_update: snapshot.needs_update,
            net,
            away_mode: facts.away_mode,
            route,
            checks_route,
            peer_lan,
            seen_since_end: facts.seen.is_some_and(|seen| {
                now.saturating_duration_since(seen) < SEEN_FOR && ended_at.is_none_or(|ended| seen > ended)
            }),
            inbound_failed: self.inbound_failures(&lan, ended_at, now),
            dial_failures: facts.dial_failures,
            bye_sleep: snapshot.ended.is_some_and(|e| e.bye_sleep),
            ended: snapshot.ended.map(|e| e.how),
        }
    }

    /// Takes the judgement in, unless the device connected or dropped anew
    /// meanwhile: the settle timer's keeps the drop, a later one may still
    /// name what "stopped answering" was, and `emit` hears a changed reason.
    fn finish(
        &self,
        peer: &DeviceId,
        snapshot: &Snapshot,
        ev: &Evidence,
        store: &Store,
        now: When,
        emit: &dyn Fn(Option<Why>),
    ) -> Option<Why> {
        let why = judge::judge(ev);
        let mut peers = lock(&self.peers);
        let state = peers.get_mut(peer)?;
        if state.online || state.epoch != snapshot.epoch {
            return state.why;
        }
        match (state.row, snapshot.ended, snapshot.trigger) {
            (None, Some(ended), Trigger::Settle(_)) => {
                if let Some(cause) = judge::start_cause(ev, snapshot.slept.is_some()) {
                    let started = match (cause, snapshot.slept) {
                        (Cause::OwnAsleep, Some(slept_at)) => slept_at.min(ended.when.unix),
                        _ => ended.when.unix,
                    };
                    match store.open_drop(peer, started, cause, now.unix) {
                        Ok(id) => state.row = Some(OpenRow { id, cause }),
                        Err(error) => tracing::debug!(peer = %peer.short(), %error, "can't keep a drop"),
                    }
                    tracing::debug!(peer = %peer.short(), cause = cause.wire(), "offline");
                }
            }
            (Some(row), Some(ended), _) if row.cause == Cause::Silence => {
                let early = now.at.saturating_duration_since(ended.when.at) <= REVISE_FOR;
                if let Some(cause) =
                    why.map(|why| why.cause).filter(|cause| early && *cause != Cause::Silence)
                {
                    match store.set_drop_cause(row.id, cause) {
                        Ok(true) => state.row = Some(OpenRow { id: row.id, cause }),
                        // Cleared meanwhile ("Clear all"): there is no row to revise.
                        Ok(false) => state.row = None,
                        Err(error) => tracing::debug!(peer = %peer.short(), %error, "can't revise a drop"),
                    }
                }
            }
            _ => {}
        }
        if state.why != why {
            state.why = why;
            emit(why);
        }
        why
    }

    /// One judgement of why `peer` is offline. `facts` is read only if one is
    /// due; blocking where the platform's network is asked.
    pub(crate) fn judge_with(
        &self,
        store: &Store,
        peer: DeviceId,
        trigger: Trigger,
        now: When,
        facts: impl FnOnce() -> Option<Facts>,
        emit: &dyn Fn(Option<Why>),
    ) -> Option<Why> {
        let snapshot = self.begin(&peer, trigger, now.at)?;
        let Some(facts) = facts() else {
            // Not a paired device that is offline: nothing of it is followed.
            let mut peers = lock(&self.peers);
            if peers.get(&peer).is_some_and(|p| !p.online && p.ended.is_none() && p.row.is_none()) {
                peers.remove(&peer);
            }
            return None;
        };
        let ev = self.evidence(&snapshot, &facts, now.at);
        self.finish(&peer, &snapshot, &ev, store, now, emit)
    }

    /// The other device's `link.report`, come at `now`: may name the cause
    /// of the drop the current session closed, or add the drop this device
    /// didn't see. Blocking.
    fn take(&self, store: &Store, peer: DeviceId, report: &LinkReport, now: i64) -> crate::Result<()> {
        if self.is_off() {
            return Ok(());
        }
        // Held across the store, as a registering session and a judgement do.
        let peers = lock(&self.peers);
        let state = peers.get(&peer);
        let local = Local {
            now,
            run_started: self.run_started,
            min_gap: self.min_gap(),
            seen_before: state.and_then(|p| p.seen_before),
            ended_here: state.and_then(|p| p.last_down),
        };
        let row = match state.and_then(|p| p.closed_id) {
            Some(id) => store.drop_closed_since(&peer, id, now.saturating_sub(REPORT_ROW_AGE_SECS))?,
            None => None,
        };
        match report::merge(row.as_ref(), report, &local) {
            Merge::Nothing => {}
            Merge::SetCause { id, cause } => {
                let changed = store.set_drop_cause(id, cause)?;
                tracing::debug!(peer = %peer.short(), cause = cause.wire(), changed, "a drop's cause, from the other device");
            }
            Merge::Insert { started, ended, cause } => {
                let added = store.insert_closed_drop(&peer, started, ended, cause, now)?;
                tracing::debug!(peer = %peer.short(), cause = cause.wire(), added, "a drop, from the other device");
            }
        }
        Ok(())
    }

    fn min_gap(&self) -> i64 {
        i64::try_from(lock(&self.settle).as_secs()).unwrap_or(i64::MAX)
    }
}

fn emitter(shared: &Shared, peer: DeviceId) -> impl Fn(Option<Why>) + '_ {
    move |why| shared.emit(NodeEvent::WhyOffline { device: peer, why })
}

/// Judges why `peer` is offline, now. Blocking.
pub(crate) fn judge_now(shared: &Shared, peer: DeviceId, trigger: Trigger) -> Option<Why> {
    shared.why.judge_with(
        &shared.store,
        peer,
        trigger,
        When::now(),
        || shared.why_facts(&peer),
        &emitter(shared, peer),
    )
}

/// A session with a paired device ended, for any reason.
pub(crate) fn session_ended(shared: &Arc<Shared>, session: &Session) {
    let tracker = &shared.why;
    if tracker.is_off() {
        return;
    }
    let peer = session.peer;
    let now = When::now();
    // A device this one doesn't reconnect to is disconnected, not dropped.
    let ended = closed_of(session).filter(|_| shared.reconnects(&peer)).map(|how| EndedAt {
        how,
        when: now,
        bye_sleep: session
            .bye_at()
            .is_some_and(|bye| now.at.saturating_duration_since(bye) <= BYE_BEFORE_END),
        session_started: session.started,
    });
    let weak = Arc::downgrade(shared);
    tracker.down(peer, ended, &shared.store, &shared.cancel, move |epoch| {
        let Some(shared) = weak.upgrade() else { return };
        let runtime = shared.runtime.clone();
        runtime.spawn_blocking(move || {
            judge_now(&shared, peer, Trigger::Settle(epoch));
        });
    });
}

/// A session with `peer` registered. Returns what to tell it of the gap.
pub(crate) fn session_up(shared: &Shared, peer: DeviceId, seen_before: Option<i64>) -> Gap {
    shared.why.up(peer, &shared.store, When::now(), seen_before, &emitter(shared, peer))
}

/// Something changed that may explain why `peer` is offline: it is judged
/// again on a blocking thread, at most once in five seconds.
pub(crate) fn poke(shared: &Arc<Shared>, peer: DeviceId) {
    if !shared.why.due(&peer, Instant::now()) {
        return;
    }
    judge_soon(shared, peer);
}

/// This device's network changed, as the platform tells it (and only when
/// it did): `peer` is judged again whenever it was last judged.
pub(crate) fn net_changed(shared: &Arc<Shared>, peer: DeviceId) {
    if !shared.why.is_off() {
        judge_soon(shared, peer);
    }
}

fn judge_soon(shared: &Arc<Shared>, peer: DeviceId) {
    let weak = Arc::downgrade(shared);
    shared.runtime.spawn_blocking(move || {
        if let Some(shared) = weak.upgrade() {
            judge_now(&shared, peer, Trigger::Poke);
        }
    });
}

/// The body of this device's `link.report` for the gap `gap`.
pub(crate) fn report_of(shared: &Shared, gap: Gap) -> LinkReport {
    LinkReport {
        now: crate::now_unix(),
        down: gap.down.filter(|down| *down > 0),
        cause: gap.cause.map(|cause| cause.wire().to_owned()).unwrap_or_default(),
        run_started: shared.why.run_started,
    }
}

/// The other device's `link.report`. Blocking.
pub(crate) fn take_report(shared: &Shared, peer: DeviceId, report: &LinkReport) -> crate::Result<()> {
    shared.why.take(&shared.store, peer, report, crate::now_unix())
}

#[cfg(test)]
mod tests;
