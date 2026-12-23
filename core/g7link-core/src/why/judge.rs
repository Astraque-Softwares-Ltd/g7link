// SPDX-License-Identifier: MPL-2.0
//! The judgement: from what this device knows to the one cause it may name.
//! Pure, and in a fixed order: the first rule whose evidence is all there
//! wins, and without evidence there is no cause.

use std::net::Ipv4Addr;

use super::{Cause, LocalNet, NetKind, Why};

/// How the last session with a device ended, in this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The other device closed it because reconnecting was turned off there.
    PeerDisconnected,
    /// The other device closed it because its app was closing.
    PeerClosedApp,
    /// Closed for having no allowed path, by this device (`own`) or the other.
    PathRule { own: bool },
    /// This device closed it when the cable came out.
    UsbUnplugged,
    /// No word from the other device: it timed out, was reset, or this
    /// device's heartbeat gave up on it.
    Quiet,
    /// It ended some other way; that alone says nothing.
    Other,
}

/// Whether packets to the other device's last address leave on its own
/// network, as far as this device checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Route {
    #[default]
    NotChecked,
    Direct,
    Missing {
        wifi: bool,
    },
}

/// What a judgement is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Evidence {
    /// This device reconnects to the other by itself.
    pub reconnects: bool,
    /// The last dial found the other device on an older protocol.
    pub needs_update: bool,
    pub net: LocalNet,
    pub away_mode: bool,
    pub route: Route,
    /// Whether this device checks routes at all (`route` then decides
    /// `own_net_ok`; elsewhere the subnets do).
    pub checks_route: bool,
    /// The other device's last private IPv4 addresses.
    pub peer_lan: Vec<Ipv4Addr>,
    /// Seen on mDNS since the session ended, and under two minutes ago.
    pub seen_since_end: bool,
    /// Incoming handshakes from the other device's last addresses that failed
    /// since the session ended.
    pub inbound_failed: usize,
    /// Dials that failed since the session ended.
    pub dial_failures: u32,
    /// It said it was going to sleep at most 90 s before the session ended.
    pub bye_sleep: bool,
    /// `None`: no session ended in this run.
    pub ended: Option<Ended>,
}

/// Whether the network `addr`/`prefix` holds `ip`.
pub(crate) fn holds((addr, prefix): (Ipv4Addr, u8), ip: Ipv4Addr) -> bool {
    if prefix == 0 || prefix > 32 {
        return false;
    }
    let mask = u32::MAX << (32 - u32::from(prefix));
    u32::from(addr) & mask == u32::from(ip) & mask
}

fn any_subnet_holds(net: &LocalNet, peers: &[Ipv4Addr]) -> bool {
    net.subnets.iter().any(|subnet| peers.iter().any(|ip| holds(*subnet, *ip)))
}

/// Why the device is offline now, if the evidence names a cause.
pub(crate) fn judge(ev: &Evidence) -> Option<Why> {
    let why = |cause| Some(Why { cause, own_net_ok: false, on_wifi: false, on_peer: false });
    if !ev.reconnects || ev.needs_update {
        return None;
    }
    if !ev.net.allowed {
        return why(Cause::OwnNotAllowed);
    }
    if ev.net.kind == NetKind::None {
        return why(Cause::OwnNoNetwork);
    }
    if ev.ended == Some(Ended::PeerDisconnected) {
        return why(Cause::PeerDisconnected);
    }
    if ev.net.kind == NetKind::Mobile && !ev.away_mode && !ev.net.tailnet {
        return why(Cause::OwnMobileData);
    }
    if let Route::Missing { wifi } = ev.route {
        return Some(Why { cause: Cause::OwnNoRoute, own_net_ok: false, on_wifi: wifi, on_peer: false });
    }
    let on_lan = matches!(ev.net.kind, NetKind::Wifi | NetKind::Wired);
    let holds_peer = any_subnet_holds(&ev.net, &ev.peer_lan);
    if on_lan && !ev.peer_lan.is_empty() && !ev.net.subnets.is_empty() && !holds_peer && !ev.seen_since_end {
        return why(Cause::OwnOtherNetwork);
    }
    if ev.inbound_failed >= 2 {
        return why(Cause::AnswersLost);
    }
    if ev.seen_since_end && ev.dial_failures >= 2 {
        return why(Cause::SeenUnreachable);
    }
    let ended = ev.ended?;
    if ev.bye_sleep {
        return why(Cause::PeerAsleep);
    }
    match ended {
        Ended::PeerClosedApp => why(Cause::PeerAppClosed),
        // "Connect over mobile data is off" isn't said by a device that has it on.
        Ended::PathRule { own } if !(own && ev.away_mode) => {
            Some(Why { cause: Cause::InternetOnly, own_net_ok: false, on_wifi: false, on_peer: ev.away_mode })
        }
        Ended::UsbUnplugged => why(Cause::UsbUnplugged),
        Ended::Quiet => {
            let own_net_ok = if ev.checks_route {
                ev.route == Route::Direct
            } else {
                ev.net.kind == NetKind::Wifi && holds_peer
            };
            Some(Why { cause: Cause::Silence, own_net_ok, on_wifi: false, on_peer: false })
        }
        Ended::PeerDisconnected | Ended::PathRule { .. } | Ended::Other => None,
    }
}

