// SPDX-License-Identifier: MPL-2.0

use std::collections::BTreeSet;

use g7link_protocol::{
    ble::LINK_SECRET_LEN,
    messages::{DeviceInfo, DeviceKind, PcWakeInfo, PowerLevel},
};
use rusqlite::params;

use super::*;
use crate::timeline::{NewTimelineEntry, TimelineKind, TimelineRetention};

/// 0.1.18 opens what 0.1.17 kept as it was: the schema doesn't move, and
/// capabilities stored under old names stay until the peer's next `hello`.
#[test]
fn a_store_from_0_1_17_opens_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let peer = DeviceId([5; 32]);
    let secret = [9u8; LINK_SECRET_LEN];
    let version = {
        let store = Store::open(dir.path()).unwrap();
        store.upsert_peer(&peer, &info("Pixel"), 1_700_000_000).unwrap();
        let old_caps: BTreeSet<String> = ["camera.stream", "pc.audio", "ble.remote", "agent.items2"]
            .into_iter()
            .map(String::from)
            .collect();
        store.update_capabilities(&peer, Some(&old_caps), None).unwrap();
        store.set_toggle(&peer, "remote_input", true).unwrap();
        store.set_toggle(&peer, "mirroring", false).unwrap();
        assert!(store.set_link_secret(&peer, &secret).unwrap());
        store.with(|c| c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))).unwrap()
    };
    let store = Store::open(dir.path()).unwrap();
    let reopened: i64 = store.with(|c| c.pragma_query_value(None, "user_version", |r| r.get(0))).unwrap();
    assert_eq!(reopened, version, "the schema is unchanged");
    assert_eq!(reopened as usize, MIGRATIONS.len());
    let record = store.get_peer(&peer).unwrap().expect("the peer is still paired");
    assert_eq!(record.info.name, "Pixel");
    assert!(record.caps.contains("camera.stream"), "old names stay until the next hello");
    assert_eq!(store.toggle(&peer, "remote_input").unwrap(), Some(true));
    assert_eq!(store.toggle(&peer, "mirroring").unwrap(), Some(false));
    assert_eq!(store.link_secret(&peer).unwrap(), Some(secret));
}

#[test]
fn upgrades_a_version_1_database() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(MIGRATIONS[0]).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    conn.execute(
        "INSERT INTO peers (id, name, kind, os, os_ver, paired_at) VALUES (?1, 'Old', 'phone', 'android', '15', 5)",
        [[9u8; 32].as_slice()],
    )
    .unwrap();
    let store = Store::init(conn).unwrap();
    let peer = store.get_peer(&DeviceId([9; 32])).unwrap().unwrap();
    assert_eq!(peer.info.name, "Old");
    assert!(peer.caps.is_empty());
    assert_eq!(peer.power, PowerLevel::Basic);
}

#[test]
fn refuses_a_database_from_a_newer_version() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(Store::init(conn), Err(Error::Storage(_))));
}

