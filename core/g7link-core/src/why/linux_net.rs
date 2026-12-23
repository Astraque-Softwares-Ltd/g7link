// SPDX-License-Identifier: MPL-2.0
//! What Linux says about this PC's own network: which networks it is on, and
//! whether packets to a peer's address on one of them leave on it. Read from
//! the kernel alone: no root, no network manager, nothing sent on the network.

use std::{fs, io, io::Read, net::Ipv4Addr, path::Path, time::Duration};

use netdev::interface::types::InterfaceType;
use netlink_packet_core::{NLM_F_REQUEST, NetlinkMessage, NetlinkPayload};
use netlink_packet_route::{
    AddressFamily, RouteNetlinkMessage,
    route::{RouteAddress, RouteAttribute, RouteMessage, RouteType},
};
use netlink_sys::{Socket, SocketAddr, protocols::NETLINK_ROUTE};

use super::{LocalNet, NetKind};
use crate::is_tailnet_ip;

/// Peer addresses looked at, and subnets reported, at most.
const MAX_ADDRS: usize = 16;
/// `/proc/net/route` has 128 bytes a route; a longer one isn't judged.
const MAX_TABLE_BYTES: u64 = 256 * 1024;
/// The kernel's answer about one route is about a hundred bytes.
const MAX_REPLY_BYTES: usize = 8 * 1024;
/// Entries read of one interface's folder in `/sys`.
const MAX_SYS_ENTRIES: usize = 256;
/// A missing route is only reported when it's still missing this much later:
/// a network being joined has its address a moment before its route.
const CONFIRM_AFTER: Duration = Duration::from_millis(200);

/// Whether packets to the peer's last LAN address leave on its own network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteCheck {
    NotChecked,
    Direct,
    Missing { wifi: bool },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NetFacts {
    /// [`NetKind::Other`] with no subnets when a network is there that is
    /// neither Wi-Fi nor wired, or when the system couldn't be read.
    pub net: LocalNet,
    pub route: RouteCheck,
}

/// Blocking. `peer_v4`: the peer's last LAN addresses, at most 16 used.
pub(crate) fn gather(peer_v4: &[Ipv4Addr]) -> NetFacts {
    confirmed(|| look(peer_v4), CONFIRM_AFTER)
}

/// What `look` finds, looked at again `after` a moment if a route is missing.
fn confirmed(look: impl Fn() -> NetFacts, after: Duration) -> NetFacts {
    let facts = look();
    if !matches!(facts.route, RouteCheck::Missing { .. }) {
        return facts;
    }
    std::thread::sleep(after);
    look()
}

fn look(peer_v4: &[Ipv4Addr]) -> NetFacts {
    let ifaces = interfaces(Path::new("/sys"));
    let table = main_table();
    assess(&ifaces, table.as_deref(), peer_v4, ask_kernel)
}

/// What an interface is, as far as `/sys` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Loopback,
    Wifi,
    Wired,
    /// A mobile broadband modem.
    Mobile,
    /// With no card behind it: a VPN's, Docker's.
    Virtual,
    Unknown,
}

#[derive(Debug, Clone)]
struct Iface {
    index: u32,
    name: String,
    link: Link,
    /// Up, and with a link: a cable that's plugged in, a Wi-Fi that's joined.
    ready: bool,
    v4: Vec<(Ipv4Addr, u8)>,
    /// Has an IPv6 address that isn't link-local.
    v6: bool,
    /// Has an address in Tailscale's ranges.
    tailnet: bool,
}

impl Iface {
    /// Its IPv4 networks, but for link-local ones.
    fn nets(&self) -> impl Iterator<Item = (Ipv4Addr, u8)> {
        self.v4.iter().copied().filter(|(addr, prefix)| !addr.is_link_local() && *prefix > 0)
    }

    fn holds(&self, ip: Ipv4Addr) -> bool {
        self.nets().any(|net| in_subnet(net, ip))
    }

    fn is_lan(&self) -> bool {
        matches!(self.link, Link::Wifi | Link::Wired)
    }
}

/// A route in the kernel's main table.
#[derive(Debug, PartialEq, Eq)]
struct MainRoute {
    iface: String,
    dest: u32,
    mask: u32,
    /// Straight to the destination, through no router.
    on_link: bool,
}

/// What the kernel does with packets to an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RouteAnswer {
    Out {
        oif: u32,
        gateway: bool,
    },
    NoRoute,
    /// No answer, or one that says neither.
    Unclear,
}

