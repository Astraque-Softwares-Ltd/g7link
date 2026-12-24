// SPDX-License-Identifier: MPL-2.0

use super::super::send_queue::cleanup_staged_payload;
use super::queue_seal::Flip;
use super::*;
use crate::{
    CameraCaptureMode,
    timeline::{NewTimelineEntry, TimelineKind},
};

#[test]
fn send_queue_fifo_clipboard_replacement_capacity_ttl_recovery_and_reassign() {
    let store = Store::in_memory().unwrap();
    let peer_a = DeviceId([0x11; 32]);
    let peer_b = DeviceId([0x22; 32]);
    let peer_a_repaired = DeviceId([0x33; 32]);
    store.upsert_peer(&peer_a, &info("Pixel 9"), 100).unwrap();
    store.upsert_peer(&peer_b, &info("Galaxy Tab"), 100).unwrap();
    store.upsert_peer(&peer_a_repaired, &info("Pixel 9"), 200).unwrap();
    let now_ms = 1_760_000_000_000i64;

    // 1. Clipboard replacement moves the replaced item to the end of the queue per peer
    // (and does not touch another peer's clip).
    let c1 = store
        .enqueue_send_item(
            "clip-a1",
            &peer_a,
            &QueuePayload::Clipboard { text: "First clip".into(), html: None, rtf: None },
            None,
            now_ms,
        )
        .unwrap();
    assert_eq!(c1.seq, 1);

    let _cb = store
        .enqueue_send_item(
            "clip-b1",
            &peer_b,
            &QueuePayload::Clipboard { text: "Peer B clip".into(), html: None, rtf: None },
            None,
            now_ms + 10,
        )
        .unwrap();

    let _link_a = store
        .enqueue_send_item(
            "link-a1",
            &peer_a,
            &QueuePayload::Link {
                url: "https://g7.astraque.io/docs".into(),
                title: None,
                user_shared: false,
            },
            None,
            now_ms + 20,
        )
        .unwrap();

    let c2 = store
        .enqueue_send_item(
            "clip-a2",
            &peer_a,
            &QueuePayload::Clipboard { text: "Latest clip".into(), html: None, rtf: None },
            None,
            now_ms + 30,
        )
        .unwrap();
    assert_eq!(c2.seq, 4, "clipboard replacement moves item to the end of the queue");
    assert_eq!(c2.title, "Latest clip");

    // Replacing text clipboard with ClipboardImage also moves to the end for the same peer.
    let c3 = store
        .enqueue_send_item(
            "clip-a3",
            &peer_a,
            &QueuePayload::ClipboardImage { mime: "image/png".into(), width: 100, height: 80 },
            Some(&[1, 2, 3, 4]),
            now_ms + 40,
        )
        .unwrap();
    assert_eq!(c3.seq, 5);
    assert_eq!(c3.kind, QueueKind::ClipboardImage);
    assert_eq!(c3.bytes_total, 4);

    // Replacing ClipboardImage with text Clipboard clears payload_blob and bytes_total.
    let c4 = store
        .enqueue_send_item(
            "clip-a4",
            &peer_a,
            &QueuePayload::Clipboard { text: "Final text clip".into(), html: None, rtf: None },
            None,
            now_ms + 50,
        )
        .unwrap();
    assert_eq!(c4.seq, 6);
    assert_eq!(c4.kind, QueueKind::Clipboard);
    assert_eq!(c4.bytes_total, 0);
    let (_, _, blob_after, _) = store.get_queue_item("clip-a4").unwrap().unwrap();
    assert!(blob_after.is_none(), "replacing ClipboardImage with text Clipboard frees payload_blob");

    let list_a = store.list_send_queue(Some(&peer_a)).unwrap();
    assert_eq!(list_a.len(), 2);
    assert_eq!(list_a[0].id, "link-a1");
    assert_eq!(list_a[1].id, "clip-a4");

    let list_b = store.list_send_queue(Some(&peer_b)).unwrap();
    assert_eq!(list_b.len(), 1);
    assert_eq!(list_b[0].id, "clip-b1");
    assert_eq!(list_b[0].title, "Peer B clip");

    // 2. Startup recovery: reset_interrupted_sending resets 'sending' back to 'waiting'.
    assert!(store.mark_queue_sending("link-a1").unwrap());
    assert_eq!(store.list_send_queue(Some(&peer_a)).unwrap()[0].status, QueueStatus::Sending);
    assert_eq!(store.reset_interrupted_sending().unwrap(), 1);
    assert_eq!(store.list_send_queue(Some(&peer_a)).unwrap()[0].status, QueueStatus::Waiting);

    // 3. Per-type TTL expiry (CameraRequest = 2 min, Link/Clip = 24h, Files = 7d).
    store
        .enqueue_send_item(
            "cam-a1",
            &peer_a,
            &QueuePayload::CameraRequest { request_id: "req-1".into(), mode: CameraCaptureMode::Photo },
            None,
            now_ms,
        )
        .unwrap();
    store
        .enqueue_send_item(
            "file-a1",
            &peer_a,
            &QueuePayload::Files {
                files: vec![QueuedFileSpec {
                    path: PathBuf::from("/tmp/doc.pdf"),
                    name: "doc.pdf".into(),
                    folder: None,
                    size: 1024,
                    mtime_ms: now_ms,
                    staged: false,
                }],
            },
            None,
            now_ms,
        )
        .unwrap();

    // Advance 3 minutes: only CameraRequest expires.
    let expired_2m = store.expire_stale_queue_items(now_ms + 3 * 60 * 1000).unwrap();
    assert_eq!(expired_2m, 1);
    let cam_item =
        store.list_send_queue(Some(&peer_a)).unwrap().into_iter().find(|i| i.id == "cam-a1").unwrap();
    assert_eq!(
        cam_item.status,
        QueueStatus::Expired { error: "Expired (camera requests expire after 2 minutes)".into() }
    );

    // Advance 25 hours: Link and Clipboard items expire and are removed, while Files (7d) stays Waiting.
    let expired_24h = store.expire_stale_queue_items(now_ms + 25 * 3600 * 1000).unwrap();
    assert_eq!(expired_24h, 3); // clip-a4, link-a1, clip-b1
    let file_item =
        store.list_send_queue(Some(&peer_a)).unwrap().into_iter().find(|i| i.id == "file-a1").unwrap();
    assert_eq!(file_item.status, QueueStatus::Waiting);

    // Advance 8 days: Files item expires with 7-day message.
    let expired_7d = store.expire_stale_queue_items(now_ms + 8 * 86_400 * 1000).unwrap();
    assert_eq!(expired_7d, 1);
    let file_item =
        store.list_send_queue(Some(&peer_a)).unwrap().into_iter().find(|i| i.id == "file-a1").unwrap();
    assert_eq!(file_item.status, QueueStatus::Expired { error: "Expired (waited more than 7 days)".into() });

    // 4. Re-pairing peer ID reassignment moves queued items to the new peer ID:
    // the camera request and the file, as expired clips and links are gone.
    let moved = store.reassign_send_queue_peer(&peer_a, &peer_a_repaired).unwrap();
    assert_eq!(moved, 2);
    assert!(store.list_send_queue(Some(&peer_a)).unwrap().is_empty());
    assert_eq!(store.list_send_queue(Some(&peer_a_repaired)).unwrap().len(), 2);

    // Clear all finished (failed + expired) items.
    store.clear_finished_queue_items(None).unwrap();
    assert!(store.list_send_queue(None).unwrap().is_empty());

    // 5. Capacity limits: > 10 GiB file bytes and > 200 active items return Error::QueueFull.
    let huge_res = store.enqueue_send_item(
        "huge-file",
        &peer_b,
        &QueuePayload::Files {
            files: vec![QueuedFileSpec {
                path: PathBuf::from("/tmp/huge.bin"),
                name: "huge.bin".into(),
                folder: None,
                size: MAX_QUEUE_ACTIVE_BYTES + 1,
                mtime_ms: now_ms,
                staged: false,
            }],
        },
        None,
        now_ms,
    );
    assert!(matches!(huge_res, Err(Error::QueueFull(_))), "expected QueueFull for >10 GiB: {huge_res:?}");

    for i in 0..MAX_QUEUE_ACTIVE_ITEMS {
        store
            .enqueue_send_item(
                &format!("item-{i}"),
                &peer_b,
                &QueuePayload::Link {
                    url: format!("https://g7.astraque.io/{i}"),
                    title: None,
                    user_shared: false,
                },
                None,
                now_ms + i as i64,
            )
            .unwrap();
    }
    let over_cap = store.enqueue_send_item(
        "item-200",
        &peer_b,
        &QueuePayload::Link {
            url: "https://g7.astraque.io/overflow".into(),
            title: None,
            user_shared: false,
        },
        None,
        now_ms + 999,
    );
    assert!(matches!(over_cap, Err(Error::QueueFull(_))), "expected QueueFull at 201st item: {over_cap:?}");
}

