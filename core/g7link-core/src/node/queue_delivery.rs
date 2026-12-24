// SPDX-License-Identifier: MPL-2.0
//! Delivering the outgoing send queue to a device once it is online.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{ClipSet, types},
};
use tokio_util::sync::CancellationToken;

use super::{Shared, lock};
use crate::{
    Error, Result,
    events::NodeEvent,
    session::{REQUEST_TIMEOUT, Session},
    transfer,
};

struct ActivePeerQueueGuard {
    weak: Weak<Shared>,
    peer: DeviceId,
}

impl Drop for ActivePeerQueueGuard {
    fn drop(&mut self) {
        if let Some(shared) = self.weak.upgrade() {
            lock(&shared.queue_active_peers).remove(&self.peer);
            if shared.session(&self.peer).is_some()
                && shared.store.has_active_queue_for_peer(&self.peer).unwrap_or(false)
            {
                shared.queue_notify.notify_waiters();
            }
        }
    }
}

pub(super) fn run_queue_coordinator(weak: Weak<Shared>, cancel: CancellationToken) {
    tokio::spawn(async move {
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let Some(shared) = weak.upgrade() else { return };
            shared.queue_coordinator_ticks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let notify = shared.queue_notify.clone();
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            let now_ms = crate::now_unix_ms();
            if shared.store.expire_stale_queue_items(now_ms).unwrap_or(0) > 0 {
                shared.emit(NodeEvent::QueueChanged);
            }
            if let Ok(peers) = shared.store.peers_with_waiting_queue() {
                for peer in peers {
                    if shared.session(&peer).is_some() {
                        let should_spawn = lock(&shared.queue_active_peers).insert(peer);
                        if should_spawn {
                            let peer_weak = weak.clone();
                            let peer_cancel = cancel.child_token();
                            tokio::spawn(async move {
                                run_peer_queue(peer_weak, peer, peer_cancel).await;
                            });
                        }
                    }
                }
            }
            let online_peers: Vec<DeviceId> = shared.live_sessions().into_iter().map(|s| s.peer).collect();
            let sleep_dur = match shared.store.next_queue_wake_ms(&online_peers).ok().flatten() {
                Some(wake_ms) if wake_ms <= now_ms => Some(Duration::from_millis(50)),
                Some(wake_ms) => Some(Duration::from_millis((wake_ms - now_ms) as u64)),
                None => None,
            };
            drop(shared);
            let sleep_fut = async move {
                match sleep_dur {
                    Some(d) => tokio::time::sleep(d).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = &mut notified => {}
                _ = sleep_fut => {}
            }
        }
    });
}

async fn run_peer_queue(weak: Weak<Shared>, peer: DeviceId, cancel: CancellationToken) {
    let _guard = ActivePeerQueueGuard { weak: weak.clone(), peer };
    loop {
        if cancel.is_cancelled() {
            return;
        }
        let Some(shared) = weak.upgrade() else { return };
        let notify = shared.queue_notify.clone();
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let now_ms = crate::now_unix_ms();
        if shared.store.expire_stale_queue_items(now_ms).unwrap_or(0) > 0 {
            shared.emit(NodeEvent::QueueChanged);
        }

        let Some(session) = shared.session(&peer) else {
            let _ = shared.store.clear_send_queue_retry_delays(&peer);
            return;
        };

        let head = match shared.store.head_waiting_item_for_peer(&peer) {
            Ok(Some(h)) => h,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(peer = %peer.short(), error = %e, "failed to query send queue head");
                return;
            }
        };

        let (item, payload, blob, next_retry_ms) = head;
        if next_retry_ms > now_ms {
            let wait_ms = (next_retry_ms - now_ms).min(15_000) as u64;
            let session_cancel = session.cancel.clone();
            drop(session);
            drop(shared);
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = session_cancel.cancelled() => continue,
                _ = &mut notified => continue,
                _ = tokio::time::sleep(Duration::from_millis(wait_ms)) => continue,
            }
        }

        match payload {
            crate::QueuePayload::Files { .. }
            | crate::QueuePayload::Folder { .. }
            | crate::QueuePayload::HandoffDocument { .. }
            | crate::QueuePayload::Recording { .. } => {
                drop(session);
                transfer::deliver_queued_files(&shared, &item, &payload).await;
            }
            _ => {
                deliver_queued_rpc(&shared, &session, &item, &payload, blob).await;
            }
        }
    }
}