fn assess(
    ifaces: &[Iface],
    table: Option<&[MainRoute]>,
    peer_v4: &[Ipv4Addr],
    ask: impl FnOnce(Ipv4Addr) -> RouteAnswer,
) -> NetFacts {
    let route = match peer_on_lan(ifaces, peer_v4) {
        Some(peer) => judge_route(ask(peer), peer, ifaces, table),
        None => RouteCheck::NotChecked,
    };
    NetFacts { net: local_net(ifaces, table), route }
}

/// The interfaces that put this PC on a network of its own.
fn qualifying(ifaces: &[Iface]) -> impl Iterator<Item = &Iface> {
    ifaces.iter().filter(|iface| {
        iface.ready
            && matches!(iface.link, Link::Wifi | Link::Wired | Link::Mobile)
            && (iface.v6 || iface.nets().next().is_some())
    })
}

fn local_net(ifaces: &[Iface], table: Option<&[MainRoute]>) -> LocalNet {
    let has = |link: Link| qualifying(ifaces).any(|iface| iface.link == link);
    let kind = if has(Link::Wifi) {
        NetKind::Wifi
    } else if has(Link::Wired) {
        NetKind::Wired
    } else if has(Link::Mobile) || !surely_offline(ifaces, table) {
        NetKind::Other
    } else {
        NetKind::None
    };
    LocalNet {
        kind,
        subnets: qualifying(ifaces)
            .filter(|iface| iface.is_lan())
            .flat_map(Iface::nets)
            .take(MAX_ADDRS)
            .collect(),
        tailnet: ifaces.iter().any(|iface| iface.ready && iface.link == Link::Virtual && iface.tailnet),
        allowed: true,
    }
}

/// With no card on a network: whether everything was read, and no default
/// route leaves another way (dial-up, a container's only interface).
fn surely_offline(ifaces: &[Iface], table: Option<&[MainRoute]>) -> bool {
    let Some(table) = table else { return false };
    !ifaces.is_empty()
        && !ifaces.iter().any(|iface| {
            iface.ready
                && (iface.link == Link::Unknown
                    || table
                        .iter()
                        .any(|route| route.dest == 0 && route.mask == 0 && route.iface == iface.name))
        })
}

/// The first of the peer's addresses on a network this PC is on. One that is
/// this PC's own by now says nothing about the peer.
fn peer_on_lan(ifaces: &[Iface], peer_v4: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    peer_v4.iter().copied().take(MAX_ADDRS).find(|&peer| {
        qualifying(ifaces).any(|iface| iface.is_lan() && iface.holds(peer))
            && !ifaces.iter().any(|iface| iface.v4.iter().any(|&(own, _)| own == peer))
    })
}

/// `Missing` takes two facts: the kernel sends packets to `peer` another way,
/// or nowhere, and its main table has no route to that network over a card
/// that is on it. The second tells a route that is gone from one a VPN
/// overrules.
fn judge_route(
    answer: RouteAnswer,
    peer: Ipv4Addr,
    ifaces: &[Iface],
    table: Option<&[MainRoute]>,
) -> RouteCheck {
    let on_lan: Vec<&Iface> =
        qualifying(ifaces).filter(|iface| iface.is_lan() && iface.holds(peer)).collect();
    if on_lan.is_empty() {
        return RouteCheck::NotChecked;
    }
    match answer {
        RouteAnswer::Unclear => return RouteCheck::NotChecked,
        RouteAnswer::Out { oif, gateway: false } if on_lan.iter().any(|iface| iface.index == oif) => {
            return RouteCheck::Direct;
        }
        // Into a VPN or a container network, which may be meant, or into a
        // cable that was just pulled, whose routes are about to go.
        RouteAnswer::Out { oif, .. } if !qualifying(ifaces).any(|iface| iface.index == oif) => {
            return RouteCheck::NotChecked;
        }
        RouteAnswer::Out { .. } | RouteAnswer::NoRoute => {}
    }
    let Some(table) = table else { return RouteCheck::NotChecked };
    let still_there = table.iter().any(|route| {
        route.on_link
            && u32::from(peer) & route.mask == route.dest
            && on_lan.iter().any(|iface| iface.name == route.iface)
    });
    if still_there {
        return RouteCheck::NotChecked;
    }
    RouteCheck::Missing { wifi: on_lan.iter().any(|iface| iface.link == Link::Wifi) }
}

fn in_subnet((addr, prefix): (Ipv4Addr, u8), ip: Ipv4Addr) -> bool {
    (1..=32).contains(&prefix) && (u32::from(addr) ^ u32::from(ip)) >> (32 - u32::from(prefix)) == 0
}

