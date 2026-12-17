//! G7 Link patch: the Wi-Fi addresses a PC doesn't offer its peers.
//!
//! A PC on the cable and the Wi-Fi of one network has two addresses in it, and
//! its peers picked between them by a single round trip each. On the Wi-Fi one
//! every packet crosses the air twice, over an adapter that often shares its
//! radio with Bluetooth. The kernel already sends to that network over the
//! cable (its route has the lower metric), so only the cable's address is
//! offered while both are up.
//!
//! Plain types and no other dependency: g7link-core includes this file in its
//! tests, as this crate's own aren't built there.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// What the rule looks at in one network interface.
#[derive(Debug, Clone, Default)]
pub(crate) struct Nic {
    pub(crate) wifi: bool,
    /// A real Ethernet port (or adapter) with its cable in.
    pub(crate) cable: bool,
    /// Its addresses with their prefix lengths.
    pub(crate) nets: Vec<(IpAddr, u8)>,
}

/// The addresses of Wi-Fi interfaces in a network that a cable is on as well.
pub(crate) fn wifi_beside_cable(nics: &[Nic]) -> Vec<IpAddr> {
    let cabled: Vec<(IpAddr, u8)> =
        nics.iter().filter(|nic| nic.cable).flat_map(|nic| nic.nets.iter().copied()).collect();
    nics.iter()
        .filter(|nic| nic.wifi && !nic.cable)
        .flat_map(|nic| nic.nets.iter().copied())
        .filter(|wifi| cabled.iter().any(|cable| same_network(*wifi, *cable)))
        .map(|(ip, _)| ip)
        // One address on both (a bond's, say) is the cable's too.
        .filter(|ip| cabled.iter().all(|(cable, _)| cable != ip))
        .collect()
}

/// Whether a Wi-Fi address is in the network `cable` is on. Link-local ones
/// never are: each link has its own.
fn same_network(wifi: (IpAddr, u8), cable: (IpAddr, u8)) -> bool {
    match (wifi, cable) {
        ((IpAddr::V4(wifi), a), (IpAddr::V4(cable), b)) => {
            !wifi.is_link_local()
                && a == b
                && network_v4(wifi, b).is_some_and(|n| Some(n) == network_v4(cable, b))
        }
        // DHCPv6 gives an address alone (/128); its network is the one announced beside it.
        ((IpAddr::V6(wifi), a), (IpAddr::V6(cable), b)) => {
            !wifi.is_unicast_link_local()
                && (a == b || a == 128)
                && network_v6(wifi, b).is_some_and(|n| Some(n) == network_v6(cable, b))
        }
        _ => false,
    }
}

fn network_v4(ip: Ipv4Addr, prefix: u8) -> Option<u32> {
    let host_bits = 32u32.checked_sub(u32::from(prefix))?;
    Some(ip.to_bits() & u32::MAX.checked_shl(host_bits).unwrap_or(0))
}

fn network_v6(ip: Ipv6Addr, prefix: u8) -> Option<u128> {
    let host_bits = 128u32.checked_sub(u32::from(prefix))?;
    Some(ip.to_bits() & u128::MAX.checked_shl(host_bits).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nets(nets: &[&str]) -> Vec<(IpAddr, u8)> {
        nets.iter()
            .map(|net| {
                let (ip, prefix) = net.split_once('/').expect("ip/prefix");
                (ip.parse().expect("an address"), prefix.parse().expect("a prefix length"))
            })
            .collect()
    }

    fn cable(addrs: &[&str]) -> Nic {
        Nic { wifi: false, cable: true, nets: nets(addrs) }
    }

    fn wifi(addrs: &[&str]) -> Nic {
        Nic { wifi: true, cable: false, nets: nets(addrs) }
    }

    /// A bridge, a VPN, a container's: neither.
    fn virtual_nic(addrs: &[&str]) -> Nic {
        Nic { wifi: false, cable: false, nets: nets(addrs) }
    }

    fn hidden(nics: &[Nic]) -> Vec<String> {
        wifi_beside_cable(nics).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn wifi_gives_way_to_a_cable_in_the_same_network() {
        assert_eq!(
            hidden(&[
                cable(&["192.168.8.34/24", "fd82:26f8:f8f1:e000:5281::78/64", "fe80::1/64"]),
                wifi(&["192.168.8.40/24", "fd82:26f8:f8f1:e000:6a62::c2/64", "fe80::2/64"]),
                virtual_nic(&["172.17.0.1/16"]),
            ]),
            ["192.168.8.40", "fd82:26f8:f8f1:e000:6a62::c2"]
        );
    }

    #[test]
    fn wifi_stays_without_a_cable_in_its_network() {
        let home = wifi(&["192.168.8.40/24", "2001:db8:1::2/64"]);
        assert!(hidden(std::slice::from_ref(&home)).is_empty(), "no cable");
        assert!(hidden(&[cable(&[]), home.clone()]).is_empty(), "the cable has no address yet");
        assert!(
            hidden(&[cable(&["10.0.0.5/24", "2001:db8:2::5/64"]), home.clone()]).is_empty(),
            "another network"
        );
        assert!(hidden(&[cable(&["192.168.8.34/16"]), home.clone()]).is_empty(), "another size of network");
        assert!(
            hidden(&[virtual_nic(&["192.168.8.1/24"]), home]).is_empty(),
            "a virtual one with the same numbers"
        );
    }

    #[test]
    fn only_the_family_the_cable_has_gives_way() {
        assert_eq!(
            hidden(&[cable(&["192.168.8.34/24"]), wifi(&["192.168.8.40/24", "2001:db8:1::2/64"])]),
            ["192.168.8.40"]
        );
    }

    #[test]
    fn an_address_alone_belongs_to_the_network_around_it() {
        assert_eq!(
            hidden(&[cable(&["2001:db8:1::5/64"]), wifi(&["2001:db8:1::7/128", "2001:db8:9::7/128"])]),
            ["2001:db8:1::7"]
        );
    }

    #[test]
    fn link_local_and_shared_addresses_stay() {
        assert!(
            hidden(&[cable(&["169.254.1.1/16", "fe80::1/64"]), wifi(&["169.254.1.2/16", "fe80::2/64"])])
                .is_empty()
        );
        assert!(hidden(&[cable(&["192.168.8.34/24"]), wifi(&["192.168.8.34/24"])]).is_empty());
    }

    #[test]
    fn odd_prefix_lengths_are_handled() {
        assert!(
            hidden(&[cable(&["192.168.8.34/33"]), wifi(&["192.168.8.40/33"])]).is_empty(),
            "no such length"
        );
        assert_eq!(
            hidden(&[cable(&["192.168.8.34/0"]), wifi(&["10.0.0.1/0"])]),
            ["10.0.0.1"],
            "the whole range"
        );
        assert!(hidden(&[cable(&["192.168.8.34/32"]), wifi(&["192.168.8.40/32"])]).is_empty());
    }
}
