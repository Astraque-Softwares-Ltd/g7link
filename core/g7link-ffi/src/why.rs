// SPDX-License-Identifier: MPL-2.0
//! Why a paired PC is offline (`core::why`): the reason the core last
//! judged, the drops it kept, and this phone's network as the phone knows it.
//!
//! The core judges; the screens only word it. Nothing here is sent anywhere.

use std::net::Ipv4Addr;

use g7link_core as core;

use crate::{G7LinkNode, Result, parse_id};

/// Most drops listed, and most of this phone's subnets taken.
const MAX_DROPS: u32 = 50;
const MAX_SUBNETS: usize = 16;

/// Why a device is, or was, offline. `Own` causes are about this phone,
/// `Peer` ones about the PC; `Unknown` is a stored code this build doesn't
/// know ("Reason not known").
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OfflineCause {
    OwnNotAllowed,
    OwnNoNetwork,
    OwnMobileData,
    OwnNoRoute,
    OwnOtherNetwork,
    OwnAsleep,
    OwnAppClosed,
    PeerAsleep,
    PeerAppClosed,
    PeerDisconnected,
    InternetOnly,
    PeerNoNetwork,
    PeerMobileData,
    PeerOtherNetwork,
    PeerNoRoute,
    UsbUnplugged,
    AnswersLost,
    SeenUnreachable,
    Silence,
    Unknown,
}

impl From<core::Cause> for OfflineCause {
    fn from(cause: core::Cause) -> Self {
        use core::Cause as C;
        match cause {
            C::OwnNotAllowed => Self::OwnNotAllowed,
            C::OwnNoNetwork => Self::OwnNoNetwork,
            C::OwnMobileData => Self::OwnMobileData,
            C::OwnNoRoute => Self::OwnNoRoute,
            C::OwnOtherNetwork => Self::OwnOtherNetwork,
            C::OwnAsleep => Self::OwnAsleep,
            C::OwnAppClosed => Self::OwnAppClosed,
            C::PeerAsleep => Self::PeerAsleep,
            C::PeerAppClosed => Self::PeerAppClosed,
            C::PeerDisconnected => Self::PeerDisconnected,
            C::InternetOnly => Self::InternetOnly,
            C::PeerNoNetwork => Self::PeerNoNetwork,
            C::PeerMobileData => Self::PeerMobileData,
            C::PeerOtherNetwork => Self::PeerOtherNetwork,
            C::PeerNoRoute => Self::PeerNoRoute,
            C::UsbUnplugged => Self::UsbUnplugged,
            C::AnswersLost => Self::AnswersLost,
            C::SeenUnreachable => Self::SeenUnreachable,
            C::Silence => Self::Silence,
        }
    }
}

/// Why a device is offline now, as last judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WhyOffline {
    pub cause: OfflineCause,
    /// `Silence` only: this phone's own network looks fine.
    pub own_net_ok: bool,
    /// `OwnNoRoute` only: the interface is Wi-Fi.
    pub on_wifi: bool,
    /// `InternetOnly` only: this phone allows mobile data, so the switch
    /// that is off is the PC's.
    #[uniffi(default = false)]
    pub on_peer: bool,
}

impl From<core::Why> for WhyOffline {
    fn from(why: core::Why) -> Self {
        Self {
            cause: why.cause.into(),
            own_net_ok: why.own_net_ok,
            on_wifi: why.on_wifi,
            on_peer: why.on_peer,
        }
    }
}

/// A time a device was offline. Times are Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct LinkDrop {
    pub started: i64,
    /// Null while it is still offline.
    pub ended: Option<i64>,
    pub cause: OfflineCause,
}

impl From<core::LinkDrop> for LinkDrop {
    fn from(drop: core::LinkDrop) -> Self {
        Self {
            started: drop.started,
            ended: drop.ended,
            cause: drop.cause.map_or(OfflineCause::Unknown, Into::into),
        }
    }
}

/// The kind of network this phone is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LocalNetKind {
    None,
    Wifi,
    Wired,
    Mobile,
    Other,
}

impl From<LocalNetKind> for core::NetKind {
    fn from(kind: LocalNetKind) -> Self {
        match kind {
            LocalNetKind::None => Self::None,
            LocalNetKind::Wifi => Self::Wifi,
            LocalNetKind::Wired => Self::Wired,
            LocalNetKind::Mobile => Self::Mobile,
            LocalNetKind::Other => Self::Other,
        }
    }
}

/// `"192.168.1.23/24"` each: what doesn't read as an IPv4 address and a
/// prefix of 1 to 32 is skipped, and at most 16 are kept.
fn parse_subnets(subnets: &[String]) -> Vec<(Ipv4Addr, u8)> {
    subnets
        .iter()
        .filter_map(|subnet| {
            let (addr, prefix) = subnet.trim().split_once('/')?;
            let prefix: u8 = prefix.parse().ok()?;
            (1..=32).contains(&prefix).then_some((addr.parse().ok()?, prefix))
        })
        .take(MAX_SUBNETS)
        .collect()
}

#[uniffi::export]
impl G7LinkNode {
    /// The newest drops of device `id`, 50 at most, newest first. Reads the
    /// store: call it off the main thread.
    pub fn recent_drops(&self, id: String) -> Result<Vec<LinkDrop>> {
        let id = parse_id(&id)?;
        Ok(self.node.recent_drops(Some(id), MAX_DROPS)?.into_iter().map(Into::into).collect())
    }

