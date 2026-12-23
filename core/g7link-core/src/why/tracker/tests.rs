// SPDX-License-Identifier: MPL-2.0
use std::sync::atomic::AtomicU64;

use g7link_protocol::messages::{DeviceInfo, DeviceKind};

use super::*;
use crate::{NetKind, store::DropRow};

const PEER: DeviceId = DeviceId([7; 32]);

fn store() -> Store {
    let store = Store::in_memory().unwrap();
    let info = DeviceInfo {
        name: "Pixel".into(),
        kind: DeviceKind::Phone,
        os: "android".into(),
        os_ver: "17".into(),
        model: None,
        accent: None,
        screen: None,
        install_id: None,
        maker: None,
        distro: None,
    };
    store.upsert_peer(&PEER, &info, 1).unwrap();
    store
}

/// A tracker that was told its network: on Wi-Fi, subnets unknown, so
/// nothing is said about this device's own network.
fn tracker() -> Tracker {
    let tracker = Tracker::new(1_000_000);
    tracker.set_net(LocalNet { kind: NetKind::Wifi, subnets: Vec::new(), tailnet: false, allowed: true });
    tracker
}

fn facts() -> Facts {
    Facts { reconnects: true, away_mode: false, seen: None, dial_failures: 0, addrs: Vec::new() }
}

fn quiet(when: When) -> Option<EndedAt> {
    Some(EndedAt { how: Ended::Quiet, when, bye_sleep: false, session_started: when.at })
}

#[derive(Default)]
struct Heard(Mutex<Vec<Option<Why>>>);

impl Heard {
    fn emit(&self) -> impl Fn(Option<Why>) + '_ {
        |why| lock(&self.0).push(why)
    }

    fn causes(&self) -> Vec<Option<Cause>> {
        lock(&self.0).iter().map(|why| why.map(|w| w.cause)).collect()
    }
}

fn rows(store: &Store) -> Vec<DropRow> {
    store.recent_drops(Some(&PEER), 50).unwrap()
}

/// Ends a session at `when` and waits out the timer; returns the epoch it fired with.
async fn drop_and_settle(tracker: &Tracker, ended: Option<EndedAt>) -> u64 {
    let fired = Arc::new(AtomicU64::new(0));
    let got = fired.clone();
    let store = Store::in_memory().unwrap();
    tracker.down(PEER, ended, &store, &CancellationToken::new(), move |epoch| {
        got.store(epoch, Ordering::SeqCst)
    });
    tokio::time::sleep(SETTLE + Duration::from_secs(1)).await;
    fired.load(Ordering::SeqCst)
}

#[test]
fn how_a_session_ended_is_read_from_its_close() {
    use Closed::*;
    assert_eq!(ended_from(ByPeer(b"reconnect off")), Some(Ended::PeerDisconnected));
    assert_eq!(ended_from(ByPeer(b"shutdown")), Some(Ended::PeerClosedApp));
    assert_eq!(ended_from(ByPeer(b"away mode disabled")), Some(Ended::PathRule { own: false }));
    assert_eq!(ended_from(Lost), Some(Ended::Quiet));
    assert_eq!(ended_from(Here(Some(b"heartbeat timeout"))), Some(Ended::Quiet));
    assert_eq!(ended_from(Here(Some(b"away mode disabled"))), Some(Ended::PathRule { own: true }));
    assert_eq!(ended_from(Here(Some(b"usb disconnected"))), Some(Ended::UsbUnplugged));
    // What this device chose is no drop.
    for own in [&b"reconnect off"[..], b"unpaired", b"shutdown"] {
        assert_eq!(ended_from(Here(Some(own))), None);
    }
    // A reason that explains nothing claims nothing: not even silence.
    for said in [&b"heartbeat timeout"[..], b"usb disconnected", b"unpaired", b"duplicate", b"", b"x"] {
        assert_eq!(ended_from(ByPeer(said)), Some(Ended::Other), "{said:?}");
    }
    assert_eq!(ended_from(Here(Some(b"duplicate"))), Some(Ended::Other));
    assert_eq!(ended_from(Here(None)), Some(Ended::Other));
    assert_eq!(ended_from(Otherwise), Some(Ended::Other));
}

