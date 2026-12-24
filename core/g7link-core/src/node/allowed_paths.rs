// SPDX-License-Identifier: MPL-2.0
//! Which addresses and paths a connection may use, away from home or not.

use std::{net::SocketAddr, time::Duration};

use g7link_protocol::DeviceId;
use iroh::{endpoint::Connection, endpoint_info::EndpointInfo};

use super::{MAX_LAN_SIGHTINGS, MAX_SIGHTING_ADDRS, Shared, lock};
use crate::session::Session;

impl Shared {
    pub fn away_mode(&self) -> bool {
        self.away_mode.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn is_allowed_peer_ip(&self, peer: &DeviceId, ip: std::net::IpAddr) -> bool {
        self.away_mode() || self.is_lan_peer_ip(peer, ip)
    }

    /// Remembers that `peer` announced `addrs` on this LAN just now.
    pub(crate) fn remember_lan_sighting(&self, peer: DeviceId, mut addrs: Vec<SocketAddr>) {
        addrs.truncate(MAX_SIGHTING_ADDRS);
        let mut by_age: Vec<(std::time::Instant, DeviceId)> = {
            let seen = lock(&self.lan_seen);
            if seen.contains_key(&peer) || seen.len() < MAX_LAN_SIGHTINGS {
                Vec::new()
            } else {
                seen.iter().map(|(id, (at, _))| (*at, *id)).collect()
            }
        };
        // Full: the oldest sightings of devices not paired go (looked up without the lock held).
        by_age.sort_unstable();
        let excess = (by_age.len() + 1).saturating_sub(MAX_LAN_SIGHTINGS);
        let evicted: Vec<DeviceId> = by_age
            .into_iter()
            .map(|(_, id)| id)
            .filter(|id| !self.store.is_paired(id).unwrap_or(false))
            .take(excess)
            .collect();
        let mut seen = lock(&self.lan_seen);
        for id in &evicted {
            seen.remove(id);
        }
        seen.insert(peer, (std::time::Instant::now(), addrs));
    }

    /// Whether `ip` reaches `peer` on this network (`session::is_lan_peer_ip`),
    /// from the addresses `peer` last announced over mDNS here.
    pub(crate) fn is_lan_peer_ip(&self, peer: &DeviceId, ip: std::net::IpAddr) -> bool {
        crate::session::is_lan_ip(ip)
            || lock(&self.lan_seen)
                .get(peer)
                .is_some_and(|(_, announced)| crate::session::is_lan_peer_ip(ip, announced))
    }

    /// The heartbeat's path rule for a live session: a direct path this
    /// device allows, or, with Away mode off, any path to a peer that is this
    /// device's default gateway and was reached there on a LAN path in this
    /// session (the laptop on the phone's own hotspot: the phone's mobile
    /// address answers too, and QUIC may settle on it).
    pub(crate) fn session_path_allowed(&self, session: &Session) -> bool {
        let gateways = self.gateways.read().unwrap_or_else(|e| e.into_inner()).clone();
        if self.is_connection_allowed(&session.conn) {
            let paths = session.conn.paths();
            let lan_ips = paths.iter().filter_map(|p| match p.remote_addr() {
                iroh::TransportAddr::Ip(addr) if !p.is_relay() && crate::session::is_lan_ip(addr.ip()) => {
                    Some(addr.ip().to_canonical())
                }
                _ => None,
            });
            for ip in lan_ips {
                if gateways.contains(&ip) {
                    session.note_reached_at_gateway(ip);
                }
            }
            return true;
        }
        allowed_via_gateway(&gateways, session.reached_at_gateway())
    }

    /// Reads this device's default gateways again (after a network change).
    pub(crate) fn refresh_gateways(&self) {
        *self.gateways.write().unwrap_or_else(|e| e.into_inner()) = default_gateways();
    }

    pub(crate) fn is_connection_allowed(&self, conn: &Connection) -> bool {
        if self.away_mode() || self.is_usb_connection(conn) {
            return true;
        }
        // Any direct LAN (or USB) path will do: a connection often reports its
        // relay path first while the direct one comes up.
        let peer = crate::device_id(&conn.remote_id());
        conn.paths().iter().any(|p| {
            !p.is_relay()
                && match p.remote_addr() {
                    iroh::TransportAddr::Ip(addr) => {
                        if self.is_usb_addr(addr) {
                            self.is_usb_addr_for(&peer, addr)
                        } else {
                            self.is_allowed_peer_ip(&peer, addr.ip())
                        }
                    }
                    _ => false,
                }
        })
    }

    pub(crate) async fn wait_connection_allowed(&self, conn: &Connection) -> bool {
        if self.away_mode() || self.is_usb_connection(conn) {
            return true;
        }
        // Up to 200 ms for a direct path, not just for the first path of any kind.
        for _ in 0..20 {
            if self.is_connection_allowed(conn) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.is_connection_allowed(conn)
    }

    /// Our direct addresses, for pairing links. Waits briefly for the
    /// endpoint to learn them right after startup; if no non-loopback
    /// interface is up yet (e.g. right after a PC restart while Wi-Fi is still
    /// associating), falls back to `127.0.0.1:<port>` from the bound socket.
    pub async fn direct_addrs(&self) -> Vec<SocketAddr> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let addrs: Vec<SocketAddr> = self
                .endpoint
                .addr()
                .ip_addrs()
                .copied()
                .filter(|a| self.away_mode() || crate::session::is_lan_ip(a.ip()))
                .collect();
            if addrs.iter().any(|a| !a.ip().is_loopback()) || tokio::time::Instant::now() >= deadline {
                if !addrs.is_empty() {
                    return addrs;
                }
                return self
                    .bound_v4_port()
                    .map(|port| vec![SocketAddr::from(([127, 0, 0, 1], port))])
                    .unwrap_or_default();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Returns the wildcard IPv4 UDP port used by the USB bridge.
    pub(crate) fn bound_v4_port(&self) -> Option<u16> {
        self.endpoint
            .bound_sockets()
            .into_iter()
            .find(|addr| addr.is_ipv4() && addr.ip().is_unspecified() && addr.port() != 0)
            .map(|addr| addr.port())
    }

    /// Whether the dialer may be given `addr` for `peer`: the cable's
    /// address; else never a loopback one, and with Away mode off only this
    /// network's (`is_lan_peer_ip`: private, link-local, tailnet, or announced
    /// over mDNS here).
    pub(crate) fn dialable(&self, peer: &DeviceId, addr: &SocketAddr) -> bool {
        self.is_usb_addr_for(peer, addr) || self.ip_dialable(peer, addr.ip())
    }

    /// [`Shared::dialable`] for an address that isn't the cable's.
    pub(crate) fn ip_dialable(&self, peer: &DeviceId, ip: std::net::IpAddr) -> bool {
        !ip.to_canonical().is_loopback() && (self.away_mode() || self.is_lan_peer_ip(peer, ip))
    }

    /// Feeds known addresses of a peer into address lookup.
    pub fn remember_addrs(&self, peer: &DeviceId, addrs: &[SocketAddr]) {
        let allow_wan = self.away_mode();
        let mut all: Vec<SocketAddr> = addrs.iter().copied().filter(|a| self.dialable(peer, a)).collect();
        if let Some(usb_addr) = self.usb_peer_addr(peer)
            && !all.contains(&usb_addr)
        {
            all.push(usb_addr);
        }
        if all.is_empty() && allow_wan {
            return;
        }
        if let Ok(key) = crate::public_key(peer) {
            self.memory.add_endpoint_info(EndpointInfo::new(key).with_ip_addrs(all));
        }
    }

    /// Removes any cached non-LAN (cellular / public IPv6 / WAN) or stale loopback
    /// addresses for `peer` so `maintain` does not repeatedly dial a dead endpoint.
    pub(crate) fn purge_non_lan_addrs(&self, peer: &DeviceId) {
        if let Ok(Some(mut record)) = self.store.get_peer(peer) {
            let lan_only: Vec<SocketAddr> = record
                .last_addrs
                .iter()
                .copied()
                .filter(|a| !a.ip().to_canonical().is_loopback() && self.is_lan_peer_ip(peer, a.ip()))
                .collect();
            if lan_only.len() != record.last_addrs.len()
                && let Some(seen) = record.last_seen
            {
                let _ = self.store.record_seen(peer, seen, &lan_only);
            }
            record.last_addrs = lan_only;
            self.remember_addrs(peer, &self.known_addrs(&record));
        }
    }
}

/// Whether a peer reached on a LAN path at `reached_at`, which is (still)
/// one of this device's default `gateways`, counts as local at any address.
pub(super) fn allowed_via_gateway(
    gateways: &[std::net::IpAddr],
    reached_at: Option<std::net::IpAddr>,
) -> bool {
    reached_at.is_some_and(|ip| gateways.contains(&ip))
}

/// This device's default IPv4 gateways, from the kernel's route table.
#[cfg(target_os = "linux")]
pub(super) fn default_gateways() -> Vec<std::net::IpAddr> {
    let table = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    parse_default_gateways(&table)
}

/// Elsewhere the apps don't say yet (Android needs it through `Platform`).
#[cfg(not(target_os = "linux"))]
pub(super) fn default_gateways() -> Vec<std::net::IpAddr> {
    Vec::new()
}

/// The gateways of the default routes in `/proc/net/route`: hexadecimal,
/// in the host's byte order (little endian), destination `00000000`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) fn parse_default_gateways(table: &str) -> Vec<std::net::IpAddr> {
    let mut gateways = Vec::new();
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (Some(&dest), Some(&gateway)) = (fields.get(1), fields.get(2)) else { continue };
        if dest != "00000000" {
            continue;
        }
        let Ok(raw) = u32::from_str_radix(gateway, 16) else { continue };
        let ip = std::net::IpAddr::V4(std::net::Ipv4Addr::from(raw.to_le_bytes()));
        if raw != 0 && !gateways.contains(&ip) {
            gateways.push(ip);
        }
    }
    gateways
}