#[test]
fn send_queue_preserved_on_clear_history_and_staged_files_deleted_on_all_terminal_paths() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let peer = DeviceId([0x44; 32]);
    store.upsert_peer(&peer, &info("Pixel 9"), 100).unwrap();
    let now_ms = 1_760_000_000_000i64;

    let stage_file = |id: &str, name: &str| -> QueuedFileSpec {
        let stage_dir = dir.path().join("queue_staging").join(id);
        std::fs::create_dir_all(&stage_dir).unwrap();
        let path = stage_dir.join(format!("0_{name}"));
        std::fs::write(&path, b"staged-bytes").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        QueuedFileSpec {
            path,
            name: name.into(),
            folder: None,
            size: meta.len(),
            mtime_ms: file_mtime_ms(&meta),
            staged: true,
        }
    };

    // Enqueue 5 staged items for the 5 terminal paths.
    for id in ["q-complete", "q-cancel", "q-expire", "q-fail-clear", "q-unpair"] {
        let spec = stage_file(id, "doc.txt");
        store.enqueue_send_item(id, &peer, &QueuePayload::Files { files: vec![spec] }, None, now_ms).unwrap();
        assert!(dir.path().join("queue_staging").join(id).exists());
    }

    // Seed timeline and chat cache, then call clear_all_history_and_cache:
    // timeline and chat cache are cleared, while send_queue and staged files are preserved.
    store
        .insert_timeline(
            &NewTimelineEntry {
                kind: TimelineKind::Link,
                device_id: peer,
                device_name: "Pixel 9".into(),
                incoming: false,
                timestamp: 100,
                title: "Example".into(),
                detail: "https://example.com".into(),
                target: "https://example.com".into(),
                size_bytes: 0,
                duration_secs: 0,
                ref_id: None,
            },
            100,
        )
        .unwrap();
    store.clear_all_history_and_cache().unwrap();
    assert_eq!(store.timeline_total_count().unwrap(), 0);
    assert_eq!(
        store.list_send_queue(Some(&peer)).unwrap().len(),
        5,
        "clear_all_history_and_cache must preserve send_queue items"
    );
    for id in ["q-complete", "q-cancel", "q-expire", "q-fail-clear", "q-unpair"] {
        assert!(
            dir.path().join("queue_staging").join(id).exists(),
            "staged directory for {id} must still exist after clear_all_history_and_cache"
        );
    }

    // Terminal path 1: Complete
    store.complete_queue_item("q-complete").unwrap();
    assert!(!dir.path().join("queue_staging").join("q-complete").exists());

    // Terminal path 2: Cancel (remove_queue_item)
    store.remove_queue_item("q-cancel").unwrap();
    assert!(!dir.path().join("queue_staging").join("q-cancel").exists());

    // Terminal path 3: Fail followed by clear_finished_queue_items
    store.mark_queue_failed("q-fail-clear", "Denied").unwrap();
    assert!(
        dir.path().join("queue_staging").join("q-fail-clear").exists(),
        "staged file remains while failed so user can retry before clearing"
    );
    store.clear_finished_queue_items(Some(&peer)).unwrap();
    assert!(!dir.path().join("queue_staging").join("q-fail-clear").exists());

    // Terminal path 4: Expire (isolate q-expire by setting its expires_at earlier than q-unpair)
    store
        .with(|c| c.execute("UPDATE send_queue SET expires_at = ?1 WHERE id = 'q-expire'", [now_ms + 100]))
        .unwrap();
    assert_eq!(store.expire_stale_queue_items(now_ms + 200).unwrap(), 1);
    assert!(
        dir.path().join("queue_staging").join("q-expire").exists(),
        "an expired item keeps its staged file, so Retry still works"
    );
    store.clear_finished_queue_items(Some(&peer)).unwrap();
    assert!(!dir.path().join("queue_staging").join("q-expire").exists());

    // Terminal path 5: Unpair, which removes the device and its queue together.
    let (existed, dropped) = store.remove_peer_with_queue(&peer).unwrap();
    assert!(existed);
    assert!(dropped.iter().any(|(id, _)| id == "q-unpair"));
    assert!(!dir.path().join("queue_staging").join("q-unpair").exists());
    assert!(store.list_send_queue(Some(&peer)).unwrap().is_empty());
    assert!(store.get_peer(&peer).unwrap().is_none());
}

