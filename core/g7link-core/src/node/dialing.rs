// SPDX-License-Identifier: MPL-2.0
//! One supervisor per paired device: dialing, and dialing again when a session ends.

use std::{
    net::SocketAddr,
    sync::{Arc, Weak},
    time::Duration,
};

use g7link_protocol::{ALPN_SESSION, DeviceId, ErrorCode};
use iroh::{
    Endpoint, EndpointAddr, RelayMode,
    endpoint::{Connection, PortmapperConfig, VarInt, presets},
};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::protocols::refused_alpn;
use super::{BACKOFF_MAX, BACKOFF_MIN, DEFER_DIAL, DIAL_TIMEOUT, Shared, Supervisor, USB_DIAL_GRACE, lock};
use crate::{
    Error, Result,
    session::{self, CLOSE_NORMAL, Session},
};

impl Shared {
    pub(super) fn start_supervisor(self: &Arc<Self>, peer: DeviceId) {
        let mut supervisors = lock(&self.supervisors);
        if supervisors.contains_key(&peer) {
            return;
        }
        let wake = Arc::new(Notify::new());
        let cancel = self.cancel.child_token();
        supervisors.insert(peer, Supervisor { wake: wake.clone(), cancel: cancel.clone() });
        tokio::spawn(maintain(Arc::downgrade(self), peer, wake, cancel));
    }

    pub(crate) fn wake_supervisor(&self, peer: &DeviceId) {
        if let Some(sup) = lock(&self.supervisors).get(peer) {
            sup.wake.notify_one();
        }
    }

    /// The paired devices that aren't connected. Memory only: none while
    /// every device is connected.
    pub(super) fn away_peers(&self) -> Vec<DeviceId> {
        let peers: Vec<DeviceId> = lock(&self.supervisors).keys().copied().collect();
        peers.into_iter().filter(|peer| self.session(peer).is_none()).collect()
    }

    /// Whether a paired device this one reconnects to isn't connected.
    pub(super) fn anyone_away(&self) -> bool {
        let peers: Vec<DeviceId> = lock(&self.supervisors).keys().copied().collect();
        peers.iter().any(|peer| self.session(peer).is_none() && self.reconnects(peer))
    }

    /// Dials a paired device and runs the handshake.
    pub(super) async fn dial(self: &Arc<Self>, peer: DeviceId) -> Result<Arc<Session>> {
        struct CloseOnDrop(Option<Connection>);
        impl Drop for CloseOnDrop {
            fn drop(&mut self) {
                if let Some(conn) = self.0.take() {
                    conn.close(VarInt::from_u32(CLOSE_NORMAL), b"dial cancelled");
                }
            }
        }

        let mut addr = EndpointAddr::new(crate::public_key(&peer)?);
        if let Some(usb_addr) = self.usb_peer_addr(&peer) {
            addr = addr.with_ip_addr(usb_addr);
        }
        let conn = tokio::time::timeout(DIAL_TIMEOUT, self.endpoint.connect(addr, ALPN_SESSION))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|e| {
                if refused_alpn(&e) {
                    // A paired device that doesn't speak this protocol: it needs an update.
                    Error::VersionTooOld { side: crate::Side::Remote }
                } else {
                    crate::error::net(e)
                }
            })?;
        let mut guard = CloseOnDrop(Some(conn));
        let conn_ref = guard.0.as_ref().expect("connection present");
        if !self.verify_usb_connection(conn_ref).await || !self.wait_connection_allowed(conn_ref).await {
            tracing::debug!(peer = %peer.short(), "refusing outgoing session on non-LAN path while away_mode is off");
            if let Some(c) = guard.0.take() {
                c.close(VarInt::from_u32(CLOSE_NORMAL), b"away mode disabled");
            }
            return Err(Error::Offline);
        }
        // The other side's dial landed meanwhile and that session is up and
        // heard from: keep it rather than tear it down for this one.
        if let Some(live) = self.session(&peer).filter(|s| s.is_settled_and_heard()) {
            if let Some(c) = guard.0.take() {
                c.close(VarInt::from_u32(session::CLOSE_DUPLICATE), b"duplicate");
            }
            return Ok(live);
        }
        let hello = session::local_hello(self);
        let (send, recv, remote) = session::handshake_dialer(conn_ref, &hello).await?;
        if let Some(live) = self.session(&peer).filter(|s| s.is_settled_and_heard()) {
            if let Some(c) = guard.0.take() {
                c.close(VarInt::from_u32(session::CLOSE_DUPLICATE), b"duplicate");
            }
            return Ok(live);
        }
        let conn = guard.0.take().expect("connection present");
        self.register_session(conn, self.id, (send, recv), remote)
            .or_else(|| self.session(&peer))
            .ok_or(Error::Offline)
    }

    /// Verifies a newly connected USB tunnel by completing a QUIC TLS 1.3 handshake
    /// exclusively over `bridge_addr` before trusting `UsbHello`.
    pub(crate) async fn probe_usb_tunnel(self: &Arc<Self>, peer: DeviceId, bridge_addr: SocketAddr) {
        let Ok(key) = crate::public_key(&peer) else {
            self.cancel_pending_usb_port(bridge_addr.port());
            return;
        };
        let Ok(builder) = Endpoint::builder(presets::Minimal)
            .secret_key(self.secret.clone())
            .relay_mode(RelayMode::Disabled)
            .portmapper_config(PortmapperConfig::Disabled)
            .clear_ip_transports()
            .bind_addr(SocketAddr::from(([127, 0, 0, 1], 0)))
        else {
            self.cancel_pending_usb_port(bridge_addr.port());
            return;
        };
        let Ok(probe_ep) = builder.bind().await else {
            self.cancel_pending_usb_port(bridge_addr.port());
            return;
        };
        let addr = EndpointAddr::new(key).with_ip_addr(bridge_addr);
        let Ok(Ok(conn)) = tokio::time::timeout(DIAL_TIMEOUT, probe_ep.connect(addr, ALPN_SESSION)).await
        else {
            self.cancel_pending_usb_port(bridge_addr.port());
            probe_ep.close().await;
            return;
        };
        if !self.verify_usb_connection(&conn).await || self.usb_peer_addr(&peer) != Some(bridge_addr) {
            self.cancel_pending_usb_port(bridge_addr.port());
        }
        conn.close(VarInt::from_u32(CLOSE_NORMAL), b"usb probe");
        probe_ep.close().await;
    }
}