async fn deliver_queued_rpc(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    item: &crate::QueueItem,
    payload: &crate::QueuePayload,
    blob: Option<Vec<u8>>,
) {
    let peer = item.peer;
    // Gone or no longer waiting (cleared, say): it must not go out now.
    if !matches!(shared.store.mark_queue_sending(&item.id), Ok(true)) {
        return;
    }
    shared.emit(NodeEvent::QueueChanged);

    let outcome: Result<()> = match payload {
        crate::QueuePayload::Clipboard { text, html, rtf } => {
            if !shared.toggle_on(&peer, crate::clipboard::TOGGLE) {
                Err(Error::Denied)
            } else {
                match Envelope::new(
                    types::CLIP_SET,
                    &ClipSet { text: text.clone(), html: html.clone(), rtf: rtf.clone(), sensitive: false },
                ) {
                    Ok(env) => match session.request(env, REQUEST_TIMEOUT).await {
                        Ok(reply) => match reply.expect(types::OK) {
                            Ok(()) => {
                                let peer_name = shared.peer_name(&peer);
                                // Cleared while it was on its way: don't bring it back.
                                let recorded = if shared.store.has_queue_item(&item.id) {
                                    shared.clipboard_history.record_text_with_id(text, &peer_name, false)
                                } else {
                                    None
                                };
                                if let Some((clip_id, evicted)) = recorded {
                                    shared.record_timeline_clip(
                                        peer, &peer_name, false, "text", clip_id, evicted,
                                    );
                                    shared.emit(NodeEvent::ClipboardHistoryChanged);
                                }
                                Ok(())
                            }
                            Err(e) => Err(e.into()),
                        },
                        Err(e) => Err(e),
                    },
                    Err(e) => Err(e.into()),
                }
            }
        }
        crate::QueuePayload::ClipboardImage { mime, .. } => match blob {
            Some(bytes) if !bytes.is_empty() => {
                crate::clipboard::send_image(shared, session, mime.clone(), bytes).await
            }
            _ => Err(Error::Internal("Queued clipboard image payload is missing".into())),
        },
        crate::QueuePayload::Link { url, title, user_shared } => {
            crate::actions::open_link_on_session(shared, session, url.clone(), title.clone(), *user_shared)
                .await
        }
        crate::QueuePayload::TaskNotify { task } => {
            crate::actions::task_notify_on_session(shared, session, task).await
        }
        crate::QueuePayload::CameraRequest { request_id, mode } => {
            crate::continuity_camera::request_on_session(shared, session, request_id.clone(), *mode).await
        }
        crate::QueuePayload::Files { .. }
        | crate::QueuePayload::Folder { .. }
        | crate::QueuePayload::HandoffDocument { .. }
        | crate::QueuePayload::Recording { .. } => {
            // File payloads go through the transfer path; reaching here is a bug, and the
            // item must fail rather than be reported as delivered.
            Err(Error::Internal("file payload routed to the message path".into()))
        }
    };

    match outcome {
        Ok(()) => {
            let _ = shared.store.complete_queue_item(&item.id);
            transfer::cleanup_staging_id(shared, &item.id);
            shared.emit(NodeEvent::QueueChanged);
        }
        Err(e) if !crate::actions::is_transient_send_error(&e) => {
            let _ = shared.store.mark_queue_failed(&item.id, &e.to_string());
            shared.emit(NodeEvent::QueueChanged);
        }
        Err(e) => {
            let peer_disconnected = !session.is_alive() || shared.session(&peer).is_none();
            if peer_disconnected {
                let _ = shared.store.mark_queue_retry_or_wait(&item.id, 0, 0, Some(&e.to_string()));
                let _ = shared.store.clear_send_queue_retry_delays(&peer);
                shared.emit(NodeEvent::QueueChanged);
            } else {
                const RETRY_BACKOFF_MS: [i64; 5] = [1_000, 2_000, 4_000, 8_000, 15_000];
                let attempts = item.attempts.saturating_add(1);
                if (attempts as usize) > RETRY_BACKOFF_MS.len() {
                    let _ = shared.store.mark_queue_failed(&item.id, &e.to_string());
                    shared.emit(NodeEvent::QueueChanged);
                } else {
                    let delay_ms = RETRY_BACKOFF_MS[(attempts as usize) - 1];
                    let next_retry = crate::now_unix_ms().saturating_add(delay_ms);
                    let _ = shared.store.mark_queue_retry_or_wait(
                        &item.id,
                        attempts,
                        next_retry,
                        Some(&e.to_string()),
                    );
                    shared.emit(NodeEvent::QueueChanged);
                }
            }
        }
    }
}
