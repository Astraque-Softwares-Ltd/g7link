// SPDX-License-Identifier: GPL-3.0-or-later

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
        card_clash: None,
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
        addr: "100.101.102.103".parse().unwrap(),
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
    assert_eq!(checks[at].detail, "At 100.101.102.103.");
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
        "Away from home your phone reaches this PC at 100.101.102.103. Allow G7 Link on tailscale0 once here."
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
        "Away from home your phone reaches this PC at 100.101.102.103. Allow UDP port 41641 on tailscale0 in your firewall."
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
fn cards_that_clash_are_named_with_a_fix() {
    let mut f = facts();
    f.card_clash = Some(desktop_checks::CardClash {
        cards: vec!["eno1".into(), "wlo1".into()],
        cut_off: vec!["eno1".into()],
    });
    let checks = diagnose(&f, 0);
    assert_eq!(checks[0].id, "cards", "{checks:?}");
    assert_eq!(checks[0].outcome, Outcome::Warn);
    assert!(checks[0].detail.starts_with("eno1 and wlo1 are on the same network"), "{}", checks[0].detail);
    assert_eq!(checks[0].fix, Some("cards"));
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
    let ap_relay = checks_relay.iter().find(|c| c.id == "ap-isolation").expect("ap-isolation warn on relay");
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
        let (oem, guide) =
            oem_battery_guide(model, name).unwrap_or_else(|| panic!("expected guide for {model:?} / {name}"));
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
