// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;

use g7link_core::{DeviceKind, Error, NodeEvent};

use crate::files::data;
use crate::harness::{TestDevice, device_with, pair_qr, wait_for, with_timeout};

/// A phone browses a PC's shared folders: the toggles named `storage` (on
/// the PC: browse that phone; on the phone: let that PC browse it) don't
/// stand in the way, whichever way they are set.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_browses_a_pcs_shared_folders() {
    use g7link_core::{FolderStorage, STORAGE_MOUNT, STORAGE_READ, STORAGE_WRITE};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[STORAGE_MOUNT, STORAGE_READ]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[STORAGE_READ, STORAGE_WRITE]).await;
    let shared = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(shared.path().join("Downloads")).unwrap();
    std::fs::write(shared.path().join("Downloads/report.pdf"), b"pdf").unwrap();
    *pc.platform.storage.lock().unwrap() = Some(FolderStorage::new(shared.path()));

    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    for (pc_toggle, phone_toggle) in [(None, None), (Some(false), Some(false)), (Some(true), Some(true))] {
        if let Some(on) = pc_toggle {
            pc.node.set_device_toggle(phone_id, "storage", on).unwrap();
        }
        if let Some(on) = phone_toggle {
            phone.node.set_device_toggle(pc_id, "storage", on).unwrap();
        }
        let root = with_timeout("list the PC", phone.node.storage_list(pc_id, "")).await.unwrap();
        assert_eq!(root.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Downloads"], "{pc_toggle:?}");
        let files =
            with_timeout("list Downloads", phone.node.storage_list(pc_id, "Downloads")).await.unwrap();
        assert_eq!(files.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["report.pdf"]);
    }

    // A PC that doesn't share its folders says no.
    *pc.platform.storage.lock().unwrap() = None;
    assert!(phone.node.storage_list(pc_id, "").await.is_err());
}

/// A folder whose entries don't fit one answer comes back whole, page by
/// page (a camera folder of thousands of photos, say).
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_too_big_for_one_answer_is_listed_whole() {
    use g7link_core::{FolderStorage, STORAGE_MOUNT, STORAGE_READ};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[STORAGE_MOUNT, STORAGE_READ]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[STORAGE_READ]).await;
    let shared = tempfile::tempdir().unwrap();
    let camera = shared.path().join("Camera");
    std::fs::create_dir_all(&camera).unwrap();
    // Long names, so a few thousand entries pass one frame (1 MiB).
    let count = 8_000;
    for i in 0..count {
        std::fs::write(camera.join(format!("{i:05}-{}.jpg", "x".repeat(140))), b"").unwrap();
    }
    *pc.platform.storage.lock().unwrap() = Some(FolderStorage::new(shared.path()));
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();

    let listed = with_timeout("list a big folder", phone.node.storage_list(pc_id, "Camera")).await.unwrap();
    assert_eq!(listed.len(), count, "every entry, across pages");
    let mut names: Vec<_> = listed.iter().map(|e| e.name.clone()).collect();
    names.dedup();
    assert_eq!(names.len(), count, "no entry twice");
}

