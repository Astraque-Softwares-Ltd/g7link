// SPDX-License-Identifier: MPL-2.0
//! Which addresses count as the local network or the tailnet.

use crate::events::ConnectionPath;

/// Returns true if `ip` is a local/private LAN or loopback address, or a
/// Tailscale tailnet address (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`).
/// Global internet addresses (public IPv4, `2000::/3`) are rejected.
///
/// Tailnet addresses count as local: Tailscale's WireGuard network is private
/// to the user's devices, and it's how a PC is reached from another network
/// without relays. Carrier CGNAT shares `100.64.0.0/10`, but a direct path
/// still needs the paired device's key, and relays stay off.
pub fn is_lan_ip(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_link_local()
                || v4.is_loopback()
                || is_tailnet_ip(std::net::IpAddr::V4(v4))
        }
        std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unicast_link_local() || v6.is_unique_local(),
    }
}

/// Returns true if `ip` reaches a peer on this network: a LAN address
/// (`is_lan_ip`), or one the peer announced over mDNS here (`announced`).
/// mDNS doesn't cross routers, so the second covers home networks numbered
/// outside the private ranges (#131).
pub(crate) fn is_lan_peer_ip(ip: std::net::IpAddr, announced: &[std::net::SocketAddr]) -> bool {
    let ip = ip.to_canonical();
    is_lan_ip(ip) || announced.iter().any(|a| a.ip().to_canonical() == ip)
}

/// Returns true if `ip` is in Tailscale's ranges: IPv4 `100.64.0.0/10` (the
/// shared address space it assigns from) or IPv6 `fd7a:115c:a1e0::/48`.
pub fn is_tailnet_ip(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (b & 0xC0) == 64
        }
        std::net::IpAddr::V6(v6) => {
            let seg = v6.segments();
            seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
        }
    }
}

/// A session's selected path (or its first, with none selected), as
/// [`path_of`] names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Picked {
    Relay,
    /// A direct path to `ip`; `usb` when it's the USB bridge's port.
    Ip {
        ip: std::net::IpAddr,
        usb: bool,
    },
    /// Anything else a transport may add.
    Other,
}

/// What a session's path is called, from its selected path and whether any
/// of its paths is the USB bridge's: the relay; USB; a direct path to a
/// tailnet address (`Tailscale`); any other direct path (`Lan`). Naming
/// only: which paths are allowed or dialed doesn't depend on it.
pub(super) fn path_of(selected: Option<Picked>, any_usb: bool) -> ConnectionPath {
    match selected {
        Some(Picked::Relay) => ConnectionPath::Relay,
        Some(Picked::Ip { usb: true, .. }) => ConnectionPath::Usb,
        _ if any_usb => ConnectionPath::Usb,
        Some(Picked::Ip { ip, .. }) if is_tailnet_ip(ip) => ConnectionPath::Tailscale,
        _ => ConnectionPath::Lan,
    }
}

/// Returns true if two IPv6 addresses share the same `/64` subnet prefix.
#[cfg(test)]
pub(crate) fn is_same_ipv6_subnet(a: std::net::Ipv6Addr, b: std::net::Ipv6Addr) -> bool {
    a.segments()[..4] == b.segments()[..4]
}
