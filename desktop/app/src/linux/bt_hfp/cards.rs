// SPDX-License-Identifier: GPL-3.0-or-later
//! The audio server's card for the phone: its profiles, and putting it on a call one.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::{ConnectFailure, Held, held};

const PACTL_TIMEOUT: Duration = Duration::from_secs(3);
/// How long the audio server gets to show the phone's card, then its call
/// audio, after it connects.
const CARD_WAIT: Duration = Duration::from_secs(3);
const CARD_POLL: Duration = Duration::from_millis(150);

/// Card profiles that can carry a phone's calls, best first: PipeWire's, then
/// PulseAudio's. A2DP profiles carry media only. PipeWire's `audio-gateway`
/// carries media too, so calls are on the PC only once the card has a
/// hands-free node ([`has_call_audio_node`]).
const CALL_PROFILES: [&str; 5] =
    ["audio-gateway", "headset-audio-gateway", "headset_audio_gateway", "handsfree_head_unit", "hfp_hf"];

/// Runs `pactl` in the C locale (its headings are translated otherwise), or
/// `None` when it's missing, fails or takes longer than [`PACTL_TIMEOUT`].
pub(super) fn pactl(args: &[&str]) -> Option<String> {
    let mut full = vec!["LC_ALL=C", "pactl"];
    full.extend_from_slice(args);
    super::super::run_cmd_timeout("env", &full, PACTL_TIMEOUT)
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Formats a Bluetooth MAC address (`AA:BB:CC:DD:EE:FF`) into its PipeWire /
/// PulseAudio BlueZ card name (`bluez_card.AA_BB_CC_DD_EE_FF`).
pub(crate) fn bluez_card_name_for_mac(mac: &str) -> String {
    let underscored: String =
        mac.trim().chars().map(|c| if c == ':' || c == '-' { '_' } else { c }).collect();
    format!("bluez_card.{underscored}")
}

/// A card as `pactl list cards` describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Card {
    /// Its profiles, with whether each is available now.
    pub profiles: Vec<(String, bool)>,
    pub active: Option<String>,
}

/// Finds `card` in `pactl list cards` output (in the C locale).
pub(crate) fn parse_card(output: &str, card: &str) -> Option<Card> {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut found: Option<Card> = None;
    let mut profiles_indent: Option<usize> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if line.starts_with("Card #") {
            if found.is_some() {
                break;
            }
            continue;
        }
        if found.is_none() {
            if trimmed.strip_prefix("Name:").map(str::trim) == Some(card) {
                found = Some(Card::default());
            }
            continue;
        }
        let Some(current) = found.as_mut() else { continue };
        if let Some(at) = profiles_indent {
            if indent(line) > at && !trimmed.is_empty() {
                if let Some((name, rest)) = trimmed.split_once(": ") {
                    current.profiles.push((name.to_owned(), !rest.contains("available: no")));
                }
                continue;
            }
            profiles_indent = None;
        }
        if trimmed == "Profiles:" {
            profiles_indent = Some(indent(line));
        } else if let Some(active) = trimmed.strip_prefix("Active Profile:") {
            current.active = Some(active.trim().to_owned()).filter(|a| !a.is_empty());
        }
    }
    found
}

/// The best available call profile the card has; never an A2DP one.
pub(crate) fn pick_call_profile(card: &Card) -> Option<&'static str> {
    let available = |wanted: &str| card.profiles.iter().any(|(name, on)| name == wanted && *on);
    CALL_PROFILES.into_iter().find(|wanted| available(wanted))
}

pub(super) fn card_listed(short_list: &str, card: &str) -> bool {
    short_list.lines().any(|line| line.split_whitespace().nth(1) == Some(card))
}

/// Waits up to [`CARD_WAIT`] for the audio server to show `card`.
fn wait_for_card(card: &str) -> bool {
    let deadline = Instant::now() + CARD_WAIT;
    loop {
        if pactl(&["list", "cards", "short"]).is_some_and(|list| card_listed(&list, card)) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(CARD_POLL);
    }
}

fn read_card(card: &str) -> Option<Card> {
    parse_card(&pactl(&["list", "cards"])?, card)
}

/// The properties of each sink or source in `pactl list sinks`/`sources`
/// output (in the C locale).
fn node_properties(output: &str) -> Vec<HashMap<&str, &str>> {
    let mut nodes: Vec<HashMap<&str, &str>> = Vec::new();
    for line in output.lines() {
        if line.starts_with(|c: char| !c.is_whitespace()) {
            nodes.push(HashMap::new());
        } else if let (Some(node), Some((key, value))) = (nodes.last_mut(), line.trim().split_once(" = ")) {
            node.insert(key, value.trim_matches('"'));
        }
    }
    nodes
}

/// Whether `pactl list sinks`/`sources` output has a hands-free node for the
/// phone at `mac`: one PipeWire made for its call audio (SCO), not for media.
pub(crate) fn has_call_audio_node(output: &str, mac: &str) -> bool {
    node_properties(output).iter().any(|node| {
        let get = |key: &str| node.get(key).copied().unwrap_or_default();
        let profile = get("api.bluez5.profile");
        let sco = get("factory.name").contains(".sco.");
        let hands_free = sco || profile.contains("headset") || profile.contains("hfp");
        hands_free && get("api.bluez5.address").eq_ignore_ascii_case(mac)
    })
}

/// Whether the audio server has a hands-free node for the phone at `mac`.
pub(super) fn call_audio_node(mac: &str) -> bool {
    ["sinks", "sources"]
        .into_iter()
        .any(|kind| pactl(&["list", kind]).is_some_and(|out| has_call_audio_node(&out, mac)))
}

/// Waits up to [`CARD_WAIT`] for the phone's hands-free node.
pub(super) fn wait_for_call_audio(mac: &str) -> bool {
    let deadline = Instant::now() + CARD_WAIT;
    loop {
        if call_audio_node(mac) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(CARD_POLL);
    }
}

/// Puts `mac`'s card on a call profile, remembering the profile it was on.
/// PipeWire's `audio-gateway` is usually on already, and isn't switched.
pub(super) fn route_call_audio(mac: &str) -> Result<(), ConnectFailure> {
    let card_name = bluez_card_name_for_mac(mac);
    if !wait_for_card(&card_name) {
        return Err(ConnectFailure::Unsupported);
    }
    let card = read_card(&card_name).ok_or(ConnectFailure::Unsupported)?;
    let profile = pick_call_profile(&card).ok_or(ConnectFailure::Unsupported)?;
    if card.active.as_deref() != Some(profile) {
        if pactl(&["set-card-profile", &card_name, profile]).is_none() {
            return Err(ConnectFailure::NotSwitched);
        }
        held(|slot| {
            if slot.as_ref().is_none_or(|h| h.mac != mac) {
                *slot = Some(Held { mac: mac.to_owned(), previous: card.active.clone() });
            }
        });
    }
    Ok(())
}
