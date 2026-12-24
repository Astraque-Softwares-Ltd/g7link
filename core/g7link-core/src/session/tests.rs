// SPDX-License-Identifier: MPL-2.0

use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use super::addresses::is_same_ipv6_subnet;
use super::heartbeat::{Liveness, PathVerdict, PathWatch, Strikes, heartbeat_period};
use super::*;
use crate::ConnectionPath;

#[test]
fn lan_ip_accepts_private_local_and_tailnet_and_rejects_wan() {
    for ok in [
        "127.0.0.1",
        "192.168.1.42",
        "10.0.0.15",
        "172.16.5.2",
        "169.254.10.20",
        "::1",
        "fe80::1234",
        "fd12:3456:789a::1",
        "100.64.0.1",
        "100.101.102.103",
        "100.127.255.254",
        "fd7a:115c:a1e0::1",
    ] {
        let ip: IpAddr = ok.parse().unwrap();
        assert!(is_lan_ip(ip), "expected {ok} to be treated as LAN IP");
    }

    for bad in ["8.8.8.8", "100.63.255.255", "100.128.0.1", "2001:4860:4860::8888", "2401:4900:1c2a:8b00::1"]
    {
        let ip: IpAddr = bad.parse().unwrap();
        assert!(!is_lan_ip(ip), "expected {bad} to be rejected as non-LAN IP");
    }
}

#[test]
fn a_public_address_the_peer_announced_over_mdns_counts_as_lan() {
    let announced: Vec<SocketAddr> = vec!["192.1.1.208:49806".parse().unwrap()];
    // The peer's own address, on any port and IPv4-mapped too.
    for ok in ["192.1.1.208", "::ffff:192.1.1.208"] {
        assert!(is_lan_peer_ip(ok.parse().unwrap(), &announced), "expected {ok} to be LAN");
    }
    // Private addresses need no announcement.
    assert!(is_lan_peer_ip("192.168.1.42".parse().unwrap(), &[]));
    // Other public addresses, even next to it, stay out.
    for bad in ["192.1.1.209", "8.8.8.8", "2001:4860:4860::8888"] {
        assert!(!is_lan_peer_ip(bad.parse().unwrap(), &announced), "expected {bad} not to be LAN");
    }
    assert!(!is_lan_peer_ip("192.1.1.208".parse().unwrap(), &[]));
}

#[test]
fn tailnet_ip_matches_only_tailscale_ranges() {
    for ok in
        ["100.64.0.0", "100.100.100.100", "100.127.255.255", "fd7a:115c:a1e0:ab12::1", "::ffff:100.64.1.2"]
    {
        assert!(is_tailnet_ip(ok.parse().unwrap()), "expected {ok} to be a tailnet IP");
    }
    for bad in ["100.63.0.1", "100.128.0.1", "192.168.1.1", "fd7a:115c:a1e1::1", "fd12::1"] {
        assert!(!is_tailnet_ip(bad.parse().unwrap()), "expected {bad} not to be a tailnet IP");
    }
}

#[test]
fn a_direct_path_to_a_tailnet_address_is_named_tailscale() {
    let ip = |text: &str, usb: bool| Some(Picked::Ip { ip: text.parse().unwrap(), usb });
    for tailnet in ["100.64.0.1", "100.101.102.103", "fd7a:115c:a1e0::1", "::ffff:100.100.1.2"] {
        assert_eq!(path_of(ip(tailnet, false), false), ConnectionPath::Tailscale, "{tailnet}");
    }
    for lan in ["192.168.1.42", "10.0.0.15", "fe80::1", "fd12::1", "100.63.0.1", "100.128.0.1", "8.8.8.8"] {
        assert_eq!(path_of(ip(lan, false), false), ConnectionPath::Lan, "{lan}");
    }
    // The relay and USB keep their names; a tailnet address doesn't change them.
    assert_eq!(path_of(Some(Picked::Relay), false), ConnectionPath::Relay);
    assert_eq!(path_of(Some(Picked::Relay), true), ConnectionPath::Relay);
    assert_eq!(path_of(ip("127.0.0.1", true), false), ConnectionPath::Usb);
    assert_eq!(path_of(ip("100.64.0.1", false), true), ConnectionPath::Usb, "the USB bridge has a path");
    // No path known yet, or one this build can't place: as before, `Lan`.
    assert_eq!(path_of(None, false), ConnectionPath::Lan);
    assert_eq!(path_of(Some(Picked::Other), false), ConnectionPath::Lan);
    assert_eq!(path_of(None, true), ConnectionPath::Usb);
    assert!(ConnectionPath::Tailscale.is_direct_ip() && ConnectionPath::Lan.is_direct_ip());
    assert!(!ConnectionPath::Relay.is_direct_ip() && !ConnectionPath::Usb.is_direct_ip());
}