#[tokio::test(start_paused = true)]
async fn a_gap_of_nine_seconds_leaves_nothing() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let start = When { at: Instant::now(), unix: 5000 };
    let fired = Arc::new(AtomicU64::new(0));
    let got = fired.clone();
    tracker
        .down(PEER, quiet(start), &store, &CancellationToken::new(), move |e| got.store(e, Ordering::SeqCst));
    assert_eq!(tracker.timers(), 1);
    tokio::time::sleep(Duration::from_secs(9)).await;
    let back = When { at: start.at + Duration::from_secs(9), unix: 5009 };
    let gap = tracker.up(PEER, &store, back, None, &heard.emit());
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(fired.load(Ordering::SeqCst), 0, "the timer ended with the gap");
    assert_eq!(tracker.timers(), 0);
    assert!(rows(&store).is_empty());
    assert!(heard.causes().is_empty(), "no reason was ever given, so none is taken back");
    // The other device is still told when this one lost it.
    assert_eq!(gap, Gap { down: Some(5000), cause: None });
}

#[tokio::test(start_paused = true)]
async fn a_gap_of_eleven_seconds_is_kept_once() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let start = When { at: Instant::now(), unix: 5000 };
    let epoch = drop_and_settle(&tracker, quiet(start)).await;
    assert_ne!(epoch, 0, "the timer fired");
    assert_eq!(tracker.timers(), 0);
    let settled = When { at: start.at + Duration::from_secs(11), unix: 5011 };
    let judge =
        |trigger, now| tracker.judge_with(&store, PEER, trigger, now, || Some(facts()), &heard.emit());
    assert_eq!(judge(Trigger::Settle(epoch), settled).map(|w| w.cause), Some(Cause::Silence));
    assert_eq!(heard.causes(), [Some(Cause::Silence)]);
    let kept = rows(&store);
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].started, kept[0].ended, kept[0].cause), (5000, None, Some(Cause::Silence)));

    // Judged again with nothing new: no second row, no second event.
    let later = When { at: start.at + Duration::from_secs(40), unix: 5040 };
    judge(Trigger::Poke, later);
    judge(Trigger::Settle(epoch), later);
    assert_eq!(rows(&store).len(), 1);
    assert_eq!(heard.causes(), [Some(Cause::Silence)]);
    assert_eq!(tracker.why(&PEER).map(|w| w.cause), Some(Cause::Silence));

    // It connects: the reason is taken back once, the drop closes.
    let back = When { at: start.at + Duration::from_secs(70), unix: 5070 };
    let gap = tracker.up(PEER, &store, back, Some(4000), &heard.emit());
    assert_eq!(gap, Gap { down: Some(5000), cause: Some(Cause::Silence) });
    assert_eq!(heard.causes(), [Some(Cause::Silence), None]);
    assert_eq!(tracker.why(&PEER), None);
    assert_eq!(rows(&store)[0].ended, Some(5070));
    // A second session right behind it says the same of the gap; a later one nothing.
    let again = When { at: back.at + Duration::from_secs(2), unix: 5072 };
    assert_eq!(tracker.up(PEER, &store, again, Some(5070), &heard.emit()), gap);
    let much_later = When { at: back.at + Duration::from_secs(600), unix: 5670 };
    assert_eq!(tracker.up(PEER, &store, much_later, Some(5072), &heard.emit()), Gap::default());
    assert_eq!(heard.causes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn silence_may_be_named_in_the_first_two_minutes_only() {
    for (after, expected) in [(60, Cause::SeenUnreachable), (130, Cause::Silence)] {
        let (tracker, store, heard) = (tracker(), store(), Heard::default());
        let start = When { at: Instant::now(), unix: 5000 };
        let epoch = drop_and_settle(&tracker, quiet(start)).await;
        let settled = When { at: start.at + Duration::from_secs(10), unix: 5010 };
        tracker.judge_with(&store, PEER, Trigger::Settle(epoch), settled, || Some(facts()), &heard.emit());
        assert_eq!(rows(&store)[0].cause, Some(Cause::Silence));

        let now = When { at: start.at + Duration::from_secs(after), unix: 5000 + after as i64 };
        let seen = Facts { seen: Some(now.at - Duration::from_secs(5)), dial_failures: 3, ..facts() };
        let why = tracker.judge_with(&store, PEER, Trigger::Poke, now, || Some(seen), &heard.emit());
        // What shows now follows the evidence either way; the list only early on.
        assert_eq!(why.map(|w| w.cause), Some(Cause::SeenUnreachable));
        assert_eq!(heard.causes(), [Some(Cause::Silence), Some(Cause::SeenUnreachable)]);
        assert_eq!(rows(&store)[0].cause, Some(expected), "after {after} s");
    }
}

#[tokio::test(start_paused = true)]
async fn a_cause_this_device_is_sure_of_is_never_revised() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let start = When { at: Instant::now(), unix: 5000 };
    let ended =
        EndedAt { how: Ended::PeerClosedApp, when: start, bye_sleep: false, session_started: start.at };
    let epoch = drop_and_settle(&tracker, Some(ended)).await;
    let settled = When { at: start.at + Duration::from_secs(10), unix: 5010 };
    tracker.judge_with(&store, PEER, Trigger::Settle(epoch), settled, || Some(facts()), &heard.emit());
    let now = When { at: start.at + Duration::from_secs(30), unix: 5030 };
    let seen = Facts { seen: Some(now.at), dial_failures: 3, ..facts() };
    tracker.judge_with(&store, PEER, Trigger::Poke, now, || Some(seen), &heard.emit());
    assert_eq!(heard.causes(), [Some(Cause::PeerAppClosed), Some(Cause::SeenUnreachable)]);
    assert_eq!(rows(&store)[0].cause, Some(Cause::PeerAppClosed));
}

