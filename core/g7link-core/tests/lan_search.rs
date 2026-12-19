// SPDX-License-Identifier: MPL-2.0
//! A device is found on the LAN whatever the network did since it started.
//! Each case runs in an empty network of its own (a Linux network namespace),
//! so this computer's network is never touched; where a user can't make one,
//! the tests say so and pass.
#![cfg(target_os = "linux")]

use std::{
    net::{Ipv4Addr, SocketAddr},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use g7link_core::{DeviceInfo, DeviceKind, Node, NodeConfig, NoopPlatform, PlainKeyProtector};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(15);
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;
const ADDR: Ipv4Addr = Ipv4Addr::new(192, 168, 77, 10);

/// Runs the ignored test `case` in an empty network.
fn alone(case: &str) {
    let allowed = Command::new("unshare")
        .args(["-rn", "ip", "link", "show"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !allowed {
        eprintln!("{case}: skipped, a network namespace can't be made here");
        return;
    }
    let out = Command::new("unshare")
        .arg("-rn")
        .arg(std::env::current_exe().unwrap())
        .args([case, "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let (said, errors) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "{said}\n{errors}");
}

#[test]
fn a_start_before_the_network_is_made_up_for() {
    alone("started_before_the_network");
}

#[test]
fn a_network_card_that_comes_back_is_searched_again() {
    alone("the_card_came_back");
}

fn ip(args: &str) {
    let status = Command::new("ip").args(args.split(' ')).status().unwrap();
    assert!(status.success(), "ip {args}");
}

/// A Wi-Fi network: an interface with an address, and the other end of its link.
fn wifi_up() {
    ip("link add wifi0 type veth peer name router0");
    ip("link set router0 up");
    ip("link set wifi0 up");
    ip(&format!("addr add {ADDR}/24 dev wifi0"));
    ip("route add default via 192.168.77.1 dev wifi0");
}

/// What a phone has before its Wi-Fi connects: no IPv4 anywhere, and an
/// interface that goes nowhere with an IPv6 address.
fn no_network() {
    ip("link set lo up");
    ip("link add nowhere0 type dummy");
    ip("link set nowhere0 multicast on");
    ip("link set nowhere0 up");
}

async fn start() -> (Node, TempDir) {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .try_init();
    let dir = tempfile::tempdir().unwrap();
    let info = DeviceInfo {
        name: "Phone".into(),
        kind: DeviceKind::Phone,
        os: "android".into(),
        os_ver: "test".into(),
        model: None,
        accent: None,
        screen: None,
        install_id: None,
        maker: None,
        distro: None,
    };
    let mut config = NodeConfig::new(dir.path(), info, "0.0.1-test");
    config.away_mode = false;
    config.key_protector = Some(Arc::new(PlainKeyProtector));
    let node = Node::start(config, Arc::new(NoopPlatform)).await.expect("node starts");
    (node, dir)
}

/// Asks the network who's there, as another device would, until the node
/// answers from its address: it has to have heard, and to be heard.
async fn answers() -> bool {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None).unwrap();
    socket.set_reuse_address(true).unwrap();
    socket.set_reuse_port(true).unwrap();
    socket.bind(&SocketAddr::from((GROUP, PORT)).into()).unwrap();
    socket.join_multicast_v4(&GROUP, &ADDR).unwrap();
    socket.set_multicast_if_v4(&ADDR).unwrap();
    socket.set_nonblocking(true).unwrap();
    let socket = tokio::net::UdpSocket::from_std(socket.into()).unwrap();
    let mut query = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in ["_g7link", "_udp", "local"] {
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.extend_from_slice(&[0, 0, 12, 0, 1]);
    let asking = async {
        loop {
            socket.send_to(&query, (GROUP, PORT)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    let hearing = async {
        let mut buf = [0; 1500];
        loop {
            let (len, from) = socket.recv_from(&mut buf).await.unwrap();
            let is_answer = len > 12 && buf[2] & 0x80 != 0;
            if is_answer && from.ip() == ADDR && buf[..len].windows(7).any(|w| w == b"_g7link") {
                return;
            }
        }
    };
    tokio::time::timeout(WAIT, async {
        tokio::select! { () = asking => {}, () = hearing => {} }
    })
    .await
    .is_ok()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs in a network of its own: a_start_before_the_network_is_made_up_for"]
async fn started_before_the_network() {
    no_network();
    let (node, _dir) = start().await;
    wifi_up();
    node.network_changed().await;
    assert!(answers().await, "the search didn't start with the network");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs in a network of its own: a_network_card_that_comes_back_is_searched_again"]
async fn the_card_came_back() {
    no_network();
    wifi_up();
    let (node, _dir) = start().await;
    assert!(answers().await, "found before");
    // Wi-Fi off and on: the same address, on what is a new interface.
    ip("link del wifi0");
    wifi_up();
    node.network_changed().await;
    assert!(answers().await, "the search stayed on the card that's gone");
}
