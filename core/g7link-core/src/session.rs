// SPDX-License-Identifier: MPL-2.0
//! One authenticated session with a paired device: the hello handshake, the
//! control stream, request/response correlation and the heartbeat.

mod addresses;
mod control;
mod handshake;
mod heartbeat;
mod streams;
#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_protocol::messages::*;
use g7link_protocol::{
    DeviceId, Envelope, SoundDatagram,
    lanes::{self, Lane, lane_of},
};
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use tokio::{
    sync::{Notify, Semaphore, mpsc, oneshot},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Error, Result,
    events::{ConnectionPath, NodeEvent},
    lane::LaneSet,
    node::Shared,
    rpc::MAX_INCOMING_RPCS,
    wire_stats::{self, Counters, LaneKind},
};
use addresses::{Picked, path_of};
use control::{control_reader, control_writer, core_queue};
use heartbeat::heartbeat;
use streams::{MAX_INCOMING_STREAMS, acceptor, datagrams};

pub(crate) use addresses::is_lan_peer_ip;
pub use addresses::{is_lan_ip, is_tailnet_ip};
pub(crate) use control::{decode_frame, store_blocking};
pub(crate) use handshake::{handshake_dialer, handshake_listener, local_hello};
pub(crate) use heartbeat::Interactive;
pub(crate) use streams::{FIRST_CONFIG_TIMEOUT, TOO_MANY_STREAMS};

#[path = "wake.rs"]
pub(crate) mod wake;

pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How often each side pings the other for the round-trip time and to catch
/// a peer that stopped answering. A link that dropped is QUIC's to notice
/// (`IDLE_TIMEOUT` in node.rs); pinging every 2.5 s kept phones awake.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
/// How often while the user has the app open (`Node::set_interactive`), so a
/// link that died shows within seconds instead of after sends wait on it.
const INTERACTIVE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_millis(3000);
const HEARTBEAT_RETRY_TIMEOUT: Duration = Duration::from_millis(1500);
/// Control messages waiting to be written at most.
const OUTBOX_CAPACITY: usize = 256;
/// Store work from control messages waiting at most (`hello.update`,
/// `device.info`, `pair.revoke`, …), run in order off the control reader.
const CORE_QUEUE: usize = 64;
/// How long the session's tasks get to finish once it ends, before they're stopped.
const WIND_DOWN: Duration = Duration::from_secs(2);

/// QUIC close code used when a duplicate connection is dropped.
pub(crate) const CLOSE_DUPLICATE: u32 = 100;
/// QUIC close code for a normal shutdown.
pub(crate) const CLOSE_NORMAL: u32 = 0;