#[test]
fn fifty_pokes_are_one_judgement_in_five_seconds() {
    let tracker = tracker();
    let start = Instant::now();
    let due = (0..50).filter(|i| tracker.due(&PEER, start + Duration::from_millis(i * 90))).count();
    assert_eq!(due, 1, "50 pokes in 4.5 s");
    assert!(tracker.due(&PEER, start + Duration::from_secs(5)));
    assert!(!tracker.due(&PEER, start + Duration::from_secs(9)));
    // Connected: nothing is judged.
    let (store, heard) = (store(), Heard::default());
    let now = When { at: start + Duration::from_secs(60), unix: 60 };
    tracker.up(PEER, &store, now, None, &heard.emit());
    assert!(!tracker.due(&PEER, now.at + Duration::from_secs(60)));
    assert_eq!(tracker.judge_with(&store, PEER, Trigger::Asked, now, || Some(facts()), &heard.emit()), None);
    assert!(tracker.offline().is_empty());
}

#[test]
fn a_reason_is_said_only_when_it_changes() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let start = Instant::now();
    let at = |secs: u64| When { at: start + Duration::from_secs(secs), unix: secs as i64 };
    let judge = |now, facts: Facts| {
        tracker.judge_with(&store, PEER, Trigger::Poke, now, || Some(facts), &heard.emit())
    };
    // Started offline, nothing known: nothing said.
    assert_eq!(judge(at(0), facts()), None);
    assert_eq!(judge(at(10), Facts { dial_failures: 9, ..facts() }), None);
    assert!(heard.causes().is_empty());
    // Seen on this network, and dials fail.
    let seen = |secs| Facts { seen: Some(at(secs).at), dial_failures: 2, ..facts() };
    judge(at(20), seen(19));
    judge(at(30), seen(29));
    assert_eq!(heard.causes(), [Some(Cause::SeenUnreachable)]);
    // The sighting grows old: back to nothing, said once.
    judge(at(200), seen(29));
    judge(at(210), seen(29));
    assert_eq!(heard.causes(), [Some(Cause::SeenUnreachable), None]);
    // Reconnecting turned off, or an old protocol: never a reason.
    assert_eq!(judge(at(220), Facts { reconnects: false, ..seen(219) }), None);
    tracker.dialed(&PEER, true);
    assert_eq!(judge(at(230), seen(229)), None);
    tracker.dialed(&PEER, false);
    assert_eq!(judge(at(240), seen(239)).map(|w| w.cause), Some(Cause::SeenUnreachable));
    // No drop is kept for a device that never connected in this run.
    assert!(rows(&store).is_empty());
    // Unpaired while a judgement ran: nothing comes of it.
    assert_eq!(tracker.judge_with(&store, PEER, Trigger::Poke, at(250), || None, &heard.emit()), None);
    tracker.forget(&PEER);
    assert_eq!(tracker.why(&PEER), None);
}