/// Dials `peer`, interrupting an in-flight non-USB dial if a USB tunnel comes up while waiting.
async fn dial_with_usb_interrupt(
    node: &Arc<Shared>,
    peer: DeviceId,
    wake: &Notify,
) -> Option<Result<Arc<Session>>> {
    let had_usb = node.usb_peer_addr(&peer).is_some();
    if had_usb {
        return Some(node.dial(peer).await);
    }
    let dial_fut = node.dial(peer);
    tokio::pin!(dial_fut);
    loop {
        tokio::select! {
            res = &mut dial_fut => return Some(res),
            _ = wake.notified() => {
                if node.usb_peer_addr(&peer).is_some() && node.session(&peer).is_none() {
                    return None;
                }
            }
        }
    }
}

/// Keeps one paired device connected: waits while a session is alive,
/// otherwise dials with exponential backoff. Woken early by LAN discovery.
async fn maintain(shared: Weak<Shared>, peer: DeviceId, wake: Arc<Notify>, cancel: CancellationToken) {
    let mut backoff = BACKOFF_MIN;
    // Set once this phone has given its PC the chance to dial through the cable.
    let mut waited_for_usb = false;
    loop {
        let Some(node) = shared.upgrade() else { return };
        if cancel.is_cancelled() {
            return;
        }
        // Reconnecting is off for this device: don't dial until the user
        // turns it back on (which wakes this loop).
        if node.session(&peer).is_none() && !node.reconnects(&peer) {
            drop(node);
            tokio::select! {
                _ = wake.notified() => {}
                _ = cancel.cancelled() => return,
            }
            backoff = BACKOFF_MIN;
            waited_for_usb = false;
            continue;
        }
        // Unplugged before the PC dialled: the next plug-in gets its grace again.
        if !node.usb_tunnel_inbound(&peer) {
            waited_for_usb = false;
        }
        if node.session(&peer).is_none() && node.usb_tunnel_inbound(&peer) && !waited_for_usb {
            // Plugged in: the PC dials through the cable. Dial only if it hasn't by then.
            waited_for_usb = true;
            drop(node);
            let deadline = tokio::time::Instant::now() + USB_DIAL_GRACE;
            loop {
                tokio::select! {
                    _ = tokio::time::sleep_until(deadline) => break,
                    _ = wake.notified() => {}
                    _ = cancel.cancelled() => return,
                }
                if shared.upgrade().is_some_and(|n| n.session(&peer).is_some()) {
                    break;
                }
            }
            continue;
        }
        if let Some(session) = node.session(&peer) {
            waited_for_usb = false;
            drop(node);
            tokio::select! {
                _ = session.cancel.cancelled() => {}
                _ = cancel.cancelled() => return,
            }
            // A session that was up and closed for liveness or a path is
            // dialled again at once, however short it was; only a refusal
            // from the other side waits, longer each time.
            let ended = end_reason(&session);
            backoff = next_redial_wait(ended, backoff);
            if ended == EndReason::Closed || shared.upgrade().is_some_and(|n| n.session(&peer).is_some()) {
                continue;
            }
            // Refused: purge non-LAN addresses and wait, so this never flaps in a tight loop.
            if let Some(n) = shared.upgrade() {
                n.purge_non_lan_addrs(&peer);
            }
            let jitter = backoff.mul_f64(rand::random::<f64>() * 0.2);
            tokio::select! {
                _ = tokio::time::sleep(backoff + jitter) => {}
                _ = wake.notified() => {}
                _ = cancel.cancelled() => return,
            }
            continue;
        }
        // A typed name is looked up again now and then; the dial doesn't wait for it.
        node.refresh_manual(&peer);
        // When both devices come up together they'd dial each other at once and
        // one connection would be dropped. The higher ID briefly defers so the
        // lower one usually wins; it still dials in case the other can't reach it.
        // Skip the deferral if an outbound USB tunnel is already ready.
        if node.id > peer && node.usb_peer_addr(&peer).is_none() {
            drop(node);
            tokio::select! {
                _ = tokio::time::sleep(DEFER_DIAL) => {}
                _ = cancel.cancelled() => return,
            }
            let Some(again) = shared.upgrade() else { return };
            if again.session(&peer).is_some() {
                continue;
            }
            let Some(result) = dial_with_usb_interrupt(&again, peer, &wake).await else {
                continue;
            };
            let ok = handle_dial_result(&again, result, peer, &mut backoff);
            drop(again);
            if ok {
                continue;
            }
        } else {
            let Some(result) = dial_with_usb_interrupt(&node, peer, &wake).await else {
                continue;
            };
            let ok = handle_dial_result(&node, result, peer, &mut backoff);
            drop(node);
            if ok {
                continue;
            }
        }
        // Up to 20% jitter so many devices don't retry in lockstep.
        let jitter = backoff.mul_f64(rand::random::<f64>() * 0.2);
        tokio::select! {
            _ = tokio::time::sleep(backoff + jitter) => {}
            _ = wake.notified() => {}
            _ = cancel.cancelled() => return,
        }
        backoff = next_redial_wait(EndReason::DialFailed, backoff);
    }
}