fn interfaces(sys: &Path) -> Vec<Iface> {
    let ifaces = netdev::get_interfaces().into_iter();
    ifaces
        .map(|nic| Iface {
            index: nic.index,
            link: if nic.is_loopback() {
                Link::Loopback
            } else {
                match link_of(sys, &nic.name, 3) {
                    Link::Wired if nic.if_type == InterfaceType::Wwan => Link::Mobile,
                    link => link,
                }
            },
            ready: nic.is_up() && nic.is_running(),
            v4: nic.ipv4.iter().map(|net| (net.addr(), net.prefix_len())).collect(),
            v6: nic.ipv6.iter().any(|net| !net.addr().is_unicast_link_local()),
            tailnet: nic.ip_addrs().into_iter().any(is_tailnet_ip),
            name: nic.name,
        })
        .collect()
}

/// What `name` is. A bridge, bond or VLAN counts as the card under it, looked
/// for `depth` layers down: on a PC set up that way it has the PC's address.
fn link_of(sys: &Path, name: &str, depth: u8) -> Link {
    let dir = sys.join("class/net").join(name);
    if !dir.is_dir() {
        return Link::Unknown;
    }
    if !sys.join("devices/virtual/net").join(name).exists() {
        let wifi = dir.join("wireless").exists() || dir.join("phy80211").exists();
        return if wifi { Link::Wifi } else { Link::Wired };
    }
    if depth == 0 {
        return Link::Virtual;
    }
    let Ok(entries) = fs::read_dir(&dir) else { return Link::Unknown };
    entries
        .take(MAX_SYS_ENTRIES)
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name();
            Some(link_of(sys, file.to_str()?.strip_prefix("lower_")?, depth - 1))
        })
        .find(|link| matches!(link, Link::Wifi | Link::Wired))
        .unwrap_or(Link::Virtual)
}

/// The kernel's main IPv4 table; `None` when it can't be read whole.
fn main_table() -> Option<Vec<MainRoute>> {
    let mut text = String::new();
    let file = fs::File::open("/proc/net/route").ok()?;
    let read = file.take(MAX_TABLE_BYTES + 1).read_to_string(&mut text).ok()?;
    (read as u64 <= MAX_TABLE_BYTES).then(|| parse_main_table(&text)).flatten()
}

fn parse_main_table(text: &str) -> Option<Vec<MainRoute>> {
    let mut lines = text.lines();
    lines.next().filter(|header| header.starts_with("Iface"))?;
    lines.map(parse_main_route).collect()
}

/// `Iface Destination Gateway Flags RefCnt Use Metric Mask …`, the addresses
/// as hexadecimal in the host's byte order.
fn parse_main_route(line: &str) -> Option<MainRoute> {
    const RTF_GATEWAY: u32 = 0x2;
    const RTF_REJECT: u32 = 0x200;
    let hex = |field: &str| u32::from_str_radix(field, 16).ok();
    let addr = |field: &str| hex(field).map(|raw| u32::from_be_bytes(raw.to_ne_bytes()));
    let mut fields = line.split_whitespace();
    let iface = fields.next()?.to_owned();
    let dest = addr(fields.next()?)?;
    let gateway = addr(fields.next()?)?;
    let flags = hex(fields.next()?)?;
    let mask = addr(fields.nth(3)?)?;
    // A router with an IPv6 address shows only in the flags.
    let on_link = gateway == 0 && flags & (RTF_GATEWAY | RTF_REJECT) == 0;
    Some(MainRoute { iface, dest, mask, on_link })
}

/// Asks the kernel where packets to `peer` would go, as `ip route get` does.
fn ask_kernel(peer: Ipv4Addr) -> RouteAnswer {
    let exchange = || -> io::Result<RouteAnswer> {
        let mut route = RouteMessage::default();
        route.header.address_family = AddressFamily::Inet;
        route.header.destination_prefix_length = 32;
        route.attributes.push(RouteAttribute::Destination(RouteAddress::Inet(peer)));
        let mut request = NetlinkMessage::from(RouteNetlinkMessage::GetRoute(route));
        request.header.flags = NLM_F_REQUEST;
        request.header.sequence_number = 1;
        request.finalize();
        let mut bytes = vec![0; request.buffer_len()];
        request.serialize(&mut bytes);

        let mut socket = Socket::new(NETLINK_ROUTE)?;
        socket.bind_auto()?;
        socket.send_to(&bytes, &SocketAddr::new(0, 0), libc::MSG_DONTWAIT)?;
        // The kernel answers while it takes the request, so this never waits.
        let mut reply = [0u8; MAX_REPLY_BYTES];
        let (len, from) = socket.recv_from(&mut &mut reply[..], libc::MSG_DONTWAIT | libc::MSG_TRUNC)?;
        let whole = reply.get(..len).filter(|_| from.port_number() == 0);
        Ok(whole.map_or(RouteAnswer::Unclear, parse_route_reply))
    };
    exchange().unwrap_or(RouteAnswer::Unclear)
}

