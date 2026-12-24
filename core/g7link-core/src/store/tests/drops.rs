// SPDX-License-Identifier: MPL-2.0

use std::net::SocketAddr;

use g7link_protocol::ble::LINK_SECRET_LEN;
use rusqlite::params;

use super::*;

/// 0.1.40 opens what 0.1.39 kept (schema v13): everything stored reads
/// back, and the list of drops starts empty.
#[test]
fn a_v13_store_opens_with_its_peers_and_no_drops() {
    use crate::Cause;
    let dir = tempfile::tempdir().unwrap();
    let peer = DeviceId([13; 32]);
    let secret = [7u8; LINK_SECRET_LEN];
    {
        let conn = Connection::open(dir.path().join(FILE_NAME)).unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        for sql in &MIGRATIONS[..13] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 13).unwrap();
        conn.execute(
            "INSERT INTO peers (id, name, kind, os, os_ver, model, paired_at, last_seen, last_addrs,
                 caps, install_id, reach, maker, link_secret)
             VALUES (?1, 'Pixel', 'phone', 'android', '17', 'Google Pixel 8 Pro', 5, 9,
                 '192.168.1.7:7718', 'core.ping,update.hint', '0123456789abcdef0123456789abcdef',
                 '0|100.64.0.7:7718', 'google', ?2)",
            params![peer.as_bytes().as_slice(), secret.as_slice()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO peer_toggles (peer, toggle, enabled) VALUES (?1, 'reconnect', 0)",
            [peer.as_bytes().as_slice()],
        )
        .unwrap();
        conn.execute("INSERT INTO meta (key, value) VALUES ('timeline_max_days', '60')", []).unwrap();
    }
    // Twice: the second opening finds the schema where the first left it.
    for _ in 0..2 {
        let store = Store::open(dir.path()).unwrap();
        let version: i64 = store.with(|c| c.pragma_query_value(None, "user_version", |r| r.get(0))).unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        let record = store.get_peer(&peer).unwrap().expect("still paired");
        assert_eq!(record.info.name, "Pixel");
        assert_eq!(record.info.maker.as_deref(), Some("google"));
        assert_eq!(record.last_seen, Some(9));
        assert_eq!(record.last_addrs, ["192.168.1.7:7718".parse::<SocketAddr>().unwrap()]);
        assert!(record.caps.contains("update.hint"));
        assert!(record.reach.is_some());
        assert_eq!(store.toggle(&peer, "reconnect").unwrap(), Some(false));
        assert_eq!(store.link_secret(&peer).unwrap(), Some(secret));
        assert_eq!(store.timeline_retention().unwrap().max_days, 60);
        assert!(store.recent_drops(None, 50).unwrap().is_empty());
    }
    let store = Store::open(dir.path()).unwrap();
    store.open_drop(&peer, 100, Cause::Silence, 200).unwrap();
    assert_eq!(store.recent_drops(Some(&peer), 50).unwrap().len(), 1);
}

/// A v14 step that stopped half way (the app was killed) left nothing
/// behind: the next opening runs it whole.
#[test]
fn an_interrupted_drops_migration_runs_again() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    for sql in &MIGRATIONS[..13] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 13).unwrap();
    conn.execute(
        "INSERT INTO peers (id, name, kind, os, os_ver, paired_at) VALUES (?1, 'Pixel', 'phone', 'android', '17', 5)",
        [[3u8; 32].as_slice()],
    )
    .unwrap();
    {
        // The step as `migrate` runs it, dropped before its commit.
        let tx = conn.unchecked_transaction().unwrap();
        tx.execute_batch(MIGRATIONS[13]).unwrap();
        tx.pragma_update(None, "user_version", 14).unwrap();
    }
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(version, 13, "the version moves only with the table");
    let store = Store::init(conn).unwrap();
    assert!(store.is_paired(&DeviceId([3; 32])).unwrap());
    assert!(store.recent_drops(None, 50).unwrap().is_empty());
}

