// SPDX-License-Identifier: GPL-3.0-or-later
//! Two of this PC's own network cards on one network, as with the cable plugged in and Wi-Fi on.
//!
//! Linux lets any card answer for the addresses of the others. NetworkManager asks the network whether an
//! address is taken before it uses it, hears this PC's other card, takes that for another device and leaves
//! the card without its routes. Connections to the phone then go nowhere, or over the worse of the two.

use std::collections::BTreeSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::process::Command;

use super::networks::up_addresses;

const NETWORK_MANAGER: &str = "NetworkManager";
const CONFLICT: &str = "conflict detected for IP address";
/// How far back NetworkManager's log is read, for `journalctl`.
const LOG_SINCE: &str = "-7d";
const LOG_LINES: &str = "100";

/// A card of this PC with an address on an IPv4 network.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Card {
    pub(super) name: String,
    pub(super) mac: String,
    /// The network's first address and its mask.
    pub(super) network: (Ipv4Addr, Ipv4Addr),
    /// It answers for the addresses of this PC's other cards.
    pub(super) answers_for_others: bool,
}

/// NetworkManager found an address of `card` taken by the device with the hardware address `mac`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Conflict {
    pub(super) card: String,
    pub(super) mac: String,
}

/// Cards of this PC that keep each other from working.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardClash {
    /// All on that network, sorted.
    pub cards: Vec<String>,
    /// The ones whose address was taken for another device's.
    pub cut_off: Vec<String>,
}

/// The conflicts in NetworkManager's log, one line each:
/// "… device (eno1): conflict detected for IP address 192.168.1.20 with host 02:00:00:00:00:0A".
pub(super) fn parse_conflicts(log: &str) -> Vec<Conflict> {
    log.lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(CONFLICT)?;
            let card = before.rsplit_once("device (")?.1.split_once(')')?.0;
            let mac = after.split_once(" with host ")?.1.split_whitespace().next()?;
            Some(Conflict { card: card.to_owned(), mac: mac.to_ascii_lowercase() })
        })
        .collect()
}

/// Two cards being on one network is common and mostly fine, so it takes a conflict between the two of them
/// to count, and it's over once neither answers for the other.
pub(super) fn find_clash(cards: &[Card], conflicts: &[Conflict]) -> Option<CardClash> {
    let same_network = |a: &Card, b: &Card| a.name != b.name && a.network == b.network;
    let cut_off: BTreeSet<&Card> = cards
        .iter()
        .filter(|card| {
            cards.iter().any(|other| {
                same_network(card, other)
                    && other.answers_for_others
                    && conflicts.iter().any(|c| c.card == card.name && c.mac == other.mac)
            })
        })
        .collect();
    let first = *cut_off.first()?;
    let on_that_network = |card: &&Card| card.network == first.network;
    let names = |found: BTreeSet<&str>| found.into_iter().map(str::to_owned).collect();
    Some(CardClash {
        cards: names(cards.iter().filter(on_that_network).map(|c| c.name.as_str()).collect()),
        cut_off: names(cut_off.into_iter().filter(on_that_network).map(|c| c.name.as_str()).collect()),
    })
}

/// A card's own setting counts together with the one for all cards: the higher of the two applies.
fn answers_for_others(proc_conf: &Path, card: &str) -> bool {
    let read = |name: &str| -> Option<u32> {
        fs::read_to_string(proc_conf.join(name).join("arp_ignore")).ok()?.trim().parse().ok()
    };
    match (read("all"), read(card)) {
        (Some(all), Some(own)) => all.max(own) == 0,
        _ => false,
    }
}