#[test]
fn the_ring_keeps_the_newest_eight_for_two_minutes() {
    let tracker = tracker();
    let start = Instant::now();
    let ip = |n: u8| IpAddr::V4(Ipv4Addr::new(192, 168, 1, n));
    for n in 0..12u8 {
        tracker.inbound_failed(ip(n), start + Duration::from_secs(u64::from(n)));
    }
    let now = start + Duration::from_secs(20);
    let all: Vec<IpAddr> = (0..12).map(ip).collect();
    assert_eq!(tracker.inbound_failures(&all, None, now), 8);
    assert_eq!(tracker.inbound_failures(&[ip(3)], None, now), 0, "the oldest four went");
    assert_eq!(tracker.inbound_failures(&[ip(4), ip(11)], None, now), 2);
    // Only what came after the session ended counts.
    assert_eq!(tracker.inbound_failures(&all, Some(start + Duration::from_secs(9)), now), 2);
    // Over two minutes old: ignored.
    assert_eq!(tracker.inbound_failures(&all, None, start + Duration::from_secs(125)), 6);
    assert_eq!(tracker.inbound_failures(&all, None, start + Duration::from_secs(300)), 0);
    // An IPv4 address that came mapped into IPv6 is the same address.
    tracker.inbound_failed("::ffff:192.168.1.50".parse().unwrap(), now);
    assert_eq!(tracker.inbound_failures(&[ip(50)], None, now), 1);
}

#[tokio::test(start_paused = true)]
async fn failed_handshakes_from_its_address_mean_answers_are_lost() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let start = When { at: Instant::now(), unix: 5000 };
    let addr: IpAddr = "192.168.1.7".parse().unwrap();
    // One from before the session ended, one from someone else: neither counts.
    tracker.inbound_failed(addr, start.at - Duration::from_secs(3));
    tracker.inbound_failed("192.168.1.99".parse().unwrap(), start.at + Duration::from_secs(4));
    tracker.inbound_failed(addr, start.at + Duration::from_secs(5));
    let epoch = drop_and_settle(&tracker, quiet(start)).await;
    let known = || Some(Facts { addrs: vec![addr, "100.64.0.7".parse().unwrap()], ..facts() });
    let settled = When { at: start.at + Duration::from_secs(10), unix: 5010 };
    let why = tracker.judge_with(&store, PEER, Trigger::Settle(epoch), settled, known, &heard.emit());
    assert_eq!(why.map(|w| w.cause), Some(Cause::Silence), "one failed handshake isn't enough");
    tracker.inbound_failed(addr, start.at + Duration::from_secs(12));
    let now = When { at: start.at + Duration::from_secs(15), unix: 5015 };
    let why = tracker.judge_with(&store, PEER, Trigger::Poke, now, known, &heard.emit());
    assert_eq!(why.map(|w| w.cause), Some(Cause::AnswersLost));
    assert_eq!(rows(&store)[0].cause, Some(Cause::AnswersLost));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_didnt_outlast_a_sleep_is_listed_as_asleep() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let up_since = Instant::now();
    let slept = When { at: up_since + Duration::from_secs(100), unix: 7000 };
    tracker.sleeping(slept);
    // Two hours on the wall clock, which the other clock doesn't count.
    let woke = slept.at + Duration::from_secs(1);
    tracker.woke(woke);
    let ended = When { at: woke + Duration::from_secs(15), unix: 14_216 };
    let epoch = drop_and_settle(
        &tracker,
        Some(EndedAt { how: Ended::Quiet, when: ended, bye_sleep: false, session_started: up_since }),
    )
    .await;
    let settled = When { at: ended.at + Duration::from_secs(10), unix: 14_226 };
    let why =
        tracker.judge_with(&store, PEER, Trigger::Settle(epoch), settled, || Some(facts()), &heard.emit());
    assert_eq!(why.map(|w| w.cause), Some(Cause::Silence), "what shows is what was seen");
    let kept = rows(&store);
    assert_eq!((kept[0].started, kept[0].cause), (7000, Some(Cause::OwnAsleep)), "from when it slept");
    let gap = tracker.up(PEER, &store, When { at: settled.at, unix: 14_300 }, None, &heard.emit());
    assert_eq!(gap, Gap { down: Some(14_216), cause: Some(Cause::OwnAsleep) });

    // A session that began after the wake, or ended long after it, wasn't slept through.
    let fresh = EndedAt { how: Ended::Quiet, when: ended, bye_sleep: false, session_started: woke };
    assert_eq!(tracker.slept_through(&fresh), None);
    let late = When { at: woke + Duration::from_secs(121), unix: 14_400 };
    let old = EndedAt { how: Ended::Quiet, when: late, bye_sleep: false, session_started: up_since };
    assert_eq!(tracker.slept_through(&old), None);
    // Told of the sleep but not yet of the wake: not known to have slept.
    tracker.sleeping(When { at: late.at, unix: 14_400 });
    let during = When { at: late.at + Duration::from_secs(1), unix: 14_401 };
    let unsure = EndedAt { how: Ended::Quiet, when: during, bye_sleep: false, session_started: up_since };
    assert_eq!(tracker.slept_through(&unsure), None);
}