fn parse_route_reply(bytes: &[u8]) -> RouteAnswer {
    let Ok(message) = NetlinkMessage::<RouteNetlinkMessage>::deserialize(bytes) else {
        return RouteAnswer::Unclear;
    };
    match message.payload {
        NetlinkPayload::InnerMessage(RouteNetlinkMessage::NewRoute(route))
            if route.header.address_family == AddressFamily::Inet
                && route.header.kind == RouteType::Unicast =>
        {
            let gateway = route
                .attributes
                .iter()
                .any(|a| matches!(a, RouteAttribute::Gateway(_) | RouteAttribute::Via(_)));
            let oif = route.attributes.iter().find_map(|a| match a {
                RouteAttribute::Oif(index) => Some(*index),
                _ => None,
            });
            oif.map_or(RouteAnswer::Unclear, |oif| RouteAnswer::Out { oif, gateway })
        }
        NetlinkPayload::Error(error)
            if error
                .code
                .is_some_and(|code| [-libc::ENETUNREACH, -libc::EHOSTUNREACH].contains(&code.get())) =>
        {
            RouteAnswer::NoRoute
        }
        _ => RouteAnswer::Unclear,
    }
}

#[cfg(test)]
mod tests {
    use data_encoding::HEXLOWER;

    use super::*;