#[test]
fn a_device_has_one_open_drop_and_it_closes_once() {
    use crate::Cause;
    let store = Store::in_memory().unwrap();
    let (peer, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    store.upsert_peer(&peer, &info("Pixel"), 1).unwrap();
    store.upsert_peer(&other, &info("Tablet"), 1).unwrap();

    let id = store.open_drop(&peer, 1000, Cause::Silence, 1010).unwrap();
    assert_eq!(store.open_drop(&peer, 1500, Cause::OwnNoNetwork, 1510).unwrap(), id, "the open one stays");
    let other_id = store.open_drop(&other, 1200, Cause::PeerAsleep, 1210).unwrap();
    assert_ne!(other_id, id);
    let open = store.recent_drops(Some(&peer), 50).unwrap();
    assert_eq!(open, [DropRow { id, peer, started: 1000, ended: None, cause: Some(Cause::Silence) }]);
    assert_eq!(store.recent_drops(None, 50).unwrap().len(), 2);
    assert_eq!(store.recent_drops(None, 1).unwrap()[0].id, other_id, "newest first");

    assert!(store.set_drop_cause(id, Cause::SeenUnreachable).unwrap());
    assert!(!store.set_drop_cause(id + 100, Cause::Silence).unwrap(), "no such drop");
    assert_eq!(store.drop_closed_since(&peer, id, 0).unwrap(), None, "still open");
    let closed = store.close_drop(&peer, 1090).unwrap().expect("it was open");
    assert_eq!(
        closed,
        DropRow { id, peer, started: 1000, ended: Some(1090), cause: Some(Cause::SeenUnreachable) }
    );
    assert_eq!(store.close_drop(&peer, 1100).unwrap(), None, "closed once");
    // Back too briefly to count: the same drop goes on, and closes again later.
    assert!(!store.reopen_drop(&other, id).unwrap(), "not another device's");
    assert!(store.reopen_drop(&peer, id).unwrap());
    assert_eq!(store.recent_drops(Some(&peer), 50).unwrap()[0].ended, None);
    assert_eq!(store.close_drop(&peer, 1090).unwrap().unwrap().id, id);
    assert_eq!(store.drop_closed_since(&peer, id, 1090).unwrap(), Some(closed.clone()));
    assert_eq!(store.drop_closed_since(&peer, other_id, 0).unwrap(), None, "by its own id only");
    assert_eq!(store.drop_closed_since(&peer, id, 1091).unwrap(), None);
    assert_eq!(store.drop_closed_since(&other, id, 0).unwrap(), None, "the other device's is its own");

    // A clock set back doesn't end a drop before it began.
    let again = store.open_drop(&peer, 2000, Cause::Silence, 2010).unwrap();
    assert_ne!(again, id);
    assert_eq!(store.close_drop(&peer, 1500).unwrap().unwrap().ended, Some(2000));

    // A device that isn't paired has no drops.
    assert!(store.open_drop(&DeviceId([9; 32]), 1, Cause::Silence, 2).is_err());
    assert!(
        !store.insert_closed_drop(&peer, 50, 40, Cause::PeerAsleep, 60).unwrap(),
        "ends before it starts"
    );
}

#[test]
fn a_closed_drop_is_added_only_where_none_overlaps() {
    use crate::Cause;
    let store = Store::in_memory().unwrap();
    let (peer, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    store.upsert_peer(&peer, &info("Pixel"), 1).unwrap();
    store.upsert_peer(&other, &info("Tablet"), 1).unwrap();
    let now = 10_000;
    assert!(store.insert_closed_drop(&peer, 1000, 2000, Cause::PeerAsleep, now).unwrap());
    for (started, ended) in [(1000, 2000), (500, 1000), (2000, 2500), (1200, 1300), (0, 9000)] {
        assert!(
            !store.insert_closed_drop(&peer, started, ended, Cause::PeerNoNetwork, now).unwrap(),
            "{started}..{ended} overlaps"
        );
    }
    assert!(store.insert_closed_drop(&peer, 2001, 2500, Cause::PeerNoNetwork, now).unwrap());
    assert!(
        store.insert_closed_drop(&other, 1000, 2000, Cause::OwnAppClosed, now).unwrap(),
        "another device"
    );
    // An open drop overlaps everything after its start.
    store.open_drop(&peer, 3000, Cause::Silence, now).unwrap();
    assert!(!store.insert_closed_drop(&peer, 5000, 6000, Cause::PeerAsleep, now).unwrap());
    assert!(store.insert_closed_drop(&peer, 2600, 2900, Cause::PeerAsleep, now).unwrap());
    assert_eq!(store.recent_drops(Some(&peer), 50).unwrap().len(), 4);
}

#[test]
fn drops_are_bounded_in_count_and_age() {
    use crate::Cause;
    let dir = tempfile::tempdir().unwrap();
    let (peer, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    let day = 24 * 60 * 60;
    let now = 100 * day;
    {
        let store = Store::open(dir.path()).unwrap();
        store.upsert_peer(&peer, &info("Pixel"), 1).unwrap();
        store.upsert_peer(&other, &info("Tablet"), 1).unwrap();
        for i in 0..51 {
            let started = now - day + i * 100;
            assert!(store.insert_closed_drop(&peer, started, started + 50, Cause::Silence, now).unwrap());
        }
        let kept = store.recent_drops(Some(&peer), 500).unwrap();
        assert_eq!(kept.len(), 50, "the 51st drops the oldest, and no more than 50 are listed");
        assert_eq!(kept.last().unwrap().started, now - day + 100);
        assert_eq!(kept[0].started, now - day + 5000);
        // The other device's count is its own.
        assert!(
            store.insert_closed_drop(&other, now - 29 * day, now - 28 * day, Cause::PeerAsleep, now).unwrap()
        );
        assert!(store.insert_closed_drop(&other, now - 500, now - 400, Cause::PeerAsleep, now).unwrap());
        assert_eq!(store.recent_drops(Some(&other), 50).unwrap().len(), 2);
        assert_eq!(store.recent_drops(Some(&peer), 50).unwrap().len(), 50);
        assert_eq!(store.prune_drops(now).unwrap(), 0, "nothing is past its bounds");
    }
    // Two days later, at startup: the one that began 31 days ago goes.
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.prune_drops(now + 2 * day).unwrap(), 1);
    let left = store.recent_drops(Some(&other), 50).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].started, now - 500);
    assert_eq!(store.recent_drops(Some(&peer), 50).unwrap().len(), 50);
}

