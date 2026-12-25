// SPDX-License-Identifier: MPL-2.0

use std::{collections::BTreeSet, net::SocketAddr};

use g7link_protocol::messages::{DeviceInfo, DeviceKind, PcWakeInfo, PowerLevel};
use rusqlite::params;

use super::*;
use crate::timeline::TimelineQuery;

#[test]
fn peer_lifecycle() {
    let store = Store::in_memory().unwrap();
    let id = DeviceId([1; 32]);
    assert!(!store.is_paired(&id).unwrap());

    store.upsert_peer(&id, &info("Pixel"), 100).unwrap();
    let peer = store.get_peer(&id).unwrap().unwrap();
    assert_eq!(peer.info, info("Pixel"));
    assert_eq!(peer.paired_at, 100);
    assert_eq!(peer.last_seen, None);
    assert!(peer.last_addrs.is_empty());

    let addrs: Vec<SocketAddr> = vec!["10.0.0.2:41641".parse().unwrap(), "[fe80::2]:41641".parse().unwrap()];
    store.record_seen(&id, 200, &addrs).unwrap();
    let mut without_accent = info("Pixel 9");
    without_accent.accent = None;
    store.update_info(&id, &without_accent).unwrap();
    let peer = store.get_peer(&id).unwrap().unwrap();
    assert_eq!(peer.last_seen, Some(200));
    assert_eq!(peer.last_addrs, addrs);
    assert_eq!(peer.info.name, "Pixel 9");
    // Stored accent is preserved when a later update omits it.
    assert_eq!(peer.info.accent, Some(0xFF8A5100));
    assert_eq!(peer.info.screen, info("Pixel 9").screen);

    assert!(store.remove_peer(&id).unwrap());
    assert!(!store.remove_peer(&id).unwrap());
    assert!(store.list_peers().unwrap().is_empty());
}

#[test]
fn capabilities_and_toggles() {
    let store = Store::in_memory().unwrap();
    let id = DeviceId([3; 32]);
    store.upsert_peer(&id, &info("Pixel"), 1).unwrap();
    let peer = store.get_peer(&id).unwrap().unwrap();
    assert!(peer.caps.is_empty());
    assert_eq!(peer.power, PowerLevel::Basic);

    let caps: BTreeSet<String> = ["clip.write".to_owned(), "device.ring".to_owned()].into();
    store.update_capabilities(&id, Some(&caps), Some(PowerLevel::Elevated)).unwrap();
    // None keeps what's stored.
    store.update_capabilities(&id, None, None).unwrap();
    let peer = store.get_peer(&id).unwrap().unwrap();
    assert_eq!(peer.caps, caps);
    assert_eq!(peer.power, PowerLevel::Elevated);
    store.update_capabilities(&id, Some(&BTreeSet::new()), None).unwrap();
    assert!(store.get_peer(&id).unwrap().unwrap().caps.is_empty());

    assert!(store.toggles(&id).unwrap().is_empty());
    store.set_toggle(&id, "clipboard", false).unwrap();
    store.set_toggle(&id, "clipboard", true).unwrap();
    store.set_toggle(&id, "photos", false).unwrap();
    let toggles = store.toggles(&id).unwrap();
    assert_eq!(toggles.len(), 2);
    assert_eq!(toggles.get("clipboard"), Some(&true));
    assert_eq!(toggles.get("photos"), Some(&false));
    assert_eq!(store.toggle(&id, "photos").unwrap(), Some(false));
    assert_eq!(store.toggle(&id, "sms").unwrap(), None);
    // Read back from memory now, so a change must show at once.
    store.set_toggle(&id, "photos", true).unwrap();
    assert_eq!(store.toggle(&id, "photos").unwrap(), Some(true));

    // Unpairing forgets the device's settings too.
    store.remove_peer(&id).unwrap();
    assert!(store.toggles(&id).unwrap().is_empty());
    assert_eq!(store.toggle(&id, "photos").unwrap(), None);
    // Paired again, it starts from the defaults.
    store.upsert_peer(&id, &info("Pixel"), 2).unwrap();
    assert_eq!(store.toggle(&id, "clipboard").unwrap(), None);
}