/// The real cards among the interfaces `addresses` names, one entry per IPv4 network a card is on.
pub(super) fn cards_among(
    addresses: impl IntoIterator<Item = (String, Ipv4Addr, Ipv4Addr)>,
    sys_class_net: &Path,
    proc_conf: &Path,
) -> Vec<Card> {
    addresses
        .into_iter()
        .filter_map(|(name, addr, mask)| {
            let folder = sys_class_net.join(&name);
            if !folder.join("device").exists() || addr.is_link_local() {
                return None;
            }
            let mac = fs::read_to_string(folder.join("address")).ok()?.trim().to_ascii_lowercase();
            let answers_for_others = answers_for_others(proc_conf, &name);
            Some(Card { name, mac, network: (addr & mask, mask), answers_for_others })
        })
        .collect()
}

fn own_cards() -> Vec<Card> {
    let addresses = up_addresses().into_iter().filter_map(|up| match (up.addr, up.netmask) {
        (Some(IpAddr::V4(addr)), Some(mask)) => Some((up.iface, addr, mask)),
        _ => None,
    });
    cards_among(addresses, Path::new("/sys/class/net"), Path::new("/proc/sys/net/ipv4/conf"))
}

/// Empty as well when this user may not read the system's log.
fn logged_conflicts() -> Vec<Conflict> {
    let output = Command::new("journalctl")
        .args(["--quiet", "--no-pager", "--output=cat", "--unit", NETWORK_MANAGER, "--since", LOG_SINCE])
        .args(["--grep", CONFLICT, "--lines", LOG_LINES])
        .output();
    output.map(|o| parse_conflicts(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// This PC's cards that keep each other from working, if NetworkManager's log says so. Blocking.
pub fn card_clash() -> Option<CardClash> {
    let cards = own_cards();
    if cards.len() < 2 {
        return None;
    }
    find_clash(&cards, &logged_conflicts())
}

/// Has each of `cards` answer for its own addresses only, now and after a restart. `None` for a name that
/// can't be an interface's: it goes into a root shell, so only 1 to 15 of `[A-Za-z0-9_.-]` pass.
pub(super) fn build_own_address_script(cards: &[String]) -> Option<String> {
    let valid = |name: &String| {
        (1..=15).contains(&name.len())
            && !name.starts_with('.')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    if cards.is_empty() || !cards.iter().all(valid) {
        return None;
    }
    let mut script = String::from("set -e; umask 022; mkdir -p /etc/sysctl.d");
    for card in cards {
        // With slashes, since a card's name can have a dot in it.
        script += &format!(
            "; printf '%s\\n' \
             '# Added by G7 Link: this network card answers for its own addresses only.' \
             '# Without it, a cable and Wi-Fi on one network can be taken for two devices with one address.' \
             'net/ipv4/conf/{card}/arp_ignore = 1' \
             'net/ipv4/conf/{card}/arp_announce = 2' \
             > /etc/sysctl.d/90-g7link-{card}.conf\
             ; echo 1 > /proc/sys/net/ipv4/conf/{card}/arp_ignore\
             ; echo 2 > /proc/sys/net/ipv4/conf/{card}/arp_announce"
        );
    }
    Some(script)
}

/// Ends the clash after the password prompt and gives the cards that lost them their routes back. Returns
/// whether it was done.
pub fn fix_card_clash() -> bool {
    let Some(clash) = card_clash() else { return false };
    let Some(script) = build_own_address_script(&clash.cards) else {
        tracing::warn!("a network card has a name the fix won't use");
        return false;
    };
    match super::super::elevated::run_elevated(Path::new("sh"), &["-c", &script]) {
        Ok(0) => {}
        Ok(code) => {
            tracing::warn!(code, "the network cards' settings couldn't be changed");
            return false;
        }
        Err(error) => {
            tracing::warn!(%error, "the network cards' settings weren't changed");
            return false;
        }
    }
    for card in &clash.cut_off {
        // Applies the card's own settings again, its routes among them; connections stay up.
        let done = Command::new("nmcli").args(["--wait", "10", "device", "reapply", card]).output();
        if !done.is_ok_and(|o| o.status.success()) {
            tracing::warn!(card, "the network card's settings couldn't be applied again");
        }
    }
    true
}