#[tokio::test(start_paused = true)]
async fn a_judgement_that_ends_after_the_device_is_back_is_dropped() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let start = When { at: Instant::now(), unix: 5000 };
    let epoch = drop_and_settle(&tracker, quiet(start)).await;
    let settled = When { at: start.at + Duration::from_secs(10), unix: 5010 };
    // The device comes back while the facts are being read.
    let back = || {
        tracker.up(PEER, &store, settled, None, &heard.emit());
        Some(facts())
    };
    assert_eq!(tracker.judge_with(&store, PEER, Trigger::Settle(epoch), settled, back, &heard.emit()), None);
    assert!(rows(&store).is_empty());
    assert!(heard.causes().is_empty());
    // The timer of an earlier drop says nothing about a later one.
    let again = When { at: settled.at + Duration::from_secs(50), unix: 5060 };
    let later = drop_and_settle(&tracker, quiet(again)).await;
    assert_ne!(later, epoch);
    let now = When { at: again.at + Duration::from_secs(10), unix: 5070 };
    assert_eq!(
        tracker.judge_with(&store, PEER, Trigger::Settle(epoch), now, || Some(facts()), &heard.emit()),
        None
    );
    assert!(rows(&store).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_session_this_device_ended_itself_starts_no_timer() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let now = When { at: Instant::now(), unix: 5000 };
    tracker.up(PEER, &store, now, None, &heard.emit());
    assert_eq!(drop_and_settle(&tracker, None).await, 0);
    assert_eq!(tracker.timers(), 0);
    assert_eq!(tracker.offline(), [PEER]);
    // Offline now, with nothing known of the end: nothing is claimed.
    let later = When { at: now.at + Duration::from_secs(30), unix: 5030 };
    assert_eq!(tracker.judge_with(&store, PEER, Trigger::Poke, later, || Some(facts()), &heard.emit()), None);
    assert!(rows(&store).is_empty());
}