/// A live session. Cheap to share; dropping the last handle does not close
/// the connection (call [`Session::close`]).
pub(crate) struct Session {
    pub peer: DeviceId,
    /// Tells this session from any other this process had.
    pub(crate) serial: u64,
    /// Who opened the connection; used to resolve duplicate connections.
    pub dialer: DeviceId,
    pub conn: Connection,
    pub(crate) ring_command: tokio::sync::Mutex<()>,
    /// Control messages to write, in order.
    outbox: mpsc::Sender<Envelope>,
    /// Control requests waiting for their answer, by `id`.
    pending: Mutex<HashMap<u64, oneshot::Sender<Envelope>>>,
    next_id: AtomicU64,
    /// Store work from control messages, run in order.
    core: mpsc::Sender<Envelope>,
    pub(crate) lanes: Arc<LaneSet>,
    /// Turns for RPCs this side opens, first come first served.
    pub(crate) rpc_out: Arc<Semaphore>,
    pub(crate) rpc_limit: usize,
    /// Slots for RPCs, and for media and bulk streams, the peer opens.
    rpc_in: Arc<Semaphore>,
    streams_in: Arc<Semaphore>,
    pub(crate) counters: Arc<Counters>,
    /// Where the session's tasks run, also when a message is queued from
    /// outside the runtime.
    pub(crate) runtime: tokio::runtime::Handle,
    rtt_ms: AtomicU32,
    pub(crate) started: Instant,
    last_rx_ms: AtomicU64,
    usb_bridge_ports: Arc<Mutex<HashMap<u16, DeviceId>>>,
    usb_peers: Arc<Mutex<HashMap<DeviceId, (std::net::SocketAddr, CancellationToken)>>>,
    /// Apps whose notification icon this peer already got.
    sent_icons: crate::notifications::SentIcons,
    /// Serializes media snapshots and remembers the artwork queued for this device.
    pub(crate) sent_art: tokio::sync::Mutex<HashSet<String>>,
    /// This peer asked for no notifications for now. Ends with the session: a
    /// PC that's still locked says so again when it reconnects.
    notifications_held: std::sync::atomic::AtomicBool,
    /// Numbers and times the PC sound sent to this peer.
    pub(crate) sound_clock: Mutex<crate::sound::SoundClock>,
    /// PC sound that datagrams couldn't carry, on its stream.
    pub(crate) sound_out: Arc<crate::sound::SoundStream>,
    /// The PC sound that came from this peer, to drop what's late.
    sound_in: Mutex<crate::sound::SoundReceived>,
    /// Whether this device plays the peer's sound (`media::TOGGLE`).
    sound_toggle: Arc<CachedToggle>,
    /// Pointer motion from the peer, for the session's motion worker.
    pub(crate) motion: Arc<crate::remote::MotionQueue>,
    /// The address this peer was reached at on a LAN path that is also this
    /// device's default gateway: the peer is our router (its hotspot).
    reached_at_gateway: Mutex<Option<std::net::IpAddr>>,
    /// Set once the node has registered the session and said it's online:
    /// what the peer sends is handled from then on.
    ready: AtomicBool,
    ready_notify: Notify,
    /// Wakes the heartbeat to ping now, and when it last was.
    ping_now: Notify,
    heartbeat_woken: Mutex<Option<Instant>>,
    /// The reason this device closed the session with, if it did: QUIC keeps
    /// only that it was closed here.
    closed_why: std::sync::OnceLock<Vec<u8>>,
    /// When the peer last said it was going to sleep (`link.bye`).
    bye: Mutex<Option<Instant>>,
    /// The peer's `link.report` came: a session takes one.
    reported: AtomicBool,
    pub(crate) cancel: CancellationToken,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("peer", &self.peer)
            .field("dialer", &self.dialer)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Starts the session's tasks. `on_end` runs once when the session ends,
    /// for any reason.
    pub(crate) fn spawn(
        shared: &Arc<Shared>,
        conn: Connection,
        dialer: DeviceId,
        (send, recv): (SendStream, RecvStream),
        on_end: impl FnOnce(Arc<Session>) + Send + 'static,
    ) -> Arc<Session> {
        let peer = crate::device_id(&conn.remote_id());
        // Start from QUIC's estimate (from the handshake) until the first
        // heartbeat measures the round trip end to end.
        let initial_rtt = conn
            .paths()
            .iter()
            .find(|p| p.is_selected())
            .map_or(0, |p| p.rtt().as_millis().min(u128::from(u32::MAX)) as u32);
        let (outbox, outbox_rx) = mpsc::channel(OUTBOX_CAPACITY);
        let (core, core_rx) = mpsc::channel(CORE_QUEUE);
        let rpc_limit = shared.outgoing_rpc_limit.load(Ordering::Relaxed).max(1);
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        let session = Arc::new(Session {
            peer,
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            dialer,
            conn,
            ring_command: Default::default(),
            outbox,
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            core,
            lanes: Default::default(),
            rpc_out: Arc::new(Semaphore::new(rpc_limit)),
            rpc_limit,
            rpc_in: Arc::new(Semaphore::new(MAX_INCOMING_RPCS)),
            streams_in: Arc::new(Semaphore::new(MAX_INCOMING_STREAMS)),
            counters: Default::default(),
            runtime: tokio::runtime::Handle::current(),
            rtt_ms: AtomicU32::new(initial_rtt),
            started: Instant::now(),
            last_rx_ms: AtomicU64::new(0),
            usb_bridge_ports: shared.usb_bridge_ports.clone(),
            usb_peers: shared.usb_peers.clone(),
            sent_icons: Default::default(),
            sent_art: Default::default(),
            notifications_held: Default::default(),
            sound_clock: Default::default(),
            sound_out: Default::default(),
            sound_in: Default::default(),
            sound_toggle: Default::default(),
            motion: Default::default(),
            reached_at_gateway: Mutex::new(None),
            ready: AtomicBool::new(false),
            ready_notify: Notify::new(),
            ping_now: Notify::new(),
            heartbeat_woken: Mutex::new(None),
            closed_why: Default::default(),
            bye: Mutex::new(None),
            reported: AtomicBool::new(false),
            cancel: shared.cancel.child_token(),
        });

        let weak = Arc::downgrade(shared);
        let count = shared.session_tasks.clone();
        let mut tasks = JoinSet::new();
        let s = &session;
        tasks.spawn(counted(&count, control_writer(send, outbox_rx)));
        tasks.spawn(counted(&count, control_reader(s.clone(), recv, weak.clone())));
        tasks.spawn(counted(&count, core_queue(s.clone(), core_rx, weak.clone())));
        tasks.spawn(counted(&count, heartbeat(s.clone(), weak.clone())));
        tasks.spawn(counted(&count, acceptor(s.clone(), weak.clone())));
        tasks.spawn(counted(&count, datagrams(s.clone(), weak.clone())));
        let closed = s.conn.clone();
        tasks.spawn(counted(&count, async move {
            closed.closed().await;
        }));
        let (queue, counters, live) = (s.motion.clone(), s.counters.clone(), Live::new(&count));
        tasks.spawn_blocking(move || {
            let _live = live;
            crate::remote::run_motion_worker(weak, peer, queue, counters);
        });
        tokio::spawn(supervise(session.clone(), tasks, on_end));
        session
    }

