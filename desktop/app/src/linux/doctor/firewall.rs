// SPDX-License-Identifier: GPL-3.0-or-later
//! The firewall: which one is on, whether it lets phones in on the node's port and on
//! Tailscale, and what opens it.

use std::fs;
use std::io::Result;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};

use super::networks::interfaces;
use super::tools::has_command;
use super::{DEFAULT_PORT, MDNS_PORT, active_node_port};

/// The installer's or the Tailscale fix's note that G7 Link is allowed in on
/// Tailscale's interface: `<interface> <port>` lines.
const TAILNET_MARKER: &str = "firewall_tailnet";

/// The node port the firewall fix opened in this run (0: none), in case its
/// note couldn't be written.
static FIREWALL_VERIFIED: AtomicU16 = AtomicU16::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Firewall {
    pub on: bool,
    pub allowed: bool,
    pub blocked: bool,
}

/// Which firewall is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirewallKind {
    Ufw,
    Firewalld,
    Nftables,
}

/// Whether the firewall lets phones in on Tailscale's interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailnetFirewall {
    /// The firewall is off, or it lets G7 Link in there.
    Open,
    /// ufw is on, with no note of a rule for the interface and port.
    Ufw,
    /// firewalld's zone for the interface doesn't allow the port.
    Firewalld,
    /// nftables, whose rules the app can't judge.
    Nftables,
}

/// The ports the firewall fixes open for G7 Link: the default one and the
/// node's.
pub(super) fn opened_ports(node_port: u16) -> Vec<u16> {
    let mut ports = vec![DEFAULT_PORT];
    if node_port != DEFAULT_PORT && node_port != MDNS_PORT && node_port > 0 {
        ports.push(node_port);
    }
    ports
}

fn record_firewall_verified(node_port: u16) {
    FIREWALL_VERIFIED.store(node_port, Ordering::SeqCst);
    let verified_path = crate::core_host::host().data_dir.join("firewall_verified");
    let lines: String = opened_ports(node_port).iter().map(|p| format!("{p}\n")).collect();
    if let Err(error) = crate::atomic_file::write(&verified_path, lines.as_bytes()) {
        tracing::warn!(%error, "can't note the firewall rule");
    }
}

fn is_firewall_verified(port: u16) -> bool {
    if port != 0 && FIREWALL_VERIFIED.load(Ordering::SeqCst) == port {
        return true;
    }
    let verified_path = crate::core_host::host().data_dir.join("firewall_verified");
    fs::read_to_string(verified_path).is_ok_and(|content| verified_lists_port(&content, port))
}

/// Whether the note that the firewall was opened (one port per line) names
/// `port`. Only the port in use counts.
pub fn verified_lists_port(content: &str, port: u16) -> bool {
    port != 0 && content.lines().any(|l| l.trim().parse::<u16>().ok() == Some(port))
}

pub fn parse_ufw_status_for_port(output: &str, port: u16) -> Option<Firewall> {
    let lower = output.to_ascii_lowercase();
    if lower.contains("status: inactive") {
        return Some(Firewall { on: false, allowed: true, blocked: false });
    }
    if !lower.contains("status: active") {
        return None;
    }

    let port_str = port.to_string();
    let port_tcp = format!("{port}/tcp");
    let port_udp = format!("{port}/udp");
    let port_colon = format!("{port}:");

    let mut tcp_allowed = false;
    let mut udp_allowed = false;
    let mut blocked = false;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("Status:")
            || trimmed.starts_with("To ")
            || trimmed.starts_with("--")
        {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        let port_spec = tokens[0].to_ascii_lowercase();
        let touches_port = port_spec == port_str
            || port_spec == port_tcp
            || port_spec == port_udp
            || port_spec.starts_with(&port_colon);
        if !touches_port {
            continue;
        }
        let upper_line = trimmed.to_ascii_uppercase();
        if upper_line.contains("DENY") || upper_line.contains("REJECT") {
            blocked = true;
        } else if upper_line.contains("ALLOW") {
            if port_spec == port_str {
                tcp_allowed = true;
                udp_allowed = true;
            } else if port_spec == port_tcp || port_spec.ends_with("/tcp") {
                tcp_allowed = true;
            } else if port_spec == port_udp || port_spec.ends_with("/udp") {
                udp_allowed = true;
            }
        }
    }

    let allowed = !blocked && tcp_allowed && udp_allowed;
    Some(Firewall { on: true, allowed, blocked })
}

