// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::messages::FilesOffer;

use super::{
    saving::{KEEP_PARTIAL, save_files},
    send::{BLOCK, ReadSource, read_ahead},
    *,
};

#[test]
fn reading_ahead_ignores_where_another_handle_moved_the_file() {
    use std::io::{Seek, SeekFrom, Write};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f");
    let data: Vec<u8> = (0..BLOCK * 3).map(|i| (i % 251) as u8).collect();
    std::fs::File::create(&path).unwrap().write_all(&data).unwrap();
    let mut other = std::fs::File::open(&path).unwrap();
    let clone = other.try_clone().unwrap();
    let start = 100u64;
    let want = data.len() as u64 - start;

    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let reader = std::thread::spawn(move || read_ahead(vec![(ReadSource::File(clone), start, want)], &tx));
    let mut got = Vec::new();
    while let Some(block) = rx.blocking_recv() {
        got.extend_from_slice(&block.expect("reads to the end"));
        // The reader of an attempt that just ended, sharing this position.
        other.seek(SeekFrom::End(0)).unwrap();
    }
    reader.join().unwrap();
    assert!(got == data[100..], "the bytes came from where they should");
}

#[test]
fn free_space_is_read_for_a_real_folder() {
    let dir = tempfile::tempdir().unwrap();
    assert!(free_space(dir.path()).is_some_and(|free| free > 0));
    assert_eq!(free_space(&dir.path().join("not-there")), None, "unknown never blocks");
}

#[test]
fn files_go_back_to_their_part_files_when_one_cant_be_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (incoming, target) = (dir.path().join("incoming"), dir.path().join("Downloads"));
    std::fs::create_dir_all(&incoming).unwrap();
    let entry = |name: &str, folder: Option<&str>| FileEntry {
        name: name.into(),
        size: 1,
        folder: folder.map(Into::into),
        blake3: None,
    };
    let entries = [entry("a.txt", None), entry("b.txt", Some("Trip")), entry("c.txt", None)];
    let parts: Vec<PathBuf> = (0..3).map(|i| incoming.join(format!("{i}.part"))).collect();
    std::fs::write(&parts[0], b"a").unwrap();
    std::fs::write(&parts[1], b"b").unwrap();
    // The third never arrived, so saving fails on it.

    assert!(save_files(&target, &entries, parts.clone()).is_err());
    assert_eq!(std::fs::read(&parts[0]).unwrap(), b"a", "back where a retry resumes");
    assert_eq!(std::fs::read(&parts[1]).unwrap(), b"b");
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0, "nothing half-delivered");

    std::fs::write(&parts[2], b"c").unwrap();
    let saved = save_files(&target, &entries, parts).unwrap();
    assert_eq!(saved, [target.join("a.txt"), target.join("Trip"), target.join("c.txt")]);
    assert_eq!(std::fs::read(target.join("Trip").join("b.txt")).unwrap(), b"b");
}

