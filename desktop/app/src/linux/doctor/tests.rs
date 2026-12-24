// SPDX-License-Identifier: GPL-3.0-or-later

use std::net::IpAddr;

use super::firewall::{
    Firewall, build_firewalld_fix_script, build_ufw_fix_script, build_ufw_tailnet_script,
    firewalld_ports_allow_udp, firewalld_tailnet_allowed, opened_ports, parse_firewalld_output_for_port,
    parse_ufw_status_for_port, tailnet_marker_matches, verified_lists_port,
};
use super::networks::{
    Network, Tailnet, parse_nmcli_active_networks, parse_nmcli_device_zones, sort_interfaces, sys_net_has_vpn,
};
use super::*;

fn parse_ufw_status(output: &str) -> Option<Firewall> {
    parse_ufw_status_for_port(output, DEFAULT_PORT)
}

fn parse_firewalld_output(state: &str, ports: &str) -> Firewall {
    parse_firewalld_output_for_port(state, ports, "", DEFAULT_PORT)
}

#[test]
fn parses_ufw_inactive_active_allowed_and_blocked() {
    assert_eq!(
        parse_ufw_status("Status: inactive\n"),
        Some(Firewall { on: false, allowed: true, blocked: false })
    );

    let allowed_output = "\
Status: active

To                         Action      From
--                         ------      ----
22/tcp                     ALLOW       Anywhere
7718/tcp                   ALLOW       Anywhere
7718/udp                   ALLOW       Anywhere
";
    assert_eq!(parse_ufw_status(allowed_output), Some(Firewall { on: true, allowed: true, blocked: false }));

    let combined_allowed_output = "\
Status: active

To                         Action      From
--                         ------      ----
7718                       ALLOW       Anywhere
";
    assert_eq!(
        parse_ufw_status(combined_allowed_output),
        Some(Firewall { on: true, allowed: true, blocked: false })
    );

    let subnet_scoped_allowed_output = "\
Status: active

To                         Action      From
--                         ------      ----
7718/tcp                   ALLOW       192.168.0.0/16
7718/udp                   ALLOW       192.168.0.0/16
5353/udp                   ALLOW       192.168.0.0/16
";
    assert_eq!(
        parse_ufw_status(subnet_scoped_allowed_output),
        Some(Firewall { on: true, allowed: true, blocked: false })
    );

    let blocked_output = "\
Status: active

To                         Action      From
--                         ------      ----
7718/tcp                   DENY        Anywhere
";
    assert_eq!(parse_ufw_status(blocked_output), Some(Firewall { on: true, allowed: false, blocked: true }));

    let unconfigured_active = "\
Status: active

To                         Action      From
--                         ------      ----
22/tcp                     ALLOW       Anywhere
";
    assert_eq!(
        parse_ufw_status(unconfigured_active),
        Some(Firewall { on: true, allowed: false, blocked: false })
    );

    assert_eq!(parse_ufw_status("ufw: command not found"), None);
}

#[test]
fn parses_firewalld_running_ports_and_scoped_rich_rules() {
    assert_eq!(
        parse_firewalld_output("not running\n", ""),
        Firewall { on: false, allowed: true, blocked: false }
    );
    assert_eq!(
        parse_firewalld_output("running\n", "80/tcp 443/tcp\n"),
        Firewall { on: true, allowed: false, blocked: false }
    );
    assert_eq!(
        parse_firewalld_output("running\n", "5353/udp 7718/tcp 7718/udp\n"),
        Firewall { on: true, allowed: true, blocked: false }
    );

    let rich = "rule family=\"ipv4\" source address=\"192.168.0.0/16\" port port=\"49152\" protocol=\"tcp\" accept\n";
    assert_eq!(
        parse_firewalld_output_for_port("running\n", "", rich, 49152),
        Firewall { on: true, allowed: true, blocked: false }
    );
}

#[test]
fn builds_scoped_ufw_and_firewalld_scripts_with_dynamic_port() {
    let ufw_script = build_ufw_fix_script(45678);
    assert!(ufw_script.contains("port 7718 proto tcp"));
    assert!(ufw_script.contains("port 45678 proto tcp"));
    assert!(ufw_script.contains("port 5353 proto udp"));
    assert!(ufw_script.contains("fe80::/10"));

    let fwd_script = build_firewalld_fix_script(45678);
    assert!(fwd_script.contains("--add-rich-rule='rule family=\"ipv4\" source address=\"192.168.0.0/16\" port port=\"7718\" protocol=\"tcp\" accept'"));
    assert!(fwd_script.contains("port=\"45678\""));
    assert!(fwd_script.contains("family=\"ipv6\" source address=\"fe80::/10\""));
    assert!(fwd_script.ends_with("firewall-cmd --reload"));
}

