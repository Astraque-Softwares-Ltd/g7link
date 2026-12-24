// SPDX-License-Identifier: MPL-2.0

use std::net::Ipv4Addr;

use super::super::lan_discovery::{interface_carries_multicast, note_cards};
use super::*;

fn nic(addr: Ipv4Addr, flags: libc::c_int) -> netdev::Interface {
    let mut nic = netdev::Interface::dummy();
    nic.ipv4 = vec![netdev::ipnet::Ipv4Net::new(addr, 24).unwrap()];
    nic.flags = flags as u32;
    nic
}

#[test]
fn point_to_point_tunnels_without_multicast_are_left_out() {
    let lan = Ipv4Addr::new(192, 168, 0, 222);
    let wireguard = Ipv4Addr::new(10, 99, 99, 132);
    let interfaces = [
        nic(lan, libc::IFF_UP | libc::IFF_BROADCAST | libc::IFF_MULTICAST | libc::IFF_RUNNING),
        nic(wireguard, libc::IFF_UP | libc::IFF_POINTOPOINT | libc::IFF_NOARP | libc::IFF_RUNNING),
    ];
    assert!(interface_carries_multicast(lan, &interfaces));
    assert!(!interface_carries_multicast(wireguard, &interfaces));
}

#[test]
fn an_address_on_a_new_card_is_noticed_once() {
    let (home, cable) = (Ipv4Addr::new(192, 168, 8, 10), Ipv4Addr::new(10, 0, 0, 5));
    let mut seen = HashMap::new();
    assert!(!note_cards(&mut seen, &[(home, 47)]), "the first time is no move");
    assert!(!note_cards(&mut seen, &[(home, 47), (cable, 3)]));
    assert!(!note_cards(&mut seen, &[]), "Wi-Fi off");
    assert!(note_cards(&mut seen, &[(home, 52)]), "on again, as another card");
    assert!(!note_cards(&mut seen, &[(home, 52)]));
}

#[test]
fn unknown_addresses_stay_in() {
    assert!(interface_carries_multicast(Ipv4Addr::new(10, 0, 0, 5), &[]));
}
