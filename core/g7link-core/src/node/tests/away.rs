// SPDX-License-Identifier: MPL-2.0

use iroh::{Watcher, endpoint_info::UserData};

use super::super::endpoint::PORT_FILE;
use super::super::lan_discovery::{WithoutName, announced_name, found_device, record_mdns_sighting};
use super::*;
use crate::config::NoopPlatform;

async fn node(dir: &tempfile::TempDir, away: bool) -> Node {
    let mut config = NodeConfig::new(
        dir.path().to_path_buf(),
        DeviceInfo {
            name: "Test".into(),
            kind: DeviceKind::Desktop,
            os: "linux".into(),
            os_ver: "6.12".into(),
            model: None,
            accent: None,
            screen: None,
            install_id: None,
            maker: None,
            distro: None,
        },
        "0.0.0-test",
    );
    config.lan_discovery = false;
    config.away_mode = away;
    config.localsend_port = 0;
    Node::start(config, Arc::new(NoopPlatform)).await.unwrap()
}

fn lookups(node: &Node) -> usize {
    node.shared.endpoint.address_lookup().unwrap().len()
}

fn relays(node: &Node) -> usize {
    node.shared.endpoint.home_relay_status().get().len()
}

/// Waits for the switch, which runs in the background.
async fn settled(node: &Node) {
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        if node.shared.away_switch.try_lock().is_ok() {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if node.shared.away_switch.try_lock().is_ok() {
                return;
            }
        }
    }
    panic!("the switch never finished");
}

#[tokio::test]
async fn turning_away_off_stops_internet_services_without_a_restart() {
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, true).await;
    let with_away = lookups(&node);
    assert!(with_away > 1, "started with internet lookups");

    node.set_away_mode(false);
    settled(&node).await;
    assert_eq!(lookups(&node), 1, "only the in-memory lookup is left");
    node.shutdown().await;
}

#[tokio::test]
async fn turning_away_on_starts_internet_services_without_a_restart() {
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    assert_eq!(lookups(&node), 1, "LAN only: nothing but the in-memory lookup");
    assert_eq!(relays(&node), 0);

    node.set_away_mode(true);
    settled(&node).await;
    assert!(lookups(&node) > 1, "internet lookups are on");

    node.set_away_mode(false);
    settled(&node).await;
    assert_eq!(lookups(&node), 1);
    node.shutdown().await;
}

/// Needs the internet: `cargo test -p g7link-core --lib -- --ignored away_switch`.
#[tokio::test]
#[ignore = "reaches the real relays"]
async fn away_switch_reaches_a_real_relay_while_running() {
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(relays(&node), 0, "LAN only reaches no relay");

    node.set_away_mode(true);
    let mut connected = false;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        connected = relays(&node) > 0;
        if connected {
            break;
        }
    }
    assert!(connected, "turning it on while running reaches a relay");
    node.shutdown().await;
}

#[tokio::test]
async fn a_new_attempt_at_a_transfer_waits_for_the_old_one_to_stop() {
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let shared = node.shared.clone();

    let first = shared.incoming_turn("t1").await;
    assert!(!first.stop.is_cancelled());
    let waiting = {
        let shared = shared.clone();
        tokio::spawn(async move { shared.incoming_turn("t1").await })
    };

    // The old attempt is told to stop, and the new one doesn't start until it has.
    tokio::time::timeout(Duration::from_secs(5), first.stop.cancelled()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished(), "two attempts on one part file");

    // Another transfer isn't held up by it.
    let other = tokio::time::timeout(Duration::from_secs(5), shared.incoming_turn("t2")).await.unwrap();
    drop(other);

    drop(first);
    let second = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap();
    assert!(!second.stop.is_cancelled());
    drop(second);
    assert!(lock(&shared.incoming_turns).is_empty(), "nothing left behind");
    node.shutdown().await;
}

/// A paired PC in the store, never connected.
fn paired_pc(node: &Node, seed: u8) -> DeviceId {
    let id = crate::device_id(&iroh::SecretKey::from_bytes(&[seed; 32]).public());
    let info = DeviceInfo {
        name: "Studio".into(),
        kind: DeviceKind::Desktop,
        os: "linux".into(),
        os_ver: "6.12".into(),
        model: None,
        accent: None,
        screen: None,
        install_id: None,
        maker: None,
        distro: None,
    };
    node.shared.store.upsert_peer(&id, &info, crate::now_unix()).unwrap();
    id
}