#[test]
fn port_file_gives_the_ipv4_port_with_one_or_two_numbers() {
    assert_eq!(parse_port_file("40314\n"), Some(40314));
    assert_eq!(parse_port_file("40314 40315\n"), Some(40314));
    assert_eq!(parse_port_file("  51000   51000  "), Some(51000));
    assert_eq!(parse_port_file("0 40314"), None);
    assert_eq!(parse_port_file(""), None);
    assert_eq!(parse_port_file("port"), None);
    assert_eq!(parse_port_file("70000"), None);
}

#[test]
fn only_an_entry_for_the_port_in_use_counts() {
    // The installer's note names the default port; the node listens elsewhere.
    assert!(!verified_lists_port("7718\n", 40314));
    assert!(verified_lists_port("7718\n", 7718));
    assert!(verified_lists_port("7718\n40314\n", 40314));
    assert!(!verified_lists_port("", 40314));
    assert!(!verified_lists_port("7718\n", 0));

    let ufw = "\
Status: active

To                         Action      From
--                         ------      ----
7718/tcp                   ALLOW       192.168.0.0/16
7718/udp                   ALLOW       192.168.0.0/16
";
    assert_eq!(
        parse_ufw_status_for_port(ufw, 40314),
        Some(Firewall { on: true, allowed: false, blocked: false })
    );
    assert_eq!(
        parse_firewalld_output_for_port("running\n", "7718/tcp 7718/udp\n", "", 40314),
        Firewall { on: true, allowed: false, blocked: false }
    );
    let rich =
        "rule family=\"ipv4\" source address=\"192.168.0.0/16\" port port=\"7718\" protocol=\"udp\" accept\n";
    assert_eq!(
        parse_firewalld_output_for_port("running\n", "", rich, 40314),
        Firewall { on: true, allowed: false, blocked: false }
    );
}

#[test]
fn the_fixes_open_the_default_and_the_node_port() {
    assert_eq!(opened_ports(DEFAULT_PORT), [DEFAULT_PORT]);
    assert_eq!(opened_ports(40314), [DEFAULT_PORT, 40314]);
    assert_eq!(opened_ports(MDNS_PORT), [DEFAULT_PORT]);
}

#[test]
fn builds_the_tailscale_rule_for_a_plain_interface_name_only() {
    assert_eq!(
        build_ufw_tailnet_script("tailscale0", 41641).as_deref(),
        Some("ufw allow in on tailscale0 to any port 41641 proto udp")
    );
    assert_eq!(
        build_ufw_tailnet_script("ts_1.home-a", 41641).as_deref(),
        Some("ufw allow in on ts_1.home-a to any port 41641 proto udp")
    );
    assert!(build_ufw_tailnet_script("abcdefghijklmno", 41641).is_some(), "15 characters");
    for refused in [
        "tailscale0; rm -rf /",
        "",
        "abcdefghijklmnop",
        "tailscale 0",
        "ts0$(reboot)",
        "ts0`id`",
        "ts0|sh",
        "ts0&",
        "ts0>x",
        "'ts0'",
        "ts0\n",
        "tailscalé",
    ] {
        assert_eq!(build_ufw_tailnet_script(refused, 41641), None, "{refused:?}");
    }
    assert_eq!(build_ufw_tailnet_script("tailscale0", 0), None);
}

#[test]
fn the_tailscale_note_must_name_this_interface_and_port() {
    assert!(tailnet_marker_matches("tailscale0 7718\n", "tailscale0", 7718));
    assert!(tailnet_marker_matches("wg9 1\ntailscale0 41641\n", "tailscale0", 41641));
    assert!(!tailnet_marker_matches("tailscale0 7718\n", "tailscale0", 40314));
    assert!(!tailnet_marker_matches("tailscale0 7718\n", "tailscale1", 7718));
    assert!(!tailnet_marker_matches("tailscale0 7718 extra\n", "tailscale0", 7718));
    assert!(!tailnet_marker_matches("tailscale0\n", "tailscale0", 7718));
    assert!(!tailnet_marker_matches("", "tailscale0", 7718));
}

