// SPDX-License-Identifier: MPL-2.0
//! The control stream: writing, reading and what the core does with a message.

use std::{
    sync::{Arc, Weak, atomic::Ordering},
    time::Instant,
};

use g7link_protocol::messages::*;
use g7link_protocol::{
    DeviceId, Envelope, ErrorCode, ProtocolError,
    lanes::{Lane, lane_of},
    read_frame, write_frame,
};
use iroh::endpoint::{RecvStream, SendStream};
use tokio::sync::mpsc;

use super::Session;
use crate::{
    Error, Result,
    dispatch::Responder,
    events::NodeEvent,
    lane::{CONTROL_PRIORITY, LARGE_FRAME},
    node::Shared,
    wire_stats::{self, LaneKind},
};

/// Decodes a frame's envelope, on a blocking thread when it's large.
pub(crate) async fn decode_frame(frame: Vec<u8>) -> std::result::Result<Envelope, ProtocolError> {
    if frame.len() < LARGE_FRAME {
        return Envelope::from_cbor(&frame);
    }
    tokio::task::spawn_blocking(move || Envelope::from_cbor(&frame))
        .await
        .map_err(|e| ProtocolError::BadMessage(e.to_string()))?
}

/// Writes the control outbox, in order. Waits on nothing but the stream.
pub(super) async fn control_writer(mut send: SendStream, mut outbox: mpsc::Receiver<Envelope>) {
    let _ = send.set_priority(CONTROL_PRIORITY);
    while let Some(env) = outbox.recv().await {
        if let Err(e) = write_frame(&mut send, &env.to_cbor()).await {
            tracing::debug!(error = %e, "control stream write failed");
            return;
        }
    }
    let _ = send.finish();
}

/// Reads control: answers go to the requests waiting for them, `ping` and
/// a few events are handled here, and everything that touches the store
/// goes to the core queue. Never waits on a platform call or the disk.
pub(super) async fn control_reader(session: Arc<Session>, mut recv: RecvStream, shared: Weak<Shared>) {
    session.wait_ready().await;
    loop {
        let frame = match read_frame(&mut recv).await {
            Ok(Some(frame)) => {
                session.touch_rx();
                frame
            }
            Ok(None) => return,
            Err(ProtocolError::FrameTooLarge(len)) => {
                tracing::warn!(peer = %session.peer.short(), len, "peer sent an oversized frame");
                session.close(ErrorCode::FrameTooLarge.close_code(), b"frame too large");
                return;
            }
            Err(e) => {
                tracing::debug!(peer = %session.peer.short(), error = %e, "control stream read failed");
                return;
            }
        };
        let env = match decode_frame(frame).await {
            Ok(env) => env,
            Err(e) => {
                tracing::warn!(peer = %session.peer.short(), error = %e, "dropping malformed message");
                continue;
            }
        };
        if env.re.is_some() {
            if let Some(id) = env.id {
                let refusal = Envelope::error(ErrorCode::BadMessage, "a request can't also be an answer");
                let _ = session.send_control(refusal.reply_to(Some(id))).await;
                continue;
            }
            if let Err(late) = session.complete(env) {
                wire_stats::late_reply(&session.counters, LaneKind::Control, &late.t);
            }
            continue;
        }
        let Some(shared) = shared.upgrade() else { return };
        on_control(&shared, &session, env).await;
    }
}