/// The cause a drop is listed with when it is first kept. `slept_through`:
/// this PC slept, and the session that was up before didn't outlast the wake.
pub(crate) fn start_cause(ev: &Evidence, slept_through: bool) -> Option<Cause> {
    if slept_through && ev.reconnects {
        return Some(Cause::OwnAsleep);
    }
    judge(ev).map(|why| why.cause)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    fn wifi(subnets: &[(&str, u8)]) -> LocalNet {
        LocalNet {
            kind: NetKind::Wifi,
            subnets: subnets.iter().map(|(addr, prefix)| (ip(addr), *prefix)).collect(),
            tailnet: false,
            allowed: true,
        }
    }

    /// At home on Wi-Fi with the other device's last address in the subnet,
    /// and nothing else known.
    fn home() -> Evidence {
        Evidence {
            reconnects: true,
            needs_update: false,
            net: wifi(&[("192.168.1.20", 24)]),
            away_mode: false,
            route: Route::NotChecked,
            checks_route: false,
            peer_lan: vec![ip("192.168.1.7")],
            seen_since_end: false,
            inbound_failed: 0,
            dial_failures: 0,
            bye_sleep: false,
            ended: None,
        }
    }

    fn cause(ev: &Evidence) -> Option<Cause> {
        judge(ev).map(|why| why.cause)
    }

    #[test]
    fn each_rule_in_its_order() {
        // Everything at once: each rule taken away lets the next one speak.
        let mut ev = Evidence {
            reconnects: false,
            needs_update: true,
            net: LocalNet { kind: NetKind::None, subnets: Vec::new(), tailnet: false, allowed: false },
            away_mode: false,
            route: Route::Missing { wifi: true },
            checks_route: true,
            peer_lan: vec![ip("192.168.1.7")],
            seen_since_end: true,
            inbound_failed: 2,
            dial_failures: 2,
            bye_sleep: true,
            ended: Some(Ended::PeerDisconnected),
        };
        assert_eq!(cause(&ev), None, "1: reconnecting is off");
        ev.reconnects = true;
        assert_eq!(cause(&ev), None, "1: it needs an update");
        ev.needs_update = false;
        assert_eq!(cause(&ev), Some(Cause::OwnNotAllowed), "2");
        ev.net.allowed = true;
        assert_eq!(cause(&ev), Some(Cause::OwnNoNetwork), "3");
        ev.net.kind = NetKind::Mobile;
        assert_eq!(cause(&ev), Some(Cause::PeerDisconnected), "4");
        ev.ended = Some(Ended::PeerClosedApp);
        assert_eq!(cause(&ev), Some(Cause::OwnMobileData), "5");
        ev.net = wifi(&[("10.0.0.5", 24)]);
        assert_eq!(
            judge(&ev),
            Some(Why { cause: Cause::OwnNoRoute, own_net_ok: false, on_wifi: true, on_peer: false }),
            "6"
        );
        ev.route = Route::Direct;
        ev.seen_since_end = false;
        assert_eq!(cause(&ev), Some(Cause::OwnOtherNetwork), "7");
        ev.net = wifi(&[("192.168.1.20", 24)]);
        assert_eq!(cause(&ev), Some(Cause::AnswersLost), "8");
        ev.inbound_failed = 1;
        ev.seen_since_end = true;
        assert_eq!(cause(&ev), Some(Cause::SeenUnreachable), "9");
        ev.dial_failures = 1;
        assert_eq!(cause(&ev), Some(Cause::PeerAsleep), "10");
        ev.bye_sleep = false;
        assert_eq!(cause(&ev), Some(Cause::PeerAppClosed), "11");
        ev.ended = Some(Ended::PathRule { own: false });
        assert_eq!(cause(&ev), Some(Cause::InternetOnly), "12");
        ev.ended = Some(Ended::UsbUnplugged);
        assert_eq!(cause(&ev), Some(Cause::UsbUnplugged), "13");
        ev.ended = Some(Ended::Quiet);
        assert_eq!(cause(&ev), Some(Cause::Silence), "14");
        ev.ended = Some(Ended::Other);
        assert_eq!(cause(&ev), None, "15: it ended, but not in a way that says anything");
        ev.ended = None;
        assert_eq!(cause(&ev), None, "15");
    }

    #[test]
    fn a_withheld_network_beats_everything_but_not_reconnecting() {
        let mut ev = home();
        ev.net.allowed = false;
        ev.ended = Some(Ended::PeerDisconnected);
        ev.route = Route::Missing { wifi: false };
        ev.inbound_failed = 5;
        assert_eq!(cause(&ev), Some(Cause::OwnNotAllowed));
        ev.reconnects = false;
        assert_eq!(cause(&ev), None);
    }

    #[test]
    fn mobile_data_is_only_the_cause_with_away_off_and_no_tailnet() {
        let mut ev = home();
        ev.net = LocalNet { kind: NetKind::Mobile, subnets: Vec::new(), tailnet: false, allowed: true };
        assert_eq!(cause(&ev), Some(Cause::OwnMobileData));
        ev.away_mode = true;
        assert_eq!(cause(&ev), None, "Away mode is on");
        ev.away_mode = false;
        ev.net.tailnet = true;
        assert_eq!(cause(&ev), None, "Tailscale is up");
    }

    #[test]
    fn another_network_needs_an_address_a_subnet_and_no_sighting() {
        let mut ev = home();
        ev.net = wifi(&[("10.0.0.5", 24)]);
        assert_eq!(cause(&ev), Some(Cause::OwnOtherNetwork));

        let mut unseen = ev.clone();
        unseen.peer_lan.clear();
        assert_eq!(cause(&unseen), None, "no address known for it");
        let mut bare = ev.clone();
        bare.net.subnets.clear();
        assert_eq!(cause(&bare), None, "this device's subnets aren't known");
        let mut seen = ev.clone();
        seen.seen_since_end = true;
        assert_eq!(cause(&seen), None, "it was just seen here");
        let mut other = ev.clone();
        other.net.kind = NetKind::Other;
        assert_eq!(cause(&other), None, "neither Wi-Fi nor wired");
        // One of two subnets holds one of two addresses: this is its network.
        ev.net.subnets.push((ip("192.168.1.20"), 24));
        ev.peer_lan.push(ip("172.16.0.9"));
        assert_eq!(cause(&ev), None);
    }

    #[test]
    fn a_subnet_holds_what_its_prefix_says() {
        assert!(holds((ip("192.168.1.20"), 24), ip("192.168.1.7")));
        assert!(!holds((ip("192.168.1.20"), 24), ip("192.168.2.7")), "inside the /16, outside the /24");
        assert!(holds((ip("192.168.1.20"), 16), ip("192.168.2.7")));
        assert!(holds((ip("10.1.2.3"), 32), ip("10.1.2.3")));
        assert!(!holds((ip("10.1.2.3"), 32), ip("10.1.2.4")));
        assert!(!holds((ip("10.1.2.3"), 0), ip("10.1.2.3")), "a prefix of 0 is no network");
        assert!(!holds((ip("10.1.2.3"), 33), ip("10.1.2.3")));

        let mut ev = home();
        ev.peer_lan = vec![ip("192.168.2.7")];
        assert_eq!(cause(&ev), Some(Cause::OwnOtherNetwork));
        ev.net = wifi(&[("192.168.1.20", 16)]);
        assert_eq!(cause(&ev), None);
    }

    #[test]
    fn a_bye_then_failed_incoming_handshakes_is_answers_lost() {
        let mut ev = home();
        ev.ended = Some(Ended::Quiet);
        ev.bye_sleep = true;
        assert_eq!(cause(&ev), Some(Cause::PeerAsleep));
        // It said it would sleep, and now it's dialing: it's awake.
        ev.inbound_failed = 2;
        assert_eq!(cause(&ev), Some(Cause::AnswersLost));
    }

    #[test]
    fn nothing_is_said_before_any_session_ended() {
        let mut ev = home();
        assert_eq!(cause(&ev), None);
        ev.dial_failures = 40;
        assert_eq!(cause(&ev), None, "failed dials alone say nothing");
        ev.bye_sleep = true;
        assert_eq!(cause(&ev), None, "a bye belongs to a session that ended");
        // What this device knows of its own network still counts.
        ev.net.kind = NetKind::None;
        assert_eq!(cause(&ev), Some(Cause::OwnNoNetwork));
    }

    #[test]
    fn the_own_network_looks_fine_only_when_checked() {
        let mut ev = home();
        ev.ended = Some(Ended::Quiet);
        // A phone: on Wi-Fi with the other device's address in its subnet.
        assert_eq!(
            judge(&ev),
            Some(Why { cause: Cause::Silence, own_net_ok: true, on_wifi: false, on_peer: false })
        );
        ev.net.kind = NetKind::Wired;
        assert!(!judge(&ev).unwrap().own_net_ok);
        ev.net = wifi(&[]);
        assert!(!judge(&ev).unwrap().own_net_ok, "no subnet known");
        // A PC: only what the route check said.
        let mut pc = home();
        pc.ended = Some(Ended::Quiet);
        pc.checks_route = true;
        assert!(!judge(&pc).unwrap().own_net_ok, "not checked");
        pc.route = Route::Direct;
        assert!(judge(&pc).unwrap().own_net_ok);
    }

    #[test]
    fn the_path_rule_isnt_named_by_a_device_that_now_allows_the_internet() {
        let mut ev = home();
        ev.ended = Some(Ended::PathRule { own: true });
        assert_eq!(cause(&ev), Some(Cause::InternetOnly));
        ev.away_mode = true;
        assert_eq!(cause(&ev), None);
        ev.ended = Some(Ended::PathRule { own: false });
        assert_eq!(cause(&ev), Some(Cause::InternetOnly), "the other device's rule");
        assert!(judge(&ev).unwrap().on_peer, "and so its switch");
        ev.away_mode = false;
        assert!(!judge(&ev).unwrap().on_peer, "this device's switch is off too");
    }

    #[test]
    fn sleeping_through_is_the_start_cause_only() {
        let mut ev = home();
        ev.ended = Some(Ended::Quiet);
        assert_eq!(start_cause(&ev, true), Some(Cause::OwnAsleep));
        assert_eq!(start_cause(&ev, false), Some(Cause::Silence));
        assert_eq!(cause(&ev), Some(Cause::Silence), "the live cause never says this PC is asleep");
        ev.reconnects = false;
        assert_eq!(start_cause(&ev, true), None);
    }

    #[test]
    fn addresses_that_arent_private_ipv4_give_no_claim() {
        // The tracker hands over private IPv4 only: with IPv6 or tailnet
        // addresses alone the list is empty.
        let mut ev = home();
        ev.peer_lan.clear();
        ev.net = wifi(&[("10.0.0.5", 24)]);
        ev.ended = Some(Ended::Quiet);
        assert_eq!(
            judge(&ev),
            Some(Why { cause: Cause::Silence, own_net_ok: false, on_wifi: false, on_peer: false })
        );
    }
}