    // Recorded from Linux 7.0 in a network namespace of its own, numbered for
    // documentation: the router is .1, Wi-Fi .20, the cable .21, the phone .30.
    const PHONE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 30);
    const WIFI: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 20);
    const CABLE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 21);

    const ETH0: u32 = 3;
    const WLAN0: u32 = 5;
    const TAILSCALE0: u32 = 7;
    const DOCKER: u32 = 8;

    // `/proc/net/route`.
    const HEADER: &str =
        "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT      \n";
    const ETH0_DEFAULT: &str = "eth0\t00000000\t010200C0\t0003\t0\t0\t100\t00000000\t0\t0\t0      \n";
    const ETH0_LAN: &str = "eth0\t000200C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0      \n";
    const WLAN0_DEFAULT: &str = "wlan0\t00000000\t010200C0\t0003\t0\t0\t600\t00000000\t0\t0\t0      \n";
    const WLAN0_LAN: &str = "wlan0\t000200C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0      \n";
    const WLAN0_LAN_VIA_V6: &str = "wlan0\t000200C0\t00000000\t0003\t0\t0\t0\t00FFFFFF\t0\t0\t0      \n";
    const DOCKER_ELSEWHERE: &str = "br-lan\t800200C0\t00000000\t0001\t0\t0\t0\t80FFFFFF\t0\t0\t0      \n";
    const DOCKER_OVER_PHONE: &str = "br-lan\t100200C0\t00000000\t0001\t0\t0\t0\tF0FFFFFF\t0\t0\t0      \n";

    // Answers to "where do packets to the phone go?".
    const OUT_ETH0: &str = "6800000018000000010000000000000002200000fe0000010002000008000f00fe000000\
        08000100c000021e080004000300000008000700c0000215080019000000000024000c0002000000\
        00000000000000000000000000000000000000000000000000000000";
    const OUT_WLAN0: &str = "6800000018000000010000000000000002200000fe0000010002000008000f00fe000000\
        08000100c000021e080004000500000008000700c0000214080019000000000024000c0002000000\
        00000000000000000000000000000000000000000000000000000000";
    const OUT_WLAN0_VIA_ROUTER: &str = "7000000018000000010000000000000002200000fe0000010002000008000f00fe000000\
        08000100c000021e080004000500000008000700c000021408000500c000020108001900\
        0000000024000c000200000000000000000000000000000000000000000000000000000000000000";
    const OUT_VIA_V6_ROUTER: &str = "8000000018000000010000000000000002200000fe0000010002000008000f00fe000000\
        08000100c000021e080004000300000008000700c0000214160012000a00fe800000000000000000\
        000000000002000008001900\
        0000000024000c000200000000000000000000000000000000000000000000000000000000000000";
    const OUT_TAILSCALE0: &str = "6800000018000000010000000000000002200000fe0000010002000008000f00fe000000\
        08000100c000021e08000400070000000800070064400009080019000000000024000c0002000000\
        00000000000000000000000000000000000000000000000000000000";
    const OUT_DOCKER: &str = "6800000018000000010000000000000002200000fe0000010002000008000f00fe000000\
        08000100c000021e080004000800000008000700c0000211080019000000000024000c0002000000\
        00000000000000000000000000000000000000000000000000000000";
    const OWN_ADDRESS: &str = "6800000018000000010000000000000002200000fe0000020002008008000f00fe000000\
        08000100c0000214080004000100000008000700c0000214080019000000000024000c0001000000\
        00000000000000000000000000000000000000000000000000000000";
    /// No route at all.
    const ENETUNREACH: &str = "380000000200000001000000000000009bffffff\
        240000001a000100010000000000000002200000000000000000000008000100c000021e";
    /// An "unreachable" route, as a VPN's kill switch sets one.
    const EHOSTUNREACH: &str = "380000000200000001000000000000008fffffff\
        240000001a000100010000000000000002200000000000000000000008000100c000021e";
    /// A "blackhole" route.
    const EINVAL: &str = "38000000020000000100000000000000eaffffff\
        240000001a000100010000000000000002200000000000000000000008000100c000021e";

    fn bytes(hex: &str) -> Vec<u8> {
        HEXLOWER.decode(hex.as_bytes()).unwrap()
    }

    fn table(rows: &[&str]) -> Vec<MainRoute> {
        parse_main_table(&(HEADER.to_owned() + &rows.concat())).unwrap()
    }

    fn iface(index: u32, name: &str, link: Link, v4: &[(Ipv4Addr, u8)]) -> Iface {
        Iface { index, name: name.into(), link, ready: true, v4: v4.to_vec(), v6: false, tailnet: false }
    }

    fn lo() -> Iface {
        iface(1, "lo", Link::Loopback, &[(Ipv4Addr::LOCALHOST, 8)])
    }

    fn wlan0() -> Iface {
        iface(WLAN0, "wlan0", Link::Wifi, &[(WIFI, 24)])
    }

    fn eth0() -> Iface {
        iface(ETH0, "eth0", Link::Wired, &[(CABLE, 24)])
    }

    fn unplugged(iface: Iface) -> Iface {
        Iface { ready: false, ..iface }
    }

    fn tailscale0() -> Iface {
        let v4 = [(Ipv4Addr::new(100, 64, 0, 9), 32)];
        Iface { tailnet: true, ..iface(TAILSCALE0, "tailscale0", Link::Virtual, &v4) }
    }

    fn docker(addr: [u8; 4], prefix: u8) -> Iface {
        iface(DOCKER, "br-lan", Link::Virtual, &[(addr.into(), prefix)])
    }

    /// The facts for the phone's address, from recorded kernel data.
    fn facts(ifaces: &[Iface], rows: &[&str], reply: &str) -> NetFacts {
        assess(ifaces, Some(&table(rows)), &[PHONE], |peer| {
            assert_eq!(peer, PHONE);
            parse_route_reply(&bytes(reply))
        })
    }

    #[test]
    fn a_wifi_route_lost_beside_a_cable_is_found() {
        // Both work.
        let both = [lo(), eth0(), wlan0()];
        let rows = [ETH0_DEFAULT, WLAN0_DEFAULT, ETH0_LAN, WLAN0_LAN];
        assert_eq!(facts(&both, &rows, OUT_ETH0).route, RouteCheck::Direct);
        // Wi-Fi's own route is gone; the cable still reaches the phone.
        let rows = [ETH0_DEFAULT, WLAN0_DEFAULT, ETH0_LAN];
        assert_eq!(facts(&both, &rows, OUT_ETH0).route, RouteCheck::Direct);
        // The cable loses its link, and for a moment keeps address and routes.
        let pulled = [lo(), unplugged(eth0()), wlan0()];
        assert_eq!(facts(&pulled, &rows, OUT_ETH0).route, RouteCheck::NotChecked);
        // Then packets for the phone go to the router.
        let gone = [lo(), Iface { v4: vec![], ..unplugged(eth0()) }, wlan0()];
        let found = facts(&gone, &[WLAN0_DEFAULT], OUT_WLAN0_VIA_ROUTER);
        assert_eq!(found.route, RouteCheck::Missing { wifi: true });
        assert_eq!(
            found.net,
            LocalNet { kind: NetKind::Wifi, subnets: vec![(WIFI, 24)], tailnet: false, allowed: true }
        );
        // Or nowhere, when the route to the internet went the same way.
        assert_eq!(facts(&gone, &[], ENETUNREACH).route, RouteCheck::Missing { wifi: true });
        // With Tailscale and Docker running beside it, it's the same.
        let busy = [lo(), wlan0(), tailscale0(), docker([172, 17, 0, 1], 16)];
        let found = facts(&busy, &[WLAN0_DEFAULT], OUT_WLAN0_VIA_ROUTER);
        assert_eq!(found.route, RouteCheck::Missing { wifi: true });
        // A lost route on a cable is one too.
        let wired = [lo(), eth0()];
        assert_eq!(facts(&wired, &[], ENETUNREACH).route, RouteCheck::Missing { wifi: false });
    }

    #[test]
    fn ordinary_networks_are_not_mistaken_for_a_lost_route() {
        let wifi = [WLAN0_DEFAULT, WLAN0_LAN];
        for (what, ifaces, rows, reply, route) in [
            ("only Wi-Fi", vec![lo(), wlan0()], wifi.to_vec(), OUT_WLAN0, RouteCheck::Direct),
            ("only a cable", vec![lo(), eth0()], vec![ETH0_DEFAULT, ETH0_LAN], OUT_ETH0, RouteCheck::Direct),
            ("Tailscale", vec![lo(), wlan0(), tailscale0()], wifi.to_vec(), OUT_WLAN0, RouteCheck::Direct),
            // The LAN's route is there, and Tailscale's own table overrules it.
            (
                "a Tailscale exit node",
                vec![lo(), wlan0(), tailscale0()],
                wifi.to_vec(),
                OUT_TAILSCALE0,
                RouteCheck::NotChecked,
            ),
            // A VPN that removes the LAN's route does it on purpose.
            (
                "a VPN that takes the LAN",
                vec![lo(), wlan0(), tailscale0()],
                vec![WLAN0_DEFAULT],
                OUT_TAILSCALE0,
                RouteCheck::NotChecked,
            ),
            (
                "a VPN's kill switch",
                vec![lo(), wlan0(), tailscale0()],
                wifi.to_vec(),
                EHOSTUNREACH,
                RouteCheck::NotChecked,
            ),
            (
                "Docker",
                vec![lo(), wlan0(), docker([192, 0, 2, 129], 25)],
                vec![WLAN0_DEFAULT, WLAN0_LAN, DOCKER_ELSEWHERE],
                OUT_WLAN0,
                RouteCheck::Direct,
            ),
            // The phone's address is in Docker's range: packets don't reach
            // it, so the network isn't fine either.
            (
                "Docker over the phone's address",
                vec![lo(), wlan0(), docker([192, 0, 2, 17], 28)],
                vec![WLAN0_DEFAULT, WLAN0_LAN, DOCKER_OVER_PHONE],
                OUT_DOCKER,
                RouteCheck::NotChecked,
            ),
            // Policy routing sends it to a router, and the route is there.
            (
                "policy routing",
                vec![lo(), wlan0()],
                wifi.to_vec(),
                OUT_WLAN0_VIA_ROUTER,
                RouteCheck::NotChecked,
            ),
        ] {
            let found = facts(&ifaces, &rows, reply);
            assert_eq!(found.route, route, "{what}");
            assert_eq!(found.net.subnets.len(), 1, "{what}: only the LAN's subnet counts");
            assert_eq!(found.net.tailnet, ifaces.iter().any(|i| i.name == "tailscale0"), "{what}");
        }
    }

    #[test]
    fn no_network_is_told_apart_from_one_that_cannot_be_named() {
        let kind = |ifaces: &[Iface], table: Option<&[MainRoute]>| {
            let found = assess(ifaces, table, &[PHONE], |_| panic!("no network, so nothing to ask"));
            assert_eq!(found.route, RouteCheck::NotChecked);
            assert!(found.net.subnets.is_empty());
            found.net.kind
        };
        let virtual_only =
            [lo(), Iface { v4: vec![], ..unplugged(wlan0()) }, tailscale0(), docker([172, 17, 0, 1], 16)];
        assert_eq!(kind(&[lo()], Some(&[])), NetKind::None);
        assert_eq!(kind(&virtual_only, Some(&table(&[DOCKER_ELSEWHERE]))), NetKind::None);
        // A pulled cable's default route doesn't make a network.
        assert_eq!(kind(&[lo(), unplugged(eth0())], Some(&table(&[ETH0_DEFAULT]))), NetKind::None);

        // The interfaces or the routes couldn't be read.
        assert_eq!(kind(&[], Some(&[])), NetKind::Other);
        assert_eq!(kind(&virtual_only, None), NetKind::Other);
        let unnamed = Iface { link: Link::Unknown, ..wlan0() };
        assert_eq!(kind(&[lo(), unnamed], Some(&[])), NetKind::Other);
        // A modem, and a virtual interface with the default route.
        let modem = iface(9, "wwan0", Link::Mobile, &[(WIFI, 24)]);
        assert_eq!(kind(&[lo(), modem], Some(&[])), NetKind::Other);
        let container = Iface { link: Link::Virtual, ..eth0() };
        assert_eq!(kind(&[lo(), container], Some(&table(&[ETH0_DEFAULT]))), NetKind::Other);
    }

    #[test]
    fn only_cards_on_a_network_qualify() {
        let link_local = [(Ipv4Addr::new(169, 254, 3, 4), 16)];
        let skipped = [
            lo(),
            unplugged(eth0()),
            tailscale0(),
            docker([172, 17, 0, 1], 16),
            Iface { link: Link::Unknown, ..eth0() },
            iface(20, "eth1", Link::Wired, &[]),
            iface(21, "eth2", Link::Wired, &link_local),
        ];
        assert_eq!(qualifying(&skipped).count(), 0);
        let v6_only = Iface { v6: true, ..iface(22, "eth3", Link::Wired, &link_local) };
        let found = local_net(&[v6_only], Some(&[]));
        assert_eq!((found.kind, found.subnets), (NetKind::Wired, vec![]));
        // Wi-Fi is named before a cable, and the subnets have a limit.
        let many: Vec<_> = (0..20).map(|n| (Ipv4Addr::new(198, 51, 100, n), 30)).collect();
        let found = local_net(&[iface(ETH0, "eth0", Link::Wired, &many), wlan0()], Some(&[]));
        assert_eq!((found.kind, found.subnets.len()), (NetKind::Wifi, MAX_ADDRS));
    }

    #[test]
    fn a_fact_that_cannot_be_read_gives_no_claim() {
        let ifaces = [lo(), wlan0()];
        let via_router = parse_route_reply(&bytes(OUT_WLAN0_VIA_ROUTER));
        assert_eq!(judge_route(via_router, PHONE, &ifaces, None), RouteCheck::NotChecked);
        assert_eq!(judge_route(RouteAnswer::Unclear, PHONE, &ifaces, Some(&[])), RouteCheck::NotChecked);
        assert_eq!(judge_route(RouteAnswer::NoRoute, PHONE, &[lo()], Some(&[])), RouteCheck::NotChecked);
        // An interface that came after the list was made.
        let newer = RouteAnswer::Out { oif: 99, gateway: true };
        assert_eq!(judge_route(newer, PHONE, &ifaces, Some(&[])), RouteCheck::NotChecked);
        // Out another card, without the phone's subnet.
        let other = iface(ETH0, "eth0", Link::Wired, &[(Ipv4Addr::new(198, 51, 100, 7), 24)]);
        let elsewhere = RouteAnswer::Out { oif: ETH0, gateway: false };
        assert_eq!(
            judge_route(elsewhere, PHONE, &[lo(), wlan0(), other], Some(&[])),
            RouteCheck::Missing { wifi: true }
        );
    }

    #[test]
    fn a_missing_route_is_looked_at_twice() {
        let missing = RouteCheck::Missing { wifi: true };
        for (seen, route, looks) in [
            (vec![RouteCheck::Direct], RouteCheck::Direct, 1),
            (vec![RouteCheck::NotChecked], RouteCheck::NotChecked, 1),
            (vec![missing, missing], missing, 2),
            // The route came a moment after the address.
            (vec![missing, RouteCheck::Direct], RouteCheck::Direct, 2),
        ] {
            let count = std::cell::Cell::new(0);
            let look = || {
                let route = seen[count.replace(count.get() + 1)];
                NetFacts { net: local_net(&[lo(), wlan0()], Some(&[])), route }
            };
            assert_eq!(confirmed(look, Duration::ZERO).route, route);
            assert_eq!(count.get(), looks);
        }
    }

    #[test]
    fn the_peer_address_asked_about_is_one_on_this_network() {
        let ifaces = [lo(), wlan0(), docker([172, 17, 0, 1], 16)];
        let elsewhere = Ipv4Addr::new(192, 0, 3, 30);
        assert_eq!(peer_on_lan(&ifaces, &[elsewhere, PHONE]), Some(PHONE));
        // This PC's own address by now, a container's, and none.
        assert_eq!(peer_on_lan(&ifaces, &[WIFI, Ipv4Addr::new(172, 17, 0, 2)]), None);
        assert_eq!(peer_on_lan(&ifaces, &[]), None);
        let mut late = vec![elsewhere; MAX_ADDRS];
        late.push(PHONE);
        assert_eq!(peer_on_lan(&ifaces, &late), None);

        for (prefix, holds) in [(0, false), (16, true), (23, true), (24, false), (32, false), (33, false)] {
            assert_eq!(in_subnet((WIFI, prefix), elsewhere), holds, "/{prefix}");
        }
        assert!(in_subnet((WIFI, 32), WIFI));
    }

    #[test]
    fn the_kernels_answers_are_read() {
        for (reply, answer) in [
            (OUT_ETH0, RouteAnswer::Out { oif: ETH0, gateway: false }),
            (OUT_WLAN0, RouteAnswer::Out { oif: WLAN0, gateway: false }),
            (OUT_WLAN0_VIA_ROUTER, RouteAnswer::Out { oif: WLAN0, gateway: true }),
            (OUT_VIA_V6_ROUTER, RouteAnswer::Out { oif: 3, gateway: true }),
            (OUT_TAILSCALE0, RouteAnswer::Out { oif: TAILSCALE0, gateway: false }),
            (OUT_DOCKER, RouteAnswer::Out { oif: DOCKER, gateway: false }),
            (OWN_ADDRESS, RouteAnswer::Unclear),
            (ENETUNREACH, RouteAnswer::NoRoute),
            (EHOSTUNREACH, RouteAnswer::NoRoute),
            (EINVAL, RouteAnswer::Unclear),
        ] {
            let whole = bytes(reply);
            assert_eq!(parse_route_reply(&whole), answer, "{reply}");
            for len in 0..whole.len() {
                assert_eq!(parse_route_reply(&whole[..len]), RouteAnswer::Unclear, "{len} bytes of {reply}");
            }
        }
        assert_eq!(parse_route_reply(&[0xff; 64]), RouteAnswer::Unclear);
        assert_eq!(parse_route_reply(&[0; 64]), RouteAnswer::Unclear);
    }

    #[test]
    fn the_main_table_is_read_whole_or_not_at_all() {
        let rows = table(&[WLAN0_DEFAULT, WLAN0_LAN, WLAN0_LAN_VIA_V6]);
        assert_eq!(rows[0], MainRoute { iface: "wlan0".into(), dest: 0, mask: 0, on_link: false });
        let lan = u32::from(Ipv4Addr::new(192, 0, 2, 0));
        let mask = u32::from(Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(rows[1], MainRoute { iface: "wlan0".into(), dest: lan, mask, on_link: true });
        assert!(!rows[2].on_link, "through a router with an IPv6 address");
        assert!(table(&[]).is_empty());
        for bad in ["", "wlan0\t0\n", &format!("{HEADER}wlan0\t000200C0\t0000"), &format!("{HEADER}{HEADER}")]
        {
            assert_eq!(parse_main_table(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_bridge_over_a_card_counts_as_the_card() {
        let sys = tempfile::tempdir().unwrap();
        let add = |name: &str, card: bool, inside: &[&str]| {
            let class = sys.path().join("class/net").join(name);
            fs::create_dir_all(&class).unwrap();
            for entry in inside {
                fs::create_dir(class.join(entry)).unwrap();
            }
            if !card {
                fs::create_dir_all(sys.path().join("devices/virtual/net").join(name)).unwrap();
            }
        };
        add("eth0", true, &["queues"]);
        add("wlan0", true, &["wireless"]);
        add("wlan1", true, &["phy80211"]);
        add("tailscale0", false, &["queues"]);
        add("veth1", false, &[]);
        add("docker0", false, &["lower_veth1"]);
        add("br0", false, &["lower_veth1", "lower_eth0"]);
        add("bond0", false, &["lower_wlan0"]);
        add("bond0.7", false, &["lower_bond0"]);
        add("loop0", false, &["lower_loop0"]);
        for (name, link) in [
            ("eth0", Link::Wired),
            ("wlan0", Link::Wifi),
            ("wlan1", Link::Wifi),
            ("tailscale0", Link::Virtual),
            ("docker0", Link::Virtual),
            ("br0", Link::Wired),
            ("bond0.7", Link::Wifi),
            ("loop0", Link::Virtual),
            ("gone0", Link::Unknown),
        ] {
            assert_eq!(link_of(sys.path(), name, 3), link, "{name}");
        }
        // Without `/sys`, Docker's bridge must not pass for a card.
        assert_eq!(link_of(&sys.path().join("nowhere"), "docker0", 3), Link::Unknown);
    }

    /// Reads the PC it runs on, and prints nothing that names its network.
    #[test]
    #[ignore = "reads this PC's own network"]
    fn this_pc() {
        let started = std::time::Instant::now();
        let alone = gather(&[]);
        println!("{:?}, {} subnets, tailnet {}", alone.net.kind, alone.net.subnets.len(), alone.net.tailnet);
        println!("took {:?}; {} routes", started.elapsed(), main_table().unwrap().len());
        assert_eq!(alone.route, RouteCheck::NotChecked);
        assert_eq!(ask_kernel(Ipv4Addr::LOCALHOST), RouteAnswer::Unclear);
        for (own, prefix) in alone.net.subnets.into_iter().filter(|(_, prefix)| *prefix < 31) {
            // The first address of the subnet that isn't this PC's.
            let first = (u32::from(own) & (u32::MAX << (32 - u32::from(prefix)))) + 1;
            let peer = if first == u32::from(own) { first + 1 } else { first };
            let started = std::time::Instant::now();
            println!("{:?} in {:?}", gather(&[peer.into()]).route, started.elapsed());
        }
    }
}