#[test]
fn staging_cleanup_never_deletes_outside_the_items_staging_folder() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("precious.txt");
    std::fs::write(&outside, b"keep").unwrap();
    let staged = dir.path().join("queue_staging").join("q1").join("a.txt");
    std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
    std::fs::write(&staged, b"x").unwrap();
    let spec = |path: PathBuf| QueuedFileSpec {
        path,
        name: "a.txt".into(),
        folder: None,
        size: 1,
        mtime_ms: 0,
        staged: true,
    };
    // A damaged row: a staged file outside staging, and a path escaping it.
    let payload = QueuePayload::Files {
        files: vec![
            spec(outside.clone()),
            spec(dir.path().join("queue_staging").join("q1").join("..").join("..").join("precious.txt")),
        ],
    };
    cleanup_staged_payload(Some(dir.path()), "q1", Some(&payload));
    assert!(outside.exists());
    assert!(!staged.exists(), "the item's own staging folder goes");
    cleanup_staged_payload(Some(dir.path()), "..", None);
    assert!(dir.path().join("queue_staging").exists(), "an id can't point at the parent");
}

#[test]
fn a_finished_queue_item_isnt_moved_back_to_sending_or_waiting() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([0x56; 32]);
    store.upsert_peer(&peer, &info("Pixel 9"), 100).unwrap();
    let id = "q-guard";
    let link = QueuePayload::Link { url: "https://example.com".into(), title: None, user_shared: false };
    store.enqueue_send_item(id, &peer, &link, None, 1_000).unwrap();
    store.mark_queue_failed(id, "Denied").unwrap();
    assert!(!store.mark_queue_sending(id).unwrap(), "a failed item stays failed");
    assert!(!store.mark_queue_retry_or_wait(id, 1, 0, None).unwrap());
    assert!(store.retry_queue_item(id, 2_000).unwrap(), "Retry is the way back");
    assert!(store.mark_queue_sending(id).unwrap());
    assert!(store.mark_queue_retry_or_wait(id, 1, 0, None).unwrap());
}

