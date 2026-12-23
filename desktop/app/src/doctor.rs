// SPDX-License-Identifier: GPL-3.0-or-later
//! The Connection Doctor: why a phone can't reach this PC, in plain words,
//! and a button to fix what can be fixed from here (the firewall, the
//! network's profile, reconnecting).
//!
//! Checks run on a worker thread (they ask the OS a few slow questions)
//! and come back as a list for the UI.

use crate::i18n::tr;
use g7link_core::{Cause, ConnectionPath, LinkState, Node, Why};
use serde::Serialize;

use crate::{
    core_host,
    sys::doctor as desktop_checks,
    why_offline::{self, PastDrop},
};

/// How many drops the list shows.
const DROPS_SHOWN: u32 = 20;

/// How a check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Ok,
    Warn,
    Fail,
}

/// One finding, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: String,
    pub outcome: Outcome,
    pub title: String,
    pub detail: String,
    /// What the fix button does (see [`fix`]), if there's one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<&'static str>,
}

/// One paired device's connection state and discovery diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFact {
    pub name: String,
    pub model: Option<String>,
    pub os: String,
    pub link: LinkState,
    pub mdns_seen_ago_secs: Option<u64>,
    /// The addresses it last announced over mDNS.
    pub mdns_addrs: Vec<std::net::SocketAddr>,
    pub dial_failures: u32,
    /// Why it is offline, checked just now.
    pub why: Option<Why>,
}

/// Tailscale on this PC: where phones reach it away from home, and whether
/// the firewall may be in the way there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailnetFact {
    pub iface: String,
    pub addr: std::net::IpAddr,
    pub port: u16,
    pub firewall: desktop_checks::TailnetFirewall,
}

/// What the OS said, gathered first so the wording can be tested.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub local_address: bool,
    pub vpn: bool,
    /// Connected networks: name, and whether it's private or domain.
    pub networks: Vec<(String, bool)>,
    /// `None` when the firewall couldn't be read.
    pub firewall: Option<desktop_checks::Firewall>,
    /// `None` when Tailscale isn't up on this PC.
    pub tailnet: Option<TailnetFact>,
    /// Paired devices: link and discovery diagnostics.
    pub devices: Vec<DeviceFact>,
    /// Optional helper tools missing from `PATH` on Linux.
    pub missing_tools: Vec<&'static str>,
    /// Linux-specific system readiness checks: `(id, title, ok, detail, fix)`.
    pub linux_checks: Vec<(String, String, bool, String, Option<&'static str>)>,
    /// The last times a device was offline, newest first. `None` when they couldn't be read.
    pub drops: Option<Vec<PastDrop>>,
}

/// Asks the OS and the core (blocking; call on a worker thread).
pub fn gather() -> Facts {
    let adapters = desktop_checks::adapters();
    let networks = desktop_checks::networks()
        .map(|list| list.into_iter().map(|n| (network_name(&n.name), n.trusted)).collect())
        .unwrap_or_default();
    let port = desktop_checks::active_node_port();
    let (firewall_kind, firewall) = desktop_checks::firewall_state(port);
    let tailnet = adapters.tailnet.map(|t| TailnetFact {
        firewall: desktop_checks::tailnet_firewall(firewall_kind, &t.iface, port),
        iface: t.iface,
        addr: t.addr,
        port,
    });
    let node = core_host::node();
    let mut devices: Vec<_> = core_host::host().hub.read(|s| {
        s.devices
            .iter()
            .map(|d| {
                let diag = node.as_ref().map(|n| n.peer_diagnostics(&d.id)).unwrap_or_default();
                let fact = DeviceFact {
                    name: d.info.name.clone(),
                    model: d.info.model.clone(),
                    os: d.info.os.clone(),
                    link: d.link.clone(),
                    mdns_seen_ago_secs: diag.mdns_seen_ago_secs,
                    mdns_addrs: diag.mdns_addrs,
                    dial_failures: diag.dial_failures,
                    why: None,
                };
                (d.id, fact)
            })
            .collect()
    });
    // Asks the system, so not while the state is locked.
    if let Some(node) = &node {
        for (id, fact) in &mut devices {
            fact.why = node.recheck_why(id);
        }
    }
    Facts {
        local_address: adapters.local_address,
        vpn: adapters.vpn,
        networks,
        firewall: Some(firewall),
        tailnet,
        devices: devices.into_iter().map(|(_, fact)| fact).collect(),
        missing_tools: desktop_checks::missing_tools(),
        linux_checks: desktop_checks::linux_checks(),
        drops: node.as_ref().and_then(past_drops),
    }
}

