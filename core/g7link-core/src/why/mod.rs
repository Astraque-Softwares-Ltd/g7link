// SPDX-License-Identifier: MPL-2.0
//! Why a paired device is offline: the causes both apps name, the drops this
//! device remembers, and the network facts a cause is judged from.

use std::net::Ipv4Addr;

use g7link_protocol::DeviceId;

mod judge;
#[cfg(target_os = "linux")]
mod linux_net;
mod report;
mod tracker;

pub(crate) use tracker::{
    Facts, Gap, Tracker, Trigger, When, judge_now, net_changed, poke, report_of, session_ended, session_up,
    take_report,
};

/// Why a device is, or was, offline. `Own` causes are about this device,
/// `Peer` ones about the other; the last three are only what was seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cause {
    /// The system keeps G7 Link from the local network.
    OwnNotAllowed,
    OwnNoNetwork,
    /// Mobile data is this device's only network, and Away mode is off.
    OwnMobileData,
    /// This PC lost the route to its own network.
    OwnNoRoute,
    /// This device isn't on the network it last reached the other on.
    OwnOtherNetwork,
    OwnAsleep,
    OwnAppClosed,
    PeerAsleep,
    PeerAppClosed,
    /// Someone turned reconnecting off on the other device.
    PeerDisconnected,
    /// Only reachable over the internet, which Away mode being off rules out.
    InternetOnly,
    PeerNoNetwork,
    PeerMobileData,
    PeerOtherNetwork,
    PeerNoRoute,
    UsbUnplugged,
    /// The other device tries to connect, but doesn't get this one's answers.
    AnswersLost,
    /// The other device is on this network, but dialing it fails.
    SeenUnreachable,
    /// It stopped answering, and nothing else is known.
    Silence,
}

impl Cause {
    const ALL: [Cause; 19] = [
        Cause::OwnNotAllowed,
        Cause::OwnNoNetwork,
        Cause::OwnMobileData,
        Cause::OwnNoRoute,
        Cause::OwnOtherNetwork,
        Cause::OwnAsleep,
        Cause::OwnAppClosed,
        Cause::PeerAsleep,
        Cause::PeerAppClosed,
        Cause::PeerDisconnected,
        Cause::InternetOnly,
        Cause::PeerNoNetwork,
        Cause::PeerMobileData,
        Cause::PeerOtherNetwork,
        Cause::PeerNoRoute,
        Cause::UsbUnplugged,
        Cause::AnswersLost,
        Cause::SeenUnreachable,
        Cause::Silence,
    ];

    /// The code it is stored and sent as.
    pub fn wire(self) -> &'static str {
        match self {
            Cause::OwnNotAllowed => "own_not_allowed",
            Cause::OwnNoNetwork => "own_no_network",
            Cause::OwnMobileData => "own_mobile_data",
            Cause::OwnNoRoute => "own_no_route",
            Cause::OwnOtherNetwork => "own_other_network",
            Cause::OwnAsleep => "own_asleep",
            Cause::OwnAppClosed => "own_app_closed",
            Cause::PeerAsleep => "peer_asleep",
            Cause::PeerAppClosed => "peer_app_closed",
            Cause::PeerDisconnected => "peer_disconnected",
            Cause::InternetOnly => "internet_only",
            Cause::PeerNoNetwork => "peer_no_network",
            Cause::PeerMobileData => "peer_mobile_data",
            Cause::PeerOtherNetwork => "peer_other_network",
            Cause::PeerNoRoute => "peer_no_route",
            Cause::UsbUnplugged => "usb_unplugged",
            Cause::AnswersLost => "answers_lost",
            Cause::SeenUnreachable => "seen_unreachable",
            Cause::Silence => "silence",
        }
    }

    /// The cause `code` names; `None` for a code this build doesn't know.
    pub fn from_wire(code: &str) -> Option<Cause> {
        Self::ALL.into_iter().find(|cause| cause.wire() == code)
    }

    /// The same cause as the other device would name it, where it has a name
    /// there.
    pub fn flipped(self) -> Option<Cause> {
        Some(match self {
            Cause::OwnNoNetwork => Cause::PeerNoNetwork,
            Cause::OwnMobileData => Cause::PeerMobileData,
            Cause::OwnNoRoute => Cause::PeerNoRoute,
            Cause::OwnOtherNetwork => Cause::PeerOtherNetwork,
            Cause::OwnAsleep => Cause::PeerAsleep,
            Cause::OwnAppClosed => Cause::PeerAppClosed,
            Cause::PeerNoNetwork => Cause::OwnNoNetwork,
            Cause::PeerMobileData => Cause::OwnMobileData,
            Cause::PeerNoRoute => Cause::OwnNoRoute,
            Cause::PeerOtherNetwork => Cause::OwnOtherNetwork,
            Cause::PeerAsleep => Cause::OwnAsleep,
            Cause::PeerAppClosed => Cause::OwnAppClosed,
            Cause::OwnNotAllowed
            | Cause::PeerDisconnected
            | Cause::InternetOnly
            | Cause::UsbUnplugged
            | Cause::AnswersLost
            | Cause::SeenUnreachable
            | Cause::Silence => return None,
        })
    }

    /// Known rather than only observed: never replaced by what the other
    /// device reports.
    pub fn certain(self) -> bool {
        !matches!(self, Cause::AnswersLost | Cause::SeenUnreachable | Cause::Silence)
    }
}

