// SPDX-License-Identifier: GPL-3.0-or-later
//! This PC's networks and adapters: Wi-Fi, cable, VPNs and Tailscale.

use std::collections::HashMap;
use std::fs;
use std::io::Result;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::process::Command;

/// `/sys/class/net/<name>/type` of a tunnel such as Tailscale's (`ARPHRD_NONE`).
const ARPHRD_NONE: &str = "65534";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    pub trusted: bool,
}

/// Tailscale's interface on this PC and its address on the tailnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tailnet {
    pub iface: String,
    pub addr: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Adapters {
    pub local_address: bool,
    pub vpn: bool,
    pub tailnet: Option<Tailnet>,
}

/// Parses `nmcli -t -f GENERAL.CONNECTION,GENERAL.ZONE device show` output into a
/// map from connection name to firewall zone.
pub fn parse_nmcli_device_zones(stdout: &str) -> HashMap<String, String> {
    let mut zones = HashMap::new();
    let mut current_conn: Option<String> = None;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(conn) = trimmed.strip_prefix("GENERAL.CONNECTION:") {
            let name = super::super::wifi::unescape_nmcli(conn.trim());
            if !name.is_empty() && name != "--" {
                current_conn = Some(name);
            } else {
                current_conn = None;
            }
        } else if let Some(zone) = trimmed.strip_prefix("GENERAL.ZONE:") {
            let zone_trimmed = zone.trim();
            if let Some(conn) = current_conn.take()
                && !zone_trimmed.is_empty()
                && zone_trimmed != "--"
            {
                zones.insert(conn, zone_trimmed.to_ascii_lowercase());
            }
        }
    }
    zones
}

/// Parses `nmcli -t -f DEVICE,NAME,TYPE,STATE connection show --active` output and combines it
/// with firewall zones from `device show`, marking `public` firewall zones as `trusted: false`.
pub fn parse_nmcli_active_networks(active_stdout: &str, zones: &HashMap<String, String>) -> Vec<Network> {
    let mut list = Vec::new();
    for line in active_stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Split from the right: `...:TYPE:STATE`, and from the left: `DEVICE:NAME`.
        let Some((rest, state)) = trimmed.rsplit_once(':') else {
            continue;
        };
        let Some((dev_and_name, kind)) = rest.rsplit_once(':') else {
            continue;
        };
        let Some((device, raw_name)) = dev_and_name.split_once(':') else {
            continue;
        };
        if state != "activated" && state != "activating" {
            continue;
        }
        if device == "lo"
            || kind == "loopback"
            || kind == "bridge"
            || kind == "tun"
            || kind == "wireguard"
            || super::super::wol::is_virtual_interface_name(device)
        {
            continue;
        }
        let name = super::super::wifi::unescape_nmcli(raw_name.trim());
        if name.is_empty() {
            continue;
        }
        let trusted =
            !zones.get(&name).is_some_and(|z| z.eq_ignore_ascii_case("public") || z.starts_with("public"));
        if !list.iter().any(|n: &Network| n.name == name) {
            list.push(Network { name, trusted });
        }
    }
    list
}

/// Whether an interface's name (lowercased) is a VPN's. Tailscale's isn't:
/// with a tailnet address it's how the phone gets here, without one it's off.
fn is_vpn_name(lower: &str) -> bool {
    ["tun", "tap", "wg", "nordlynx", "ppp", "zt"].iter().any(|prefix| lower.starts_with(prefix))
}

/// Whether the interface `name` is a tunnel such as Tailscale's, by its
/// kind in `/sys/class/net`.
fn is_tunnel(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return false;
    }
    fs::read_to_string(Path::new("/sys/class/net").join(name).join("type"))
        .is_ok_and(|kind| kind.trim() == ARPHRD_NONE)
}

/// An address of an interface that is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UpAddress {
    pub(super) iface: String,
    /// `None` for kinds other than IPv4 and IPv6.
    pub(super) addr: Option<IpAddr>,
    /// Of an IPv4 address.
    pub(super) netmask: Option<Ipv4Addr>,
}

/// The interfaces that are up (not loopback), one entry per address
/// `getifaddrs` lists.
pub(super) fn up_addresses() -> Vec<UpAddress> {
    let mut entries = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();

    // SAFETY: `getifaddrs` allocates and populates a linked list freed by `freeifaddrs`.
    if unsafe { libc::getifaddrs(&mut ifap) } == 0 && !ifap.is_null() {
        let mut cur = ifap;
        // SAFETY: iterating valid `ifaddrs` nodes before `freeifaddrs`; each
        // `ifa_addr` is cast to the `sockaddr` kind its family names.
        unsafe {
            while let Some(ifa) = cur.as_ref() {
                cur = ifa.ifa_next;
                if ifa.ifa_name.is_null() {
                    continue;
                }
                let flags = ifa.ifa_flags as i32;
                if (flags & libc::IFF_UP) == 0 || (flags & libc::IFF_LOOPBACK) != 0 {
                    continue;
                }
                let Ok(name) = std::ffi::CStr::from_ptr(ifa.ifa_name).to_str() else {
                    continue;
                };
                if name.eq_ignore_ascii_case("lo") {
                    continue;
                }
                let addr = if ifa.ifa_addr.is_null() {
                    None
                } else {
                    match i32::from((*ifa.ifa_addr).sa_family) {
                        libc::AF_INET => {
                            let sin_addr = (*ifa.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                            Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(sin_addr))))
                        }
                        libc::AF_INET6 => {
                            let octets = (*ifa.ifa_addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr;
                            Some(IpAddr::V6(Ipv6Addr::from(octets)))
                        }
                        _ => None,
                    }
                };
                let netmask =
                    (matches!(addr, Some(IpAddr::V4(_))) && !ifa.ifa_netmask.is_null()).then(|| {
                        let mask = (*ifa.ifa_netmask.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                        Ipv4Addr::from(u32::from_be(mask))
                    });
                entries.push(UpAddress { iface: name.to_owned(), addr, netmask });
            }
            libc::freeifaddrs(ifap);
        }
    }
    entries
}

