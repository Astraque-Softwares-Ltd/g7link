// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;

use g7link_core::{Cause, DeviceKind, LinkDrop, LocalNet, NetKind, NodeEvent, Why};

use crate::harness::{
    TestDevice, device, drain, pair_qr, poll_until, start_in, wait_for, wait_offline, wait_online,
    with_timeout,
};
use crate::protocol::ping;

// ---- Why a device is offline, and the drops kept ----

/// A network that says nothing by itself: on Wi-Fi, subnets not known. Tests
/// tell it, so no reason depends on the machine they run on.
fn plain_net() -> LocalNet {
    LocalNet { kind: NetKind::Wifi, subnets: Vec::new(), tailnet: false, allowed: true }
}

/// A paired PC and phone whose drops settle after `settle`.
async fn why_pair(settle: Duration) -> (TestDevice, TestDevice) {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    for dev in [&pc, &phone] {
        dev.node.debug_set_drop_settle(settle);
        dev.node.set_local_net(plain_net());
    }
    pair_qr(&mut pc, &mut phone).await;
    (pc, phone)
}

async fn wait_why(dev: &mut TestDevice, peer: g7link_core::DeviceId, cause: Cause) -> Why {
    wait_for(dev, "the reason it is offline", |e| match e {
        NodeEvent::WhyOffline { device, why: Some(why) } if *device == peer && why.cause == cause => {
            Some(*why)
        }
        _ => None,
    })
    .await
}

fn drops(dev: &TestDevice, peer: g7link_core::DeviceId) -> Vec<LinkDrop> {
    dev.node.recent_drops(Some(peer), 50).unwrap()
}