#[tokio::test(start_paused = true)]
async fn timers_end_with_the_node_and_with_the_device() {
    let (tracker, store) = (tracker(), store());
    let node = CancellationToken::new();
    let when = When { at: Instant::now(), unix: 5000 };
    let fired = Arc::new(AtomicU64::new(0));
    for peer in [PEER, DeviceId([8; 32])] {
        let got = fired.clone();
        tracker.down(peer, quiet(when), &store, &node, move |epoch| got.store(epoch, Ordering::SeqCst));
    }
    assert_eq!(tracker.timers(), 2);
    tracker.forget(&PEER);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(tracker.timers(), 1, "unpaired");
    node.cancel();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(tracker.timers(), 0, "shut down");
    tokio::time::sleep(SETTLE).await;
    assert_eq!(fired.load(Ordering::SeqCst), 0);
    // A drop right after another replaces its timer.
    let node = CancellationToken::new();
    for _ in 0..3 {
        tracker.down(PEER, quiet(when), &store, &node, |_| {});
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(tracker.timers(), 1);
}

/// A device that turns this one away on every dial is "back" for a
/// moment each time: that is one drop, not one per dial.
#[tokio::test(start_paused = true)]
async fn a_session_too_short_to_count_doesnt_end_the_drop() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let node = CancellationToken::new();
    let start = When { at: Instant::now(), unix: 5000 };
    let turned_away = |when| {
        Some(EndedAt { how: Ended::PeerDisconnected, when, bye_sleep: false, session_started: when.at })
    };
    let fired = Arc::new(AtomicU64::new(0));
    let got = fired.clone();
    tracker.down(PEER, turned_away(start), &store, &node, move |e| got.store(e, Ordering::SeqCst));
    tokio::time::sleep(SETTLE + Duration::from_secs(1)).await;
    let settled = When { at: start.at + Duration::from_secs(10), unix: 5010 };
    let epoch = fired.load(Ordering::SeqCst);
    tracker.judge_with(&store, PEER, Trigger::Settle(epoch), settled, || Some(facts()), &heard.emit());
    assert_eq!(rows(&store)[0].cause, Some(Cause::PeerDisconnected));

    // Five dials, each registered and turned away within a second.
    let mut at = settled;
    for _ in 0..5 {
        at = When { at: at.at + Duration::from_secs(60), unix: at.unix + 60 };
        tracker.up(PEER, &store, at, None, &heard.emit());
        assert_eq!(rows(&store)[0].ended, Some(at.unix));
        let gone = When { at: at.at + Duration::from_secs(1), unix: at.unix + 1 };
        let got = fired.clone();
        tracker.down(PEER, turned_away(gone), &store, &node, move |e| got.store(e, Ordering::SeqCst));
        tokio::time::sleep(SETTLE + Duration::from_secs(1)).await;
        let now = When { at: gone.at + Duration::from_secs(10), unix: gone.unix + 10 };
        let epoch = fired.load(Ordering::SeqCst);
        tracker.judge_with(&store, PEER, Trigger::Settle(epoch), now, || Some(facts()), &heard.emit());
    }
    let kept = rows(&store);
    assert_eq!(kept.len(), 1, "one drop");
    assert_eq!((kept[0].started, kept[0].ended), (5000, None));

    // A session that lasted is the end of it: the next drop is a new one.
    at = When { at: at.at + Duration::from_secs(60), unix: at.unix + 60 };
    tracker.up(PEER, &store, at, None, &heard.emit());
    let gone = When { at: at.at + Duration::from_secs(30), unix: at.unix + 30 };
    let got = fired.clone();
    tracker.down(PEER, turned_away(gone), &store, &node, move |e| got.store(e, Ordering::SeqCst));
    tokio::time::sleep(SETTLE + Duration::from_secs(1)).await;
    let now = When { at: gone.at + Duration::from_secs(10), unix: gone.unix + 10 };
    let epoch = fired.load(Ordering::SeqCst);
    tracker.judge_with(&store, PEER, Trigger::Settle(epoch), now, || Some(facts()), &heard.emit());
    let kept = rows(&store);
    assert_eq!(kept.len(), 2);
    assert_eq!((kept[0].started, kept[1].ended), (gone.unix, Some(at.unix)));
}

#[test]
fn the_network_is_taken_bounded_and_only_when_it_changed() {
    let tracker = Tracker::new(1);
    let ip = |n: u8| Ipv4Addr::new(10, 0, n, 1);
    let mut net = LocalNet {
        kind: NetKind::Wifi,
        subnets: (0..40).map(|n| (ip(n), 24)).collect(),
        tailnet: false,
        allowed: true,
    };
    net.subnets.insert(0, (ip(200), 0));
    net.subnets.insert(1, (ip(201), 33));
    assert!(tracker.set_net(net.clone()));
    assert!(!tracker.set_net(net.clone()), "the same again");
    let kept = lock(&tracker.net).clone().unwrap();
    assert_eq!(kept.subnets.len(), MAX_SUBNETS);
    assert_eq!(kept.subnets[0], (ip(0), 24), "a prefix that is no network is left out");
    net.kind = NetKind::Mobile;
    assert!(tracker.set_net(net));
}

#[test]
fn turned_off_it_follows_nothing() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    tracker.turn_off();
    let now = When { at: Instant::now(), unix: 5000 };
    assert!(!tracker.due(&PEER, now.at));
    tracker.inbound_failed("192.168.1.7".parse().unwrap(), now.at);
    assert!(lock(&tracker.inbound).is_empty());
    assert_eq!(tracker.up(PEER, &store, now, None, &heard.emit()), Gap::default());
    assert_eq!(tracker.judge_with(&store, PEER, Trigger::Asked, now, || Some(facts()), &heard.emit()), None);
    assert!(lock(&tracker.peers).is_empty());
}

fn asleep_since(down: i64, now: i64) -> LinkReport {
    LinkReport { now, down: Some(down), cause: "own_asleep".into(), run_started: 1 }
}