#[test]
fn ipv6_same_subnet_matches_dual_stack_router_prefix_and_rejects_cellular() {
    let pc_wifi: Ipv6Addr = "2001:db8:2042:8b43:894c:6df4:ca1c:7561".parse().unwrap();
    let phone_wifi: Ipv6Addr = "2001:db8:2042:8b43:a9eb:bf3f:78e8:35bf".parse().unwrap();
    let phone_lte: Ipv6Addr = "2001:db8:1c2a:9911:1122:3344:5566:7788".parse().unwrap();
    assert!(is_same_ipv6_subnet(pc_wifi, phone_wifi));
    assert!(!is_same_ipv6_subnet(pc_wifi, phone_lte));
}

#[test]
fn no_allowed_path_must_last_to_close() {
    let start = std::time::Instant::now();
    let at = |s: u64| start + Duration::from_secs(s);
    let mut watch = PathWatch::default();
    assert_eq!(watch.observe(false, at(0)), PathVerdict::FirstMiss);
    assert_eq!(watch.observe(false, at(5)), PathVerdict::Missing, "two misses, but only 5 s");
    assert_eq!(watch.observe(true, at(8)), PathVerdict::Allowed, "a path came back");
    assert_eq!(watch.observe(false, at(9)), PathVerdict::FirstMiss, "counting starts over");
    assert_eq!(watch.observe(false, at(14)), PathVerdict::Missing);
    assert_eq!(watch.observe(false, at(19)), PathVerdict::Close, "10 s across two heartbeats");
    // One long look alone isn't two heartbeats.
    let mut watch = PathWatch::default();
    assert_eq!(watch.observe(false, at(0)), PathVerdict::FirstMiss);
    assert_eq!(watch.observe(false, at(30)), PathVerdict::Close);
}

#[test]
fn one_missed_heartbeat_round_is_a_strike_not_a_close() {
    let mut strikes = Strikes::default();
    assert_eq!(strikes.round(false, 100), Liveness::Strike);
    assert_eq!(strikes.round(true, 100), Liveness::Alive, "answered: the strike is gone");
    assert_eq!(strikes.round(false, 100), Liveness::Strike);
}

#[test]
fn two_missed_rounds_with_no_bytes_close() {
    let mut strikes = Strikes::default();
    assert_eq!(strikes.round(false, 100), Liveness::Strike);
    assert_eq!(strikes.round(false, 100), Liveness::Dead);
}

#[test]
fn bytes_arriving_clear_the_strike() {
    let mut strikes = Strikes::default();
    assert_eq!(strikes.round(false, 100), Liveness::Strike);
    assert_eq!(strikes.round(false, 180), Liveness::Strike, "bytes came between the rounds");
    assert_eq!(strikes.round(false, 180), Liveness::Dead);
}

#[test]
fn heartbeat_pings_every_5_s_with_the_app_open_and_every_15_s_otherwise() {
    assert_eq!(heartbeat_period(true), Duration::from_secs(5));
    assert_eq!(heartbeat_period(false), Duration::from_secs(15));
}

#[tokio::test(start_paused = true)]
async fn heartbeat_waits_out_the_period_for_the_current_mode() {
    let interactive = Interactive::default();
    let started = tokio::time::Instant::now();
    interactive.wait_for_next_ping().await;
    let waited = started.elapsed();
    assert!(waited >= Duration::from_secs(15) && waited < Duration::from_millis(15_100), "{waited:?}");

    interactive.set(true);
    let started = tokio::time::Instant::now();
    interactive.wait_for_next_ping().await;
    let waited = started.elapsed();
    assert!(waited >= Duration::from_secs(5) && waited < Duration::from_millis(5_100), "{waited:?}");
}

#[tokio::test(start_paused = true)]
async fn opening_the_app_ends_a_background_wait_right_away() {
    let interactive = Arc::new(Interactive::default());
    let waiting = tokio::spawn({
        let interactive = interactive.clone();
        async move { interactive.wait_for_next_ping().await }
    });
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(!waiting.is_finished(), "a background wait lasts 15 s");

    let opened_at = tokio::time::Instant::now();
    interactive.set(true);
    waiting.await.expect("the wait finishes");
    assert!(opened_at.elapsed() < Duration::from_secs(1), "woke after {:?}", opened_at.elapsed());
}

#[tokio::test(start_paused = true)]
async fn closing_the_app_doesnt_cut_a_wait_short() {
    let interactive = Arc::new(Interactive::default());
    interactive.set(true);
    let waiting = tokio::spawn({
        let interactive = interactive.clone();
        async move { interactive.wait_for_next_ping().await }
    });
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(1)).await;
    interactive.set(false);
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    tokio::time::advance(Duration::from_secs(4)).await;
    waiting.await.expect("the wait finishes");
}