fn why_events(dev: &mut TestDevice) -> usize {
    drain(dev).iter().filter(|e| matches!(e, NodeEvent::WhyOffline { .. })).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_quit_is_named() {
    let (pc, mut phone) = why_pair(Duration::from_millis(200)).await;
    let pc_id = pc.node.device_id();
    pc.node.shutdown().await;
    let why = wait_why(&mut phone, pc_id, Cause::PeerAppClosed).await;
    assert_eq!(phone.node.why_offline(&pc_id), Some(why));
    let kept = poll_until("the drop", || Some(drops(&phone, pc_id)).filter(|d| !d.is_empty())).await;
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].peer, kept[0].ended, kept[0].cause), (pc_id, None, Some(Cause::PeerAppClosed)));
    assert_eq!(phone.node.recheck_why(&pc_id).map(|w| w.cause), Some(Cause::PeerAppClosed));
    // The PC closed itself: that is no drop there.
    assert!(pc.node.recent_drops(None, 50).unwrap().is_empty());
    assert_eq!(phone.node.debug_why_timers(), 0, "the timer is done");
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_on_one_side_is_named_on_the_other() {
    let (mut pc, mut phone) = why_pair(Duration::from_secs(1)).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_reconnect(phone_id, false).unwrap();
    wait_why(&mut phone, pc_id, Cause::PeerDisconnected).await;
    // The phone keeps dialing and is turned away each time: still one drop.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let kept = drops(&phone, pc_id);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].cause, Some(Cause::PeerDisconnected));
    // The PC chose it: nothing is kept or said there.
    assert!(pc.node.recent_drops(None, 50).unwrap().is_empty());
    assert_eq!(pc.node.why_offline(&phone_id), None);
    assert_eq!(pc.node.recheck_why(&phone_id), None);
    assert_eq!(why_events(&mut pc), 0);
    assert_eq!(pc.node.debug_why_timers(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blip_leaves_no_trace() {
    let (mut pc, mut phone) = why_pair(Duration::from_secs(8)).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    drain(&mut pc);
    drain(&mut phone);
    pc.node.debug_close_session(phone_id);
    wait_offline(&mut pc, phone_id).await;
    wait_online(&mut pc, phone_id).await;
    poll_until("the phone is back", || phone.node.debug_session_serial(pc_id)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    for (dev, peer) in [(&mut pc, phone_id), (&mut phone, pc_id)] {
        assert!(dev.node.recent_drops(None, 50).unwrap().is_empty(), "{}", dev.name);
        assert_eq!(dev.node.why_offline(&peer), None, "{}", dev.name);
        assert_eq!(why_events(dev), 0, "{}", dev.name);
        assert_eq!(dev.node.debug_why_timers(), 0, "{}", dev.name);
    }
}

/// The PC is killed: the phone only saw it stop answering. Back, the PC's
/// report says its app started after that, and the phone's drop says so.
#[tokio::test(flavor = "multi_thread")]
async fn the_report_turns_silence_into_the_peers_cause() {
    let (pc, mut phone) = why_pair(Duration::from_millis(200)).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    // The phone gives up on the link itself, and the PC is gone before it can come back.
    phone.node.debug_close_session(pc_id);
    pc.node.shutdown().await;
    wait_why(&mut phone, pc_id, Cause::Silence).await;
    let kept = poll_until("the drop", || Some(drops(&phone, pc_id)).filter(|d| !d.is_empty())).await;
    assert_eq!((kept[0].ended, kept[0].cause), (None, Some(Cause::Silence)));
    // Clocks count seconds: the PC's next run starts in a later one.
    tokio::time::sleep(Duration::from_millis(1200)).await;

    let TestDevice { node: old_node, dir, .. } = pc;
    drop(old_node);
    let mut pc = start_in(dir, "Desktop", DeviceKind::Desktop).await;
    pc.node.debug_set_drop_settle(Duration::from_millis(200));
    pc.node.set_local_net(plain_net());
    wait_online(&mut pc, phone_id).await;
    wait_for(&mut phone, "the reason taken back", |e| match e {
        NodeEvent::WhyOffline { device, why: None } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    let kept = poll_until("the PC's word on it", || {
        Some(drops(&phone, pc_id)).filter(|d| d[0].cause == Some(Cause::PeerAppClosed))
    })
    .await;
    assert_eq!(kept.len(), 1);
    assert!(kept[0].ended.is_some(), "closed when it came back");
    assert_eq!(phone.node.why_offline(&pc_id), None);
    // The PC kept nothing itself; the phone's report tells it when it was lost.
    let on_pc = poll_until("the phone's word on it", || {
        Some(pc.node.recent_drops(None, 50).unwrap()).filter(|d| !d.is_empty())
    })
    .await;
    assert_eq!(on_pc.len(), 1);
    assert_eq!(on_pc[0].cause, Some(Cause::OwnAppClosed));
    assert!(on_pc[0].ended.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bye_before_silence_is_sleep() {
    let (pc, mut phone) = why_pair(Duration::from_millis(200)).await;
    let pc_id = pc.node.device_id();
    let asked = std::time::Instant::now();
    pc.node.going_to_sleep().await;
    assert!(asked.elapsed() < Duration::from_millis(300), "{:?}", asked.elapsed());
    // The link dies with no word, and the PC doesn't come back.
    phone.node.debug_close_session(pc_id);
    pc.node.shutdown().await;
    wait_why(&mut phone, pc_id, Cause::PeerAsleep).await;
    let kept = poll_until("the drop", || Some(drops(&phone, pc_id)).filter(|d| !d.is_empty())).await;
    assert_eq!(kept[0].cause, Some(Cause::PeerAsleep));

    // With nobody connected there is nobody to tell: it returns at once.
    let asked = std::time::Instant::now();
    phone.node.going_to_sleep().await;
    assert!(asked.elapsed() < Duration::from_millis(100), "{:?}", asked.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_peer_gets_neither_message() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    // The PC is a build from before `link.why`.
    pc.node.debug_without_link_why();
    phone.node.debug_set_drop_settle(Duration::from_millis(200));
    phone.node.set_local_net(plain_net());
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let cap = g7link_protocol::messages::link_why::CAPABILITY;
    assert!(!phone.node.peer_offers(pc_id, cap));
    assert!(pc.node.peer_offers(phone_id, cap));

    // The phone has nothing to say to it, and returns at once.
    let asked = std::time::Instant::now();
    phone.node.going_to_sleep().await;
    assert!(asked.elapsed() < Duration::from_millis(100));
    // Sessions, heartbeats and reconnects as before.
    assert!(ping(&pc, phone_id).await < Duration::from_secs(1));
    let serial = phone.node.debug_session_serial(pc_id);
    drain(&mut phone);
    phone.node.debug_close_session(pc_id);
    wait_offline(&mut phone, pc_id).await;
    wait_online(&mut phone, pc_id).await;
    assert_ne!(phone.node.debug_session_serial(pc_id), serial);
    assert!(ping(&phone, pc_id).await < Duration::from_secs(1));
    // An old build answers a message it doesn't know with `Unsupported`: none was sent.
    let bye = g7link_protocol::Envelope::new(
        g7link_protocol::messages::types::LINK_BYE,
        &g7link_protocol::messages::LinkBye { why: "sleep".into() },
    )
    .unwrap();
    let refused = phone.node.debug_request(pc_id, bye, Duration::from_secs(5)).await.unwrap();
    assert_eq!(refused.t, g7link_protocol::messages::types::ERROR, "what it would have answered");

    // The phone still keeps its own view; the old PC keeps none.
    pc.node.shutdown().await;
    wait_why(&mut phone, pc_id, Cause::PeerAppClosed).await;
    let kept = poll_until("the drop", || Some(drops(&phone, pc_id)).filter(|d| !d.is_empty())).await;
    assert_eq!(kept.last().unwrap().cause, Some(Cause::PeerAppClosed));
    assert!(pc.node.recent_drops(None, 50).unwrap().is_empty());
    assert_eq!(pc.node.why_offline(&phone_id), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_runs_while_connected() {
    // One pair with `link.why`, one as a build before it, side by side.
    let (pc, phone) = why_pair(Duration::from_millis(200)).await;
    let mut old_pc = device("Old desktop", DeviceKind::Desktop).await;
    let mut old_phone = device("Old pixel", DeviceKind::Phone).await;
    old_pc.node.debug_without_link_why();
    old_phone.node.debug_without_link_why();
    pair_qr(&mut old_pc, &mut old_phone).await;
    let all = [&pc, &phone, &old_pc, &old_phone];
    for dev in all {
        dev.node.set_interactive(true);
    }
    let peer_of = |dev: &TestDevice| dev.node.paired_devices().unwrap()[0].id;
    let pings = |dev: &TestDevice| dev.node.wire_counters(peer_of(dev)).unwrap().heartbeat_pings;
    let serials: Vec<_> = all.iter().map(|dev| dev.node.debug_session_serial(peer_of(dev))).collect();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (tasks, before): (Vec<_>, Vec<_>) =
        all.iter().map(|dev| (dev.node.debug_session_tasks(), pings(dev))).unzip();
    // Three heartbeats, and a network change on the way.
    tokio::time::sleep(Duration::from_secs(8)).await;
    for dev in all {
        dev.node.network_changed().await;
        dev.node.set_local_net(LocalNet { kind: NetKind::Mobile, ..plain_net() });
    }
    tokio::time::sleep(Duration::from_secs(8)).await;
    for (i, dev) in all.iter().enumerate() {
        assert_eq!(dev.node.debug_why_timers(), 0, "{}", dev.name);
        assert_eq!(dev.node.debug_session_tasks(), tasks[i], "{}", dev.name);
        assert_eq!(dev.node.debug_session_serial(peer_of(dev)), serials[i], "{}", dev.name);
        assert_eq!(dev.node.why_offline(&peer_of(dev)), None, "{}", dev.name);
        assert!(dev.node.recent_drops(None, 50).unwrap().is_empty(), "{}", dev.name);
    }
    let sent: Vec<u64> = all.iter().zip(&before).map(|(dev, before)| pings(dev) - before).collect();
    assert!(sent[0] >= 3, "{sent:?}");
    // The same heartbeats with and without it (a network change may add one ping).
    assert!(sent[0].abs_diff(sent[2]) <= 1 && sent[1].abs_diff(sent[3]) <= 1, "{sent:?}");
    assert_eq!(pc.node.debug_session_tasks(), old_pc.node.debug_session_tasks());
    assert_eq!(phone.node.debug_session_tasks(), old_phone.node.debug_session_tasks());
}

#[tokio::test(flavor = "multi_thread")]
async fn unpairing_takes_the_drops() {
    let (pc, mut phone) = why_pair(Duration::from_millis(200)).await;
    let pc_id = pc.node.device_id();
    pc.node.shutdown().await;
    wait_why(&mut phone, pc_id, Cause::PeerAppClosed).await;
    poll_until("the drop", || Some(drops(&phone, pc_id)).filter(|d| !d.is_empty())).await;
    with_timeout("unpair", phone.node.unpair(pc_id)).await.unwrap();
    assert!(phone.node.recent_drops(None, 50).unwrap().is_empty());
    assert!(drops(&phone, pc_id).is_empty());
    assert_eq!(phone.node.why_offline(&pc_id), None);
    assert_eq!(phone.node.recheck_why(&pc_id), None);
    assert_eq!(phone.node.debug_why_timers(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_all_takes_the_drops_and_a_changed_network_is_judged_by_itself() {
    let (pc, mut phone) = why_pair(Duration::from_millis(200)).await;
    let pc_id = pc.node.device_id();
    phone.node.debug_close_session(pc_id);
    pc.node.shutdown().await;
    wait_why(&mut phone, pc_id, Cause::Silence).await;
    poll_until("the drop", || Some(drops(&phone, pc_id)).filter(|d| !d.is_empty())).await;
    // The phone leaves Wi-Fi and says only that: no `network_changed`, and no wait for a dial.
    phone.node.set_local_net(LocalNet { kind: NetKind::None, ..plain_net() });
    wait_why(&mut phone, pc_id, Cause::OwnNoNetwork).await;
    phone.node.set_local_net(LocalNet { kind: NetKind::Mobile, ..plain_net() });
    wait_why(&mut phone, pc_id, Cause::OwnMobileData).await;
    phone.node.set_local_net(LocalNet { allowed: false, ..plain_net() });
    wait_why(&mut phone, pc_id, Cause::OwnNotAllowed).await;

    phone.node.clear_all_local_data().unwrap();
    assert!(phone.node.recent_drops(None, 50).unwrap().is_empty());
    assert_eq!(phone.node.paired_devices().unwrap().len(), 1, "the device stays");
}
