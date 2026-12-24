// SPDX-License-Identifier: MPL-2.0
//! The connection through a USB cable.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use g7link_protocol::DeviceId;
use iroh::endpoint::Connection;
use tokio_util::sync::CancellationToken;

use super::lan_discovery::found_device;
use super::{DIAL_TIMEOUT, PendingUsbTunnel, Shared, lock};
use crate::{events::NodeEvent, pairing, session::CLOSE_NORMAL};

impl Shared {
    pub(crate) fn register_usb_bridge_port(&self, port: u16, peer: DeviceId) {
        lock(&self.usb_bridge_ports).insert(port, peer);
    }

    pub(crate) fn unregister_usb_bridge_port(&self, port: u16) {
        lock(&self.usb_bridge_ports).remove(&port);
        lock(&self.usb_pending).remove(&port);
    }

    pub(crate) fn cancel_pending_usb_port(&self, port: u16) {
        if let Some(pending) = lock(&self.usb_pending).remove(&port) {
            pending.cancel.cancel();
        }
    }

    pub(crate) fn is_usb_addr(&self, addr: &SocketAddr) -> bool {
        addr.ip().to_canonical().is_loopback() && lock(&self.usb_bridge_ports).contains_key(&addr.port())
    }

    pub(crate) fn is_usb_addr_for(&self, peer: &DeviceId, addr: &SocketAddr) -> bool {
        addr.ip().to_canonical().is_loopback() && lock(&self.usb_bridge_ports).get(&addr.port()) == Some(peer)
    }

    pub(crate) fn usb_peer_addr(&self, peer: &DeviceId) -> Option<SocketAddr> {
        lock(&self.usb_peers).get(peer).map(|(addr, _)| *addr)
    }

    pub(crate) fn usb_peer_or_pending_addr(&self, peer: &DeviceId) -> Option<(SocketAddr, bool)> {
        if let Some(addr) = self.usb_peer_addr(peer) {
            return Some((addr, false));
        }
        lock(&self.usb_pending).values().find(|p| &p.peer == peer).map(|p| (p.bridge_addr, true))
    }

    /// Whether `peer` is a PC this phone is plugged into: the PC dials through the cable.
    /// If this device dialed too (over Wi-Fi, say), the two connections would replace each
    /// other, and a Wi-Fi path that only works one way would keep breaking the USB one.
    pub(crate) fn usb_tunnel_inbound(&self, peer: &DeviceId) -> bool {
        lock(&self.usb_inbound).contains(peer) && self.usb_peer_addr(peer).is_some()
    }

    /// Whether `peer` is a phone this PC is plugged into: this device dialed the
    /// tunnel to a phone it found over ADB. The phone's end, a loopback port,
    /// is open to any app on the phone.
    pub(crate) fn usb_tunnel_dialed(&self, peer: &DeviceId) -> bool {
        self.usb_peer_addr(peer).is_some() && !lock(&self.usb_inbound).contains(peer)
    }

    pub(crate) fn is_usb_connection(&self, conn: &Connection) -> bool {
        let peer = crate::device_id(&conn.remote_id());
        if self.usb_peer_addr(&peer).is_some() {
            return true;
        }
        conn.paths().iter().any(|p| match p.remote_addr() {
            iroh::TransportAddr::Ip(addr) => self.is_usb_addr_for(&peer, addr),
            _ => false,
        })
    }