#[test]
fn migrates_from_every_historical_schema_version_to_the_latest() {
    use g7link_protocol::messages::{
        Notification, NotificationChatMessage, NotificationConversation, ScreenCorners, ScreenRect,
        ScreenShape,
    };

    for start_version in 1..MIGRATIONS.len() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        for sql in &MIGRATIONS[..start_version] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", start_version as i64).unwrap();

        let peer = DeviceId([start_version as u8; 32]);
        let paired_at = 1_700_000_000i64 + start_version as i64;
        let last_seen = paired_at + 50;
        let addrs_str = "192.168.1.10:42718";

        // Seed v1 peers row.
        conn.execute(
            "INSERT INTO peers (id, name, kind, os, os_ver, model, accent, paired_at, last_seen, last_addrs)
             VALUES (?1, ?2, 'phone', 'android', '15', 'Pixel 9', ?3, ?4, ?5, ?6)",
            params![
                peer.as_bytes().as_slice(),
                format!("Peer-v{start_version}"),
                0xFF3B82F6u32 as i64,
                paired_at,
                last_seen,
                addrs_str,
            ],
        )
        .unwrap();

        // Seed v2 columns & peer_toggles.
        if start_version >= 2 {
            conn.execute(
                "UPDATE peers SET caps = ?2, power = 'assist' WHERE id = ?1",
                params![peer.as_bytes().as_slice(), "clipboard,files"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO peer_toggles (peer, toggle, enabled) VALUES (?1, 'clipboard', 0)",
                params![peer.as_bytes().as_slice()],
            )
            .unwrap();
        }

        // Seed v3 wake_info column.
        if start_version >= 3 {
            let wake = PcWakeInfo {
                macs: vec!["aa:bb:cc:dd:ee:ff".into()],
                broadcasts: vec!["192.168.1.255".into()],
            };
            conn.execute(
                "UPDATE peers SET wake_info = ?2 WHERE id = ?1",
                params![peer.as_bytes().as_slice(), wake.to_storage_string()],
            )
            .unwrap();
        }

        // Seed v4 screen column.
        let expected_screen = ScreenShape {
            v: 1,
            aspect: 0.45,
            corners: Some(ScreenCorners { tl: 0.08, tr: 0.08, br: 0.08, bl: 0.08 }),
            cutouts: vec![ScreenRect { x: 0.45, y: 0.01, w: 0.1, h: 0.03 }],
            cutout_path: None,
        };
        if start_version >= 4 {
            conn.execute(
                "UPDATE peers SET screen = ?2 WHERE id = ?1",
                params![peer.as_bytes().as_slice(), serde_json::to_string(&expected_screen).unwrap()],
            )
            .unwrap();
        }

        // Seed v5 timeline and meta tables.
        if start_version >= 5 {
            conn.execute(
                "INSERT INTO timeline (kind, device_id, device_name, incoming, timestamp, title, detail, target, size_bytes, duration_secs, ref_id)
                 VALUES ('file', ?1, 'Pixel 9', 1, ?2, 'photo.jpg', 'Saved', '/tmp/photo.jpg', 4096, 0, 'xfer-1')",
                params![peer.as_bytes().as_slice(), paired_at],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO meta (key, value) VALUES ('timeline_max_days', '60'), ('timeline_max_entries', '2500')",
                [],
            )
            .unwrap();
        }

        // Seed a v6 chat, titled with its count as WhatsApp titles groups.
        if start_version >= 6 {
            conn.execute(
                "INSERT INTO chat_threads (peer, thread_id, app, app_name, notification_key, title,
                     updated_ms, unread, active)
                 VALUES (?1, 'chat:com.whatsapp:book club (3 messages)', 'com.whatsapp', 'WhatsApp',
                     'wa|club', 'Book Club (3 messages)', ?2, 3, 1)",
                params![peer.to_string(), paired_at * 1000],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO chat_messages (peer, thread_id, sender, text, time_ms)
                 VALUES (?1, 'chat:com.whatsapp:book club (3 messages)', 'Ana', 'Hi', ?2)",
                params![peer.to_string(), paired_at * 1000],
            )
            .unwrap();
        }

        // Run Store::init to migrate from `start_version` to the latest.
        let store = Store::init(conn).unwrap();
        let final_ver: i64 =
            store.with(|c| c.pragma_query_value(None, "user_version", |r| r.get(0))).unwrap();
        assert_eq!(final_ver as usize, MIGRATIONS.len(), "migrated from v{start_version} to the latest");

        // A store already at v11 had its chats merged when it got there.
        if (6..CHAT_IDENTITY_VERSION).contains(&start_version) {
            let club = store.chat_thread(&peer, "chat:com.whatsapp:t:book club").unwrap().expect("merged");
            assert_eq!(club.title, "Book Club");
            assert!(!club.active && club.unread == 0 && club.retired_ms.is_some());
            assert_eq!(store.chat_messages(&peer, &club.thread_id, 10).unwrap().len(), 1);
        }

        // Verify v1..v4 peer record survived intact.
        let rec = store.get_peer(&peer).unwrap().expect("peer preserved across migration");
        assert_eq!(rec.info.name, format!("Peer-v{start_version}"));
        assert_eq!(rec.info.kind, DeviceKind::Phone);
        assert_eq!(rec.info.model.as_deref(), Some("Pixel 9"));
        assert_eq!(rec.info.accent, Some(0xFF3B82F6));
        assert_eq!(rec.paired_at, paired_at);
        assert_eq!(rec.last_seen, Some(last_seen));
        assert_eq!(rec.last_addrs.len(), 1);

        if start_version >= 2 {
            assert!(rec.caps.contains("clipboard"));
            assert_eq!(rec.power, PowerLevel::Assist);
            assert_eq!(store.toggles(&peer).unwrap().get("clipboard"), Some(&false));
        } else {
            assert!(rec.caps.is_empty());
            assert_eq!(rec.power, PowerLevel::Basic);
        }

        if start_version >= 3 {
            assert_eq!(rec.wake_info.as_ref().unwrap().macs, vec!["aa:bb:cc:dd:ee:ff"]);
            assert_eq!(rec.wake_info.as_ref().unwrap().broadcasts, vec!["192.168.1.255"]);
        } else {
            assert!(rec.wake_info.is_none());
        }

        if start_version >= 4 {
            assert_eq!(rec.info.screen, Some(expected_screen));
        } else {
            assert!(rec.info.screen.is_none());
        }

        if start_version >= 5 {
            assert_eq!(store.timeline_total_count().unwrap(), 1);
            assert_eq!(
                store.timeline_retention().unwrap(),
                TimelineRetention { max_days: 60, max_entries: 2500 }
            );
        } else {
            assert_eq!(store.timeline_total_count().unwrap(), 0);
        }

        // Verify v5 timeline, v6 chat, and v7 send_queue tables are writable and queryable after migration.
        store
            .insert_timeline(
                &NewTimelineEntry {
                    kind: TimelineKind::Link,
                    device_id: peer,
                    device_name: rec.info.name.clone(),
                    incoming: false,
                    timestamp: paired_at + 100,
                    title: "https://g7.astraque.io".into(),
                    detail: "Sent".into(),
                    target: "https://g7.astraque.io".into(),
                    size_bytes: 0,
                    duration_secs: 0,
                    ref_id: None,
                },
                paired_at + 100,
            )
            .unwrap();

        let note = Notification {
            key: "msg|1".into(),
            app: "com.google.android.apps.messaging".into(),
            app_name: "Messages".into(),
            title: Some("Sam".into()),
            text: Some("Migrated!".into()),
            sub: None,
            when: paired_at * 1000,
            actions: vec![],
            silent: false,
            ongoing: false,
            icon: None,
            image: None,
            live: None,
            conversation: Some(NotificationConversation {
                v: 1,
                id: None,
                title: "Sam".into(),
                group: false,
                avatar: None,
                messages: vec![NotificationChatMessage {
                    sender: Some("Sam".into()),
                    text: "Migrated!".into(),
                    time: paired_at * 1000,
                    self_sent: false,
                    avatar: None,
                }],
            }),
        };
        let tid = store.upsert_chat_notification(&peer, &note, None, false).unwrap().unwrap();
        assert_eq!(store.chat_messages(&peer, &tid, 10).unwrap().len(), 1);

        store
            .enqueue_send_item(
                "q-mig-1",
                &peer,
                &QueuePayload::Link { url: "https://g7.astraque.io".into(), title: None, user_shared: false },
                None,
                paired_at * 1000,
            )
            .unwrap();
        assert_eq!(store.list_send_queue(Some(&peer)).unwrap().len(), 1);

        // v12: nothing said or typed yet, and both columns take a value.
        assert_eq!((rec.reach.as_ref(), rec.manual_addr.as_ref()), (None, None));
        let reach =
            crate::reach::PeerReach { tailnet: vec!["100.64.0.7:7718".parse().unwrap()], away: false };
        let typed = crate::reach::PeerAddress::parse("100.64.0.7").unwrap();
        store.update_reach(&peer, Some(&reach)).unwrap();
        store.set_manual_addr(&peer, Some(&typed)).unwrap();
        let after = store.get_peer(&peer).unwrap().unwrap();
        assert_eq!((after.reach, after.manual_addr), (Some(reach), Some(typed)));

        // v13: no mark until the device names one, then it's kept.
        assert_eq!((after.info.maker.as_deref(), after.info.distro.as_deref()), (None, None));
        let marked = DeviceInfo { maker: Some("google".into()), ..after.info };
        store.update_info(&peer, &marked).unwrap();
        assert_eq!(store.get_peer(&peer).unwrap().unwrap().info, marked);
    }
}