#[test]
fn firewalld_allows_tailscale_in_the_trusted_zone_or_with_the_udp_port() {
    assert!(firewalld_tailnet_allowed(Some("trusted"), "", 41641));
    assert!(firewalld_tailnet_allowed(Some("public"), "22/tcp 41641/udp", 41641));
    assert!(firewalld_tailnet_allowed(None, "41000-42000/udp", 41641));
    assert!(!firewalld_tailnet_allowed(Some("public"), "41641/tcp", 41641));
    assert!(!firewalld_tailnet_allowed(Some("public"), "7718/udp 41642-41700/udp", 41641));
    assert!(!firewalld_tailnet_allowed(Some("home"), "", 41641));
    assert!(!firewalld_ports_allow_udp("x-y/udp 41641 /udp", 41641));
}

fn entry(name: &str, addr: Option<&str>) -> (String, Option<IpAddr>) {
    (name.into(), addr.map(|a| a.parse().unwrap()))
}

#[test]
fn tailscale_is_found_and_isnt_a_vpn() {
    let entries = [
        entry("wlp2s0", Some("192.168.1.20")),
        entry("tailscale0", None),
        entry("tailscale0", Some("fd7a:115c:a1e0::1")),
        entry("tailscale0", Some("100.78.127.19")),
        entry("tailscale0", Some("fe80::1")),
    ];
    let found = sort_interfaces(&entries, |_| false);
    assert!(!found.vpn, "{found:?}");
    assert_eq!(found.ipv4, ["wlp2s0"]);
    assert_eq!(
        found.tailnet,
        Some(Tailnet { iface: "tailscale0".into(), addr: "100.78.127.19".parse().unwrap() })
    );

    // Any tunnel with a tailnet address is Tailscale's (another name, IPv6 only).
    let entries = [entry("ts9", Some("fd7a:115c:a1e0::5")), entry("eth0", Some("10.0.0.2"))];
    let found = sort_interfaces(&entries, |name| name == "ts9");
    assert!(!found.vpn);
    assert_eq!(
        found.tailnet,
        Some(Tailnet { iface: "ts9".into(), addr: "fd7a:115c:a1e0::5".parse().unwrap() })
    );

    // A carrier's 100.64/10 address on an ordinary interface isn't Tailscale.
    let entries = [entry("wwan0", Some("100.70.1.2"))];
    let found = sort_interfaces(&entries, |_| false);
    assert_eq!(found.tailnet, None);
    assert_eq!(found.ipv4, ["wwan0"]);
}

#[test]
fn other_vpns_are_still_vpns() {
    // Tailscale's interface without a tailnet address is Tailscale turned off: no VPN.
    let entries = [entry("tailscale0", Some("fe80::1")), entry("eth0", Some("192.168.1.2"))];
    let found = sort_interfaces(&entries, |_| false);
    assert!(!found.vpn);
    assert_eq!(found.tailnet, None);
    // WireGuard is one.
    let entries = [entry("wg0", Some("10.8.0.2")), entry("tailscale0", Some("100.78.127.19"))];
    let found = sort_interfaces(&entries, |_| true);
    assert!(found.vpn);
    assert!(found.tailnet.is_some());
    assert!(found.ipv4.is_empty());

    let sys = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter().map(|(n, s)| ((*n).to_owned(), format!("{s}\n"))).collect()
    };
    let listed = sys(&[("lo", "unknown"), ("wlp2s0", "up"), ("tailscale0", "unknown")]);
    assert!(!sys_net_has_vpn(listed.clone(), Some("tailscale0")));
    assert!(!sys_net_has_vpn(listed, None));
    assert!(sys_net_has_vpn(sys(&[("tailscale0", "unknown"), ("wg0", "up")]), Some("tailscale0")));
    assert!(!sys_net_has_vpn(sys(&[("wg0", "down")]), None));
}

#[test]
fn parses_nmcli_networks_and_marks_public_zone_untrusted() {
    let dev_show = "\
GENERAL.CONNECTION:Cafe\\:Free
GENERAL.ZONE:public

GENERAL.CONNECTION:Home WiFi
GENERAL.ZONE:home
";
    let zones = parse_nmcli_device_zones(dev_show);
    let active = "\
wlan0:Cafe\\:Free:802-11-wireless:activated
eth0:Home WiFi:802-3-ethernet:activated
lo:lo:loopback:activated
tun0:wg0:tun:activated
";
    let nets = parse_nmcli_active_networks(active, &zones);
    assert_eq!(
        nets,
        vec![
            Network { name: "Cafe:Free".into(), trusted: false },
            Network { name: "Home WiFi".into(), trusted: true },
        ]
    );
}