fn past_drops(node: &Node) -> Option<Vec<PastDrop>> {
    let drops = node
        .recent_drops(None, DROPS_SHOWN)
        .inspect_err(|error| tracing::warn!(%error, "can't read the recent drops"))
        .ok()?;
    Some(core_host::host().hub.read(|s| {
        drops
            .into_iter()
            .map(|drop| PastDrop {
                device: s.name_of(&drop.peer).unwrap_or_else(|| drop.peer.short()),
                cause: drop.cause,
                started: drop.started,
                ended: drop.ended,
            })
            .collect()
    }))
}

/// A network's name as people say it. A network still being identified is
/// called "Loading..." (or "Identifying..."), which says nothing.
fn network_name(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name.ends_with("...") || name.ends_with('…') {
        tr!("Doctor", "This network")
    } else {
        name.to_owned()
    }
}

fn check(
    id: &str,
    outcome: Outcome,
    title: impl Into<String>,
    detail: impl Into<String>,
    fix: Option<&'static str>,
) -> Check {
    Check { id: id.into(), outcome, title: title.into(), detail: detail.into(), fix }
}

fn match_oem(raw: &str) -> Option<(&'static str, String)> {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("samsung") || lower.contains("galaxy") || lower.contains("sm-") {
        Some((
            "Samsung",
            tr!(
                "Doctor",
                "On Samsung: open Settings → Apps → G7 Link → Battery and choose Unrestricted, then in \
             Device care → Battery → Background usage limits make sure G7 Link is never put to sleep."
            ),
        ))
    } else if lower.contains("xiaomi") || lower.contains("redmi") || lower.contains("poco") {
        Some((
            "Xiaomi",
            tr!(
                "Doctor",
                "On Xiaomi / HyperOS / MIUI: open Settings → Apps → Manage apps → G7 Link, turn on \
             Autostart, and set Battery saver to No restrictions."
            ),
        ))
    } else if lower.contains("oneplus") {
        Some((
            "OnePlus",
            tr!(
                "Doctor",
                "On OnePlus / OxygenOS: open Settings → Apps → App management → G7 Link → Battery usage and \
             turn on Allow background activity and Allow auto-launch."
            ),
        ))
    } else if lower.contains("oppo") || lower.contains("realme") || lower.contains("rmx") {
        Some((
            "Oppo / Realme",
            tr!(
                "Doctor",
                "On Oppo / Realme: open Settings → Apps → App management → G7 Link → Battery usage and turn \
             on Allow background activity and Allow auto-launch."
            ),
        ))
    } else if lower.contains("vivo") || lower.contains("iqoo") {
        Some((
            "Vivo",
            tr!(
                "Doctor",
                "On Vivo / OriginOS / Funtouch: open Settings → Battery → Background power consumption \
             management → G7 Link and choose Unrestricted, and allow Autostart."
            ),
        ))
    } else if lower.contains("huawei") || lower.contains("honor") {
        Some((
            "Huawei",
            tr!(
                "Doctor",
                "On Huawei / Honor: open Settings → Battery → App launch, turn off Manage automatically for \
             G7 Link, and keep Auto-launch, Secondary launch, and Run in background on."
            ),
        ))
    } else if lower.contains("pixel") || lower.contains("google") {
        Some((
            "Pixel",
            tr!(
                "Doctor",
                "On Pixel: open Settings → Apps → See all apps → G7 Link → App battery usage, tap Allow \
             background usage, and choose Unrestricted."
            ),
        ))
    } else {
        None
    }
}

/// Returns the `(oem_label, guide_text)` for a phone's manufacturer when recognized.
pub fn oem_battery_guide(model: Option<&str>, name: &str) -> Option<(&'static str, String)> {
    model.and_then(match_oem).or_else(|| match_oem(name))
}

