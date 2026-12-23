// SPDX-License-Identifier: MPL-2.0

use super::hub::{ClientSlot, Outbox, Subscription};
use super::*;

#[test]
fn thinking_reaches_each_client_in_the_form_it_understands() {
    let hub = Hub::default();
    let mut boxes = Vec::new();
    for (id, items2) in [(1, false), (2, true)] {
        let outbox = Arc::new(Outbox::new());
        let mut slot = ClientSlot::new(ClientKind::Test, Caps { items2, items3: true }, outbox.clone());
        slot.subscription =
            Some(Subscription { threads: ThreadSelection::All, deltas: true, sessions: false });
        hub.lock().insert(id, slot);
        boxes.push(outbox);
    }
    let item = Item { text: Some("Look.".into()), ..Item::new(3, "r", ItemKind::Reasoning, 1) };
    hub.broadcast(&Event::ThreadItem(ThreadItemEvent { thread_id: "t".into(), item: item.clone() }));
    hub.broadcast_items2(&Event::ThreadDelta(ThreadDeltaEvent {
        thread_id: "t".into(),
        seq: 3,
        item_id: "r".into(),
        offset: 0,
        text: "Look.".into(),
    }));
    let unknown = Item::new(4, "x", ItemKind::Unknown, 1);
    hub.broadcast(&Event::ThreadItem(ThreadItemEvent { thread_id: "t".into(), item: unknown }));
    let events = |outbox: &Outbox| {
        let mut seen = Vec::new();
        while let Some(line) = outbox.pop() {
            let ServerLine::Event(line) = ServerLine::parse(&line.text).unwrap() else { panic!() };
            seen.push(Event::from_line(&line).unwrap());
        }
        seen
    };
    let old = events(&boxes[0]);
    assert_eq!(old, [Event::ThreadItem(ThreadItemEvent { thread_id: "t".into(), item: item.legacy() })]);
    let new = events(&boxes[1]);
    assert_eq!(new.len(), 2);
    assert_eq!(new[0], Event::ThreadItem(ThreadItemEvent { thread_id: "t".into(), item }));
    assert!(matches!(&new[1], Event::ThreadDelta(d) if d.seq == 3));
}

#[test]
fn a_full_outbox_drops_deltas_first_then_closes() {
    let outbox = Outbox::new();
    for i in 0..CLIENT_QUEUE {
        outbox.push(format!("d{i}"), i % 2 == 0);
    }
    outbox.push("delta".into(), true);
    assert_eq!(outbox.queue.lock().unwrap().len(), CLIENT_QUEUE, "a delta into a full queue is dropped");
    outbox.push("item".into(), false);
    assert_eq!(outbox.queue.lock().unwrap().back().unwrap().text, "item");
    assert!(!outbox.is_closed());
    assert_eq!(outbox.queue.lock().unwrap().front().unwrap().text, "d1", "the oldest delta went first");
    for i in 0..CLIENT_QUEUE {
        outbox.push(format!("x{i}"), false);
    }
    assert!(outbox.is_closed(), "full of items: closed");
}

fn phone(device: &str, thread: Option<&str>) -> RemoteView {
    RemoteView {
        device_id: device.into(),
        device_name: "Pixel".into(),
        thread_id: thread.map(str::to_owned),
        session_id: None,
        pane: None,
        dnd: false,
    }
}

#[test]
fn only_g7_link_says_who_is_at_the_pc() {
    assert!(Role::Client(ClientKind::Link, Caps::default()).sets_presence());
    for kind in [ClientKind::Launcher, ClientKind::Bridge, ClientKind::Cli, ClientKind::Test] {
        assert!(!Role::Client(kind, Caps::default()).sets_presence(), "{kind:?}");
    }
    assert!(!Role::Bridge { thread_id: "a".repeat(32), generation: 1 }.sets_presence());
}

#[tokio::test]
async fn presence_from_anyone_but_g7_link_is_denied() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let params = serde_json::to_value(UiPresenceParams { at_pc: true, ..Default::default() }).unwrap();
    let err = host.ui_presence(false, 1, params.clone()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Denied);
    assert_eq!(host.hub.presence_event(Instant::now()), PresenceEvent::default(), "nothing kept");
    host.ui_presence(true, 1, params).unwrap();
    assert!(host.hub.presence_event(Instant::now()).at_pc);
    let nine = (0..9).map(|n| phone(&n.to_string(), None)).collect();
    let nine = serde_json::to_value(UiPresenceParams { remote: nine, ..Default::default() }).unwrap();
    assert_eq!(host.ui_presence(true, 1, nine).unwrap_err().code, ErrorCode::BadRequest);
    assert!(host.hub.presence_event(Instant::now()).at_pc, "a refused one changes nothing");
}