pub fn parse_firewalld_output_for_port(state: &str, ports: &str, rich_rules: &str, port: u16) -> Firewall {
    if !state.trim().eq_ignore_ascii_case("running") {
        return Firewall { on: false, allowed: true, blocked: false };
    }
    let port_tcp = format!("{port}/tcp");
    let port_dash = format!("{port}-");
    let port_attr = format!("port=\"{port}\"");

    let mut blocked = false;
    let mut rich_allowed = false;
    for line in rich_rules.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains(&port_attr) {
            if lower.contains("reject") || lower.contains("drop") {
                blocked = true;
            } else if lower.contains("accept") {
                rich_allowed = true;
            }
        }
    }

    let port_allowed =
        ports.split_whitespace().any(|p| p.eq_ignore_ascii_case(&port_tcp) || p.starts_with(&port_dash));
    Firewall { on: true, allowed: !blocked && (port_allowed || rich_allowed), blocked }
}

fn check_ufw_config_fallback(port: u16) -> Option<Firewall> {
    let conf = fs::read_to_string("/etc/ufw/ufw.conf").ok()?;
    let enabled = conf.lines().any(|l| {
        let t = l.trim();
        t.eq_ignore_ascii_case("ENABLED=yes") || t.eq_ignore_ascii_case("ENABLED=\"yes\"")
    });
    if !enabled {
        return Some(Firewall { on: false, allowed: true, blocked: false });
    }
    let port_str = port.to_string();
    for rules_path in ["/etc/ufw/user.rules", "/lib/ufw/user.rules"] {
        if let Ok(rules) = fs::read_to_string(rules_path) {
            let touches = |l: &str| l.contains(&port_str);
            let has_drop =
                rules.lines().any(|l| touches(l) && (l.contains("-j DROP") || l.contains("-j REJECT")));
            let has_accept = rules.lines().any(|l| touches(l) && l.contains("-j ACCEPT"));
            return Some(Firewall { on: true, allowed: !has_drop && has_accept, blocked: has_drop });
        }
    }
    // Non-root users cannot read `/etc/ufw/user.rules` (0640 root:root); consult verified state.
    Some(Firewall { on: true, allowed: is_firewall_verified(port), blocked: false })
}

fn is_service_active(service: &str) -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", service])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn firewall(_exe: &Path) -> Result<Firewall> {
    Ok(firewall_state(active_node_port()).1)
}