    /// Up for longer than two dials racing take, and heard from within a
    /// heartbeat period: a session a new connection mustn't replace.
    pub(crate) fn is_settled_and_heard(&self) -> bool {
        const SETTLED: Duration = Duration::from_secs(3);
        let now = Instant::now();
        self.is_alive()
            && self.started.elapsed() >= SETTLED
            && self.rx_since(now.checked_sub(INTERACTIVE_HEARTBEAT_INTERVAL).unwrap_or(self.started))
    }

    pub(crate) fn note_reached_at_gateway(&self, ip: std::net::IpAddr) {
        *self.reached_at_gateway.lock().unwrap_or_else(|e| e.into_inner()) = Some(ip);
    }

    pub(crate) fn reached_at_gateway(&self) -> Option<std::net::IpAddr> {
        *self.reached_at_gateway.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// QUIC's own round-trip estimate on the selected path.
    pub(crate) fn path_rtt(&self) -> Duration {
        self.conn.paths().iter().find(|p| p.is_selected()).map_or(Duration::ZERO, |p| p.rtt())
    }

    pub fn rtt_ms(&self) -> u32 {
        self.rtt_ms.load(Ordering::Relaxed)
    }

    pub(crate) fn touch_rx(&self) {
        let elapsed = self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        self.last_rx_ms.store(elapsed, Ordering::Relaxed);
    }

    pub(crate) fn rx_since(&self, since: Instant) -> bool {
        let since_ms = since
            .checked_duration_since(self.started)
            .map_or(0, |d| d.as_millis().min(u128::from(u64::MAX)) as u64);
        self.last_rx_ms.load(Ordering::Relaxed) > since_ms
    }

    fn is_usb_addr(&self, addr: &std::net::SocketAddr) -> bool {
        addr.ip().to_canonical().is_loopback()
            && self.usb_bridge_ports.lock().unwrap_or_else(|e| e.into_inner()).get(&addr.port())
                == Some(&self.peer)
    }

    fn has_usb_tunnel(&self) -> bool {
        self.usb_peers.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&self.peer)
    }