#[test]
fn a_thread_a_phone_shows_is_viewed_while_fresh_and_its_connection_is_open() {
    let hub = Hub::default();
    let t = "a".repeat(32);
    let t0 = Instant::now();
    assert!(!hub.viewed_at(&t, t0));
    let link = hub.test_viewer(ClientKind::Link, None);
    let presence = UiPresenceParams { remote: vec![phone("p", Some(&t))], ..Default::default() };
    hub.lock_presence().set(link, presence.clone(), t0);
    assert!(hub.viewed_at(&t, t0 + Duration::from_secs(59)));
    assert!(!hub.viewed_at(&"b".repeat(32), t0));
    assert!(!hub.viewed_at(&t, t0 + Duration::from_secs(61)), "stale");
    hub.lock_presence().set(link, presence, t0);
    hub.lock().remove(&link);
    assert!(hub.lock_presence().closed(link));
    assert!(!hub.viewed_at(&t, t0), "its connection closed");
}

#[test]
fn the_presence_event_lists_views_newest_first_to_those_that_asked() {
    let hub = Hub::default();
    let ids: Vec<String> = (1..=6).map(|n| format!("{n:032x}")).collect();
    let launcher = hub.test_viewer(ClientKind::Launcher, None);
    let link = hub.test_viewer(ClientKind::Link, None);
    let quiet = hub.test_viewer(ClientKind::Launcher, None);
    let test = hub.test_viewer(ClientKind::Test, Some(&ids[5]));
    let view = |client: u64, id: &str| {
        let seq = hub.next_seq();
        hub.set(client, |s| {
            s.viewing = Some(id.to_owned());
            s.viewing_since = seq;
        });
    };
    view(launcher, &ids[0]);
    view(link, &ids[1]);
    view(quiet, &ids[1]);
    view(launcher, &ids[2]);
    let extra: Vec<u64> = (0..3).map(|_| hub.test_viewer(ClientKind::Link, None)).collect();
    for (client, id) in extra.iter().zip(&ids[3..5]) {
        view(*client, id);
    }
    view(extra[2], "not a thread id");
    let event = hub.presence_event(Instant::now());
    let newest = [&ids[4], &ids[3], &ids[2], &ids[1]].map(String::clone);
    assert_eq!(event.viewing, newest, "newest first, each once, at most 4");
    assert!(!event.viewing.contains(&ids[5]), "a test connection shows nobody anything");
    for client in [launcher, link, test] {
        hub.set(client, |s| s.presence = true);
    }
    hub.send_presence(&event, None);
    let line = Event::UiPresence(event.clone()).to_line();
    assert_eq!(hub.test_lines(launcher), std::slice::from_ref(&line));
    assert_eq!(hub.test_lines(link), [line]);
    assert!(hub.test_lines(quiet).is_empty(), "it didn't say presence");
    assert!(hub.test_lines(test).is_empty(), "not a launcher or G7 Link");
    hub.send_presence(&event, Some(link));
    assert!(hub.test_lines(launcher).is_empty());
    assert_eq!(hub.test_lines(link).len(), 1);
}

#[test]
fn scan_progress_reaches_only_the_connections_that_scan() {
    let hub = Hub::default();
    let subscribed = hub.test_subscriber(Caps::default());
    let scanning = hub.test_viewer(ClientKind::Link, None);
    hub.set(scanning, |slot| slot.scans = true);
    let scanned = Event::SessionsScanned(SessionsScannedEvent { total: 12, scanning: true, partial: false });
    hub.broadcast(&scanned);
    let progress = Event::ImportProgress(ImportProgressEvent {
        job: "0123456789abcdef".into(),
        done: 1,
        failed: 0,
        total: 2,
        thread_id: None,
    });
    hub.broadcast(&progress);
    let cut =
        Event::ThreadCut(ThreadCutEvent { thread_id: "t".into(), from_seq: 3, to_seq: 9, restored: false });
    hub.broadcast(&cut);
    assert_eq!(hub.test_lines(scanning), [scanned.to_line()], "unsubscribed, but it asked to scan");
    assert_eq!(hub.test_lines(subscribed), [progress.to_line(), cut.to_line()]);
}