/// 0.1.33 opens what 0.1.32 kept (schema v12): its peers read back with no
/// mark until they next connect.
#[test]
fn a_v12_store_opens_and_its_peers_have_no_mark_yet() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    for sql in &MIGRATIONS[..12] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 12).unwrap();
    conn.execute(
        "INSERT INTO peers (id, name, kind, os, os_ver, model, paired_at, install_id, reach)
         VALUES (?1, 'Pixel', 'phone', 'android', '16', 'Google Pixel 9', 5,
             '0123456789abcdef0123456789abcdef', '0|100.64.0.7:7718')",
        [[12u8; 32].as_slice()],
    )
    .unwrap();
    let store = Store::init(conn).unwrap();
    let version: i64 = store.with(|c| c.pragma_query_value(None, "user_version", |r| r.get(0))).unwrap();
    assert_eq!(version, 14);
    let peer = store.get_peer(&DeviceId([12; 32])).unwrap().expect("still paired");
    assert_eq!(peer.info.name, "Pixel");
    assert_eq!(peer.info.model.as_deref(), Some("Google Pixel 9"));
    assert_eq!(peer.info.install_id.as_deref(), Some("0123456789abcdef0123456789abcdef"));
    assert!(peer.reach.is_some());
    assert_eq!((peer.info.maker, peer.info.distro), (None, None));
}