/// Connected for ten hours, apart for two seconds (no drop is kept for
/// that), then "I was asleep for ten hours": nothing is added.
#[tokio::test(start_paused = true)]
async fn a_report_after_a_blip_adds_no_drop_over_the_session() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let node = CancellationToken::new();
    let start = Instant::now();
    let at = |secs: u64| When { at: start + Duration::from_secs(secs), unix: 100_000 + secs as i64 };
    tracker.up(PEER, &store, at(0), None, &heard.emit());
    tracker.down(PEER, quiet(at(36_000)), &store, &node, |_| {});
    tracker.up(PEER, &store, at(36_002), Some(at(0).unix), &heard.emit());
    tracker.take(&store, PEER, &asleep_since(at(0).unix, at(36_002).unix), at(36_002).unix).unwrap();
    assert!(rows(&store).is_empty(), "{:?}", rows(&store));

    // Apart for ten minutes with nothing kept here (no cause was known):
    // the drop may be added, from where this device lost it.
    tracker.down(PEER, quiet(at(40_000)), &store, &node, |_| {});
    tracker.up(PEER, &store, at(40_600), Some(at(36_002).unix), &heard.emit());
    tracker.take(&store, PEER, &asleep_since(at(0).unix, at(40_600).unix), at(40_600).unix).unwrap();
    let kept = rows(&store);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].cause, Some(Cause::PeerAsleep));
    assert_eq!(
        (kept[0].started, kept[0].ended),
        (at(40_000).unix - report::NOTICED_WITHIN_SECS, Some(at(40_600).unix))
    );
}

/// A report is about the drop its session closed: one that came after a
/// later blip doesn't rename the drop before.
#[tokio::test(start_paused = true)]
async fn a_report_names_only_the_drop_its_session_closed() {
    let (tracker, store, heard) = (tracker(), store(), Heard::default());
    let node = CancellationToken::new();
    let start = Instant::now();
    let at = |secs: u64| When { at: start + Duration::from_secs(secs), unix: 100_000 + secs as i64 };
    let fired = Arc::new(AtomicU64::new(0));
    tracker.up(PEER, &store, at(0), None, &heard.emit());
    // Gone for twenty seconds: kept as "stopped answering".
    let got = fired.clone();
    tracker.down(PEER, quiet(at(100)), &store, &node, move |e| got.store(e, Ordering::SeqCst));
    tokio::time::sleep(SETTLE + Duration::from_secs(1)).await;
    let epoch = fired.load(Ordering::SeqCst);
    tracker.judge_with(&store, PEER, Trigger::Settle(epoch), at(110), || Some(facts()), &heard.emit());
    tracker.up(PEER, &store, at(120), Some(at(0).unix), &heard.emit());
    assert_eq!(rows(&store)[0].cause, Some(Cause::Silence));
    // That session lasts; then a blip, and the report of the session after it.
    tracker.down(PEER, quiet(at(140)), &store, &node, |_| {});
    tracker.up(PEER, &store, at(142), Some(at(120).unix), &heard.emit());
    tracker.take(&store, PEER, &asleep_since(at(100).unix, at(142).unix), at(142).unix).unwrap();
    let kept = rows(&store);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].cause, Some(Cause::Silence), "the older drop keeps its cause");

    // The report of the session that closed a drop does name it, and a
    // second session right after (both sides dialed) is about the same one.
    let got = fired.clone();
    tracker.down(PEER, quiet(at(300)), &store, &node, move |e| got.store(e, Ordering::SeqCst));
    tokio::time::sleep(SETTLE + Duration::from_secs(1)).await;
    let epoch = fired.load(Ordering::SeqCst);
    tracker.judge_with(&store, PEER, Trigger::Settle(epoch), at(310), || Some(facts()), &heard.emit());
    tracker.up(PEER, &store, at(320), Some(at(142).unix), &heard.emit());
    tracker.up(PEER, &store, at(321), Some(at(320).unix), &heard.emit());
    tracker.take(&store, PEER, &asleep_since(at(300).unix, at(321).unix), at(321).unix).unwrap();
    let kept = rows(&store);
    assert_eq!(kept.len(), 2);
    assert_eq!((kept[0].cause, kept[1].cause), (Some(Cause::PeerAsleep), Some(Cause::Silence)));
}