#[test]
fn a_toggle_kept_the_same_on_both_devices_keeps_the_later_change() {
    let store = Store::in_memory().unwrap();
    let id = DeviceId([4; 32]);
    store.upsert_peer(&id, &info("Pixel"), 1).unwrap();
    // Set the old way (before it was stamped): a stamped change wins.
    store.set_toggle(&id, "bt_media", true).unwrap();
    assert_eq!(store.stamped_toggle(&id, "bt_media").unwrap(), None);
    assert!(store.set_toggle_if_newer(&id, "bt_media", false, 100).unwrap());
    assert_eq!(store.toggle(&id, "bt_media").unwrap(), Some(false));
    assert_eq!(store.stamped_toggle(&id, "bt_media").unwrap(), Some((false, 100)));

    // Older or as old as what's here: kept as it is.
    assert!(!store.set_toggle_if_newer(&id, "bt_media", true, 99).unwrap());
    assert!(!store.set_toggle_if_newer(&id, "bt_media", true, 100).unwrap());
    assert_eq!(store.toggle(&id, "bt_media").unwrap(), Some(false));
    assert_eq!(store.stamped_toggle(&id, "bt_media").unwrap(), Some((false, 100)));

    // Changed here with a clock behind the last change: stamped just after it.
    assert_eq!(store.set_toggle_changed(&id, "bt_media", true, 50).unwrap(), 101);
    assert_eq!(store.toggle(&id, "bt_media").unwrap(), Some(true));
    assert_eq!(store.set_toggle_changed(&id, "bt_media", false, 500).unwrap(), 500);
    assert_eq!(store.stamped_toggle(&id, "bt_media").unwrap(), Some((false, 500)));
    // Never set, never stamped; a plain set keeps the stamp.
    assert_eq!(store.stamped_toggle(&id, "clipboard").unwrap(), None);
    store.set_toggle(&id, "bt_media", true).unwrap();
    assert_eq!(store.stamped_toggle(&id, "bt_media").unwrap(), Some((true, 500)));
    // A first change from the other device is set.
    let other = DeviceId([5; 32]);
    store.upsert_peer(&other, &info("Pixel 2"), 1).unwrap();
    assert!(store.set_toggle_if_newer(&other, "bt_media", true, 7).unwrap());
    assert_eq!(store.toggle(&other, "bt_media").unwrap(), Some(true));
}

#[test]
fn lists_in_pairing_order_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = Store::open(dir.path()).unwrap();
        store.upsert_peer(&DeviceId([2; 32]), &info("second"), 20).unwrap();
        store.upsert_peer(&DeviceId([1; 32]), &info("first"), 10).unwrap();
    }
    let store = Store::open(dir.path()).unwrap();
    let names: Vec<_> = store.list_peers().unwrap().into_iter().map(|p| p.info.name).collect();
    assert_eq!(names, ["first", "second"]);
}

#[test]
fn wake_info_persists_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let id = DeviceId([7; 32]);
    let wake =
        PcWakeInfo { macs: vec!["00:00:5e:00:53:01".into()], broadcasts: vec!["192.168.1.255".into()] };
    {
        let store = Store::open(dir.path()).unwrap();
        store.upsert_peer(&id, &info("Studio"), 42).unwrap();
        assert_eq!(store.get_peer(&id).unwrap().unwrap().wake_info, None);
        store.update_wake_info(&id, Some(&wake)).unwrap();
    }
    {
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.get_peer(&id).unwrap().unwrap().wake_info, Some(wake));
        store.update_wake_info(&id, None).unwrap();
        assert_eq!(store.get_peer(&id).unwrap().unwrap().wake_info, None);
    }
}

#[test]
fn reach_and_typed_address_persist_across_reopen() {
    use crate::reach::{AddressHost, PeerAddress, PeerReach};
    let dir = tempfile::tempdir().unwrap();
    let id = DeviceId([8; 32]);
    let reach = PeerReach { tailnet: vec!["100.101.102.103:7718".parse().unwrap()], away: true };
    let typed = PeerAddress { host: AddressHost::Name("guchu".into()), port: Some(7718) };
    {
        let store = Store::open(dir.path()).unwrap();
        store.upsert_peer(&id, &info("Studio"), 42).unwrap();
        let fresh = store.get_peer(&id).unwrap().unwrap();
        assert_eq!((fresh.reach, fresh.manual_addr), (None, None));
        store.update_reach(&id, Some(&reach)).unwrap();
        store.set_manual_addr(&id, Some(&typed)).unwrap();
    }
    {
        let store = Store::open(dir.path()).unwrap();
        let peer = store.get_peer(&id).unwrap().unwrap();
        assert_eq!(peer.reach, Some(reach));
        assert_eq!(peer.manual_addr, Some(typed));
        store.update_reach(&id, None).unwrap();
        store.set_manual_addr(&id, None).unwrap();
        let cleared = store.get_peer(&id).unwrap().unwrap();
        assert_eq!((cleared.reach, cleared.manual_addr), (None, None));
    }
}