#[test]
fn send_queue_clipboard_image_size_cap_and_active_bytes_accounting() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([0x55; 32]);
    store.upsert_peer(&peer, &info("Pixel 9"), 100).unwrap();
    let now_ms = 1_760_000_000_000i64;

    // 1. ClipboardImage > MAX_QUEUE_CLIPBOARD_IMAGE_BYTES (50 MiB) is rejected with QueueFull.
    let oversized = vec![0u8; MAX_QUEUE_CLIPBOARD_IMAGE_BYTES + 1];
    let res = store.enqueue_send_item(
        "img-too-big",
        &peer,
        &QueuePayload::ClipboardImage { mime: "image/png".into(), width: 100, height: 100 },
        Some(&oversized),
        now_ms,
    );
    assert!(matches!(res, Err(Error::QueueFull(_))), "expected QueueFull for >50 MiB image: {res:?}");

    // 2. ClipboardImage bytes count toward MAX_QUEUE_ACTIVE_BYTES (10 GiB).
    store
        .enqueue_send_item(
            "almost-full-file",
            &peer,
            &QueuePayload::Files {
                files: vec![QueuedFileSpec {
                    path: PathBuf::from("/tmp/big.bin"),
                    name: "big.bin".into(),
                    folder: None,
                    size: MAX_QUEUE_ACTIVE_BYTES - 10,
                    mtime_ms: now_ms,
                    staged: false,
                }],
            },
            None,
            now_ms,
        )
        .unwrap();
    let img_exceeding_total = store.enqueue_send_item(
        "img-overflow-total",
        &peer,
        &QueuePayload::ClipboardImage { mime: "image/png".into(), width: 10, height: 10 },
        Some(&[0u8; 20]),
        now_ms + 1,
    );
    assert!(
        matches!(img_exceeding_total, Err(Error::QueueFull(_))),
        "expected QueueFull when ClipboardImage pushes active bytes over 10 GiB: {img_exceeding_total:?}"
    );
}