#[tokio::test(flavor = "multi_thread")]
async fn phone_storage_lists_reads_ranges_writes_resumes_mutates_and_enforces_security() {
    use g7link_core::{FolderStorage, STORAGE_MOUNT, STORAGE_READ, STORAGE_WRITE};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[STORAGE_MOUNT]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[STORAGE_READ, STORAGE_WRITE]).await;

    let storage_root = tempfile::tempdir().unwrap();
    let trash_root = tempfile::tempdir().unwrap();
    let outside_root = tempfile::tempdir().unwrap();
    std::fs::write(outside_root.path().join("outside.txt"), b"do not expose").unwrap();

    std::fs::create_dir_all(storage_root.path().join("Documents")).unwrap();
    std::fs::create_dir_all(storage_root.path().join("DCIM")).unwrap();
    std::fs::write(storage_root.path().join("Documents/readme.txt"), b"0123456789abcdef").unwrap();
    std::fs::write(storage_root.path().join("DCIM/photo.jpg"), b"fake-jpeg-bytes").unwrap();

    // Create a directory link inside storage_root pointing to outside_root to verify symlink/junction rejection.
    {
        let _ = std::os::unix::fs::symlink(outside_root.path(), storage_root.path().join("escape_link"));
    }

    *phone.platform.storage.lock().unwrap() =
        Some(FolderStorage::new(storage_root.path()).with_trash_dir(trash_root.path()));

    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // `storage` toggle is OFF by default on the phone.
    let toggles = phone.node.device_toggles(pc_id).unwrap();
    assert!(toggles.contains(&("storage", false)));

    // Requests while `storage` is off are denied and emit `StorageRequested` once on the phone.
    assert!(matches!(pc.node.storage_list(phone_id, "").await, Err(Error::Denied)));
    wait_for(&mut phone, "storage requested prompt", |e| match e {
        NodeEvent::StorageRequested { device } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    assert!(matches!(
        pc.node.storage_read(phone_id, "Documents/readme.txt", 0, None).await,
        Err(Error::Denied)
    ));
    assert!(matches!(pc.node.storage_mkdir(phone_id, "NewFolder").await, Err(Error::Denied)));

    // Enable `storage` on the phone for this PC.
    phone.node.set_device_toggle(pc_id, "storage", true).unwrap();

    // Root listing returns DCIM and Documents (sorted), and omits `escape_link` pointing outside root.
    let root_entries = with_timeout("list root", pc.node.storage_list(phone_id, "")).await.unwrap();
    let names: Vec<&str> = root_entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["DCIM", "Documents"]);
    assert!(root_entries.iter().all(|e| e.is_dir));
    assert!(phone.node.storage_open_folders().contains(&String::new()));

    // Listing `Documents` returns `readme.txt` with its size.
    let doc_entries =
        with_timeout("list Documents", pc.node.storage_list(phone_id, "Documents")).await.unwrap();
    assert_eq!(doc_entries.len(), 1);
    assert_eq!(doc_entries[0].name, "readme.txt");
    assert_eq!(doc_entries[0].size, 16);
    assert!(!doc_entries[0].is_dir);

    // The phone says when it couldn't read all of it, and what it could read is still listed.
    for incomplete in [false, true] {
        phone.platform.storage_incomplete.store(incomplete, std::sync::atomic::Ordering::SeqCst);
        let listing =
            with_timeout("list it again", pc.node.storage_listing(phone_id, "Documents")).await.unwrap();
        assert_eq!(listing.incomplete, incomplete);
        assert_eq!(listing.entries, doc_entries);
        let listed = with_timeout("browse it", pc.node.storage_list(phone_id, "Documents")).await.unwrap();
        assert_eq!(listed, doc_entries);
    }

    // Full read and ranged read (`offset` + `length`).
    let (meta_full, bytes_full) =
        with_timeout("read full", pc.node.storage_read(phone_id, "Documents/readme.txt", 0, None))
            .await
            .unwrap();
    assert_eq!(meta_full.size, 16);
    assert_eq!(meta_full.length, 16);
    assert_eq!(bytes_full, b"0123456789abcdef");

    let (meta_range, bytes_range) =
        with_timeout("read range", pc.node.storage_read(phone_id, "Documents/readme.txt", 6, Some(5)))
            .await
            .unwrap();
    assert_eq!(meta_range.size, 16);
    assert_eq!(meta_range.length, 5);
    assert_eq!(bytes_range, b"6789a");

    let (meta_eof, bytes_eof) =
        with_timeout("read past eof", pc.node.storage_read(phone_id, "Documents/readme.txt", 100, Some(10)))
            .await
            .unwrap();
    assert_eq!(meta_eof.size, 16);
    assert_eq!(meta_eof.length, 0);
    assert!(bytes_eof.is_empty());

    // `mkdir` creates a directory and triggers `storage.changed` for watched parent `""`.
    with_timeout("mkdir Projects", pc.node.storage_mkdir(phone_id, "Projects")).await.unwrap();
    assert!(storage_root.path().join("Projects").is_dir());
    let changed_dir = wait_for(&mut pc, "storage changed on root", |e| match e {
        NodeEvent::StorageChanged { device, path } if *device == phone_id => Some(path.clone()),
        _ => None,
    })
    .await;
    assert_eq!(changed_dir, "");

    // `write` with interruption and resume using the same upload ID.
    let upload_src = tempfile::tempdir().unwrap();
    let payload = data(250 * 1024, 9);
    let local_file = upload_src.path().join("upload.bin");
    std::fs::write(&local_file, &payload).unwrap();

    // First attempt stops after 100 KiB.
    let interrupted = pc
        .node
        .storage_write_with_id(
            phone_id,
            "Documents/upload.bin",
            &local_file,
            Some("resume-upload-01".into()),
            Some(100 * 1024),
        )
        .await;
    assert!(interrupted.is_err());
    assert!(!storage_root.path().join("Documents/upload.bin").exists());

    // Wait briefly for the phone to flush the partial staging file, then resume with the same ID.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let done = with_timeout(
        "resumed write",
        pc.node.storage_write_with_id(
            phone_id,
            "Documents/upload.bin",
            &local_file,
            Some("resume-upload-01".into()),
            None,
        ),
    )
    .await
    .unwrap();
    assert_eq!(done.size, payload.len() as u64);
    assert_eq!(std::fs::read(storage_root.path().join("Documents/upload.bin")).unwrap(), payload);

    // If a partial upload is interrupted and the source file's content changes (same size and ID),
    // the second upload does not splice the stale prefix into the new content.
    let payload_v1 = data(200 * 1024, 11);
    let payload_v2 = data(200 * 1024, 22);
    let changed_file = upload_src.path().join("changed.bin");
    std::fs::write(&changed_file, &payload_v1).unwrap();
    let _ = pc
        .node
        .storage_write_with_id(
            phone_id,
            "Documents/changed.bin",
            &changed_file,
            Some("resume-upload-changed".into()),
            Some(80 * 1024),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::write(&changed_file, &payload_v2).unwrap();
    with_timeout(
        "write after content change",
        pc.node.storage_write_with_id(
            phone_id,
            "Documents/changed.bin",
            &changed_file,
            Some("resume-upload-changed".into()),
            None,
        ),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(storage_root.path().join("Documents/changed.bin")).unwrap(), payload_v2);
    pc.node.storage_delete(phone_id, "Documents/changed.bin", true).await.unwrap();

    // `rename` moves the uploaded file into `Projects/renamed.bin`.
    with_timeout(
        "rename file",
        pc.node.storage_rename(phone_id, "Documents/upload.bin", "Projects/renamed.bin"),
    )
    .await
    .unwrap();
    assert!(!storage_root.path().join("Documents/upload.bin").exists());
    assert_eq!(std::fs::read(storage_root.path().join("Projects/renamed.bin")).unwrap(), payload);

    // `delete`: media file moves to trash even with `confirmed = false`; non-media requires `confirmed = true`.
    with_timeout("trash photo", pc.node.storage_delete(phone_id, "DCIM/photo.jpg", false)).await.unwrap();
    assert!(!storage_root.path().join("DCIM/photo.jpg").exists());
    assert_eq!(std::fs::read(trash_root.path().join("photo.jpg")).unwrap(), b"fake-jpeg-bytes");

    assert!(matches!(
        pc.node.storage_delete(phone_id, "Projects/renamed.bin", false).await,
        Err(Error::Denied)
    ));
    with_timeout("confirmed delete", pc.node.storage_delete(phone_id, "Projects/renamed.bin", true))
        .await
        .unwrap();
    assert!(!storage_root.path().join("Projects/renamed.bin").exists());

    // Path traversal, absolute paths, `/data`, and symlinks/junctions outside root are refused.
    for bad in ["..", "../outside.txt", "Documents/../../outside.txt", "/etc/passwd", "/data/data"] {
        assert!(pc.node.storage_list(phone_id, bad).await.is_err(), "list {bad}");
        assert!(pc.node.storage_read(phone_id, bad, 0, None).await.is_err(), "read {bad}");
        assert!(pc.node.storage_mkdir(phone_id, bad).await.is_err(), "mkdir {bad}");
        assert!(pc.node.storage_delete(phone_id, bad, true).await.is_err(), "delete {bad}");
    }
    if storage_root.path().join("escape_link").exists() {
        assert!(matches!(
            pc.node.storage_list(phone_id, "escape_link").await,
            Err(Error::Denied | Error::NotFound)
        ));
        assert!(matches!(
            pc.node.storage_read(phone_id, "escape_link/outside.txt", 0, None).await,
            Err(Error::Denied | Error::NotFound)
        ));
    }
}