/// Why a device is offline now, as last judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Why {
    pub cause: Cause,
    /// [`Cause::Silence`] only: this device's own checks passed.
    pub own_net_ok: bool,
    /// [`Cause::OwnNoRoute`] only: the interface is Wi-Fi.
    pub on_wifi: bool,
    /// [`Cause::InternetOnly`] only: this device allows the internet, so the
    /// switch that is off is the other device's.
    pub on_peer: bool,
}

/// A time a paired device was offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDrop {
    pub peer: DeviceId,
    /// Unix seconds.
    pub started: i64,
    /// `None` while it is still offline.
    pub ended: Option<i64>,
    /// `None` for a stored code this build doesn't know.
    pub cause: Option<Cause>,
}

/// The kind of network a device is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetKind {
    #[default]
    None,
    Wifi,
    Wired,
    Mobile,
    Other,
}

/// The network this device is on, kept in memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalNet {
    pub kind: NetKind,
    /// Of Wi-Fi and wired networks only: (address, prefix length). At most 16.
    pub subnets: Vec<(Ipv4Addr, u8)>,
    pub tailnet: bool,
    /// False only where the system withholds the local network from the app.
    pub allowed: bool,
}

#[cfg(test)]
mod tests {
    use super::Cause;

    #[test]
    fn every_cause_round_trips_its_code() {
        assert_eq!(Cause::ALL.len(), Cause::Silence as usize + 1);
        for (i, cause) in Cause::ALL.into_iter().enumerate() {
            assert_eq!(cause as usize, i, "{cause:?} is listed out of order or twice");
            assert_eq!(Cause::from_wire(cause.wire()), Some(cause));
            // The code is the variant's name in snake case, and fits the wire.
            let mut snake = String::new();
            for c in format!("{cause:?}").chars() {
                if c.is_ascii_uppercase() && !snake.is_empty() {
                    snake.push('_');
                }
                snake.push(c.to_ascii_lowercase());
            }
            assert_eq!(cause.wire(), snake);
            let report = g7link_protocol::messages::LinkReport {
                now: 1,
                down: None,
                cause: cause.wire().into(),
                run_started: 1,
            };
            assert!(report.is_valid(), "{cause:?}");
        }
        for unknown in ["", "own", "OWN_NO_NETWORK", "own_no_network ", "peer_on_fire"] {
            assert_eq!(Cause::from_wire(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn flipping_twice_gives_the_same_cause() {
        let pairs = [
            (Cause::OwnNoNetwork, Cause::PeerNoNetwork),
            (Cause::OwnMobileData, Cause::PeerMobileData),
            (Cause::OwnOtherNetwork, Cause::PeerOtherNetwork),
            (Cause::OwnNoRoute, Cause::PeerNoRoute),
            (Cause::OwnAsleep, Cause::PeerAsleep),
            (Cause::OwnAppClosed, Cause::PeerAppClosed),
        ];
        for (own, peer) in pairs {
            assert_eq!(own.flipped(), Some(peer));
            assert_eq!(peer.flipped(), Some(own));
        }
        for cause in Cause::ALL {
            let paired = pairs.iter().any(|&(own, peer)| cause == own || cause == peer);
            assert_eq!(cause.flipped().is_some(), paired, "{cause:?}");
        }
    }

    #[test]
    fn only_what_was_merely_seen_is_uncertain() {
        let uncertain: Vec<Cause> = Cause::ALL.into_iter().filter(|cause| !cause.certain()).collect();
        assert_eq!(uncertain, [Cause::AnswersLost, Cause::SeenUnreachable, Cause::Silence]);
    }
}