/// What the interfaces that are up say about this PC's networks.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Interfaces {
    /// Interfaces with a usable IPv4 address (not VPNs, not Tailscale).
    pub(super) ipv4: Vec<String>,
    pub(super) vpn: bool,
    pub(super) tailnet: Option<Tailnet>,
}

/// Sorts `entries`, the interfaces that are up with their addresses.
/// Tailscale's interface is one up with a tailnet address, named `tailscale…`
/// or a tunnel; it isn't counted as a VPN, and its IPv4 address is preferred.
pub(super) fn sort_interfaces(
    entries: &[(String, Option<IpAddr>)],
    is_tunnel: impl Fn(&str) -> bool,
) -> Interfaces {
    let mut tailnet: Option<Tailnet> = None;
    let mut tailnet_ifaces: Vec<&str> = Vec::new();
    for (name, addr) in entries {
        let Some(addr) = *addr else { continue };
        if !g7link_core::is_tailnet_ip(addr)
            || !(name.to_ascii_lowercase().starts_with("tailscale") || is_tunnel(name))
        {
            continue;
        }
        if !tailnet_ifaces.contains(&name.as_str()) {
            tailnet_ifaces.push(name);
        }
        if tailnet.as_ref().is_none_or(|found| found.addr.is_ipv6() && addr.is_ipv4()) {
            tailnet = Some(Tailnet { iface: name.clone(), addr });
        }
    }

    let mut out = Interfaces { tailnet, ..Interfaces::default() };
    for (name, addr) in entries {
        if tailnet_ifaces.contains(&name.as_str()) {
            continue;
        }
        if is_vpn_name(&name.to_ascii_lowercase()) {
            out.vpn = true;
            continue;
        }
        if let Some(IpAddr::V4(ip)) = addr
            && !ip.is_loopback()
            && !ip.is_link_local()
            && !ip.is_unspecified()
            && !out.ipv4.contains(name)
        {
            out.ipv4.push(name.clone());
        }
    }
    out
}

pub(super) fn interfaces() -> Interfaces {
    let entries: Vec<_> = up_addresses().into_iter().map(|up| (up.iface, up.addr)).collect();
    sort_interfaces(&entries, is_tunnel)
}

/// Whether `/sys/class/net` lists a VPN interface that is up, given its
/// `(name, operstate)` pairs. Tailscale's interface (`tailnet`) isn't one.
pub(super) fn sys_net_has_vpn(
    ifaces: impl IntoIterator<Item = (String, String)>,
    tailnet: Option<&str>,
) -> bool {
    ifaces.into_iter().any(|(name, state)| {
        let name = name.to_ascii_lowercase();
        let state = state.trim().to_ascii_lowercase();
        (state == "up" || state == "unknown")
            && !tailnet.is_some_and(|t| t.eq_ignore_ascii_case(&name))
            && is_vpn_name(&name)
    })
}

pub fn networks() -> Result<Vec<Network>> {
    if let Ok(active_out) = Command::new("nmcli")
        .args(["-t", "-f", "DEVICE,NAME,TYPE,STATE", "connection", "show", "--active"])
        .output()
        && active_out.status.success()
    {
        let zones = Command::new("nmcli")
            .args(["-t", "-f", "GENERAL.CONNECTION,GENERAL.ZONE", "device", "show"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_nmcli_device_zones(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();
        let active_str = String::from_utf8_lossy(&active_out.stdout);
        let parsed = parse_nmcli_active_networks(&active_str, &zones);
        if !parsed.is_empty() {
            return Ok(parsed);
        }
    }

    let list = interfaces().ipv4.into_iter().map(|name| Network { name, trusted: true }).collect();
    Ok(list)
}

pub fn adapters() -> Adapters {
    let Interfaces { ipv4, mut vpn, tailnet } = interfaces();

    if !vpn && let Ok(entries) = fs::read_dir("/sys/class/net") {
        let ifaces = entries.flatten().map(|entry| {
            let state = fs::read_to_string(entry.path().join("operstate")).unwrap_or_default();
            (entry.file_name().to_string_lossy().into_owned(), state)
        });
        vpn = sys_net_has_vpn(ifaces, tailnet.as_ref().map(|t| t.iface.as_str()));
    }

    Adapters { local_address: !ipv4.is_empty(), vpn, tailnet }
}