/// How a session with a peer came to an end, for the next dial's wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndReason {
    /// It was up, and closed: a dead link, a path gone, either side's app.
    Closed,
    /// The dial didn't get through.
    DialFailed,
    /// The other side turned the session away (unpaired, an old version,
    /// reconnecting off, not on this network).
    Refused,
}

/// Why `session` ended, from how its connection was closed.
fn end_reason(session: &Session) -> EndReason {
    use iroh::endpoint::ConnectionError;
    match session.conn.close_reason() {
        Some(ConnectionError::ApplicationClosed(close)) => {
            let code = close.error_code.into_inner();
            let refused_code = [ErrorCode::Unpaired, ErrorCode::VersionTooOld, ErrorCode::Denied]
                .iter()
                .any(|c| u64::from(c.close_code()) == code);
            let refused_reason =
                matches!(&close.reason[..], b"away mode disabled" | b"reconnect off" | b"unpaired");
            if refused_code || refused_reason { EndReason::Refused } else { EndReason::Closed }
        }
        _ => EndReason::Closed,
    }
}

/// The wait before dialing again after `ended`, from the last wait.
pub(super) fn next_redial_wait(ended: EndReason, backoff: Duration) -> Duration {
    match ended {
        EndReason::Closed => BACKOFF_MIN,
        EndReason::DialFailed | EndReason::Refused => (backoff * 2).min(BACKOFF_MAX),
    }
}

/// Returns true if the dial succeeded (backoff is reset once the session stays up >= 15s).
fn handle_dial_result(
    shared: &Arc<Shared>,
    result: Result<Arc<Session>>,
    peer: DeviceId,
    backoff: &mut Duration,
) -> bool {
    match result {
        Ok(_) => true,
        Err(e) => {
            *lock(&shared.dial_failures).entry(peer).or_insert(0) += 1;
            tracing::debug!(peer = %peer.short(), error = %e, retry_in = ?backoff, "dial failed");
            let needs_update = matches!(e, Error::VersionTooOld { side: crate::Side::Remote });
            if needs_update {
                shared.say_needs_update(peer);
            }
            // A failed dial may change why the device is offline.
            shared.why.dialed(&peer, needs_update);
            crate::why::poke(shared, peer);
            false
        }
    }
}