#[test]
fn a_transfer_that_arrived_is_known_when_its_offered_again() {
    let (phone, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    let offer = |id: &str, name: &str, size: u64| FilesOffer {
        id: id.into(),
        files: vec![FileEntry { name: name.into(), size, folder: None, blake3: None }],
        recording: false,
        markers: Vec::new(),
        open_on_arrival: false,
    };
    let mut received = Received::default();
    let photo = offer("one", "photo.jpg", 5);
    assert!(!received.has(phone, &photo));
    received.add(phone, &photo);
    assert!(received.has(phone, &photo));
    assert!(!received.has(other, &photo), "another device's id says nothing");
    assert!(!received.has(phone, &offer("two", "photo.jpg", 5)), "the same photo, sent again on purpose");
    assert!(!received.has(phone, &offer("one", "photo.jpg", 6)));
    for i in 0..Received::MAX {
        received.add(phone, &offer(&i.to_string(), "a", 1));
    }
    assert_eq!(received.0.len(), Received::MAX);
    assert!(!received.has(phone, &photo), "the oldest goes first");
}

#[test]
fn storage_writes_are_swept_one_part_file_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("storage").join("peer");
    std::fs::create_dir_all(&peer).unwrap();
    let fresh = peer.join("fresh.part");
    let stale = peer.join("stale.part");
    std::fs::write(&fresh, b"resume me").unwrap();
    std::fs::write(&stale, b"old").unwrap();
    let old = std::time::SystemTime::now() - KEEP_PARTIAL - Duration::from_secs(60);
    std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();

    clean_incoming(dir.path());
    assert!(fresh.exists(), "a recent write stays resumable");
    assert!(!stale.exists());

    std::fs::remove_file(&fresh).unwrap();
    clean_incoming(dir.path());
    assert!(!dir.path().join("storage").exists(), "emptied folders go");

    let ls = dir.path().join("localsend");
    let ls_fresh = ls.join("lss_fresh");
    let ls_stale = ls.join("lss_stale");
    std::fs::create_dir_all(&ls_fresh).unwrap();
    std::fs::create_dir_all(&ls_stale).unwrap();
    std::fs::File::options().write(true).open(&ls_stale).ok();
    let _ = filetime_backdate_dir(&ls_stale, old);
    clean_incoming(dir.path());
    assert!(ls_fresh.exists(), "a recent LocalSend session stays intact");
    std::fs::remove_dir_all(&ls_fresh).unwrap();
    std::fs::remove_dir_all(&ls_stale).ok();
    clean_incoming(dir.path());
    assert!(!ls.exists(), "emptied localsend folder goes");
}

#[tokio::test]
async fn unpairing_takes_only_that_devices_half_received_files() {
    let dir = tempfile::tempdir().unwrap();
    let (gone, kept) = (DeviceId([1; 32]), DeviceId([2; 32]));
    for peer in [gone, kept] {
        for folder in [dir.path().join(peer.to_string()), dir.path().join("storage").join(peer.to_string())] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("half.part"), b"half").unwrap();
        }
    }
    forget_incoming(dir.path(), &gone).await;
    assert!(!dir.path().join(gone.to_string()).exists());
    assert!(!dir.path().join("storage").join(gone.to_string()).exists());
    assert!(dir.path().join(kept.to_string()).join("half.part").exists());
    assert!(dir.path().join("storage").join(kept.to_string()).join("half.part").exists());
    forget_incoming(dir.path(), &gone).await;
}

fn filetime_backdate_dir(path: &Path, time: std::time::SystemTime) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let f =
            std::fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
        f.set_modified(time)
    }
    #[cfg(not(windows))]
    {
        let f = std::fs::File::open(path)?;
        f.set_modified(time)
    }
}

#[test]
fn names_are_made_safe() {
    assert_eq!(safe_file_name("photo.jpg"), "photo.jpg");
    assert_eq!(safe_file_name(r"C:\Users\x\report.pdf"), "report.pdf");
    assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
    assert_eq!(safe_file_name("a\nb"), "a_b");
    assert_eq!(safe_file_name(".."), "file");
    assert_eq!(safe_file_name(""), "file");
    assert_eq!(safe_file_name("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
    assert_eq!(safe_file_name("\u{2066}a\u{2069}\u{200F}\u{061C}.txt"), "a.txt");
    assert_eq!(safe_file_name("\u{202E}"), "file");
    assert!(safe_file_name(&"é".repeat(300)).len() <= files::MAX_NAME_BYTES);
}

#[test]
fn taken_names_get_a_number() {
    let dir = tempfile::tempdir().unwrap();
    let claim = |name: &str| claim_unique_file(dir.path(), name).unwrap().0;
    assert_eq!(claim("a.txt"), dir.path().join("a.txt"));
    std::fs::write(dir.path().join("a (2).txt"), "x").unwrap();
    assert_eq!(claim("a.txt"), dir.path().join("a (3).txt"));
    std::fs::write(dir.path().join("README"), "x").unwrap();
    assert_eq!(claim("README"), dir.path().join("README (2)"));
    std::fs::write(dir.path().join(".env"), "x").unwrap();
    assert_eq!(claim(".env"), dir.path().join(".env (2)"));
    std::fs::create_dir(dir.path().join("Trip")).unwrap();
    assert_eq!(claim_unique_dir(dir.path(), "Trip").unwrap(), dir.path().join("Trip (2)"));
    assert!(dir.path().join("Trip (2)").is_dir());
}

#[cfg(unix)]
#[test]
fn a_received_file_is_never_saved_through_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, dir.path().join("a.txt")).unwrap();
    let (to, claimed) = claim_unique_file(dir.path(), "a.txt").unwrap();
    assert_eq!(to, dir.path().join("a (2).txt"));
    let part = dir.path().join("a.part");
    std::fs::write(&part, "hello").unwrap();
    move_into_claimed(&part, &to, claimed).unwrap();
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "hello");
    assert!(!part.exists());
    assert!(!elsewhere.exists());
}