#[test]
fn drops_go_with_their_device_and_with_clear_all() {
    use crate::Cause;
    let store = Store::in_memory().unwrap();
    let (peer, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    store.upsert_peer(&peer, &info("Pixel"), 1).unwrap();
    store.upsert_peer(&other, &info("Tablet"), 1).unwrap();
    store.open_drop(&peer, 1000, Cause::Silence, 1010).unwrap();
    assert!(store.insert_closed_drop(&peer, 100, 200, Cause::PeerAsleep, 1010).unwrap());
    assert!(store.insert_closed_drop(&other, 100, 200, Cause::PeerAsleep, 1010).unwrap());

    // Unpairing takes the device's drops, and only its own.
    let (existed, _) = store.remove_peer_with_queue(&peer).unwrap();
    assert!(existed);
    let left = store.recent_drops(None, 50).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].peer, other);
    let rows: i64 = store.with(|c| c.query_row("SELECT COUNT(*) FROM drops", [], |r| r.get(0))).unwrap();
    assert_eq!(rows, 1);
    // Paired again, it starts with none.
    store.upsert_peer(&peer, &info("Pixel"), 2).unwrap();
    assert!(store.recent_drops(Some(&peer), 50).unwrap().is_empty());

    // Updating a paired device's entry keeps its drops.
    store.upsert_peer(&other, &info("Tablet 2"), 3).unwrap();
    assert_eq!(store.recent_drops(Some(&other), 50).unwrap().len(), 1);

    store.clear_all_history_and_cache().unwrap();
    assert!(store.recent_drops(None, 50).unwrap().is_empty());
    assert_eq!(store.list_peers().unwrap().len(), 2, "the devices stay");
}

#[test]
fn a_stored_code_this_build_doesnt_know_reads_as_no_cause() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([1; 32]);
    store.upsert_peer(&peer, &info("Pixel"), 1).unwrap();
    store
        .with(|c| {
            c.execute(
                "INSERT INTO drops (peer, started, ended, cause) VALUES (?1, 100, 200, 'peer_on_the_moon')",
                [peer.as_bytes().as_slice()],
            )
        })
        .unwrap();
    let rows = store.recent_drops(Some(&peer), 50).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].started, rows[0].ended, rows[0].cause), (100, Some(200), None));
}