/// What the PC would expect of `name` in the phone's folder `folder`, as it's listed now.
async fn as_listed(
    pc: &TestDevice,
    phone: g7link_core::DeviceId,
    folder: &str,
    name: &str,
) -> g7link_core::StorageExpect {
    let listing = with_timeout("list", pc.node.storage_listing(phone, folder)).await.unwrap();
    let entry = listing.entries.iter().find(|entry| entry.name == name).unwrap();
    g7link_core::StorageExpect::file(entry.size, entry.modified)
}

/// A write or a delete that says what it expects doesn't take an edit made on
/// the phone in the meantime with it.
#[tokio::test(flavor = "multi_thread")]
async fn phone_files_that_changed_meanwhile_are_left_alone() {
    use g7link_core::{FolderStorage, STORAGE_MOUNT, STORAGE_READ, STORAGE_WRITE, StorageExpect};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[STORAGE_MOUNT]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[STORAGE_READ, STORAGE_WRITE]).await;
    let shared = tempfile::tempdir().unwrap();
    let notes = shared.path().join("notes.txt");
    std::fs::write(&notes, b"as synced").unwrap();
    *phone.platform.storage.lock().unwrap() = Some(FolderStorage::new(shared.path()));
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    phone.node.set_device_toggle(pc_id, "storage", true).unwrap();
    let sources = tempfile::tempdir().unwrap();
    let source = sources.path().join("notes.txt");
    std::fs::write(&source, b"written on the PC").unwrap();
    let write = async |path: &str, expect: StorageExpect| {
        with_timeout("write", pc.node.storage_write_expecting(phone_id, path, &source, expect)).await
    };
    let delete = async |path: &str, confirmed: bool, expect: StorageExpect| {
        with_timeout("delete", pc.node.storage_delete_expecting(phone_id, path, confirmed, expect)).await
    };

    // Edited after the PC looked, or there where the PC saw nothing.
    let synced = as_listed(&pc, phone_id, "", "notes.txt").await;
    std::fs::write(&notes, b"edited on the phone").unwrap();
    for expect in [synced, StorageExpect::NOTHING] {
        assert!(matches!(write("notes.txt", expect).await, Err(Error::Conflict)));
        assert!(matches!(delete("notes.txt", true, expect).await, Err(Error::Conflict)));
    }
    assert_eq!(std::fs::read(&notes).unwrap(), b"edited on the phone");
    // The uploads that weren't put in place are gone.
    let staged = phone.dir.path().join("incoming/storage").join(pc_id.to_string());
    assert_eq!(std::fs::read_dir(staged).unwrap().count(), 0);

    // Untouched since the PC looked.
    let edited = as_listed(&pc, phone_id, "", "notes.txt").await;
    write("notes.txt", edited).await.unwrap();
    assert_eq!(std::fs::read(&notes).unwrap(), b"written on the PC");
    write("New/notes.txt", StorageExpect::NOTHING).await.unwrap();
    assert_eq!(std::fs::read(shared.path().join("New/notes.txt")).unwrap(), b"written on the PC");

    // Deleting still has to be confirmed.
    let new = as_listed(&pc, phone_id, "New", "notes.txt").await;
    assert!(matches!(delete("New/notes.txt", false, new).await, Err(Error::Denied)));
    delete("New/notes.txt", true, new).await.unwrap();
    assert!(!shared.path().join("New/notes.txt").exists());

    // Deleted on the phone, it isn't brought back.
    assert!(matches!(delete("New/notes.txt", true, new).await, Err(Error::NotFound)));
    assert!(matches!(write("New/notes.txt", new).await, Err(Error::Conflict)));
    assert!(!shared.path().join("New/notes.txt").exists());
}
