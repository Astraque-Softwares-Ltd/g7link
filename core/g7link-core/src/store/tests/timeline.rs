// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::timeline::{NewTimelineEntry, TimelineKind, TimelineQuery, TimelineRetention};

#[test]
fn timeline_crud_filters_and_retention() {
    let store = Store::in_memory().unwrap();
    let dev_a = DeviceId([1; 32]);
    let dev_b = DeviceId([2; 32]);
    let now = 1_700_000_000i64;

    let file_id = store
        .insert_timeline(
            &NewTimelineEntry {
                kind: TimelineKind::File,
                device_id: dev_a,
                device_name: "Pixel 9".into(),
                incoming: true,
                timestamp: now - 300,
                title: "report.pdf".into(),
                detail: "1 file".into(),
                target: "/tmp/report.pdf".into(),
                size_bytes: 4096,
                duration_secs: 0,
                ref_id: Some("tx-1".into()),
            },
            now,
        )
        .unwrap();
    let _clip_id = store
        .insert_timeline(
            &NewTimelineEntry {
                kind: TimelineKind::Clip,
                device_id: dev_a,
                device_name: "Pixel 9".into(),
                incoming: false,
                timestamp: now - 200,
                title: String::new(),
                detail: "text".into(),
                target: String::new(),
                size_bytes: 0,
                duration_secs: 0,
                ref_id: Some("clip-42".into()),
            },
            now,
        )
        .unwrap();
    let session_id = store
        .insert_timeline(
            &NewTimelineEntry {
                kind: TimelineKind::Session,
                device_id: dev_b,
                device_name: "Galaxy Tab".into(),
                incoming: true,
                timestamp: now - 100,
                title: "Webcam".into(),
                detail: "1920×1080 · 30 fps".into(),
                target: String::new(),
                size_bytes: 0,
                duration_secs: 0,
                ref_id: None,
            },
            now,
        )
        .unwrap();

    // Update session duration on stream end.
    assert!(store.update_timeline_duration(session_id, 95).unwrap());
    assert_eq!(store.get_timeline(session_id).unwrap().unwrap().duration_secs, 95);

    // Upgrade transfer row to Photo when saved by the photo pipeline.
    assert!(
        store
            .update_timeline_by_ref(
                "tx-1",
                TimelineKind::Photo,
                "IMG_0001.jpg",
                "Saved photo",
                "/tmp/IMG_0001.jpg",
                8192
            )
            .unwrap()
    );
    let updated = store.get_timeline(file_id).unwrap().unwrap();
    assert_eq!(updated.kind, TimelineKind::Photo);
    assert_eq!(updated.title, "IMG_0001.jpg");
    assert_eq!(updated.size_bytes, 8192);

    // Filter by kind.
    let photos = store
        .query_timeline(
            &TimelineQuery { kind: Some(TimelineKind::Photo), limit: 10, ..Default::default() },
            &[],
        )
        .unwrap();
    assert_eq!(photos.total, 1);
    assert_eq!(photos.entries[0].title, "IMG_0001.jpg");

    // Filter by device.
    let tab = store
        .query_timeline(&TimelineQuery { device: Some(dev_b), limit: 10, ..Default::default() }, &[])
        .unwrap();
    assert_eq!(tab.total, 1);
    assert_eq!(tab.entries[0].title, "Webcam");

    // Search matching linked clip IDs (without clip text in SQLite).
    let clips = store
        .query_timeline(
            &TimelineQuery { search: Some("secret-phrase".into()), limit: 10, ..Default::default() },
            &["clip-42".to_owned()],
        )
        .unwrap();
    assert_eq!(clips.total, 1);
    assert_eq!(clips.entries[0].kind, TimelineKind::Clip);

    // Retention auto-purge by max_entries and max_days.
    store.set_timeline_retention(TimelineRetention { max_days: 1, max_entries: 2 }, now).unwrap();
    let all = store.query_timeline(&TimelineQuery { limit: 10, ..Default::default() }, &[]).unwrap();
    assert_eq!(all.total, 2);

    assert!(store.delete_timeline(session_id).unwrap());
    assert_eq!(store.clear_timeline().unwrap(), 1);
}

