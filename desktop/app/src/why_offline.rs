// SPDX-License-Identifier: GPL-3.0-or-later
//! Why a device is offline, in plain words: the sentence under it on Home and
//! in the Connection Doctor, and the Doctor's list of recent drops.

use g7link_core::{Cause, Why};

use crate::i18n::tr;

/// What to say about an offline device now. `None` when the reason says
/// nothing useful while it is still offline; the list has a label for it.
pub fn sentence(why: &Why, name: &str) -> Option<String> {
    Some(match why.cause {
        Cause::OwnNoNetwork => tr!("WhyOffline", "This PC isn't connected to a network."),
        Cause::OwnNoRoute => {
            let lost = tr!("WhyOffline", "This PC has lost the route to its own network.");
            format!("{lost} {}", route_advice(why.on_wifi))
        }
        Cause::OwnOtherNetwork => {
            tr!("WhyOffline", "This PC isn't on the network it last reached %1 on.", name)
        }
        Cause::PeerAsleep => tr!("WhyOffline", "%1 went to sleep.", name),
        Cause::PeerAppClosed => tr!("WhyOffline", "G7 Link was closed on %1.", name),
        Cause::PeerDisconnected => tr!("WhyOffline", "Reconnecting is turned off on %1.", name),
        // This PC's own switch is on, so the one that is off is the other device's.
        Cause::InternetOnly if why.on_peer => tr!(
            "WhyOffline",
            "%1 can only be reached over the internet right now, and Connect over mobile data is off on %1.",
            name
        ),
        Cause::InternetOnly => tr!(
            "WhyOffline",
            "%1 can only be reached over the internet right now, and Connect over mobile data is off.",
            name
        ),
        Cause::UsbUnplugged => tr!("WhyOffline", "The USB cable was unplugged."),
        Cause::AnswersLost => {
            tr!("WhyOffline", "%1 is trying to connect, but this PC's answers aren't reaching it.", name)
        }
        Cause::SeenUnreachable => {
            tr!("WhyOffline", "%1 is on this network, but this PC can't connect to it.", name)
        }
        Cause::Silence => {
            let silent = tr!("WhyOffline", "%1 stopped answering.", name);
            if why.own_net_ok {
                format!("{silent} {}", tr!("WhyOffline", "This PC's network looks fine."))
            } else {
                silent
            }
        }
        Cause::OwnNotAllowed
        | Cause::OwnMobileData
        | Cause::OwnAsleep
        | Cause::OwnAppClosed
        | Cause::PeerNoNetwork
        | Cause::PeerMobileData
        | Cause::PeerOtherNetwork
        | Cause::PeerNoRoute => return None,
    })
}

/// What brings back a route this PC lost.
pub fn route_advice(on_wifi: bool) -> String {
    if on_wifi {
        tr!("WhyOffline", "Turn Wi‑Fi off and on again.")
    } else {
        tr!("WhyOffline", "Disconnect from the network and connect again.")
    }
}