    pub(crate) fn uses_usb_bridge_port(&self, port: u16) -> bool {
        self.usb_peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.peer)
            .is_some_and(|(addr, _)| addr.port() == port)
            || self.conn.paths().iter().any(|p| {
                matches!(
                    p.remote_addr(),
                    iroh::TransportAddr::Ip(addr) if addr.port() == port && self.is_usb_addr(addr)
                )
            })
    }

    pub(crate) fn relay_url(&self) -> Option<iroh::RelayUrl> {
        if self.has_usb_tunnel() {
            return None;
        }
        let paths = self.conn.paths();
        let path = paths.iter().find(|p| p.is_selected()).or_else(|| paths.iter().next())?;
        match path.remote_addr() {
            iroh::TransportAddr::Relay(url) => Some(url.clone()),
            _ => None,
        }
    }

    /// The path the connection currently uses.
    pub fn path(&self) -> ConnectionPath {
        if self.has_usb_tunnel() {
            return ConnectionPath::Usb;
        }
        let paths = self.conn.paths();
        let selected = paths.iter().find(|p| p.is_selected()).or_else(|| paths.iter().next());
        let picked = selected.map(|p| match p.remote_addr() {
            _ if p.is_relay() => Picked::Relay,
            iroh::TransportAddr::Ip(addr) => Picked::Ip { ip: addr.ip(), usb: self.is_usb_addr(addr) },
            _ => Picked::Other,
        });
        let any_usb = paths
            .iter()
            .any(|p| matches!(p.remote_addr(), iroh::TransportAddr::Ip(addr) if self.is_usb_addr(addr)));
        path_of(picked, any_usb)
    }

    /// The peer's direct IP addresses currently in use, for reconnecting later.
    pub fn remote_ip_addrs(&self) -> Vec<std::net::SocketAddr> {
        self.conn
            .paths()
            .iter()
            .filter_map(|p| match p.remote_addr() {
                iroh::TransportAddr::Ip(addr) if !self.is_usb_addr(addr) && !addr.ip().is_loopback() => {
                    Some(*addr)
                }
                _ => None,
            })
            .collect()
    }

    pub(crate) fn sent_icons(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<String>> {
        self.sent_icons.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn notifications_held(&self) -> bool {
        self.notifications_held.load(Ordering::Relaxed)
    }

    pub(crate) fn hold_notifications(&self, held: bool) {
        self.notifications_held.store(held, Ordering::Relaxed);
    }

    pub fn is_alive(&self) -> bool {
        !self.cancel.is_cancelled() && self.conn.close_reason().is_none()
    }

    /// Sends a QUIC datagram (`docs/protocol/v1.md` §5).
    pub fn send_datagram(&self, data: bytes::Bytes) -> Result<()> {
        self.conn.send_datagram(data).map_err(crate::error::net)
    }

    /// Opens a bidirectional stream on the session connection.
    pub async fn open_bi(&self) -> Result<(SendStream, RecvStream)> {
        self.conn.open_bi().await.map_err(crate::error::net)
    }

    pub(crate) fn next_request_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Sends a one-way message on the stream its type goes on: control, or
    /// its service's lane (`docs/protocol/v1.md` §4).
    pub async fn send(&self, env: Envelope) -> Result<()> {
        match lane_of(&env.t) {
            Some(Lane::Control) => self.send_control(env).await,
            Some(Lane::Service(svc)) => self.lane_send(svc, env).await,
            _ => Err(Error::Protocol(format!("{} isn't sent one way", env.t))),
        }
    }

    /// Queues a one-way message without waiting, so messages queued one after
    /// another from outside the runtime keep their order. Fails when the
    /// connection is gone, or with [`Error::QueueFull`] when its stream has
    /// a backlog.
    pub(crate) fn send_now(&self, env: Envelope) -> Result<()> {
        match lane_of(&env.t) {
            Some(Lane::Control) => self.outbox.try_send(env).map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => Error::QueueFull("the control stream is full".into()),
                mpsc::error::TrySendError::Closed(_) => Error::Offline,
            }),
            Some(Lane::Service(svc)) => self.lane_send_now(svc, env),
            _ => Err(Error::Protocol(format!("{} isn't sent one way", env.t))),
        }
    }

    /// Queues a loss-tolerant lane message (a text delta, a text state that
    /// a newer one replaces) without waiting; dropped while its lane is stuck.
    pub(crate) fn send_lossy(&self, env: Envelope) -> Result<()> {
        match lane_of(&env.t) {
            Some(Lane::Service(svc)) => self.lane_send_lossy(svc, env),
            _ => self.send_now(env),
        }
    }

    /// Writes a control message (or an answer on control).
    pub(crate) async fn send_control(&self, env: Envelope) -> Result<()> {
        wire_stats::control_depth(OUTBOX_CAPACITY.saturating_sub(self.outbox.capacity()));
        self.outbox.send(env).await.map_err(|_| Error::Offline)
    }

    /// Sends a request on the stream its type goes on, and waits up to
    /// `timeout` for the answer: the `ok` or `error` (or, on control, the
    /// typed reply). A paged RPC goes through [`Session::request_paged`].
    pub async fn request(&self, env: Envelope, timeout: Duration) -> Result<Envelope> {
        self.request_tracked(env, timeout).await.0
    }

    /// Like [`request`](Self::request), and also says whether the request was
    /// sent. A request that went out may have run on the peer even if no
    /// reply came back, so only an unsent one is safe to send again.
    pub async fn request_tracked(&self, env: Envelope, timeout: Duration) -> (Result<Envelope>, bool) {
        match lane_of(&env.t) {
            Some(Lane::Rpc { .. }) => {
                let Some(op) = lanes::rpc_of(&env.t) else {
                    return (Err(Error::Internal("an RPC without an op".into())), false);
                };
                let (answer, sent) = self.rpc_tracked(op, env, timeout).await;
                let answer = answer.and_then(|answer| {
                    if answer.parts.is_empty() {
                        Ok(answer.last)
                    } else {
                        Err(Error::Protocol(format!("{} answered in parts", op.t)))
                    }
                });
                (answer, sent)
            }
            Some(Lane::Service(svc)) => self.lane_request(svc, env, timeout).await,
            Some(Lane::Control) => self.control_request(env, timeout).await,
            _ => (Err(Error::Protocol(format!("{} isn't a request", env.t))), false),
        }
    }

    async fn control_request(&self, env: Envelope, timeout: Duration) -> (Result<Envelope>, bool) {
        let started = Instant::now();
        let t = env.t.clone();
        let id = self.next_request_id();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        let mut sent = false;
        let exchange = async {
            self.send_control(env.with_id(id)).await?;
            sent = true;
            rx.await.map_err(|_| Error::Offline)
        };
        let result = tokio::select! {
            r = tokio::time::timeout(timeout, exchange) => r.unwrap_or(Err(Error::Timeout)),
            () = self.cancel.cancelled() => Err(Error::Offline),
        };
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        if t != types::PING {
            wire_stats::request(wire_stats::RequestStats {
                svc: "control",
                op: &t,
                lane: LaneKind::Control,
                took: started.elapsed(),
                outcome: wire_stats::Outcome::of(&result),
                parts: 0,
                bytes: 0,
            });
        }
        (result, sent)
    }

    /// Closes the connection with an application code.
    pub fn close(&self, code: u32, reason: &[u8]) {
        // The first close is the one that counts, as it is for QUIC.
        let _ = self.closed_why.set(reason.to_vec());
        self.conn.close(VarInt::from_u32(code), reason);
        self.cancel.cancel();
    }

    /// The reason this device closed the session with ([`Session::close`]);
    /// `None` if it ended another way.
    pub(crate) fn closed_why(&self) -> Option<&[u8]> {
        self.closed_why.get().map(Vec::as_slice)
    }

    /// When the peer last said it was going to sleep.
    pub(crate) fn bye_at(&self) -> Option<Instant> {
        *self.bye.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hands a control answer to the request waiting for it, if one is.
    fn complete(&self, env: Envelope) -> std::result::Result<(), Envelope> {
        let Some(re) = env.re else { return Err(env) };
        match self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&re) {
            Some(tx) => {
                let _ = tx.send(env);
                Ok(())
            }
            None => Err(env),
        }
    }

    /// Fails every request still waiting, on control, lanes and RPCs.
    fn fail_waiting(&self) {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.lanes.fail_all();
        self.rpc_out.close();
    }

    /// The session's wire counters (`plans/protocol-v1-contract.md` §3).
    pub(crate) fn wire_counters(&self) -> wire_stats::WireCounters {
        self.counters.snapshot()
    }
}