fn sa(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

#[tokio::test]
async fn known_addrs_merge_where_it_was_seen_what_it_said_and_what_was_typed() {
    use crate::reach::{PeerAddressOutcome, PeerReach};
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let pc = paired_pc(&node, 21);
    let shared = node.shared.clone();
    shared.store.record_seen(&pc, 1, &[sa("192.168.1.5:40314")]).unwrap();
    shared
        .store_reach(
            &pc,
            &g7link_protocol::messages::DeviceReach {
                tailnet: vec!["100.64.0.7:7719".into(), "192.168.1.5:7719".into()],
                away: false,
            },
        )
        .unwrap();
    let said = shared.store.get_peer(&pc).unwrap().unwrap().reach;
    assert_eq!(said, Some(PeerReach { tailnet: vec![sa("100.64.0.7:7719")], away: false }), "tailnet only");

    assert_eq!(node.set_peer_address(pc, "100.64.0.9").await.unwrap(), PeerAddressOutcome::Ready);
    let record = shared.store.get_peer(&pc).unwrap().unwrap();
    assert_eq!(
        shared.known_addrs(&record),
        ["192.168.1.5:40314", "100.64.0.7:7719", "100.64.0.9:7718", "100.64.0.9:7719", "100.64.0.9:40314",]
            .map(sa),
        "seen, said, then typed on the default and the known ports"
    );
    for addr in shared.known_addrs(&record) {
        assert!(node.dial_addrs(pc).contains(&addr), "{addr} is dialed");
    }

    // Typing what it said adds nothing twice.
    assert_eq!(node.set_peer_address(pc, "100.64.0.7:7719").await.unwrap(), PeerAddressOutcome::Ready);
    let record = shared.store.get_peer(&pc).unwrap().unwrap();
    assert_eq!(shared.known_addrs(&record), ["192.168.1.5:40314", "100.64.0.7:7719"].map(sa));
    node.shutdown().await;
}

#[tokio::test]
async fn an_announcement_drops_the_addresses_a_pc_left_behind() {
    use crate::reach::PeerAddressOutcome;
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let pc = paired_pc(&node, 23);
    let shared = node.shared.clone();
    let seen = ["192.168.8.40:7718", "192.168.8.39:7718", "10.0.0.5:7718"].map(sa);
    shared.store.record_seen(&pc, 1, &seen).unwrap();
    shared.remember_addrs(&pc, &seen);
    let announce = |addrs: &[&str]| {
        let key = crate::public_key(&pc).unwrap();
        let info = iroh::address_lookup::EndpointInfo::new(key)
            .with_ip_addrs(addrs.iter().map(|a| sa(a)).collect::<Vec<_>>());
        record_mdns_sighting(&shared, &info);
    };
    let stored = || shared.store.get_peer(&pc).unwrap().unwrap().last_addrs;

    announce(&[]);
    assert_eq!(stored(), seen, "it said nothing");
    announce(&["192.168.8.40:7718", "192.168.8.34:7718"]);
    assert_eq!(stored(), ["192.168.8.40:7718", "10.0.0.5:7718"].map(sa), "both are its own, .39 is gone");

    // On the cable only: the Wi-Fi address goes, another network's stays.
    announce(&["192.168.8.34:7718"]);
    assert_eq!(stored(), [sa("10.0.0.5:7718")]);
    assert_eq!(node.dial_addrs(pc), [sa("10.0.0.5:7718")]);
    assert_eq!(shared.store.get_peer(&pc).unwrap().unwrap().last_seen, Some(1), "not seen any later");

    // One the user typed is theirs to take away.
    assert_eq!(node.set_peer_address(pc, "192.168.8.40:7718").await.unwrap(), PeerAddressOutcome::Ready);
    announce(&["192.168.8.34:7718"]);
    assert!(node.dial_addrs(pc).contains(&sa("192.168.8.40:7718")));
    node.shutdown().await;
}

#[tokio::test]
async fn a_typed_name_counts_by_its_answers_and_never_dials_loopback() {
    use crate::reach::PeerAddressOutcome;
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let pc = paired_pc(&node, 22);
    let shared = node.shared.clone();

    // Answered, but only with this machine: saved, never dialed.
    assert_eq!(node.set_peer_address(pc, "LOCALHOST:5000").await.unwrap(), PeerAddressOutcome::NotAllowed);
    assert_eq!(node.peer_address(pc).unwrap().as_deref(), Some("localhost:5000"));
    let record = shared.store.get_peer(&pc).unwrap().unwrap();
    assert!(shared.known_addrs(&record).contains(&sa("127.0.0.1:5000")), "the answer counts");
    assert!(node.dial_addrs(pc).iter().all(|a| !a.ip().to_canonical().is_loopback()));

    // No answer (the name can't exist): saved all the same.
    assert_eq!(node.set_peer_address(pc, "g7link-test.invalid").await.unwrap(), PeerAddressOutcome::NotFound);
    assert_eq!(node.peer_address(pc).unwrap().as_deref(), Some("g7link-test.invalid"));
    let record = shared.store.get_peer(&pc).unwrap().unwrap();
    assert!(shared.known_addrs(&record).is_empty(), "the other name's answers are gone");
    node.shutdown().await;
}

#[tokio::test]
async fn a_public_typed_ip_is_kept_but_dialed_only_with_away_mode_on() {
    use crate::reach::PeerAddressOutcome;
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let pc = paired_pc(&node, 23);
    let public = sa("8.8.8.8:7718");

    assert_eq!(node.set_peer_address(pc, "8.8.8.8:7718").await.unwrap(), PeerAddressOutcome::NotAllowed);
    assert_eq!(node.peer_address(pc).unwrap().as_deref(), Some("8.8.8.8:7718"));
    assert!(!node.dial_addrs(pc).contains(&public), "not with Away mode off");

    node.set_away_mode(true);
    settled(&node).await;
    assert!(node.dial_addrs(pc).contains(&public), "Away mode on: it's dialed");
    node.set_away_mode(false);
    settled(&node).await;
    node.shutdown().await;
}

#[tokio::test]
async fn clearing_a_typed_address_stops_dialing_it() {
    use crate::reach::PeerAddressOutcome;
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let pc = paired_pc(&node, 24);
    let typed = sa("100.64.0.9:5000");

    assert_eq!(node.set_peer_address(pc, " 100.64.0.9:5000 ").await.unwrap(), PeerAddressOutcome::Ready);
    assert!(node.dial_addrs(pc).contains(&typed));
    assert_eq!(node.set_peer_address(pc, "http://x").await.unwrap(), PeerAddressOutcome::Invalid);
    assert_eq!(node.peer_address(pc).unwrap().as_deref(), Some("100.64.0.9:5000"), "nothing saved");

    assert_eq!(node.set_peer_address(pc, "").await.unwrap(), PeerAddressOutcome::Cleared);
    assert_eq!(node.peer_address(pc).unwrap(), None);
    assert!(!node.dial_addrs(pc).contains(&typed));

    // A device that isn't paired.
    let stranger = crate::device_id(&iroh::SecretKey::from_bytes(&[99; 32]).public());
    assert!(matches!(node.set_peer_address(stranger, "100.64.0.9").await, Err(Error::NotPaired)));
    assert!(matches!(node.peer_address(stranger), Err(Error::NotPaired)));
    assert!(matches!(node.away_reach(stranger, true), Err(Error::NotPaired)));
    node.shutdown().await;
}

#[tokio::test]
async fn what_a_peer_says_replaces_what_it_said_before() {
    use crate::reach::AwayReach;
    use g7link_protocol::messages::DeviceReach;
    let dir = tempfile::TempDir::new().unwrap();
    let node = node(&dir, false).await;
    let pc = paired_pc(&node, 25);
    let shared = node.shared.clone();
    assert_eq!(node.away_reach(pc, true).unwrap(), AwayReach::HomeOnly);

    let said =
        |addrs: &[&str], away| DeviceReach { tailnet: addrs.iter().map(|a| (*a).into()).collect(), away };
    shared.store_reach(&pc, &said(&["100.64.0.7:7718"], false)).unwrap();
    assert!(node.dial_addrs(pc).contains(&sa("100.64.0.7:7718")));
    assert_eq!(node.away_reach(pc, true).unwrap(), AwayReach::Tailscale);
    assert_eq!(node.away_reach(pc, false).unwrap(), AwayReach::TailscaleOff);

    shared.store_reach(&pc, &said(&["100.64.0.8:7718"], true)).unwrap();
    let dialed = node.dial_addrs(pc);
    assert!(dialed.contains(&sa("100.64.0.8:7718")) && !dialed.contains(&sa("100.64.0.7:7718")));
    assert_eq!(node.peer_reach(pc).unwrap().map(|r| r.away), Some(true));

    shared.store_reach(&pc, &said(&[], false)).unwrap();
    assert!(node.dial_addrs(pc).is_empty());
    assert_eq!(node.away_reach(pc, true).unwrap(), AwayReach::HomeOnly);
    node.shutdown().await;
}

#[test]
fn ports_are_tried_preferred_then_saved_then_any() {
    let p = |v4, v6| Ports { v4, v6 };
    let r = PORT_RETRIES;
    assert_eq!(
        port_order(Some(7000), Some(p(40314, None)), false),
        vec![(p(7000, Some(7000)), r), (p(40314, None), 0)]
    );
    assert_eq!(
        port_order(Some(7000), Some(p(40314, Some(40315))), true),
        vec![(p(7000, Some(7000)), r), (p(7000, None), 0), (p(40314, Some(40315)), 0)]
    );
    // The saved port is the preferred one: it's tried once.
    assert_eq!(port_order(Some(7000), Some(p(7000, None)), false), vec![(p(7000, Some(7000)), r)]);
    assert_eq!(
        port_order(Some(7000), Some(p(7000, None)), true),
        vec![(p(7000, Some(7000)), r), (p(7000, None), 0)]
    );
    // No preferred port (the phone, the CLI): the saved ports, as before.
    assert_eq!(port_order(None, Some(p(40314, None)), false), vec![(p(40314, None), r)]);
    assert_eq!(port_order(Some(0), None, true), vec![]);
    assert_eq!(port_order(None, None, false), vec![]);
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("0.0.0.0:0").unwrap().local_addr().unwrap().port()
}

async fn node_preferring(dir: &tempfile::TempDir, port: u16) -> Node {
    let mut config = NodeConfig::new(
        dir.path().to_path_buf(),
        DeviceInfo {
            name: "Test".into(),
            kind: DeviceKind::Desktop,
            os: "linux".into(),
            os_ver: "6.12".into(),
            model: None,
            accent: None,
            screen: None,
            install_id: None,
            maker: None,
            distro: None,
        },
        "0.0.0-test",
    );
    config.lan_discovery = false;
    config.localsend_port = 0;
    config.preferred_port = Some(port);
    Node::start(config, Arc::new(NoopPlatform)).await.unwrap()
}

#[tokio::test]
async fn a_free_preferred_port_is_the_one_listened_on() {
    let dir = tempfile::TempDir::new().unwrap();
    let port = free_udp_port();
    let node = node_preferring(&dir, port).await;
    assert_eq!(node.listen_port(), Some(port));
    assert_eq!(Ports::load(dir.path()).map(|p| p.v4), Some(port), "and it's remembered");
    node.shutdown().await;
}

#[tokio::test]
async fn a_busy_preferred_port_falls_back_to_the_saved_one_then_any() {
    let held = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let busy = held.local_addr().unwrap().port();

    let dir = tempfile::TempDir::new().unwrap();
    let saved = free_udp_port();
    std::fs::write(dir.path().join(PORT_FILE), saved.to_string()).unwrap();
    let node = node_preferring(&dir, busy).await;
    assert_eq!(node.listen_port(), Some(saved), "the saved port");
    node.shutdown().await;

    let dir = tempfile::TempDir::new().unwrap();
    let node = node_preferring(&dir, busy).await;
    let port = node.listen_port().expect("it still starts");
    assert_ne!(port, busy);
    assert_eq!(Ports::load(dir.path()).map(|p| p.v4), Some(port), "the port file names the bound port");
    node.shutdown().await;
    drop(held);
}

#[test]
fn a_found_devices_name_is_tidied() {
    let id = DeviceId([1; 32]);
    let shown = |said: &str| found_device(id, Some(said)).name;
    assert_eq!(shown(" Bee's phone\n\u{7}").as_deref(), Some("Bee's phone"));
    assert_eq!(shown(&"é".repeat(500)).map(|name| name.chars().count()), Some(64));
    assert_eq!(shown("\u{1b}\n"), None);
    assert_eq!(found_device(id, None).name, None);
}

#[test]
fn the_name_is_on_the_lan_only_while_pairing() {
    assert!(announced_name("Bee's phone", false).is_none());
    let named = announced_name("Bee's phone", true).map(|d| d.to_string());
    assert_eq!(named.as_deref(), Some("Bee's phone"));
    let long = "é".repeat(UserData::MAX_LENGTH);
    let cut = announced_name(&long, true).expect("a long name is cut, not dropped").to_string();
    assert!(cut.len() <= UserData::MAX_LENGTH && long.starts_with(&cut));
}

#[test]
fn what_is_published_has_no_device_name() {
    use iroh::address_lookup::{AddressLookup, EndpointData};
    #[derive(Debug, Clone, Default)]
    struct Seen(Arc<Mutex<Option<EndpointData>>>);
    impl AddressLookup for Seen {
        fn publish(&self, data: &EndpointData) {
            *self.0.lock().unwrap() = Some(data.clone());
        }
    }
    let seen = Seen::default();
    let data = EndpointData::new(Vec::new()).with_user_data("Bee's phone".parse().unwrap());
    WithoutName(seen.clone()).publish(&data);
    assert!(seen.0.lock().unwrap().as_ref().unwrap().user_data().is_none());
}