#[test]
fn timeline_5000_entries_paging_is_fast() {
    let store = Store::in_memory().unwrap();
    let dev = DeviceId([5; 32]);
    let base = 1_700_000_000i64;
    for i in 0..5_050i64 {
        store
            .insert_timeline(
                &NewTimelineEntry {
                    kind: if i % 2 == 0 { TimelineKind::File } else { TimelineKind::Link },
                    device_id: dev,
                    device_name: "Pixel 9".into(),
                    incoming: i % 3 == 0,
                    timestamp: base + i,
                    title: format!("item-{i}.txt"),
                    detail: "1 file".into(),
                    target: format!("/tmp/item-{i}.txt"),
                    size_bytes: 128,
                    duration_secs: 0,
                    ref_id: None,
                },
                base + i,
            )
            .unwrap();
    }
    let started = std::time::Instant::now();
    let page0 =
        store.query_timeline(&TimelineQuery { offset: 0, limit: 100, ..Default::default() }, &[]).unwrap();
    let page25 =
        store.query_timeline(&TimelineQuery { offset: 2500, limit: 100, ..Default::default() }, &[]).unwrap();
    let elapsed = started.elapsed();
    // Default cap is 5,000 entries, so oldest 50 were auto-purged.
    assert_eq!(page0.total, 5_000);
    assert_eq!(page0.entries.len(), 100);
    assert!(page0.has_more);
    assert_eq!(page0.entries[0].title, "item-5049.txt");
    assert_eq!(page25.entries.len(), 100);
    assert!(elapsed.as_millis() < 200, "paging 5,000 entries took {elapsed:?}");
}

#[test]
fn data_retention_counts_and_clear_all_preserves_peers_and_meta() {
    use g7link_protocol::messages::{Notification, NotificationChatMessage, NotificationConversation};
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([8; 32]);
    let now = 1_700_000_000i64;

    // Seed peer, toggle, and meta.
    store.upsert_peer(&peer, &info("Pixel 9"), now).unwrap();
    store.set_toggle(&peer, "clipboard", false).unwrap();
    store.set_timeline_retention(TimelineRetention { max_days: 30, max_entries: 5000 }, now).unwrap();

    // Seed timeline entries (2 File + 1 Link).
    for (i, kind) in [TimelineKind::File, TimelineKind::File, TimelineKind::Link].into_iter().enumerate() {
        store
            .insert_timeline(
                &NewTimelineEntry {
                    kind,
                    device_id: peer,
                    device_name: "Pixel 9".into(),
                    incoming: true,
                    timestamp: now + i as i64,
                    title: format!("entry-{i}"),
                    detail: "detail".into(),
                    target: String::new(),
                    size_bytes: 1024,
                    duration_secs: 0,
                    ref_id: None,
                },
                now + i as i64,
            )
            .unwrap();
    }

    // Seed chat conversation cache.
    let note = Notification {
        key: "wa|alex".into(),
        app: "com.whatsapp".into(),
        app_name: "WhatsApp".into(),
        title: Some("Alex".into()),
        text: Some("Hey there".into()),
        sub: None,
        when: now * 1000,
        actions: vec![],
        silent: false,
        ongoing: false,
        icon: None,
        image: None,
        live: None,
        conversation: Some(NotificationConversation {
            v: 1,
            id: None,
            title: "Alex".into(),
            group: false,
            avatar: None,
            messages: vec![
                NotificationChatMessage {
                    sender: Some("Alex".into()),
                    text: "Hello!".into(),
                    time: now * 1000 - 1000,
                    self_sent: false,
                    avatar: None,
                },
                NotificationChatMessage {
                    sender: None,
                    text: "Hi Alex".into(),
                    time: now * 1000,
                    self_sent: true,
                    avatar: None,
                },
            ],
        }),
    };
    store.upsert_chat_notification(&peer, &note, None, false).unwrap();

    assert_eq!(store.timeline_total_count().unwrap(), 3);
    assert_eq!(store.timeline_count_by_kind(TimelineKind::File).unwrap(), 2);
    assert_eq!(store.timeline_count_by_kind(TimelineKind::Link).unwrap(), 1);
    assert_eq!(store.chat_cache_counts().unwrap(), (1, 2));

    // Deleting only File timeline entries leaves Link entries intact.
    assert_eq!(store.delete_timeline_kind(TimelineKind::File).unwrap(), 2);
    assert_eq!(store.timeline_count_by_kind(TimelineKind::File).unwrap(), 0);
    assert_eq!(store.timeline_total_count().unwrap(), 1);

    // Clear all history and cache wipes timeline + chat tables while preserving peers, toggles, and meta.
    store.clear_all_history_and_cache().unwrap();
    assert_eq!(store.timeline_total_count().unwrap(), 0);
    assert_eq!(store.chat_cache_counts().unwrap(), (0, 0));
    assert_eq!(store.list_peers().unwrap().len(), 1);
    assert_eq!(store.toggles(&peer).unwrap().get("clipboard"), Some(&false));
    assert_eq!(store.timeline_retention().unwrap().max_days, 30);
}