#[test]
fn unreadable_reach_and_typed_address_load_as_none() {
    let store = Store::in_memory().unwrap();
    let id = DeviceId([9; 32]);
    store.upsert_peer(&id, &info("Studio"), 42).unwrap();
    for (reach, manual) in [("2|100.64.0.1:1", "http://x"), ("1|8.8.8.8:53", "127.0.0.1"), ("garbage", " ")] {
        store
            .with(|c| {
                c.execute(
                    "UPDATE peers SET reach = ?2, manual_addr = ?3 WHERE id = ?1",
                    params![id.as_bytes().as_slice(), reach, manual],
                )
            })
            .unwrap();
        let peer = store.get_peer(&id).unwrap().expect("the device still loads");
        assert_eq!((peer.reach, peer.manual_addr), (None, None), "{reach:?} {manual:?}");
    }
}

#[test]
fn marks_are_replaced_not_kept_and_checked_again_when_read() {
    let store = Store::init(Connection::open_in_memory().unwrap()).unwrap();
    let phone = DeviceId([21; 32]);
    let pc = DeviceId([22; 32]);
    let marks = |id: &DeviceId| {
        let info = store.get_peer(id).unwrap().unwrap().info;
        (info.maker, info.distro)
    };
    let some = |token: &str| Some(token.to_owned());

    store.upsert_peer(&phone, &DeviceInfo { maker: some("google"), ..info("Pixel") }, 1).unwrap();
    assert_eq!(marks(&phone), (some("google"), None));
    // A device that stops naming its maker loses its mark.
    store.upsert_peer(&phone, &info("Pixel"), 2).unwrap();
    assert_eq!(marks(&phone), (None, None));
    store.update_info(&phone, &DeviceInfo { maker: some("redmi"), ..info("Pixel") }).unwrap();
    assert_eq!(marks(&phone), (some("redmi"), None));
    store.update_info(&phone, &DeviceInfo { maker: some("poco"), ..info("Pixel") }).unwrap();
    assert_eq!(marks(&phone), (some("poco"), None));
    store.update_info(&phone, &info("Pixel")).unwrap();
    assert_eq!(marks(&phone), (None, None));

    let studio = DeviceInfo { kind: DeviceKind::Laptop, os: "linux".into(), ..info("Studio") };
    store.upsert_peer(&pc, &DeviceInfo { distro: some("ubuntu"), ..studio.clone() }, 3).unwrap();
    assert_eq!(marks(&pc), (None, some("ubuntu")));
    store.update_info(&pc, &DeviceInfo { distro: some("fedora"), ..studio.clone() }).unwrap();
    assert_eq!(marks(&pc), (None, some("fedora")));

    // Never stored unlisted, even from info that skipped sanitizing.
    let unlisted = DeviceInfo { maker: some("../google"), distro: some("Ubuntu"), ..studio.clone() };
    store.update_info(&pc, &unlisted).unwrap();
    assert_eq!(marks(&pc), (None, None));
    store.upsert_peer(&pc, &unlisted, 4).unwrap();
    assert_eq!(marks(&pc), (None, None));

    // A token a later release dropped (or a hand-edited row) reads as none.
    store
        .with(|c| {
            c.execute(
                "UPDATE peers SET maker = 'transsion', distro = 'nosuchos' WHERE id = ?1",
                [pc.as_bytes().as_slice()],
            )
        })
        .unwrap();
    assert_eq!(marks(&pc), (None, None));
    let listed = store.list_peers().unwrap();
    assert!(listed.iter().all(|p| p.info.maker.is_none() && p.info.distro.is_none()), "{listed:?}");
}