/// A control message that isn't an answer.
async fn on_control(shared: &Arc<Shared>, session: &Arc<Session>, env: Envelope) {
    let peer = session.peer;
    if lane_of(&env.t) != Some(Lane::Control) {
        wire_stats::wrong_lane(&session.counters, LaneKind::Control, &env.t);
        if env.id.is_some() {
            let reply = Envelope::error(ErrorCode::BadMessage, format!("{} doesn't go on control", env.t));
            let _ = session.send_control(reply.reply_to(env.id)).await;
        }
        return;
    }
    match env.t.as_str() {
        types::PING => match env.body::<Ping>() {
            Ok(ping) => {
                // Never waits: a pong held up behind a full outbox is a missed heartbeat.
                if let Ok(pong) = Envelope::new(types::PONG, &ping)
                    && session.outbox.try_send(pong.reply_to(env.id)).is_err()
                {
                    tracing::debug!(peer = %peer.short(), "the control outbox is full; no pong");
                }
            }
            Err(_) => tracing::debug!(peer = %peer.short(), "ignored a malformed ping"),
        },
        types::DEVICE_BATTERY => match env.body::<Battery>() {
            Ok(battery) => shared.emit(NodeEvent::Battery { device: peer, battery: battery.sanitized() }),
            Err(_) => tracing::debug!(peer = %peer.short(), "ignored a malformed device.battery"),
        },
        types::DEVICE_UPDATE => match env.body::<UpdateHint>().ok().and_then(UpdateHint::sanitized) {
            Some(hint) => shared.emit(NodeEvent::UpdateHint {
                device: peer,
                channel: hint.channel,
                version: hint.version,
            }),
            None => tracing::debug!(peer = %peer.short(), "ignored a malformed update hint"),
        },
        types::DEVICE_RING_STOPPED => match env.body::<RingStopped>() {
            Ok(stopped) => shared.clear_remote_ring(peer, Some(stopped.token)),
            Err(_) => tracing::debug!(peer = %peer.short(), "ignored a malformed device.ring_stopped"),
        },
        types::HELLO => tracing::debug!(peer = %peer.short(), "ignored a second hello"),
        types::PONG => {}
        _ => {
            // Store and platform work, in order, off this reader.
            let id = env.id;
            if let Err(e) = session.core.try_send(env) {
                tracing::warn!(peer = %peer.short(), "control work is backed up; refusing a message");
                if id.is_some() {
                    let busy = Envelope::error(ErrorCode::Busy, "too much at once");
                    let _ = session.send_control(busy.reply_to(id)).await;
                }
                drop(e);
            }
        }
    }
}

/// Runs the store and platform work of control messages, one at a time, in
/// the order they came.
pub(super) async fn core_queue(
    session: Arc<Session>,
    mut queue: mpsc::Receiver<Envelope>,
    shared: Weak<Shared>,
) {
    while let Some(env) = queue.recv().await {
        let Some(shared) = shared.upgrade() else { return };
        let rsp = Responder::control(&session, env.id);
        let started = Instant::now();
        if let Err(e) = on_core(&shared, &session, &env, &rsp).await {
            tracing::warn!(peer = %session.peer.short(), t = %env.t, error = %e, "failed to handle message");
            if !rsp.answered() {
                let _ = rsp.send(crate::dispatch::error_reply(&e)).await;
            }
        }
        wire_stats::handler("core", &env.t, LaneKind::Control, started.elapsed());
    }
}

