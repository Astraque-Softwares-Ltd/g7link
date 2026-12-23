// SPDX-License-Identifier: MPL-2.0
//! The devices found on the network, and what an unproven announcement may
//! change.

use std::{collections::HashMap, time::Instant};

use g7link_protocol::DeviceId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Characters kept of a name a device gives itself, its model or its kind.
pub(super) const MAX_NAME: usize = 64;
/// A fingerprint is a SHA-256 in hex; the longest one looked at.
pub(super) const MAX_FINGERPRINT: usize = 128;

/// A LocalSend device discovered on the local network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSendPeer {
    pub id: DeviceId,
    pub alias: String,
    pub device_model: Option<String>,
    pub device_type: String,
    pub fingerprint: String,
    pub ip: String,
    pub port: u16,
    /// `"https"` or `"http"`.
    pub protocol: String,
}

impl LocalSendPeer {
    /// With its names short enough to show and keep; `None` when it has no
    /// name, or says a fingerprint no certificate has.
    pub(super) fn tidied(mut self) -> Option<Self> {
        if self.fingerprint.len() > MAX_FINGERPRINT {
            return None;
        }
        self.alias = short_name(&self.alias);
        self.device_model = self.device_model.map(|model| short_name(&model));
        self.device_type = short_name(&self.device_type);
        (!self.alias.is_empty()).then_some(self)
    }
}

/// A name another device gave itself, fit to show: no control characters, and
/// not too long.
pub(crate) fn short_name(said: &str) -> String {
    let shown: String = said.trim().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    shown.trim_end().to_owned()
}

/// The devices found on the network. Anyone on it can make up any number of
/// them, so the ones heard from longest ago make room.
#[derive(Debug, Default)]
pub(super) struct Peers(pub(super) HashMap<DeviceId, (LocalSendPeer, Instant)>);

impl Peers {
    pub(super) const MAX: usize = 128;
    pub(super) const MAX_PER_IP: usize = 8;

    pub(super) fn get(&self, id: &DeviceId) -> Option<&LocalSendPeer> {
        self.0.get(id).map(|(peer, _)| peer)
    }

    /// Whether that changed anything.
    pub(super) fn insert(&mut self, peer: LocalSendPeer) -> bool {
        let now = Instant::now();
        if let Some((known, heard)) = self.0.get_mut(&peer.id) {
            *heard = now;
            let changed = *known != peer;
            *known = peer;
            return changed;
        }
        let crowded = self.0.values().filter(|(p, _)| p.ip == peer.ip).count() >= Self::MAX_PER_IP;
        if crowded || self.0.len() >= Self::MAX {
            let oldest = self
                .0
                .iter()
                .filter(|(_, (p, _))| !crowded || p.ip == peer.ip)
                .min_by_key(|(_, (_, heard))| *heard)
                .map(|(id, _)| *id);
            if let Some(id) = oldest {
                self.0.remove(&id);
            }
        }
        self.0.insert(peer.id, (peer, now));
        true
    }
}

/// Derives a deterministic G7 Link [`DeviceId`] for a LocalSend peer from its
/// certificate fingerprint (or `ip:port` when encryption is off).
pub fn peer_device_id(fingerprint: &str, ip: &str, port: u16) -> DeviceId {
    let mut hasher = Sha256::new();
    hasher.update(b"g7link-localsend:v2:");
    let trimmed = fingerprint.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("random") {
        hasher.update(trimmed.as_bytes());
    } else {
        hasher.update(format!("{ip}:{port}").as_bytes());
    }
    let digest = hasher.finalize();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    DeviceId(bytes)
}

/// Whether `update` would move a peer known to speak HTTPS to plain HTTP. An
/// unauthenticated announce claiming its fingerprint mustn't do that.
pub(super) fn downgrades(known: Option<&LocalSendPeer>, update: &LocalSendPeer) -> bool {
    update.protocol == "http" && known.is_some_and(|known| known.protocol == "https")
}

/// Whether unverified `update` claims another address for a peer already
/// known, and if so puts it back to the known one: anyone on the network can
/// announce a known device's fingerprint with their own address. Only the
/// peer's certificate moves it ([`confirm_new_address`]).
pub(super) fn keep_known_address(known: Option<&LocalSendPeer>, update: &mut LocalSendPeer) -> bool {
    let Some(known) = known else { return false };
    if known.ip == update.ip && known.port == update.port {
        return false;
    }
    update.ip.clone_from(&known.ip);
    update.port = known.port;
    update.protocol.clone_from(&known.protocol);
    true
}