    /// This phone's network, from the callbacks it already has. Say it when
    /// it changed (the same again is ignored): a device that is offline is
    /// judged again by this alone, without `network_changed`.
    /// `subnets`: "192.168.1.23/24" each, of Wi-Fi and wired networks only;
    /// unparsable ones are skipped, at most 16 kept. They stay in memory.
    pub fn set_local_net(&self, kind: LocalNetKind, subnets: Vec<String>, tailnet: bool, allowed: bool) {
        self.node.set_local_net(core::LocalNet {
            kind: kind.into(),
            subnets: parse_subnets(&subnets),
            tailnet,
            allowed,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cause_reaches_kotlin_as_its_own() {
        use OfflineCause as O;
        use g7link_core::Cause as C;
        let all = [
            (C::OwnNotAllowed, O::OwnNotAllowed),
            (C::OwnNoNetwork, O::OwnNoNetwork),
            (C::OwnMobileData, O::OwnMobileData),
            (C::OwnNoRoute, O::OwnNoRoute),
            (C::OwnOtherNetwork, O::OwnOtherNetwork),
            (C::OwnAsleep, O::OwnAsleep),
            (C::OwnAppClosed, O::OwnAppClosed),
            (C::PeerAsleep, O::PeerAsleep),
            (C::PeerAppClosed, O::PeerAppClosed),
            (C::PeerDisconnected, O::PeerDisconnected),
            (C::InternetOnly, O::InternetOnly),
            (C::PeerNoNetwork, O::PeerNoNetwork),
            (C::PeerMobileData, O::PeerMobileData),
            (C::PeerOtherNetwork, O::PeerOtherNetwork),
            (C::PeerNoRoute, O::PeerNoRoute),
            (C::UsbUnplugged, O::UsbUnplugged),
            (C::AnswersLost, O::AnswersLost),
            (C::SeenUnreachable, O::SeenUnreachable),
            (C::Silence, O::Silence),
        ];
        for (cause, offline) in all {
            assert_eq!(OfflineCause::from(cause), offline);
            // Every code the core knows is listed here once.
            assert_eq!(C::from_wire(cause.wire()), Some(cause));
            assert_eq!(all.iter().filter(|(c, _)| *c == cause).count(), 1);
            assert_eq!(format!("{offline:?}"), format!("{cause:?}"));
        }
        assert_eq!(all.len(), 19);
    }

    #[test]
    fn a_drop_with_a_code_this_build_doesnt_know_has_no_known_reason() {
        let peer = core::DeviceId([3; 32]);
        let stored = core::LinkDrop { peer, started: 5, ended: None, cause: None };
        assert_eq!(
            LinkDrop::from(stored),
            LinkDrop { started: 5, ended: None, cause: OfflineCause::Unknown }
        );
        let known = core::LinkDrop { peer, started: 5, ended: Some(9), cause: Some(core::Cause::PeerAsleep) };
        assert_eq!(
            LinkDrop::from(known),
            LinkDrop { started: 5, ended: Some(9), cause: OfflineCause::PeerAsleep }
        );
    }

    #[test]
    fn subnets_that_dont_read_are_skipped_and_sixteen_are_kept() {
        let said = |list: &[&str]| parse_subnets(&list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(
            said(&["192.168.1.23/24", " 10.0.0.5/8 ", "172.16.4.1/32"]),
            [
                (Ipv4Addr::new(192, 168, 1, 23), 24),
                (Ipv4Addr::new(10, 0, 0, 5), 8),
                (Ipv4Addr::new(172, 16, 4, 1), 32)
            ]
        );
        let junk = [
            "",
            "192.168.1.23",
            "192.168.1.23/",
            "192.168.1.23/0",
            "192.168.1.23/33",
            "192.168.1.23/-1",
            "192.168.1.23/24/24",
            "192.168.1.256/24",
            "fe80::1/64",
            "wlan0/24",
            "/24",
        ];
        assert!(said(&junk).is_empty());
        let many: Vec<String> = (0..40).map(|n| format!("10.0.{n}.1/24")).collect();
        let kept = parse_subnets(&many);
        assert_eq!(kept.len(), 16);
        assert_eq!(kept[15], (Ipv4Addr::new(10, 0, 15, 1), 24));
        // Junk doesn't use up the sixteen.
        let mixed: Vec<String> =
            (0..40).map(|n| if n % 2 == 0 { "x".into() } else { format!("10.0.{n}.1/24") }).collect();
        assert_eq!(parse_subnets(&mixed).len(), 16);
    }

    #[test]
    fn the_reason_event_carries_the_core_s_judgement() {
        use crate::Event;
        let device = core::DeviceId([3; 32]);
        let why =
            core::Why { cause: core::Cause::InternetOnly, own_net_ok: false, on_wifi: false, on_peer: true };
        let event = Event::from_node(core::NodeEvent::WhyOffline { device, why: Some(why) });
        let Some(Event::WhyOffline { id, why }) = event else { panic!("the event is passed on") };
        assert_eq!(id, device.to_string());
        assert_eq!(
            why,
            Some(WhyOffline {
                cause: OfflineCause::InternetOnly,
                own_net_ok: false,
                on_wifi: false,
                on_peer: true
            })
        );
        let cleared = Event::from_node(core::NodeEvent::WhyOffline { device, why: None });
        assert!(matches!(cleared, Some(Event::WhyOffline { why: None, .. })));
    }
}