/// The findings, most important first.
pub fn diagnose(facts: &Facts, now_secs: i64) -> Vec<Check> {
    let mut checks = Vec::new();

    // The network itself.
    if !facts.local_address {
        checks.push(check(
            "network",
            Outcome::Fail,
            tr!("Doctor", "This PC isn't on a network"),
            tr!("Doctor", "Connect it to the same Wi-Fi or wired network as your phone."),
            None,
        ));
    } else {
        let title = match facts.networks.first() {
            Some((name, _)) if *name != tr!("Doctor", "This network") => {
                tr!("Doctor", "Connected to %1", name)
            }
            _ => tr!("Doctor", "Connected to a network"),
        };
        checks.push(check("network", Outcome::Ok, title, "", None));
    }
    if let Some(why) = facts.devices.iter().filter_map(|d| d.why).find(|w| w.cause == Cause::OwnNoRoute) {
        checks.push(check(
            "route",
            Outcome::Fail,
            tr!("Doctor", "This PC has lost the route to its own network"),
            why_offline::route_advice(why.on_wifi),
            None,
        ));
    }
    if let Some((name, _)) = facts.networks.iter().find(|(_, trusted)| !trusted) {
        let profile_detail = tr!(
            "Doctor",
            "On public networks the firewall keeps other devices from finding this PC. If it's your home or work \
             network, open network settings and set its firewall zone to Home or Trusted."
        );
        checks.push(check(
            "profile",
            Outcome::Warn,
            tr!("Doctor", "%1 is set as a public network", name),
            profile_detail,
            Some("network-settings"),
        ));
    }

    // The firewall.
    match facts.firewall {
        None => {}
        Some(f) if !f.on => {
            let title = tr!("Doctor", "The firewall is off for this network");
            checks.push(check("firewall", Outcome::Ok, title, "", None));
        }
        Some(f) if f.blocked => {
            let (title, detail) = (
                tr!("Doctor", "The firewall blocks G7 Link"),
                tr!(
                    "Doctor",
                    "A firewall rule blocks incoming G7 Link connections. Allow it, and your phone can connect."
                ),
            );
            checks.push(check("firewall", Outcome::Fail, title, detail, Some("firewall")));
        }
        Some(f) if !f.allowed => {
            let title = tr!("Doctor", "G7 Link isn't allowed through the firewall");
            checks.push(check(
                "firewall",
                Outcome::Warn,
                title,
                tr!("Doctor", "Your phone may not be able to connect. Allow it once here."),
                Some("firewall"),
            ));
        }
        Some(_) => {
            let title = tr!("Doctor", "The firewall lets your phone connect");
            checks.push(check("firewall", Outcome::Ok, title, "", None));
        }
    }

    // Away from home, through Tailscale. Whether ufw blocks its interface at
    // all isn't known (Tailscale's own rules may come first), hence "may".
    if let Some(t) = &facts.tailnet {
        use desktop_checks::TailnetFirewall;
        let may_block = tr!("Doctor", "The firewall may block your phone on Tailscale");
        let finding = match t.firewall {
            TailnetFirewall::Open => check(
                "tailscale",
                Outcome::Ok,
                tr!("Doctor", "Away from home, your phone reaches this PC through Tailscale"),
                tr!("Doctor", "At %1.", t.addr),
                None,
            ),
            TailnetFirewall::Ufw => check(
                "tailscale",
                Outcome::Warn,
                may_block,
                tr!(
                    "Doctor",
                    "Away from home your phone reaches this PC at %1. Allow G7 Link on %2 once here.",
                    t.addr,
                    t.iface
                ),
                Some("firewall-tailscale"),
            ),
            TailnetFirewall::Firewalld | TailnetFirewall::Nftables => check(
                "tailscale",
                Outcome::Warn,
                may_block,
                tr!(
                    "Doctor",
                    "Away from home your phone reaches this PC at %1. Allow UDP port %3 on %2 in your firewall.",
                    t.addr,
                    t.iface,
                    t.port
                ),
                (t.firewall == TailnetFirewall::Firewalld).then_some("firewall-settings"),
            ),
        };
        checks.push(finding);
    }

    if facts.vpn {
        checks.push(check(
            "vpn",
            Outcome::Warn,
            tr!("Doctor", "A VPN is on"),
            tr!("Doctor", "VPNs often keep devices on your network from reaching this PC. If your phone can't connect, try \
             turning it off."),
            None,
        ));
    }

    if !facts.missing_tools.is_empty() {
        let list = facts.missing_tools.join(", ");
        checks.push(check(
            "linux-tools",
            Outcome::Warn,
            format!("Optional helper tools not found: {list}"),
            format!(
                "Install {list} with your package manager for background clipboard sync and opening files or links."
            ),
            None,
        ));
    }

    for (id, title, ok, detail, fix) in &facts.linux_checks {
        checks.push(check(
            id,
            if *ok { Outcome::Ok } else { Outcome::Warn },
            title.clone(),
            detail.clone(),
            *fix,
        ));
    }

    // Each phone.
    for (i, d) in facts.devices.iter().enumerate() {
        let name = &d.name;
        // Reached only through the relay or Tailscale while it announces
        // itself here: the direct path on this network was refused.
        let ap_isolated = (!matches!(d.link, LinkState::Online { .. })
            || matches!(
                d.link,
                LinkState::Online { path: ConnectionPath::Relay | ConnectionPath::Tailscale, .. }
            ))
            && d.mdns_seen_ago_secs.is_some_and(|s| s <= 120)
            && d.dial_failures >= 1;
        // A network numbered outside the private ranges (#131): G7 Link
        // before 0.1.5 refused it without Connect over mobile data, which
        // looks the same from here as a router keeping devices apart.
        let direct =
            matches!(d.link, LinkState::Online { path: ConnectionPath::Lan | ConnectionPath::Usb, .. });
        let outside_private = !direct
            && d.mdns_seen_ago_secs.is_some_and(|s| s <= 120)
            && !d.mdns_addrs.is_empty()
            && d.mdns_addrs.iter().all(|a| !g7link_core::is_lan_ip(a.ip()));
        if outside_private {
            let id = if i == 0 { "outside-private".to_owned() } else { format!("outside-private-{i}") };
            let outcome =
                if matches!(d.link, LinkState::Online { .. }) { Outcome::Warn } else { Outcome::Fail };
            checks.push(check(
                &id,
                outcome,
                tr!("Doctor", "%1 is on this Wi-Fi at an address outside the usual home ranges", name),
                tr!(
                    "Doctor",
                    "%1 announces itself at %2, which isn't in a private range such as 192.168.x.x. \
                     G7 Link connects on such a network once both apps are up to date. Until then, \
                     turn on Connect over mobile data on both, or connect with a USB cable.",
                    name,
                    d.mdns_addrs[0].ip()
                ),
                Some("reconnect"),
            ));
        } else if ap_isolated {
            let ap_id = if i == 0 { "ap-isolation".to_owned() } else { format!("ap-isolation-{i}") };
            let outcome =
                if matches!(d.link, LinkState::Online { .. }) { Outcome::Warn } else { Outcome::Fail };
            checks.push(check(
                &ap_id,
                outcome,
                tr!(
                    "Doctor",
                    "%1 is on this Wi-Fi, but the router blocks direct connections (AP isolation)",
                    name
                ),
                tr!(
                    "Doctor",
                    "This PC can see %1 announce itself on the network, but the router is blocking \
                     devices from talking directly to each other (often called AP Isolation, Client \
                     Isolation, or Guest Wi-Fi). Move both devices off any Guest Wi-Fi network, turn off AP \
                     / Client Isolation in your router's Wi-Fi settings, or connect with a USB cable.",
                    name
                ),
                Some("reconnect"),
            ));
        }

        let id = format!("device{i}");
        let finding = match &d.link {
            LinkState::Online { path, rtt_ms } => {
                let how = match path {
                    ConnectionPath::Lan => tr!("Doctor", "On this network"),
                    ConnectionPath::Usb => tr!("Doctor", "On USB"),
                    ConnectionPath::Relay => tr!("Doctor", "While away"),
                    ConnectionPath::Tailscale => tr!("Doctor", "Over Tailscale"),
                };
                check(
                    &id,
                    Outcome::Ok,
                    tr!("Doctor", "%1 is connected", name),
                    tr!("Doctor", "%1 · %2 ms", how, rtt_ms),
                    None,
                )
            }
            LinkState::Connecting => check(
                &id,
                Outcome::Warn,
                tr!("Doctor", "Connecting to %1…", name),
                tr!("Doctor", "This usually takes a few seconds."),
                None,
            ),
            LinkState::Offline { last_seen } => {
                let seen = last_seen.map_or_else(
                    || tr!("Doctor", "It hasn't connected yet."),
                    |at| tr!("Doctor", "Last seen %1.", ago(now_secs - at)),
                );
                let detail = match d.why.and_then(|why| why_offline::sentence(&why, name)) {
                    Some(reason) => format!("{seen} {reason}"),
                    None => tr!(
                        "Doctor",
                        "%1 Open G7 Link on the phone and keep both on the same network. If the phone \
                         asks to run in the background, allow it.",
                        seen
                    ),
                };
                check(
                    &id,
                    Outcome::Warn,
                    tr!("Doctor", "%1 isn't connected", name),
                    detail,
                    Some("reconnect"),
                )
            }
        };
        checks.push(finding);

        if matches!(d.link, LinkState::Offline { .. })
            && (d.os.eq_ignore_ascii_case("android") || d.os.is_empty())
            && let Some((oem, guide)) = oem_battery_guide(d.model.as_deref(), name)
        {
            checks.push(check(
                &format!("oem-battery-{i}"),
                Outcome::Warn,
                tr!("Doctor", "Keep %1 reachable in the background (%2)", name, oem),
                guide,
                None,
            ));
        }
    }

    // Failures first, then warnings, then what's fine (stable within each).
    checks.sort_by_key(|c| match c.outcome {
        Outcome::Fail => 0,
        Outcome::Warn => 1,
        Outcome::Ok => 2,
    });
    checks
}