/// A session task, counted while it runs, so ending sessions can be seen to
/// leave none behind.
struct Live(Arc<AtomicUsize>);

impl Live {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Live(count.clone())
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn counted<F>(count: &Arc<AtomicUsize>, task: F) -> impl std::future::Future<Output = ()> + Send + 'static
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let live = Live::new(count);
    async move {
        let _live = live;
        task.await
    }
}

/// Waits for the first of the session's tasks to end (or the session to be
/// cancelled), then winds the session down (`plans/protocol-v1-contract.md`
/// §2.1): every waiting request fails `Offline`, the lanes go, `on_end`
/// runs once, the tasks get a moment to finish, and the connection closes.
async fn supervise(session: Arc<Session>, mut tasks: JoinSet<()>, on_end: impl FnOnce(Arc<Session>)) {
    tokio::select! {
        () = session.cancel.cancelled() => {}
        _ = tasks.join_next() => {}
    }
    session.cancel.cancel();
    session.fail_waiting();
    session.motion.close();
    tracing::debug!(peer = %session.peer.short(), "session ended");
    on_end(session.clone());
    let finished =
        tokio::time::timeout(WIND_DOWN, async { while tasks.join_next().await.is_some() {} }).await;
    if finished.is_err() {
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
    // Streams the peer opened run on tasks of their own, holding the
    // connection: closing it ends them with the session.
    if session.conn.close_reason().is_none() {
        session.conn.close(VarInt::from_u32(CLOSE_NORMAL), b"session ended");
    }
}

/// A device toggle read per datagram: from memory, read again on a blocking
/// thread at most once a second.
#[derive(Debug, Default)]
pub(crate) struct CachedToggle {
    on: AtomicBool,
    /// When it was last read, in ms since the session started, plus one (0: never).
    read_at: AtomicU64,
    reading: AtomicBool,
}

impl CachedToggle {
    const FRESH_MS: u64 = 1000;

    fn get(self: &Arc<Self>, shared: &Arc<Shared>, session: &Session, toggle: &'static str) -> bool {
        let now = session.started.elapsed().as_millis().min(u128::from(u64::MAX - 1)) as u64 + 1;
        let read_at = self.read_at.load(Ordering::Relaxed);
        if read_at == 0 {
            // The first time only: one read here.
            let on = shared.toggle_on(&session.peer, toggle);
            self.on.store(on, Ordering::Relaxed);
            self.read_at.store(now, Ordering::Relaxed);
            return on;
        }
        if now.saturating_sub(read_at) >= Self::FRESH_MS && !self.reading.swap(true, Ordering::AcqRel) {
            let (cached, shared, peer) = (self.clone(), shared.clone(), session.peer);
            tokio::task::spawn_blocking(move || {
                cached.on.store(shared.toggle_on(&peer, toggle), Ordering::Relaxed);
                cached.read_at.store(now, Ordering::Relaxed);
                cached.reading.store(false, Ordering::Release);
            });
        }
        self.on.load(Ordering::Relaxed)
    }
}

/// PC sound in a datagram from the peer of `session`.
fn sound_datagram(shared: &Arc<Shared>, session: &Session, bytes: &[u8]) {
    // A rate or layout out of range would play at the wrong speed: dropped.
    let Ok(sound) = SoundDatagram::decode(bytes) else { return };
    emit_sound(shared, session, sound);
}

/// Hands PC sound from the peer of `session` to the app, unless it's older
/// than what came last.
pub(crate) fn emit_sound(shared: &Arc<Shared>, session: &Session, sound: SoundDatagram) {
    if !session.sound_toggle.get(shared, session, crate::media::TOGGLE) {
        return;
    }
    if !session.sound_in.lock().unwrap_or_else(|e| e.into_inner()).take(sound.seq, &session.counters) {
        return;
    }
    shared.emit(NodeEvent::PcAudioFrame {
        device: session.peer,
        sample_rate: sound.rate,
        channels: sound.channels,
        seq: sound.seq,
        ts_ms: sound.ts_ms,
        pcm: sound.payload,
    });
}