/// The firewall's state for the node's `port`, and which firewall it is
/// (`None` when none is on).
pub fn firewall_state(port: u16) -> (Option<FirewallKind>, Firewall) {
    let kind_of = |fw: Firewall, kind| (fw.on.then_some(kind), fw);

    // 1. Try ufw status
    if let Ok(out) = Command::new("ufw").arg("status").output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Some(fw) = parse_ufw_status_for_port(&stdout, port) {
            return kind_of(fw, FirewallKind::Ufw);
        }
    }
    if is_service_active("ufw")
        && let Some(fw) = check_ufw_config_fallback(port)
    {
        return kind_of(fw, FirewallKind::Ufw);
    }

    // 2. Try firewalld (firewall-cmd --state, --list-ports, --list-rich-rules)
    if let Ok(state_out) = Command::new("firewall-cmd").arg("--state").output() {
        let state_str = String::from_utf8_lossy(&state_out.stdout);
        if state_str.trim().eq_ignore_ascii_case("running") {
            let ports_str = Command::new("firewall-cmd")
                .arg("--list-ports")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let rich_str = Command::new("firewall-cmd")
                .arg("--list-rich-rules")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let mut fw = parse_firewalld_output_for_port(&state_str, &ports_str, &rich_str, port);
            if !fw.allowed && !fw.blocked && is_firewall_verified(port) {
                fw.allowed = true;
            }
            return kind_of(fw, FirewallKind::Firewalld);
        }
    }

    // 3. Try nftables
    if is_service_active("nftables") {
        let ruleset = Command::new("nft")
            .args(["list", "ruleset"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .or_else(|| fs::read_to_string("/etc/nftables.conf").ok());
        if let Some(conf) = ruleset {
            let lower = conf.to_ascii_lowercase();
            let has_policy_drop = lower.contains("policy drop");
            let port_str = port.to_string();
            let has_port = lower.contains(&port_str);
            if has_policy_drop || has_port {
                let verified = is_firewall_verified(port);
                let fw = Firewall { on: true, allowed: has_port || verified, blocked: false };
                return kind_of(fw, FirewallKind::Nftables);
            }
        }
    }

    (None, Firewall { on: false, allowed: true, blocked: false })
}

/// Whether the firewall lets phones in on Tailscale's interface `iface` to
/// the node's `port`. The app can't read ufw's rules without root, so there
/// only the installer's or the fix's note counts.
pub fn tailnet_firewall(kind: Option<FirewallKind>, iface: &str, port: u16) -> TailnetFirewall {
    let Some(kind) = kind else { return TailnetFirewall::Open };
    let marker = crate::core_host::host().data_dir.join(TAILNET_MARKER);
    if fs::read_to_string(marker).is_ok_and(|content| tailnet_marker_matches(&content, iface, port)) {
        return TailnetFirewall::Open;
    }
    match kind {
        FirewallKind::Ufw => TailnetFirewall::Ufw,
        FirewallKind::Firewalld => {
            let zone = Command::new("firewall-cmd")
                .arg(format!("--get-zone-of-interface={iface}"))
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .filter(|zone| !zone.is_empty());
            // An interface in no zone of its own is in the default zone, which
            // `--list-ports` lists without `--zone`.
            let mut list = Command::new("firewall-cmd");
            if let Some(zone) = &zone {
                list.arg(format!("--zone={zone}"));
            }
            let ports = list
                .arg("--list-ports")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            if firewalld_tailnet_allowed(zone.as_deref(), &ports, port) {
                TailnetFirewall::Open
            } else {
                TailnetFirewall::Firewalld
            }
        }
        FirewallKind::Nftables => TailnetFirewall::Nftables,
    }
}

/// Whether firewalld lets UDP `port` in on an interface in `zone`: the
/// `trusted` zone lets everything in, other zones need the port listed.
pub fn firewalld_tailnet_allowed(zone: Option<&str>, ports: &str, port: u16) -> bool {
    zone.is_some_and(|z| z.eq_ignore_ascii_case("trusted")) || firewalld_ports_allow_udp(ports, port)
}

/// Whether firewalld's `--list-ports` output ("`7718/udp 8000-8100/udp`")
/// covers UDP `port`.
pub fn firewalld_ports_allow_udp(ports: &str, port: u16) -> bool {
    ports.split_whitespace().any(|entry| {
        let Some((range, proto)) = entry.rsplit_once('/') else { return false };
        if !proto.eq_ignore_ascii_case("udp") {
            return false;
        }
        match range.split_once('-') {
            Some((low, high)) => match (low.parse::<u16>(), high.parse::<u16>()) {
                (Ok(low), Ok(high)) => (low..=high).contains(&port),
                _ => false,
            },
            None => range.parse::<u16>() == Ok(port),
        }
    })
}

/// Whether the note left by the installer or the Tailscale fix names this
/// interface and port. A changed port or interface makes it stale.
pub fn tailnet_marker_matches(content: &str, iface: &str, port: u16) -> bool {
    content.lines().any(|line| {
        let mut words = line.split_whitespace();
        match (words.next(), words.next().and_then(|p| p.parse::<u16>().ok()), words.next()) {
            (Some(name), Some(noted), None) => name == iface && noted == port,
            _ => false,
        }
    })
}

pub fn build_ufw_fix_script(node_port: u16) -> String {
    let port_cmds: Vec<String> = opened_ports(node_port)
        .iter()
        .map(|p| {
            format!(
                "ufw allow from \"$cidr\" to any port {p} proto tcp && ufw allow from \"$cidr\" to any port {p} proto udp"
            )
        })
        .collect();
    let joined = port_cmds.join(" && ");
    format!(
        "for cidr in 192.168.0.0/16 10.0.0.0/8 172.16.0.0/12 fe80::/10; do \
           {joined} && \
           ufw allow from \"$cidr\" to any port {MDNS_PORT} proto udp || exit 1; \
         done"
    )
}

pub fn build_firewalld_fix_script(node_port: u16) -> String {
    let ports = opened_ports(node_port);
    let mut cmds = Vec::new();
    for cidr in ["192.168.0.0/16", "10.0.0.0/8", "172.16.0.0/12"] {
        for &p in &ports {
            cmds.push(format!(
                "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv4\" source address=\"{cidr}\" port port=\"{p}\" protocol=\"tcp\" accept'"
            ));
            cmds.push(format!(
                "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv4\" source address=\"{cidr}\" port port=\"{p}\" protocol=\"udp\" accept'"
            ));
        }
        cmds.push(format!(
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv4\" source address=\"{cidr}\" port port=\"{MDNS_PORT}\" protocol=\"udp\" accept'"
        ));
    }
    for &p in &ports {
        cmds.push(format!(
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv6\" source address=\"fe80::/10\" port port=\"{p}\" protocol=\"tcp\" accept'"
        ));
        cmds.push(format!(
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv6\" source address=\"fe80::/10\" port port=\"{p}\" protocol=\"udp\" accept'"
        ));
    }
    cmds.push(format!(
        "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv6\" source address=\"fe80::/10\" port port=\"{MDNS_PORT}\" protocol=\"udp\" accept'"
    ));
    cmds.push("firewall-cmd --reload".into());
    cmds.join(" && ")
}

pub fn fix_firewall(_exe: &Path) -> Result<bool> {
    let port = active_node_port();
    if is_service_active("ufw") || has_command("ufw") {
        let script = build_ufw_fix_script(port);
        let status = super::super::elevated::run_elevated(Path::new("sh"), &["-c", &script]);
        if matches!(status, Ok(0)) {
            record_firewall_verified(port);
            return Ok(true);
        }
        return Ok(false);
    }
    if is_service_active("firewalld") || has_command("firewall-cmd") {
        let script = build_firewalld_fix_script(port);
        let status = super::super::elevated::run_elevated(Path::new("sh"), &["-c", &script]);
        if matches!(status, Ok(0)) {
            record_firewall_verified(port);
            return Ok(true);
        }
        return Ok(false);
    }
    Ok(false)
}

/// The command that lets G7 Link in on Tailscale's interface `iface` with
/// ufw, or `None` for a name that can't be an interface's: it goes into a
/// root shell, so only 1 to 15 of `[A-Za-z0-9_.-]` pass.
pub fn build_ufw_tailnet_script(iface: &str, port: u16) -> Option<String> {
    let valid_name = (1..=15).contains(&iface.len())
        && iface.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
    (valid_name && port != 0).then(|| format!("ufw allow in on {iface} to any port {port} proto udp"))
}

/// Lets G7 Link in on Tailscale's interface with ufw (after the password
/// prompt) and notes it, since the app can't read the rule back. Returns
/// whether the rule was added.
pub fn fix_firewall_tailnet() -> bool {
    let Some(tailnet) = interfaces().tailnet else { return false };
    let port = active_node_port();
    let Some(script) = build_ufw_tailnet_script(&tailnet.iface, port) else {
        tracing::warn!("Tailscale's interface has a name the firewall fix won't use");
        return false;
    };
    if !matches!(super::super::elevated::run_elevated(Path::new("sh"), &["-c", &script]), Ok(0)) {
        return false;
    }
    let marker = crate::core_host::host().data_dir.join(TAILNET_MARKER);
    if let Err(error) = crate::atomic_file::write(&marker, format!("{} {port}\n", tailnet.iface).as_bytes()) {
        tracing::warn!(%error, "can't note the Tailscale firewall rule");
    }
    true
}