fn ago(seconds: i64) -> String {
    let minutes = seconds / 60;
    match minutes {
        ..=0 => tr!("Doctor", "just now"),
        1 => tr!("Doctor", "a minute ago"),
        2..=59 => tr!("Doctor", "%1 minutes ago", minutes),
        60..=119 => tr!("Doctor", "an hour ago"),
        120..=1439 => tr!("Doctor", "%1 hours ago", minutes / 60),
        _ => tr!("Doctor", "%1 days ago", minutes / 1440),
    }
}

/// Runs a fix (blocking: the firewall one waits for the elevation prompt).
/// Returns whether anything was done.
pub fn fix(id: &str) -> bool {
    match id {
        "firewall" => {
            let Ok(exe) = std::env::current_exe() else {
                return desktop_checks::open_firewall_settings();
            };
            let fixed = match desktop_checks::fix_firewall(&exe) {
                Ok(true) => desktop_checks::firewall(&exe).map(|f| f.allowed && !f.blocked).unwrap_or(true),
                Ok(false) => false,
                Err(e) => {
                    tracing::warn!(error = %e, "can't change the firewall");
                    false
                }
            };
            if !fixed {
                let _ = desktop_checks::open_firewall_settings();
            }
            true
        }
        "firewall-tailscale" => desktop_checks::fix_firewall_tailnet(),
        "firewall-settings" => desktop_checks::open_firewall_settings(),
        "network-settings" => desktop_checks::open_network_settings(),
        "reconnect" => {
            if let Some(node) = core_host::node() {
                core_host::spawn(async move { node.refresh().await });
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device_fact(name: &str, link: LinkState) -> DeviceFact {
        DeviceFact {
            name: name.into(),
            model: None,
            os: "android".into(),
            link,
            mdns_seen_ago_secs: None,
            mdns_addrs: Vec::new(),
            dial_failures: 0,
            why: None,
        }
    }

    fn facts() -> Facts {
        Facts {
            local_address: true,
            vpn: false,
            networks: vec![("Home".into(), true)],
            firewall: Some(desktop_checks::Firewall { on: true, allowed: true, blocked: false }),
            tailnet: None,
            devices: vec![device_fact("Pixel", LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 4 })],
            missing_tools: Vec::new(),
            linux_checks: Vec::new(),
            drops: None,
        }
    }

    fn tailnet(firewall: desktop_checks::TailnetFirewall) -> Option<TailnetFact> {
        Some(TailnetFact {
            iface: "tailscale0".into(),
            addr: "100.78.127.19".parse().unwrap(),
            port: 41641,
            firewall,
        })
    }

    #[test]
    fn tailscale_open_says_how_phones_reach_this_pc_right_after_the_firewall() {
        let mut f = facts();
        f.tailnet = tailnet(desktop_checks::TailnetFirewall::Open);
        let checks = diagnose(&f, 0);
        assert!(checks.iter().all(|c| c.outcome == Outcome::Ok), "{checks:?}");
        let at = checks.iter().position(|c| c.id == "tailscale").expect("tailscale check");
        assert_eq!(checks[at - 1].id, "firewall");
        assert_eq!(checks[at].title, "Away from home, your phone reaches this PC through Tailscale");
        assert_eq!(checks[at].detail, "At 100.78.127.19.");
        assert_eq!(checks[at].fix, None);
    }

    #[test]
    fn tailscale_behind_ufw_offers_to_allow_it() {
        let mut f = facts();
        f.tailnet = tailnet(desktop_checks::TailnetFirewall::Ufw);
        let checks = diagnose(&f, 0);
        let ts = checks.iter().find(|c| c.id == "tailscale").expect("tailscale check");
        assert_eq!(ts.outcome, Outcome::Warn);
        assert_eq!(ts.title, "The firewall may block your phone on Tailscale");
        assert_eq!(
            ts.detail,
            "Away from home your phone reaches this PC at 100.78.127.19. Allow G7 Link on tailscale0 once here."
        );
        assert_eq!(ts.fix, Some("firewall-tailscale"));
    }

    #[test]
    fn tailscale_behind_firewalld_or_nftables_names_the_port() {
        let mut f = facts();
        f.tailnet = tailnet(desktop_checks::TailnetFirewall::Firewalld);
        let checks = diagnose(&f, 0);
        let ts = checks.iter().find(|c| c.id == "tailscale").expect("tailscale check");
        assert_eq!(ts.outcome, Outcome::Warn);
        assert_eq!(ts.title, "The firewall may block your phone on Tailscale");
        assert_eq!(
            ts.detail,
            "Away from home your phone reaches this PC at 100.78.127.19. Allow UDP port 41641 on tailscale0 in your firewall."
        );
        assert_eq!(ts.fix, Some("firewall-settings"));

        f.tailnet = tailnet(desktop_checks::TailnetFirewall::Nftables);
        let checks = diagnose(&f, 0);
        let ts = checks.iter().find(|c| c.id == "tailscale").expect("tailscale check");
        assert_eq!(ts.outcome, Outcome::Warn);
        assert!(ts.detail.contains("Allow UDP port 41641 on tailscale0"), "{}", ts.detail);
        assert_eq!(ts.fix, None);
    }

    #[test]
    fn no_tailscale_interface_no_tailscale_check() {
        let checks = diagnose(&facts(), 0);
        assert!(!checks.iter().any(|c| c.id == "tailscale"), "{checks:?}");
    }

    fn outcomes(checks: &[Check]) -> Vec<(&str, Outcome)> {
        checks.iter().map(|c| (c.id.as_str(), c.outcome)).collect()
    }

    #[test]
    fn all_well() {
        let checks = diagnose(&facts(), 0);
        assert!(checks.iter().all(|c| c.outcome == Outcome::Ok), "{checks:?}");
        assert_eq!(checks[0].title, "Connected to Home");
        assert_eq!(checks.last().unwrap().detail, "On this network · 4 ms");
    }

    #[test]
    fn problems_come_first_with_fixes() {
        let mut f = facts();
        f.networks = vec![("Cafe".into(), false)];
        f.firewall = Some(desktop_checks::Firewall { on: true, allowed: true, blocked: true });
        f.vpn = true;
        f.devices = vec![device_fact("Phone", LinkState::Offline { last_seen: Some(1_000) })];
        let checks = diagnose(&f, 1_000 + 3 * 3600);
        assert_eq!(
            outcomes(&checks),
            [
                ("firewall", Outcome::Fail),
                ("profile", Outcome::Warn),
                ("vpn", Outcome::Warn),
                ("device0", Outcome::Warn),
                ("network", Outcome::Ok)
            ]
        );
        assert_eq!(checks[0].fix, Some("firewall"));
        assert_eq!(checks[1].fix, Some("network-settings"));
        assert!(checks[3].detail.starts_with("Last seen 3 hours ago."), "{}", checks[3].detail);
        assert_eq!(checks[3].fix, Some("reconnect"));
    }

    fn why(cause: Cause) -> Why {
        Why { cause, own_net_ok: false, on_wifi: false, on_peer: false }
    }

    #[test]
    fn a_known_reason_replaces_the_general_advice() {
        let mut f = facts();
        f.devices = vec![device_fact("Phone", LinkState::Offline { last_seen: Some(1_000) })];
        let detail = |f: &Facts| {
            let checks = diagnose(f, 1_000 + 3 * 3600);
            let device = checks.iter().find(|c| c.id == "device0").expect("device check");
            assert_eq!(device.outcome, Outcome::Warn);
            assert_eq!(device.title, "Phone isn't connected");
            assert_eq!(device.fix, Some("reconnect"));
            device.detail.clone()
        };
        let general = "Last seen 3 hours ago. Open G7 Link on the phone and keep both on the same network. \
                       If the phone asks to run in the background, allow it.";
        assert_eq!(detail(&f), general);
        f.devices[0].why = Some(why(Cause::PeerAsleep));
        assert_eq!(detail(&f), "Last seen 3 hours ago. Phone went to sleep.");
        // One that only the list of drops names says nothing here.
        f.devices[0].why = Some(why(Cause::PeerNoNetwork));
        assert_eq!(detail(&f), general);
    }

    #[test]
    fn a_lost_route_is_a_problem_of_this_pc() {
        let mut f = facts();
        f.devices = vec![
            device_fact("Phone", LinkState::Offline { last_seen: Some(900) }),
            device_fact("Tablet", LinkState::Offline { last_seen: Some(900) }),
        ];
        f.devices[0].why = Some(why(Cause::PeerAsleep));
        assert!(!diagnose(&f, 1_000).iter().any(|c| c.id == "route"));

        f.devices[1].why = Some(Why { on_wifi: true, ..why(Cause::OwnNoRoute) });
        let checks = diagnose(&f, 1_000);
        assert_eq!(checks[0].id, "route", "{checks:?}");
        assert_eq!(checks[0].outcome, Outcome::Fail);
        assert_eq!(checks[0].title, "This PC has lost the route to its own network");
        assert_eq!(checks[0].detail, why_offline::route_advice(true));
        assert_eq!(checks[0].fix, None);

        // Once, however many devices it keeps away.
        f.devices[0].why = Some(why(Cause::OwnNoRoute));
        assert_eq!(diagnose(&f, 1_000).iter().filter(|c| c.id == "route").count(), 1);
    }

    #[test]
    fn ap_isolation_detected_when_mdns_seen_and_direct_dial_fails() {
        let mut f = facts();
        f.devices = vec![DeviceFact {
            name: "Galaxy S24".into(),
            model: Some("SM-S921B".into()),
            os: "android".into(),
            link: LinkState::Offline { last_seen: Some(900) },
            mdns_seen_ago_secs: Some(15),
            mdns_addrs: vec!["192.168.1.55:4242".parse().unwrap()],
            dial_failures: 2,
            why: None,
        }];
        let checks = diagnose(&f, 1_000);
        let ap = checks.iter().find(|c| c.id == "ap-isolation").expect("ap-isolation check present");
        assert_eq!(ap.outcome, Outcome::Fail);
        assert!(ap.title.contains("AP isolation"), "{}", ap.title);
        assert!(ap.detail.contains("Guest Wi-Fi"), "{}", ap.detail);
        assert_eq!(ap.fix, Some("reconnect"));

        // Relay-connected with recent mDNS and failed direct dial warns about AP isolation.
        f.devices[0].link = LinkState::Online { path: ConnectionPath::Relay, rtt_ms: 48 };
        let checks_relay = diagnose(&f, 1_000);
        let ap_relay =
            checks_relay.iter().find(|c| c.id == "ap-isolation").expect("ap-isolation warn on relay");
        assert_eq!(ap_relay.outcome, Outcome::Warn);

        // A phone announcing only a public address is a network outside the
        // private ranges (#131), not AP isolation.
        f.devices[0].link = LinkState::Offline { last_seen: Some(900) };
        f.devices[0].mdns_addrs = vec!["192.1.1.208:49806".parse().unwrap()];
        let checks_public = diagnose(&f, 1_000);
        assert!(!checks_public.iter().any(|c| c.id == "ap-isolation"));
        let outside =
            checks_public.iter().find(|c| c.id == "outside-private").expect("outside-private check present");
        assert_eq!(outside.outcome, Outcome::Fail);
        assert!(outside.detail.contains("192.1.1.208"), "{}", outside.detail);
        // Once it's connected on this network, there's nothing to report.
        f.devices[0].link = LinkState::Online { path: ConnectionPath::Lan, rtt_ms: 4 };
        assert!(!diagnose(&f, 1_000).iter().any(|c| c.id == "outside-private"));
        f.devices[0].link = LinkState::Online { path: ConnectionPath::Relay, rtt_ms: 48 };
        f.devices[0].mdns_addrs = vec!["192.168.1.55:4242".parse().unwrap()];

        // Stale mDNS (> 120s) does not trigger AP isolation.
        f.devices[0].mdns_seen_ago_secs = Some(121);
        let checks_stale = diagnose(&f, 1_000);
        assert!(!checks_stale.iter().any(|c| c.id == "ap-isolation"));
    }

    #[test]
    fn oem_battery_guides_match_all_seven_manufacturers_individually() {
        let cases = [
            (Some("SM-S928B"), "Phone", "Samsung", "Device care"),
            (Some("23127PN0CC"), "Xiaomi 14", "Xiaomi", "HyperOS / MIUI"),
            (Some("CPH2581"), "OnePlus 12", "OnePlus", "OxygenOS"),
            (Some("RMX3888"), "My Phone", "Oppo / Realme", "On Oppo / Realme:"),
            (Some("V2307A"), "vivo X100", "Vivo", "OriginOS / Funtouch"),
            (Some("ALN-AL00"), "Huawei Mate 60", "Huawei", "On Huawei / Honor:"),
            (Some("Pixel 9 Pro"), "Phone", "Pixel", "On Pixel:"),
        ];
        for (model, name, expected_oem, expected_snippet) in cases {
            let (oem, guide) = oem_battery_guide(model, name)
                .unwrap_or_else(|| panic!("expected guide for {model:?} / {name}"));
            assert_eq!(oem, expected_oem);
            assert!(guide.contains(expected_snippet), "{oem}: {guide}");

            let mut f = facts();
            f.devices = vec![DeviceFact {
                name: name.into(),
                model: model.map(str::to_owned),
                os: "android".into(),
                link: LinkState::Offline { last_seen: Some(500) },
                mdns_seen_ago_secs: None,
                mdns_addrs: Vec::new(),
                dial_failures: 0,
                why: None,
            }];
            let checks = diagnose(&f, 600);
            let oem_checks: Vec<_> = checks.iter().filter(|c| c.id.starts_with("oem-battery-")).collect();
            assert_eq!(oem_checks.len(), 1, "only the matching OEM's guide is shown");
            assert_eq!(oem_checks[0].outcome, Outcome::Warn);
            assert!(oem_checks[0].title.contains(expected_oem), "{}", oem_checks[0].title);
            assert!(oem_checks[0].detail.contains(expected_snippet), "{}", oem_checks[0].detail);
        }
    }

    #[test]
    fn no_network_and_no_allow_rule() {
        let mut f = facts();
        f.local_address = false;
        f.firewall = Some(desktop_checks::Firewall { on: true, allowed: false, blocked: false });
        let checks = diagnose(&f, 0);
        assert_eq!(checks[0].title, "This PC isn't on a network");
        assert_eq!(checks[1].outcome, Outcome::Warn);
        assert_eq!(checks[1].fix, Some("firewall"));
    }

    #[test]
    fn networks_being_identified_get_a_plain_name() {
        assert_eq!(network_name("Loading..."), "This network");
        assert_eq!(network_name("Identifying…"), "This network");
        assert_eq!(network_name("Home 5G"), "Home 5G");
        let mut f = facts();
        f.networks = vec![("This network".into(), false)];
        let checks = diagnose(&f, 0);
        assert_eq!(checks[0].title, "This network is set as a public network");
        let network = checks.iter().find(|c| c.id == "network").unwrap();
        assert_eq!(network.title, "Connected to a network");
    }

    #[test]
    fn times_read_naturally() {
        assert_eq!(ago(10), "just now");
        assert_eq!(ago(90), "a minute ago");
        assert_eq!(ago(600), "10 minutes ago");
        assert_eq!(ago(5400), "an hour ago");
        assert_eq!(ago(3 * 86400), "3 days ago");
    }

    #[test]
    fn includes_linux_readiness_checks_and_platform_titles() {
        let mut f = facts();
        f.linux_checks = vec![
            (
                "linux-appindicator".into(),
                "GNOME system tray extension not detected".into(),
                false,
                "Install gnome-shell-extension-appindicator".into(),
                None,
            ),
            (
                "linux-fuse".into(),
                "Phone storage can open in your file manager".into(),
                true,
                String::new(),
                None,
            ),
        ];
        let checks = diagnose(&f, 0);
        let fw = checks.iter().find(|c| c.id == "firewall").expect("firewall check");
        assert_eq!(fw.title, "The firewall lets your phone connect");
        let appind = checks.iter().find(|c| c.id == "linux-appindicator").expect("appindicator check");
        assert_eq!(appind.outcome, Outcome::Warn);
        let fuse = checks.iter().find(|c| c.id == "linux-fuse").expect("fuse check");
        assert_eq!(fuse.outcome, Outcome::Ok);
    }
}