    /// Verifies that if `conn` uses a local USB bridge port, its QUIC TLS `DeviceId`
    /// matches the `UsbHello` recorded for that bridge port, promoting the pending
    /// USB tunnel only once authenticated.
    pub(crate) async fn verify_usb_connection(self: &Arc<Self>, conn: &Connection) -> bool {
        let peer = crate::device_id(&conn.remote_id());
        let has_pending_for_peer = || lock(&self.usb_pending).values().any(|p| p.peer == peer);
        let max_iters = if has_pending_for_peer() { 25 } else { 1 };
        for i in 0..max_iters {
            let mut matched_ports = Vec::new();
            for p in conn.paths().iter() {
                let iroh::TransportAddr::Ip(addr) = p.remote_addr() else { continue };
                if !addr.ip().to_canonical().is_loopback() {
                    continue;
                }
                let Some(expected) = lock(&self.usb_bridge_ports).get(&addr.port()).copied() else {
                    continue;
                };
                if expected != peer {
                    self.cancel_pending_usb_port(addr.port());
                    return false;
                }
                matched_ports.push(addr.port());
            }
            if !matched_ports.is_empty() {
                for port in matched_ports {
                    let pending = lock(&self.usb_pending).remove(&port);
                    if let Some(pending) = pending {
                        self.activate_usb_tunnel(pending);
                    }
                }
                return true;
            }
            if i + 1 < max_iters && has_pending_for_peer() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            } else {
                break;
            }
        }
        true
    }

    fn activate_usb_tunnel(self: &Arc<Self>, mut pending: PendingUsbTunnel) {
        let peer = pending.peer;
        let bridge_addr = pending.bridge_addr;
        let bridge_port = bridge_addr.port();
        if let Some(cb) = pending.on_verified.take() {
            cb();
        }
        if let Some((old_addr, old_cancel)) =
            lock(&self.usb_peers).insert(peer, (bridge_addr, pending.cancel))
            && old_addr != bridge_addr
        {
            old_cancel.cancel();
        }
        if pending.inbound {
            lock(&self.usb_inbound).insert(peer);
        } else {
            lock(&self.usb_inbound).remove(&peer);
            if pending.auto_pair {
                lock(&self.usb_manual_pair).remove(&peer);
            } else {
                lock(&self.usb_manual_pair).insert(peer);
            }
            if let Some((serial, adb_addr)) = pending.serial {
                lock(&self.usb_serials).insert(peer, (serial, adb_addr, bridge_port));
            }
        }
        self.note_discovered(peer, (!pending.name.is_empty()).then_some(pending.name));
        self.remember_addrs(&peer, &[bridge_addr]);
        if self.store.is_paired(&peer).unwrap_or(false) {
            self.start_supervisor(peer);
            self.wake_supervisor(&peer);
            if let Some(session) = self.session(&peer) {
                self.publish_online(&session);
            }
            self.refresh_capabilities(&peer);
        } else if !pending.inbound && pending.auto_pair {
            let s = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                if !s.store.is_paired(&peer).unwrap_or(false) {
                    let _ = pairing::start_usb_auto(&s, peer).await;
                }
            });
        }
    }

    /// This phone's pairing screen just opened: starts the code check with
    /// each unpaired PC it's plugged into. The PC tried when the cable went
    /// in, and the phone refused while its pairing screen was closed.
    pub(crate) fn pair_with_plugged_in_pcs(self: &Arc<Self>) {
        let pcs: Vec<DeviceId> = lock(&self.usb_inbound).iter().copied().collect();
        for pc in pcs {
            if self.usb_tunnel_inbound(&pc) && !self.store.is_paired(&pc).unwrap_or(false) {
                let s = self.clone();
                tokio::spawn(async move {
                    let _ = pairing::start_nearby(&s, pc).await;
                });
            }
        }
    }

    pub(crate) fn note_discovered(&self, peer: DeviceId, name: Option<String>) {
        if self.store.is_paired(&peer).unwrap_or(false) {
            return;
        }
        let device = found_device(peer, name.as_deref());
        let is_new = lock(&self.discovered).insert(peer, device.clone()).as_ref() != Some(&device);
        if is_new {
            self.emit(NodeEvent::Discovered(device));
        }
    }

    pub(crate) fn on_usb_tunnel_accepted(
        self: &Arc<Self>,
        peer: DeviceId,
        name: String,
        bridge_addr: SocketAddr,
        cancel: CancellationToken,
    ) {
        let port = bridge_addr.port();
        if let Some(old) = lock(&self.usb_pending).insert(
            port,
            PendingUsbTunnel {
                peer,
                name,
                bridge_addr,
                cancel: cancel.clone(),
                inbound: true,
                auto_pair: false,
                serial: None,
                on_verified: None,
            },
        ) {
            old.cancel.cancel();
        }
        let s = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = tokio::time::sleep(DIAL_TIMEOUT + Duration::from_secs(5)) => {
                    s.cancel_pending_usb_port(port);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn on_usb_tunnel_connected(
        self: &Arc<Self>,
        peer: DeviceId,
        name: String,
        bridge_addr: SocketAddr,
        cancel: CancellationToken,
        auto_pair: bool,
        serial: Option<(String, SocketAddr)>,
        on_verified: Option<Box<dyn FnOnce() + Send>>,
    ) {
        let port = bridge_addr.port();
        if let Some(old) = lock(&self.usb_pending).insert(
            port,
            PendingUsbTunnel {
                peer,
                name,
                bridge_addr,
                cancel,
                inbound: false,
                auto_pair,
                serial,
                on_verified,
            },
        ) {
            old.cancel.cancel();
        }
        let s = self.clone();
        tokio::spawn(async move {
            s.probe_usb_tunnel(peer, bridge_addr).await;
        });
    }

    pub(crate) async fn on_usb_tunnel_disconnected(&self, peer: DeviceId, bridge_addr: SocketAddr) {
        let bridge_port = bridge_addr.port();
        lock(&self.usb_pending).remove(&bridge_port);
        let removed = {
            let mut peers = lock(&self.usb_peers);
            if peers.get(&peer).is_some_and(|(addr, _)| *addr == bridge_addr) {
                peers.remove(&peer);
                lock(&self.usb_inbound).remove(&peer);
                lock(&self.usb_manual_pair).remove(&peer);
                let mut serials = lock(&self.usb_serials);
                if serials.get(&peer).is_some_and(|(_, _, port)| *port == bridge_port) {
                    serials.remove(&peer);
                    // The cable is out: a helper started over it has stopped with it.
                    if let Some(helper) = lock(&self.usb_helpers).remove(&peer) {
                        helper.abort();
                    }
                }
                true
            } else {
                false
            }
        };
        if !removed {
            return;
        }
        if !self.store.is_paired(&peer).unwrap_or(false) && !lock(&self.lan_seen).contains_key(&peer) {
            if lock(&self.discovered).remove(&peer).is_some() {
                self.emit(NodeEvent::DiscoveryExpired(peer));
            }
            return;
        }
        if let Ok(Some(record)) = self.store.get_peer(&peer) {
            self.remember_addrs(&peer, &self.known_addrs(&record));
        }
        self.endpoint.network_change().await;
        if let Some(session) = self.session(&peer) {
            if session.uses_usb_bridge_port(bridge_port) {
                session.close(CLOSE_NORMAL, b"usb disconnected");
            } else {
                self.publish_online(&session);
            }
        }
        self.wake_supervisor(&peer);
        self.refresh_capabilities(&peer);
    }

    pub(crate) fn retry_usb_auto_pair(self: &Arc<Self>) {
        let peers: Vec<DeviceId> = lock(&self.usb_peers).keys().copied().collect();
        let manual = lock(&self.usb_manual_pair).clone();
        for peer in peers.into_iter().filter(|p| !manual.contains(p)) {
            if !self.store.is_paired(&peer).unwrap_or(false) {
                let s = self.clone();
                tokio::spawn(async move {
                    let _ = pairing::start_usb_auto(&s, peer).await;
                });
            }
        }
    }
}