#[test]
fn names_every_common_filesystem_can_store() {
    assert_eq!(storable_name("photo.jpg"), "photo.jpg");
    assert_eq!(storable_name("CON"), "_CON");
    assert_eq!(storable_name("nul.txt"), "_nul.txt");
    assert_eq!(storable_name("com1"), "_com1");
    assert_eq!(storable_name("COMPUTER"), "COMPUTER");
    assert_eq!(storable_name("what?: \"x\"."), "what__ _x_");
    assert_eq!(storable_name(". "), "file");
}

#[test]
fn items_are_files_and_folders() {
    let entry = |name: &str, folder: Option<&str>| FileEntry {
        name: name.into(),
        size: 1,
        folder: folder.map(Into::into),
        blake3: None,
    };
    let entries = [
        entry("a.txt", None),
        entry("1.jpg", Some("Trip")),
        entry("2.jpg", Some("Trip/Day 2")),
        entry("b.txt", None),
        entry("x", Some("Other")),
    ];
    assert_eq!(items(&entries), ["a.txt", "Trip", "b.txt", "Other"]);
}

#[test]
fn folders_are_walked() {
    let dir = tempfile::tempdir().unwrap();
    let trip = dir.path().join("Trip");
    std::fs::create_dir_all(trip.join("Day 1")).unwrap();
    std::fs::create_dir_all(trip.join("empty")).unwrap();
    std::fs::write(trip.join("Day 1").join("b.jpg"), "b").unwrap();
    std::fs::write(trip.join("a.jpg"), "a").unwrap();
    std::fs::write(dir.path().join("note.txt"), "n").unwrap();
    let files = outgoing_paths(&[dir.path().join("note.txt"), trip]).unwrap();
    let listed: Vec<(&str, Option<&str>)> =
        files.iter().map(|f| (f.name.as_str(), f.folder.as_deref())).collect();
    assert_eq!(listed, [("note.txt", None), ("b.jpg", Some("Trip/Day 1")), ("a.jpg", Some("Trip"))]);
}

#[test]
fn ids_are_valid() {
    assert!(g7link_protocol::messages::is_valid_transfer_id(&new_id()));
    assert_ne!(new_id(), new_id());
}

#[test]
fn read_ahead_opens_paths_on_demand() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.bin");
    let b = dir.path().join("b.bin");
    std::fs::write(&a, b"hello ").unwrap();
    std::fs::write(&b, b"world").unwrap();
    let plan = vec![(ReadSource::Path(a), 0, 6), (ReadSource::Path(b), 0, 5)];
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    read_ahead(plan, &tx);
    drop(tx);
    let mut out = Vec::new();
    while let Some(block) = rx.blocking_recv() {
        out.extend_from_slice(&block.unwrap());
    }
    assert_eq!(out, b"hello world");
}