#[test]
fn cleanup_peers_merges_only_the_same_install_id() {
    let dir = tempfile::tempdir().unwrap();
    let pixel = DeviceId([0xD0; 32]);
    let old_phone = DeviceId([0xA1; 32]);
    let new_phone = DeviceId([0xA2; 32]);
    let sibling_a = DeviceId([0xB1; 32]);
    let sibling_b = DeviceId([0xB2; 32]);
    let legacy_a = DeviceId([0xC1; 32]);
    let legacy_b = DeviceId([0xC2; 32]);
    let reinstalled = "0123456789abcdef0123456789abcdef";
    let now = 1_760_000_000i64;

    {
        let conn = Connection::open(dir.path().join(FILE_NAME)).unwrap();
        migrate(&conn).unwrap();
        let insert = |id: DeviceId, name: &str, model: Option<&str>, install: Option<&str>, paired: i64| {
            conn.execute(
                "INSERT INTO peers (id, name, kind, os, os_ver, model, accent, paired_at, last_seen, install_id)
                 VALUES (?1, ?2, 'phone', 'android', '16', ?3, NULL, ?4, ?4, ?5)",
                params![id.as_bytes().as_slice(), name, model, paired, install],
            )
            .unwrap();
        };
        // A phone whose model isn't known yet is never removed.
        insert(pixel, "Pixel 9", None, None, now - 500);
        // The same phone paired again after a reinstall: same install ID, new identity.
        insert(old_phone, "Test Phone", Some("Example X1"), Some(reinstalled), now - 300);
        insert(new_phone, "Test Phone", Some("Example X1"), Some(reinstalled), now - 100);
        // Two family phones with the same model and default name: different devices.
        insert(
            sibling_a,
            "Family Phone",
            Some("Example X1"),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            now - 90,
        );
        insert(
            sibling_b,
            "Family Phone",
            Some("Example X1"),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
            now - 80,
        );
        // Entries from app versions without install IDs are never merged on name alone.
        insert(legacy_a, "Old Phone", Some("Example X1"), None, now - 70);
        insert(legacy_b, "Old Phone", Some("Example X1"), None, now - 60);

        conn.execute(
            "INSERT INTO timeline (kind, device_id, device_name, incoming, timestamp, title, detail, target, size_bytes, duration_secs)
             VALUES ('file', ?1, 'Test Phone', 1, ?2, 'notes.pdf', '1 file', '/tmp/notes.pdf', 1024, 0)",
            params![old_phone.as_bytes().as_slice(), now - 250],
        )
        .unwrap();
    }

    let store = Store::open(dir.path()).unwrap();
    let mut ids: Vec<DeviceId> = store.list_peers().unwrap().into_iter().map(|p| p.id).collect();
    ids.sort_by_key(|id| id.0);
    assert_eq!(
        ids,
        vec![new_phone, sibling_a, sibling_b, legacy_a, legacy_b, pixel],
        "only the reinstalled phone's old entry is merged away"
    );

    let page = store.query_timeline(&TimelineQuery { limit: 10, ..Default::default() }, &[]).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.entries[0].device_id, new_phone, "history moves to the current entry");
}

#[test]
fn re_pairing_with_an_install_id_replaces_the_old_entry() {
    let store = Store::in_memory().unwrap();
    let (old, new) = (DeviceId([0x01; 32]), DeviceId([0x02; 32]));
    let mut phone = info("Test Phone");
    phone.install_id = Some("0123456789abcdef0123456789abcdef".into());
    store.upsert_peer(&old, &phone, 100).unwrap();
    store.set_toggle(&old, "clipboard", false).unwrap();
    store.set_toggle(&old, "remote_input", true).unwrap();
    store.upsert_peer(&new, &phone, 200).unwrap();
    let ids: Vec<DeviceId> = store.list_peers().unwrap().into_iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![new], "the new pairing wins");
    assert_eq!(
        store.toggle(&new, "clipboard").unwrap(),
        Some(false),
        "disabled privacy toggle is preserved across re-pairing"
    );
    assert_eq!(
        store.toggle(&new, "remote_input").unwrap(),
        Some(true),
        "enabled toggle is preserved across re-pairing"
    );

    // An online peer in skip_ids is not deleted when another peer claims the same install_id.
    let online_new = DeviceId([0x05; 32]);
    store.upsert_peer_skipping(&online_new, &phone, 250, &[new]).unwrap();
    let mut both: Vec<DeviceId> = store.list_peers().unwrap().into_iter().map(|p| p.id).collect();
    both.sort_by_key(|id| id.0);
    assert_eq!(both, vec![new, online_new], "skipped online peer is preserved");
    store.remove_peer(&online_new).unwrap();

    // Malformed IDs are never stored, so they can't merge anything.
    let mut bad = info("Other Phone");
    bad.install_id = Some("not-hex".into());
    store.upsert_peer(&DeviceId([0x03; 32]), &bad, 300).unwrap();
    store.upsert_peer(&DeviceId([0x04; 32]), &bad, 400).unwrap();
    assert_eq!(store.list_peers().unwrap().len(), 3);
}

#[test]
fn a_paired_device_cannot_claim_another_ones_install_id_later() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (phone, other) = (DeviceId([0x01; 32]), DeviceId([0x02; 32]));
    let mut mine = info("My Phone");
    mine.install_id = Some("0123456789abcdef0123456789abcdef".into());
    let mut theirs = info("Their Phone");
    theirs.install_id = Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into());
    store.upsert_peer(&phone, &mine, 100).unwrap();
    store.upsert_peer(&other, &theirs, 200).unwrap();

    // On a later connection the other device reports this phone's install ID.
    let mut claimed = theirs.clone();
    claimed.install_id = mine.install_id.clone();
    store.update_info(&other, &claimed).unwrap();
    // Nor at the next start, when duplicates are merged.
    drop(store);
    let store = Store::open(dir.path()).unwrap();

    let mut peers = store.list_peers().unwrap();
    peers.sort_by_key(|p| p.id.0);
    assert_eq!(peers.iter().map(|p| p.id).collect::<Vec<_>>(), vec![phone, other], "both stay paired");
    assert_eq!(peers[1].info.install_id, theirs.install_id, "its own install ID is kept");
}