/// Why a device was offline, for the list. `None`: a reason this version doesn't know.
pub fn label(cause: Option<Cause>, name: &str) -> String {
    let Some(cause) = cause else { return tr!("WhyOffline", "Reason not known") };
    match cause {
        Cause::OwnNotAllowed => tr!("WhyOffline", "G7 Link wasn't allowed on the network"),
        Cause::OwnNoNetwork => tr!("WhyOffline", "This PC had no network"),
        Cause::OwnMobileData => tr!("WhyOffline", "This PC was on mobile data"),
        Cause::OwnNoRoute => tr!("WhyOffline", "This PC lost the route to its network"),
        Cause::OwnOtherNetwork => tr!("WhyOffline", "This PC was on another network"),
        Cause::OwnAsleep => tr!("WhyOffline", "This PC was asleep"),
        Cause::OwnAppClosed => tr!("WhyOffline", "G7 Link wasn't running on this PC"),
        Cause::PeerAsleep => tr!("WhyOffline", "%1 was asleep", name),
        Cause::PeerAppClosed => tr!("WhyOffline", "G7 Link wasn't running on %1", name),
        Cause::PeerDisconnected => tr!("WhyOffline", "Reconnecting was off on %1", name),
        Cause::InternetOnly => tr!("WhyOffline", "Only reachable over the internet"),
        Cause::PeerNoNetwork => tr!("WhyOffline", "%1 had no network", name),
        Cause::PeerMobileData => tr!("WhyOffline", "%1 was on mobile data", name),
        Cause::PeerOtherNetwork => tr!("WhyOffline", "%1 was on another network", name),
        Cause::PeerNoRoute => tr!("WhyOffline", "%1 lost the route to its network", name),
        Cause::UsbUnplugged => tr!("WhyOffline", "USB cable unplugged"),
        Cause::AnswersLost => tr!("WhyOffline", "This PC's answers didn't reach %1", name),
        Cause::SeenUnreachable => tr!("WhyOffline", "On the same network, but couldn't connect"),
        Cause::Silence => tr!("WhyOffline", "%1 stopped answering", name),
    }
}

/// One time a device was offline. The times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastDrop {
    /// The device's name, as Home shows it.
    pub device: String,
    pub cause: Option<Cause>,
    pub started: i64,
    /// `None` while it is still offline.
    pub ended: Option<i64>,
}

