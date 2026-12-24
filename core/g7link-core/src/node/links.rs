// SPDX-License-Identifier: MPL-2.0
//! Live sessions, what a peer offers and what is said to all of them.

use std::{net::SocketAddr, sync::Arc};

use g7link_protocol::{DeviceId, Envelope, messages::types};

use super::{RECONNECT_TOGGLE, Shared, lock};
use crate::{
    events::{LinkState, NodeEvent},
    features,
    session::Session,
};

impl Shared {
    /// Every connected device's session.
    pub fn live_sessions(&self) -> Vec<Arc<Session>> {
        lock(&self.sessions).values().filter(|s| s.is_alive()).cloned().collect()
    }

    /// Whether this device reconnects to `peer` by itself (see [`Node::set_reconnect`]).
    pub(crate) fn reconnects(&self, peer: &DeviceId) -> bool {
        self.store.toggle(peer, RECONNECT_TOGGLE).ok().flatten().unwrap_or(true)
    }

    /// What is known of offline `peer` for judging why it is offline; `None`
    /// when it isn't paired or is connected. Reads the store.
    pub(crate) fn why_facts(&self, peer: &DeviceId) -> Option<crate::why::Facts> {
        if self.session(peer).is_some() {
            return None;
        }
        let record = self.store.get_peer(peer).ok().flatten()?;
        Some(crate::why::Facts {
            reconnects: self.reconnects(peer),
            away_mode: self.away_mode(),
            seen: lock(&self.lan_seen).get(peer).map(|(at, _)| *at),
            dial_failures: lock(&self.dial_failures).get(peer).copied().unwrap_or(0),
            addrs: record.last_addrs.iter().map(SocketAddr::ip).collect(),
        })
    }

    /// Tells `session`'s peer what this device knows of the gap before it.
    pub(super) async fn send_link_report(&self, session: &Session, gap: crate::why::Gap) {
        let cap = g7link_protocol::messages::link_why::CAPABILITY;
        if !self.we_offer(cap) || !self.peer_offers_cap(&session.peer, cap) {
            return;
        }
        if let Ok(env) = Envelope::new(types::LINK_REPORT, &crate::why::report_of(self, gap)) {
            let _ = session.send(env).await;
        }
    }

    /// Whether a device toggle (see [`features::DEVICE_TOGGLES`]) is on for
    /// `peer`; unknown toggles are off.
    /// Signs `message` with this device's key.
    pub(crate) fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.secret.sign(message).to_bytes()
    }

    /// `peer`'s capabilities as last stored, from memory; read from the
    /// store the first time.
    pub(crate) fn peer_caps(&self, peer: &DeviceId) -> Arc<std::collections::BTreeSet<String>> {
        if let Some(caps) = self.peer_caps.read().unwrap_or_else(|e| e.into_inner()).get(peer) {
            return caps.clone();
        }
        self.refresh_peer_caps(peer)
    }

    /// Whether paired `peer` offers `cap`, from memory.
    pub(crate) fn peer_offers_cap(&self, peer: &DeviceId, cap: &str) -> bool {
        self.peer_caps(peer).contains(cap)
    }

    /// Re-reads `peer`'s capabilities after they were stored, or after it was
    /// forgotten. Call it wherever capabilities are written.
    pub(crate) fn refresh_peer_caps(&self, peer: &DeviceId) -> Arc<std::collections::BTreeSet<String>> {
        let caps = self.store.get_peer(peer).ok().flatten().map(|p| Arc::new(p.caps));
        let mut cache = self.peer_caps.write().unwrap_or_else(|e| e.into_inner());
        match caps {
            Some(caps) => {
                cache.insert(*peer, caps.clone());
                caps
            }
            None => {
                cache.remove(peer);
                Arc::default()
            }
        }
    }

    /// Whether the test hook [`Node::debug_refuse_paths`] is on.
    pub(crate) fn debug_paths_refused(&self) -> bool {
        self.debug_refuse_paths.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether `toggle` is on for `peer`. Off when that can't be read: the
    /// default would bring back one the user turned off.
    pub fn toggle_on(&self, peer: &DeviceId, toggle: &str) -> bool {
        match self.store.toggle(peer, toggle) {
            Ok(set) => set.or_else(|| features::toggle_default(toggle)).unwrap_or(false),
            Err(error) => {
                tracing::warn!(%error, toggle, "can't read a toggle; taking it as off");
                false
            }
        }
    }

    /// The capabilities this device offers right now.
    pub fn local_capabilities(&self) -> Vec<String> {
        self.local.read().unwrap_or_else(|e| e.into_inner()).capabilities()
    }

    /// Whether this device offers `cap` right now (checked per message, so it
    /// doesn't build the list).
    pub fn we_offer(&self, cap: &str) -> bool {
        self.local.read().unwrap_or_else(|e| e.into_inner()).offers(cap)
    }

    pub fn session(&self, peer: &DeviceId) -> Option<Arc<Session>> {
        lock(&self.sessions).get(peer).filter(|s| s.is_alive()).cloned()
    }

    pub(super) fn set_link(&self, peer: DeviceId, link: LinkState) {
        let changed = lock(&self.links).insert(peer, link.clone()).as_ref() != Some(&link);
        if changed {
            self.emit(NodeEvent::LinkChanged { device: peer, link });
            self.route_refresh(&peer);
        }
    }

    pub fn link(&self, peer: &DeviceId, last_seen: Option<i64>) -> LinkState {
        lock(&self.links).get(peer).cloned().unwrap_or(LinkState::Offline { last_seen })
    }

    /// Publishes the session's current path and round-trip time, if it's
    /// still the peer's session (a replaced one has nothing to say).
    pub fn publish_online(&self, session: &Session) {
        let sessions = lock(&self.sessions);
        if sessions
            .get(&session.peer)
            .is_some_and(|current| std::ptr::eq(current.as_ref(), session) && current.is_alive())
        {
            self.set_link(session.peer, LinkState::Online { path: session.path(), rtt_ms: session.rtt_ms() });
        }
    }

    /// Whether `session`'s path is no longer the one its link was last
    /// published with (only while that link says it's online).
    pub(crate) fn path_moved(&self, session: &Session) -> bool {
        let published = match lock(&self.links).get(&session.peer) {
            Some(LinkState::Online { path, .. }) => *path,
            _ => return false,
        };
        published != session.path()
    }

    /// Sends a message to every connected device.
    /// Tells `session`'s peer of the newest builds this device heard of.
    pub(super) async fn send_update_hints(&self, session: &Session) {
        if !self.offers(&session.peer, g7link_protocol::messages::UPDATE_HINT).unwrap_or(false) {
            return;
        }
        let hints: Vec<(String, String)> = lock(&self.update_hints).clone().into_iter().collect();
        for (channel, version) in hints {
            let hint = g7link_protocol::messages::UpdateHint { channel, version };
            if let Ok(env) = Envelope::new(types::DEVICE_UPDATE, &hint) {
                let _ = session.send(env).await;
            }
        }
    }

    pub(super) async fn broadcast(&self, env: Envelope) {
        for session in self.live_sessions() {
            if let Err(e) = session.send(env.clone()).await {
                tracing::debug!(peer = %session.peer.short(), error = %e, "broadcast failed");
            }
        }
    }
}
