// SPDX-License-Identifier: MPL-2.0
//! A session starting and ending.

use std::{net::SocketAddr, sync::Arc};

use g7link_protocol::{DeviceId, Envelope, ErrorCode, messages::types};
use iroh::endpoint::{Connection, VarInt};

use super::{Shared, lock};
use crate::{
    events::{ConnectionPath, LinkState, NodeEvent},
    features,
    session::{CLOSE_DUPLICATE, CLOSE_NORMAL, Session},
};

impl Shared {
    /// Registers an established session, resolving duplicates: if both
    /// devices dialed at once, the connection opened by the device with the
    /// lower ID wins on both sides.
    pub(super) fn register_session(
        self: &Arc<Self>,
        conn: Connection,
        dialer: DeviceId,
        streams: (iroh::endpoint::SendStream, iroh::endpoint::RecvStream),
        remote: g7link_protocol::messages::Hello,
    ) -> Option<Arc<Session>> {
        let peer = crate::device_id(&conn.remote_id());
        if conn.close_reason().is_some() {
            return None;
        }
        if !self.is_connection_allowed(&conn) {
            tracing::debug!(peer = %peer.short(), "refusing session on non-LAN path while away_mode is off");
            conn.close(VarInt::from_u32(CLOSE_NORMAL), b"away mode disabled");
            return None;
        }
        // Unpaired while the handshake ran (both sides check before it).
        if !self.store.is_paired(&peer).unwrap_or(false) {
            tracing::debug!(peer = %peer.short(), "refusing session: no longer paired");
            conn.close(VarInt::from_u32(ErrorCode::Unpaired.close_code()), b"unpaired");
            return None;
        }
        // Either side may have dialed: while the user has reconnecting off,
        // this device stays disconnected from that one.
        if !self.reconnects(&peer) {
            tracing::debug!(peer = %peer.short(), "refusing session: reconnecting is off for this device");
            conn.close(VarInt::from_u32(CLOSE_NORMAL), b"reconnect off");
            return None;
        }
        let is_usb = self.is_usb_connection(&conn);
        let mut sessions = lock(&self.sessions);
        if let Some(existing) = sessions.get(&peer).filter(|s| s.is_alive()) {
            let keep_existing = if is_usb && existing.path() != ConnectionPath::Usb {
                false
            } else if !is_usb && existing.path() == ConnectionPath::Usb {
                true
            } else {
                existing.dialer != dialer && existing.dialer < dialer
            };
            if keep_existing {
                drop(sessions);
                conn.close(VarInt::from_u32(CLOSE_DUPLICATE), b"duplicate");
                return None;
            }
            existing.close(CLOSE_DUPLICATE, b"duplicate");
        }

        let localsend = remote.localsend_fingerprint().map(str::to_ascii_lowercase);
        let localsend_changed = {
            let mut known = lock(&self.paired_localsend);
            match &localsend {
                Some(f) => known.insert(peer, f.clone()).as_ref() != Some(f),
                None => known.remove(&peer).is_some(),
            }
        };
        if localsend_changed {
            self.emit(NodeEvent::LocalSendChanged);
        }
        let remote_device = remote.device.sanitized();
        if let Err(e) = self.store.update_info(&peer, &remote_device) {
            tracing::warn!(error = %e, "failed to update peer info");
        }
        // What the apps show is what's stored, so the event carries that.
        let stored = self.store.get_peer(&peer).ok().flatten();
        // When the session before this one began (`record_seen` below moves it).
        let seen_before = stored.as_ref().and_then(|p| p.last_seen);
        let effective_device = stored.map(|p| p.info);
        let caps = features::sanitize_capabilities(remote.caps);
        if let Err(e) = self.store.update_capabilities(&peer, Some(&caps), Some(remote.power.effective())) {
            tracing::warn!(error = %e, "failed to update peer capabilities");
        }
        self.refresh_peer_caps(&peer);

        let weak = Arc::downgrade(self);
        let session = Session::spawn(self, conn, dialer, streams, move |ended| {
            if let Some(shared) = weak.upgrade() {
                shared.on_session_end(&ended);
            }
        });
        sessions.insert(peer, session.clone());
        drop(sessions);
        lock(&self.dial_failures).remove(&peer);

        tracing::info!(peer = %peer.short(), path = ?session.path(), "connected");
        let allow_wan = self.away_mode();
        let addrs: Vec<SocketAddr> = session
            .remote_ip_addrs()
            .into_iter()
            .filter(|a| {
                !a.ip().to_canonical().is_loopback() && (allow_wan || self.is_lan_peer_ip(&peer, a.ip()))
            })
            .collect();
        let persisted_addrs = if addrs.is_empty() {
            self.store
                .get_peer(&peer)
                .ok()
                .flatten()
                .map(|r| {
                    r.last_addrs
                        .into_iter()
                        .filter(|a| {
                            !a.ip().to_canonical().is_loopback()
                                && (allow_wan || self.is_lan_peer_ip(&peer, a.ip()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            addrs
        };
        if let Err(e) = self.store.record_seen(&peer, crate::now_unix(), &persisted_addrs) {
            tracing::warn!(error = %e, "failed to record peer addresses");
        }
        self.remember_addrs(&peer, &persisted_addrs);
        if let Some(info) = effective_device {
            self.emit(NodeEvent::PeerInfoChanged { device: peer, info });
        }
        self.emit(NodeEvent::PeerPowerChanged { device: peer, power: remote.power.effective() });
        self.refresh_capabilities(&peer);
        self.publish_online(&session);
        // Under the lock `on_session_end` takes, so "up" never lands after
        // the "down" of this very session. Before anything the peer sends
        // is handled: its report is about the drop this closes.
        let gap = {
            let sessions = lock(&self.sessions);
            sessions
                .get(&peer)
                .is_some_and(|current| Arc::ptr_eq(current, &session) && current.is_alive())
                .then(|| crate::why::session_up(self, peer, seen_before))
        };
        // The apps hear the device is online before anything it sends.
        session.mark_ready();
        self.queue_notify.notify_waiters();

        // Bring the peer up to date with state it may have missed.
        let battery = self.local.read().unwrap_or_else(|e| e.into_inner()).battery.clone();
        let shared = self.clone();
        let s = session.clone();
        tokio::spawn(async move {
            if let Some(gap) = gap {
                shared.send_link_report(&s, gap).await;
            }
            if let Some(battery) = battery
                && let Ok(env) = Envelope::new(types::DEVICE_BATTERY, &battery)
            {
                let _ = s.send(env).await;
            }
            shared.send_media_state(&s).await;
            shared.send_bt_media_state(&s).await;
            shared.send_ble_key(&s).await;
            shared.send_held_notifications(&s).await;
            shared.send_notification_snapshot(&s).await;
            shared.send_call_state(&s).await;
            shared.send_toggles_state(&s).await;
            crate::actions::send_wake_info(&shared, &s).await;
            shared.send_reach(&s).await;
            crate::actions::send_active_tasks(&shared, &s).await;
            shared.send_deck(&s).await;
            crate::agents::send_catalog(&shared, &s).await;
            shared.send_update_hints(&s).await;
        });
        Some(session)
    }

    fn on_session_end(self: &Arc<Self>, ended: &Arc<Session>) {
        let paired = self.store.is_paired(&ended.peer).unwrap_or(false);
        let mut sessions = lock(&self.sessions);
        let current = sessions.get(&ended.peer).is_some_and(|current| Arc::ptr_eq(current, ended));
        if current {
            sessions.remove(&ended.peer);
            self.clear_remote_ring(ended.peer, None);
            lock(&self.pc_mirror_sessions).remove(&ended.peer);
            lock(&self.watch_offers).remove(&ended.peer);
            lock(&self.storage).remove_peer(&ended.peer);
            self.toggles.remove_peer(&ended.peer);
            self.deck.remove_peer(&ended.peer);
            if self.agents.session_ended(&ended.peer) {
                crate::agents::unwatch_on_platform(self, ended.peer);
            }
            if paired {
                // Why, as QUIC tells it: timed out, closed by the other side...
                let reason = ended.conn.close_reason().map(|r| r.to_string()).unwrap_or_default();
                tracing::info!(peer = %ended.peer.short(), %reason, "disconnected");
                // Still under the lock: a new session for the peer can't
                // register (and say it's online) until this is said, so a
                // stale "offline" never lands after a fresh "online".
                self.set_link(ended.peer, LinkState::Offline { last_seen: Some(crate::now_unix()) });
                // Under the lock too, for the same reason.
                crate::why::session_ended(self, ended);
            }
            drop(sessions);
            self.stop_showing_all(&ended.peer);
            self.sound_sources.session_ended(&ended.peer);
            self.stop_webcam(&ended.peer);
            self.stop_mic(&ended.peer);
            let outgoing = self.take_outgoing_mirror_sessions(&ended.peer);
            if !outgoing.is_empty() {
                let peer = ended.peer;
                let platform = self.platform.clone();
                tokio::task::spawn_blocking(move || {
                    for session_id in outgoing {
                        platform.mirror_stop_requested(&peer, session_id);
                    }
                });
            }
            let _ = self.store.clear_send_queue_retry_delays(&ended.peer);
            self.queue_notify.notify_waiters();
        }
    }
}