#[test]
fn send_queue_wake_ms_ignores_offline_peer_retries_and_clears_retry_delays() {
    let store = Store::in_memory().unwrap();
    let offline_peer = DeviceId([0x66; 32]);
    let online_peer = DeviceId([0x77; 32]);
    store.upsert_peer(&offline_peer, &info("Offline Phone"), 100).unwrap();
    store.upsert_peer(&online_peer, &info("Online Phone"), 100).unwrap();
    let now_ms = 1_760_000_000_000i64;

    let item_off = store
        .enqueue_send_item(
            "off-1",
            &offline_peer,
            &QueuePayload::Link { url: "https://g7.astraque.io/off".into(), title: None, user_shared: false },
            None,
            now_ms,
        )
        .unwrap();
    store.mark_queue_retry_or_wait("off-1", 1, now_ms + 1_000, Some("disconnected")).unwrap();

    // When offline_peer is not in online_peers, next_queue_wake_ms ignores its next_retry_ms
    // and returns only min(expires_at).
    let wake_no_online = store.next_queue_wake_ms(&[]).unwrap();
    assert_eq!(wake_no_online, Some(item_off.expires_at));

    // When offline_peer IS in online_peers, its next_retry_ms is returned.
    let wake_with_online = store.next_queue_wake_ms(&[offline_peer]).unwrap();
    assert_eq!(wake_with_online, Some(now_ms + 1_000));

    // clear_send_queue_retry_delays resets next_retry_ms to 0 for the disconnected peer.
    assert_eq!(store.clear_send_queue_retry_delays(&offline_peer).unwrap(), 1);
    assert_eq!(store.next_queue_wake_ms(&[offline_peer, online_peer]).unwrap(), Some(item_off.expires_at));
}

#[test]
fn clips_are_removed_at_their_deadline_and_files_stay_for_retry() {
    let store = Store::in_memory().unwrap();
    store.seal_queue_with(Arc::new(Flip)).unwrap();
    let peer = DeviceId([7; 32]);
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    let clip = QueuePayload::Clipboard { text: "x".into(), html: None, rtf: None };
    store.enqueue_send_item("c", &peer, &clip, None, 1000).unwrap();
    assert_eq!(store.expire_stale_queue_items(i64::MAX).unwrap(), 1);
    assert!(!store.has_queue_item("c"));
}

#[test]
fn clearing_kinds_leaves_other_kinds() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([7; 32]);
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    let clip = QueuePayload::Clipboard { text: "x".into(), html: None, rtf: None };
    let link = QueuePayload::Link { url: "https://example.com".into(), title: None, user_shared: false };
    store.enqueue_send_item("c", &peer, &clip, None, 1000).unwrap();
    store.enqueue_send_item("l", &peer, &link, None, 1000).unwrap();
    assert_eq!(store.remove_queue_items_of_kinds(&[QueueKind::Clipboard]).unwrap(), 1);
    assert!(!store.has_queue_item("c") && store.has_queue_item("l"));
}

#[test]
fn retry_queue_item_enforces_limits_and_deduplicates_clipboard() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([0x88; 32]);
    store.upsert_peer(&peer, &info("Pixel 9"), 100).unwrap();
    let now_ms = 1_760_000_000_000i64;

    store
        .enqueue_send_item(
            "clip-failed",
            &peer,
            &QueuePayload::Clipboard { text: "old".into(), html: None, rtf: None },
            None,
            now_ms,
        )
        .unwrap();
    store.mark_queue_failed("clip-failed", "offline").unwrap();

    store
        .enqueue_send_item(
            "clip-waiting",
            &peer,
            &QueuePayload::Clipboard { text: "new".into(), html: None, rtf: None },
            None,
            now_ms + 1,
        )
        .unwrap();

    assert!(store.retry_queue_item("clip-failed", now_ms + 2).unwrap());
    let waiting: Vec<_> = store
        .list_send_queue(Some(&peer))
        .unwrap()
        .into_iter()
        .filter(|i| i.status == QueueStatus::Waiting)
        .collect();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, "clip-failed");
}
