// SPDX-License-Identifier: MPL-2.0
//! What the endpoint accepts: sessions, pairing and the answer to a forgotten device.

use std::{sync::Weak, time::Duration};

use g7link_protocol::{DeviceId, ErrorCode};
use iroh::{
    endpoint::{Connection, VarInt},
    protocol::{AcceptError, ProtocolHandler},
};

use super::{Shared, lock};
use crate::{
    Error, Result,
    events::NodeEvent,
    pairing,
    session::{self, CLOSE_NORMAL},
};

/// Streams one peer may have open on a connection at once.
pub(super) const MAX_BIDI_STREAMS: u32 = 256;
/// Datagram bytes waiting to be sent, at most.
pub(super) const DATAGRAM_SEND_BUFFER: usize = 64 * 1024;

/// Accepts `g7link/1` sessions from paired devices.
#[derive(Debug, Clone)]
pub(super) struct SessionProtocol(pub(super) Weak<Shared>);

impl ProtocolHandler for SessionProtocol {
    /// As the default: waits for the handshake. One that fails is remembered
    /// by where it came from (`crate::why`, in memory), since a device whose
    /// handshakes fail here is trying to connect and not getting answers.
    async fn on_accepting(&self, accepting: iroh::endpoint::Accepting) -> Result<Connection, AcceptError> {
        let from = accepting.remote_addr();
        match accepting.await {
            Ok(conn) => Ok(conn),
            Err(e) => {
                if let (iroh::endpoint::IncomingAddr::Ip(addr), Some(shared)) = (from, self.0.upgrade()) {
                    shared.why.inbound_failed(addr.ip(), std::time::Instant::now());
                }
                Err(e.into())
            }
        }
    }

    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let Some(shared) = self.0.upgrade() else { return Err(AcceptError::from_err(Error::Offline)) };
        let peer = crate::device_id(&conn.remote_id());
        if !shared.verify_usb_connection(&conn).await {
            tracing::debug!(peer = %peer.short(), "refusing session: USB hello identity mismatch");
            conn.close(VarInt::from_u32(ErrorCode::Denied.close_code()), b"usb identity mismatch");
            return Err(AcceptError::from_err(Error::Denied));
        }
        if !shared.store.is_paired(&peer).unwrap_or(false) {
            tracing::debug!(peer = %peer.short(), "refusing session from unpaired device");
            conn.close(VarInt::from_u32(ErrorCode::Unpaired.close_code()), b"unpaired");
            return Err(AcceptError::from_err(Error::NotPaired));
        }
        if !shared.wait_connection_allowed(&conn).await {
            tracing::debug!(peer = %peer.short(), "refusing incoming session on non-LAN path while away_mode is off");
            conn.close(VarInt::from_u32(CLOSE_NORMAL), b"away mode disabled");
            return Err(AcceptError::from_err(Error::Offline));
        }
        let hello = session::local_hello(&shared);
        match session::handshake_listener(&conn, &hello).await {
            Ok((send, recv, remote)) => {
                shared.register_session(conn, peer, (send, recv), remote);
                Ok(())
            }
            Err(e) => {
                tracing::debug!(peer = %peer.short(), error = %e, "incoming handshake failed");
                Err(AcceptError::from_err(e))
            }
        }
    }
}

/// Whether a dial failed because the other side's TLS took none of the
/// protocols offered (`no_application_protocol`): it doesn't speak this one.
pub(super) fn refused_alpn(err: &iroh::endpoint::ConnectError) -> bool {
    use iroh::endpoint::{ConnectError, ConnectingError, ConnectionError, TransportErrorCode};
    /// The TLS alert a server sends when it shares no ALPN with the client.
    const NO_APPLICATION_PROTOCOL: u8 = 120;
    let closed = match err {
        ConnectError::Connecting { source: ConnectingError::ConnectionError { source, .. }, .. } => source,
        ConnectError::Connection { source, .. } => source,
        _ => return false,
    };
    matches!(
        closed,
        ConnectionError::ConnectionClosed(close)
            if close.error_code == TransportErrorCode::crypto(NO_APPLICATION_PROTOCOL)
    )
}

/// How often a paired device on an old protocol is said to need an update, at most.
const NEEDS_UPDATE_EVERY: Duration = Duration::from_secs(60);

impl Shared {
    /// Tells the apps that paired `peer` needs an update of G7 Link, at most
    /// once a minute.
    pub(crate) fn say_needs_update(&self, peer: DeviceId) {
        let now = std::time::Instant::now();
        let due = {
            let mut said = lock(&self.needs_update_said);
            let due =
                said.get(&peer).is_none_or(|at| now.saturating_duration_since(*at) >= NEEDS_UPDATE_EVERY);
            if due {
                said.insert(peer, now);
            }
            due
        };
        if due {
            tracing::info!(peer = %peer.short(), "a paired device needs an update of G7 Link");
            self.emit(NodeEvent::PeerNeedsUpdate { device: peer });
        }
    }
}

/// Answers `g7link/0`, the protocol before this one, only to turn it away: a
/// paired device is told it needs an update (`docs/protocol/v1.md` §2) and
/// closed with `VERSION_TOO_OLD`, anyone else with `UNPAIRED`. It opens no
/// streams and reads nothing.
#[derive(Debug, Clone)]
pub(super) struct TombstoneProtocol(pub(super) Weak<Shared>);

impl ProtocolHandler for TombstoneProtocol {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let Some(shared) = self.0.upgrade() else { return Err(AcceptError::from_err(Error::Offline)) };
        let peer = crate::device_id(&conn.remote_id());
        if shared.store.is_paired(&peer).unwrap_or(false) {
            shared.say_needs_update(peer);
            conn.close(VarInt::from_u32(ErrorCode::VersionTooOld.close_code()), b"update G7 Link");
        } else {
            conn.close(VarInt::from_u32(ErrorCode::Unpaired.close_code()), b"unpaired");
        }
        Ok(())
    }
}

/// Accepts `g7link-pair/0` connections while pairing.
#[derive(Debug, Clone)]
pub(super) struct PairProtocol(pub(super) Weak<Shared>);

impl ProtocolHandler for PairProtocol {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let Some(shared) = self.0.upgrade() else { return Err(AcceptError::from_err(Error::Offline)) };
        if !shared.verify_usb_connection(&conn).await {
            conn.close(VarInt::from_u32(ErrorCode::Denied.close_code()), b"usb identity mismatch");
            return Err(AcceptError::from_err(Error::Denied));
        }
        if !shared.wait_connection_allowed(&conn).await {
            tracing::debug!("refusing incoming pairing on non-LAN path while away_mode is off");
            conn.close(VarInt::from_u32(CLOSE_NORMAL), b"away mode disabled");
            return Err(AcceptError::from_err(Error::Offline));
        }
        pairing::accept(shared, conn).await;
        Ok(())
    }
}