async fn on_core(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<()> {
    let peer = session.peer;
    match env.t.as_str() {
        types::DEVICE_INFO => {
            let info = env.body::<DeviceInfo>()?.sanitized();
            let effective = store_blocking(shared, move |shared| update_info(shared, peer, info)).await?;
            shared.emit(NodeEvent::PeerInfoChanged { device: peer, info: effective });
        }
        types::HELLO_UPDATE => {
            let update: HelloUpdate = env.body()?;
            if let Some(info) = update.device.map(DeviceInfo::sanitized) {
                let effective = store_blocking(shared, move |shared| update_info(shared, peer, info)).await?;
                shared.emit(NodeEvent::PeerInfoChanged { device: peer, info: effective });
            }
            let caps = update.caps.map(crate::features::sanitize_capabilities);
            let power = update.power.map(PowerLevel::effective);
            let had_caps = caps.is_some();
            if caps.is_some() || power.is_some() {
                store_blocking(shared, move |shared| {
                    shared.store.update_capabilities(&peer, caps.as_ref(), power)?;
                    shared.refresh_peer_caps(&peer);
                    Ok(())
                })
                .await?;
            }
            if let Some(power) = power {
                shared.emit(NodeEvent::PeerPowerChanged { device: peer, power });
            }
            shared.refresh_capabilities(&peer);
            if had_caps {
                shared.send_toggles_state(session).await;
                crate::agents::peer_caps_changed(shared, &peer);
                crate::agents::refresh_catalogs(shared, Some(peer)).await;
            }
        }
        types::DEVICE_RING => {
            let ring: Ring = env.body()?;
            let alive = Arc::downgrade(session);
            shared.receive_ring(peer, move || alive.upgrade().is_some_and(|s| s.is_alive()), ring).await;
            rsp.ok().await?;
        }
        types::PAIR_REVOKE => {
            tracing::info!(peer = %peer.short(), "peer unpaired this device");
            // Forgetting the peer ends this session, and this task with it:
            // the cleanup runs on a task of its own.
            let shared = shared.clone();
            tokio::spawn(async move { shared.forget_peer(&peer).await })
                .await
                .map_err(|err| Error::Internal(err.to_string()))??;
        }
        types::DEVICE_REACH => match env.body::<DeviceReach>() {
            Ok(reach) if reach.is_valid() => {
                store_blocking(shared, move |shared| shared.store_reach(&peer, &reach)).await?;
            }
            _ => tracing::debug!(peer = %peer.short(), "ignored a malformed device.reach"),
        },
        // Only a build that offers `link.why` knows these two.
        types::LINK_REPORT if shared.we_offer(link_why::CAPABILITY) => {
            // The first one counts, whatever it holds: a peer gets one say per session.
            let first = !session.reported.swap(true, Ordering::Relaxed);
            match env.body::<LinkReport>() {
                Ok(report) if first && report.is_valid() => {
                    // What the other device says never ends the session.
                    let taken =
                        store_blocking(shared, move |shared| crate::why::take_report(shared, peer, &report))
                            .await;
                    if let Err(error) = taken {
                        tracing::debug!(peer = %peer.short(), %error, "couldn't take a link.report");
                    }
                }
                _ => tracing::debug!(peer = %peer.short(), first, "ignored a link.report"),
            }
        }
        types::LINK_BYE if shared.we_offer(link_why::CAPABILITY) => {
            if env.body::<LinkBye>().is_ok_and(|bye| bye.why == link_why::BYE_SLEEP) {
                *session.bye.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            }
            rsp.ok().await?;
        }
        types::BLE_KEY => match env.body::<BleKey>() {
            Ok(body) => {
                store_blocking(shared, move |shared| shared.ble_key_from_peer(peer, body)).await?;
            }
            Err(_) => tracing::debug!(peer = %peer.short(), "ignored a malformed ble.key"),
        },
        types::BLE_USE => {
            let (shared, env) = (shared.clone(), env.clone());
            let reply = tokio::task::spawn_blocking(move || shared.ble_use_reply(peer, &env))
                .await
                .map_err(|e| Error::Internal(e.to_string()))?;
            rsp.send(reply).await?;
        }
        other => {
            rsp.error(ErrorCode::Unsupported, format!("unknown message type {other}")).await?;
        }
    }
    Ok(())
}

/// Runs store work on a blocking thread: a busy database or a slow disk then
/// holds up that thread, not one of the runtime's workers (two on Android),
/// which every session's heartbeat needs.
pub(crate) async fn store_blocking<T: Send + 'static>(
    shared: &Arc<Shared>,
    work: impl FnOnce(&Shared) -> Result<T> + Send + 'static,
) -> Result<T> {
    let shared = shared.clone();
    tokio::task::spawn_blocking(move || work(&shared)).await.map_err(|e| Error::Internal(e.to_string()))?
}

/// Stores what `peer` says about itself; what the apps show (the stored info).
fn update_info(shared: &Shared, peer: DeviceId, info: DeviceInfo) -> Result<DeviceInfo> {
    shared.store.update_info(&peer, &info)?;
    Ok(shared.store.get_peer(&peer).ok().flatten().map(|p| p.info).unwrap_or(info))
}