/// The list for the Doctor, in the order given: `[{ device, label, started, ended }]`,
/// where an `ended` of 0 means still offline.
pub fn drops_json(drops: &[PastDrop]) -> String {
    let rows: Vec<_> = drops
        .iter()
        .map(|drop| {
            serde_json::json!({
                "device": drop.device,
                "label": label(drop.cause, &drop.device),
                "started": drop.started,
                "ended": drop.ended.unwrap_or(0),
            })
        })
        .collect();
    serde_json::Value::Array(rows).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(cause: Cause) -> Why {
        Why { cause, own_net_ok: false, on_wifi: false, on_peer: false }
    }

    fn says(cause: Cause) -> Option<String> {
        sentence(&why(cause), "Pixel")
    }

    /// Every cause: the sentence while offline (if any) and the label afterwards.
    const EVERY_CAUSE: [(Cause, Option<&str>, &str); 19] = [
        (Cause::OwnNotAllowed, None, "G7 Link wasn't allowed on the network"),
        (Cause::OwnNoNetwork, Some("This PC isn't connected to a network."), "This PC had no network"),
        (Cause::OwnMobileData, None, "This PC was on mobile data"),
        (
            Cause::OwnNoRoute,
            Some(
                "This PC has lost the route to its own network. Disconnect from the network and connect again.",
            ),
            "This PC lost the route to its network",
        ),
        (
            Cause::OwnOtherNetwork,
            Some("This PC isn't on the network it last reached Pixel on."),
            "This PC was on another network",
        ),
        (Cause::OwnAsleep, None, "This PC was asleep"),
        (Cause::OwnAppClosed, None, "G7 Link wasn't running on this PC"),
        (Cause::PeerAsleep, Some("Pixel went to sleep."), "Pixel was asleep"),
        (Cause::PeerAppClosed, Some("G7 Link was closed on Pixel."), "G7 Link wasn't running on Pixel"),
        (
            Cause::PeerDisconnected,
            Some("Reconnecting is turned off on Pixel."),
            "Reconnecting was off on Pixel",
        ),
        (
            Cause::InternetOnly,
            Some(
                "Pixel can only be reached over the internet right now, and Connect over mobile data is off.",
            ),
            "Only reachable over the internet",
        ),
        (Cause::PeerNoNetwork, None, "Pixel had no network"),
        (Cause::PeerMobileData, None, "Pixel was on mobile data"),
        (Cause::PeerOtherNetwork, None, "Pixel was on another network"),
        (Cause::PeerNoRoute, None, "Pixel lost the route to its network"),
        (Cause::UsbUnplugged, Some("The USB cable was unplugged."), "USB cable unplugged"),
        (
            Cause::AnswersLost,
            Some("Pixel is trying to connect, but this PC's answers aren't reaching it."),
            "This PC's answers didn't reach Pixel",
        ),
        (
            Cause::SeenUnreachable,
            Some("Pixel is on this network, but this PC can't connect to it."),
            "On the same network, but couldn't connect",
        ),
        (Cause::Silence, Some("Pixel stopped answering."), "Pixel stopped answering"),
    ];

    #[test]
    fn every_cause_reads_as_agreed() {
        for (cause, now, past) in EVERY_CAUSE {
            assert_eq!(says(cause).as_deref(), now, "{cause:?}");
            assert_eq!(label(Some(cause), "Pixel"), past, "{cause:?}");
        }
        let mut causes: Vec<_> = EVERY_CAUSE.iter().map(|(cause, ..)| cause.wire()).collect();
        causes.sort_unstable();
        causes.dedup();
        assert_eq!(causes.len(), EVERY_CAUSE.len(), "each cause once");
        assert_eq!(label(None, "Pixel"), "Reason not known");
    }

    #[test]
    fn the_switch_that_is_off_is_named_on_the_right_side() {
        let there = Why { on_peer: true, ..why(Cause::InternetOnly) };
        assert_eq!(
            sentence(&there, "Pixel").as_deref(),
            Some(
                "Pixel can only be reached over the internet right now, and Connect over mobile data is off on Pixel."
            )
        );
        // It is only about that switch.
        for (cause, now, _) in EVERY_CAUSE.iter().filter(|(cause, ..)| *cause != Cause::InternetOnly) {
            let said = sentence(&Why { on_peer: true, ..why(*cause) }, "Pixel");
            assert_eq!(said.as_deref(), *now, "{cause:?}");
        }
    }

    #[test]
    fn a_lost_route_says_what_to_do() {
        let on_wifi = Why { on_wifi: true, ..why(Cause::OwnNoRoute) };
        assert_eq!(
            sentence(&on_wifi, "Pixel").as_deref(),
            Some("This PC has lost the route to its own network. Turn Wi‑Fi off and on again.")
        );
        assert_eq!(route_advice(true), "Turn Wi‑Fi off and on again.");
        assert_eq!(route_advice(false), "Disconnect from the network and connect again.");
    }

    #[test]
    fn silence_vouches_for_this_pcs_network_only_when_it_was_checked() {
        let checked = Why { own_net_ok: true, ..why(Cause::Silence) };
        assert_eq!(
            sentence(&checked, "Pixel").as_deref(),
            Some("Pixel stopped answering. This PC's network looks fine.")
        );
        assert_eq!(says(Cause::Silence).as_deref(), Some("Pixel stopped answering."));
    }

    #[test]
    fn a_name_is_never_read_as_a_placeholder() {
        let name = "100%1 mine";
        assert_eq!(sentence(&why(Cause::PeerAsleep), name).as_deref(), Some("100%1 mine went to sleep."));
        assert_eq!(label(Some(Cause::Silence), name), "100%1 mine stopped answering");
    }

    #[test]
    fn drops_keep_their_order_and_mark_the_open_one() {
        let drops = [
            PastDrop { device: "Pixel".into(), cause: Some(Cause::PeerAsleep), started: 2_000, ended: None },
            PastDrop { device: "Tab \"S9\"".into(), cause: None, started: 1_000, ended: Some(1_090) },
        ];
        let list: serde_json::Value = serde_json::from_str(&drops_json(&drops)).unwrap();
        assert_eq!(
            list,
            serde_json::json!([
                { "device": "Pixel", "label": "Pixel was asleep", "started": 2_000, "ended": 0 },
                { "device": "Tab \"S9\"", "label": "Reason not known", "started": 1_000, "ended": 1_090 },
            ])
        );
        assert_eq!(drops_json(&[]), "[]");
    }
}
