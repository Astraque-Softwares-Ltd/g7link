// SPDX-License-Identifier: MPL-2.0
//! Streams and datagrams the peer opens, and which service gets each.

use std::{
    sync::{Arc, Weak, atomic::Ordering},
    time::Duration,
};

use g7link_protocol::messages::*;
use g7link_protocol::{Envelope, ErrorCode, lanes, write_frame};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::task::JoinSet;

use super::{Session, sound_datagram};
use crate::{
    node::Shared,
    wire_stats::{self, Counters, LaneKind},
};

/// Concurrent incoming media and bulk streams allowed from one peer at a time.
pub(crate) const MAX_INCOMING_STREAMS: usize = 32;
/// The message of the BUSY a stream past [`MAX_INCOMING_STREAMS`] is
/// answered with: a sender tells it from a full disk by it, and tries again.
pub(crate) const TOO_MANY_STREAMS: &str = "too many streams at once";

/// How long a webcam or microphone stream may take to say its format.
pub(crate) const FIRST_CONFIG_TIMEOUT: Duration = Duration::from_secs(30);

/// Accepts the streams the peer opens and hands each to a task of its own:
/// lanes and RPCs end with the session, media and bulk streams with the
/// connection.
pub(super) async fn acceptor(session: Arc<Session>, shared: Weak<Shared>) {
    session.wait_ready().await;
    let mut streams = JoinSet::new();
    loop {
        tokio::select! {
            accepted = session.conn.accept_bi() => {
                let Ok((send, recv)) = accepted else { break };
                session.touch_rx();
                let Some(shared) = shared.upgrade() else { break };
                streams.spawn(route_stream(shared, session.clone(), send, recv));
            }
            Some(_) = streams.join_next(), if !streams.is_empty() => {}
        }
    }
}

/// Reads a stream's header and serves it as what it says it is.
async fn route_stream(
    shared: Arc<Shared>,
    session: Arc<Session>,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Some(header) = crate::transfer::read_header(&mut recv).await else {
        crate::transfer::refuse_unknown(send).await;
        return;
    };
    if header.op == lanes::OP_LANE {
        match lanes::LANE_SERVICES.iter().find(|svc| **svc == header.svc) {
            Some(svc) if header.v == lanes::VERSION => {
                crate::lane::serve(shared, session, svc, send, recv).await
            }
            _ => crate::transfer::refuse_unknown(send).await,
        }
        return;
    }
    if let Some(op) = lanes::rpc_by_header(&header.svc, &header.op) {
        if header.v != lanes::VERSION {
            return crate::transfer::refuse_unknown(send).await;
        }
        match session.rpc_in.clone().try_acquire_owned() {
            Ok(slot) => crate::rpc::serve(shared, session, op, send, recv, slot).await,
            Err(_) => crate::rpc::refuse_busy(&session, op, send).await,
        }
        return;
    }
    let Ok(slot) = session.streams_in.clone().try_acquire_owned() else {
        wire_stats::busy(&session.counters, &header.svc, &header.op, LaneKind::Stream, true);
        let busy = Envelope::error(ErrorCode::Busy, TOO_MANY_STREAMS);
        let _ = write_frame(&mut send, &busy.to_cbor()).await;
        let _ = send.finish();
        return;
    };
    // Media and bulk streams hold the connection and end with it, not with
    // the session's tasks: a transfer cleans up after itself when its stream fails.
    let peer = session.peer;
    let counters = session.counters.clone();
    let conn = session.conn.clone();
    tokio::spawn(async move {
        if counters.streams_in.fetch_add(1, Ordering::Relaxed) == 0 {
            tokio::spawn(report_conn(conn, counters.clone()));
        }
        let _ = send.set_priority(crate::lane::priority_of(&header.svc, &header.op));
        crate::transfer::serve_stream(shared, peer, header, send, recv).await;
        counters.streams_in.fetch_sub(1, Ordering::Relaxed);
        drop(slot);
    });
    drop(session);
}

/// Every 5 s while a media or bulk stream from the peer runs: how the
/// connection carries it (`plans/protocol-v1-contract.md` §3, `conn`).
async fn report_conn(conn: Connection, counters: Arc<Counters>) {
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        if counters.streams_in.load(Ordering::Relaxed) == 0 || conn.close_reason().is_some() {
            return;
        }
        let stats = conn.stats();
        let path = conn.paths().iter().find(|p| p.is_selected()).map(|p| p.stats());
        let (cwnd, rtt) = path.map_or((0, Duration::ZERO), |p| (p.cwnd, p.rtt));
        wire_stats::conn(stats.lost_packets, cwnd, rtt, stats.udp_tx.bytes);
    }
}

/// Reads datagrams: pointer motion and PC sound. Calls nothing that waits.
pub(super) async fn datagrams(session: Arc<Session>, shared: Weak<Shared>) {
    session.wait_ready().await;
    loop {
        match session.conn.read_datagram().await {
            Ok(bytes) => {
                session.touch_rx();
                let Some(shared) = shared.upgrade() else { return };
                match bytes.first() {
                    Some(&g7link_protocol::DATAGRAM_SOUND) => sound_datagram(&shared, &session, &bytes),
                    Some(&g7link_protocol::DATAGRAM_INPUT) => match RemoteInput::from_datagram(&bytes) {
                        Ok(event) => session.motion.push(event, &session.counters),
                        Err(_) => Counters::add(&session.counters.unknown_datagrams, 1),
                    },
                    _ => Counters::add(&session.counters.unknown_datagrams, 1),
                }
            }
            Err(_) => {
                // If datagrams aren't available on this connection, stay parked
                // until the session ends rather than tearing it down.
                std::future::pending::<()>().await;
            }
        }
    }
}
