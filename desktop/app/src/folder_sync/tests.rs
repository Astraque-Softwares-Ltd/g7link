// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::Path;

use g7link_core::{StorageEntry, StorageListing};

use super::{listing::*, plan::*, receive::*, send::*, *};

fn entry(rel_path: &str, size: u64, modified_ms: i64) -> SyncEntry {
    SyncEntry { rel_path: rel_path.into(), size, modified_ms }
}

#[test]
fn removals_only_touch_what_was_synced_and_left_alone() {
    let phone = vec![entry("kept.jpg", 1, 1_000)];
    let pc = vec![
        entry("kept.jpg", 1, 1_000),
        entry("gone.jpg", 2, 2_000),
        entry("edited.jpg", 9, 9_000),
        entry("only_on_pc.jpg", 3, 3_000),
    ];
    let base = HashMap::from([
        ("kept.jpg".to_owned(), (1, 1_000)),
        ("gone.jpg".to_owned(), (2, 2_000)),
        ("edited.jpg".to_owned(), (4, 4_000)),
    ]);
    assert_eq!(plan_removals(&phone, &pc, &base), vec!["gone.jpg".to_owned()]);
}

#[test]
fn a_synced_copy_keeps_the_phones_date() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    std::fs::write(&path, b"x").unwrap();
    keep_phone_date(&std::fs::File::options().write(true).open(&path).unwrap(), 1_700_000_000_000);
    let read = read_pc_entries(dir.path());
    assert_eq!(read.files[0].modified_ms, 1_700_000_000_000);
}

#[test]
fn both_ways_a_deletion_on_either_side_goes_across() {
    let phone = vec![entry("keep.txt", 1, 1_000), entry("gone_from_pc.txt", 2, 2_000)];
    let pc = vec![entry("keep.txt", 1, 1_000), entry("gone_from_phone.txt", 3, 3_000)];
    let base = HashMap::from([
        ("keep.txt".to_owned(), (1, 1_000)),
        ("gone_from_pc.txt".to_owned(), (2, 2_000)),
        ("gone_from_phone.txt".to_owned(), (3, 3_000)),
    ]);
    let (from_pc, from_phone) = plan_two_way_removals(&phone, &pc, &base);
    assert_eq!(from_pc, vec!["gone_from_phone.txt".to_owned()]);
    assert_eq!(from_phone, vec!["gone_from_pc.txt".to_owned()]);
}

#[test]
fn both_ways_a_file_changed_since_or_never_synced_stays() {
    let phone = vec![entry("edited.txt", 9, 9_000), entry("new_on_phone.txt", 4, 4_000)];
    let pc = vec![entry("other.txt", 1, 1_000)];
    let base = HashMap::from([("edited.txt".to_owned(), (2, 2_000))]);
    assert_eq!(plan_two_way_removals(&phone, &pc, &base), (Vec::new(), Vec::new()));
}

#[test]
fn both_ways_an_emptied_side_removes_nothing_from_the_other() {
    let files = vec![entry("a.txt", 1, 1_000), entry("b.txt", 2, 2_000)];
    let base = HashMap::from([("a.txt".to_owned(), (1, 1_000)), ("b.txt".to_owned(), (2, 2_000))]);
    assert_eq!(plan_two_way_removals(&[], &files, &base), (Vec::new(), Vec::new()));
    assert_eq!(plan_two_way_removals(&files, &[], &base), (Vec::new(), Vec::new()));
}

#[test]
fn most_of_a_folder_vanishing_at_once_removes_nothing() {
    let names: Vec<String> = (0..30).map(|i| format!("{i}.txt")).collect();
    let base: HashMap<String, (u64, i64)> = names.iter().map(|n| (n.clone(), (1, 1_000))).collect();
    let all: Vec<SyncEntry> = names.iter().map(|n| entry(n, 1, 1_000)).collect();
    // 20 of 30 gone from the phone: too many at once.
    assert_eq!(plan_two_way_removals(&all[20..], &all, &base), (Vec::new(), Vec::new()));
    // 5 gone: an ordinary clean-up.
    assert_eq!(plan_two_way_removals(&all[5..], &all, &base).0.len(), 5);
    // A small folder is small enough to empty by hand, down to one file left.
    assert!(!too_many_removals(MANY_REMOVALS, MANY_REMOVALS + 1));
}

#[test]
fn an_empty_phone_folder_removes_nothing() {
    let pc = vec![entry("a.jpg", 1, 1_000)];
    let base = HashMap::from([("a.jpg".to_owned(), (1, 1_000))]);
    assert!(plan_removals(&[], &pc, &base).is_empty());
}

#[test]
fn one_way_pc_to_phone_pushes_new_and_changed_and_never_pulls() {
    let phone = vec![
        entry("same.txt", 5, 5_000),
        entry("on_phone_only.txt", 6, 6_000),
        entry("bigger.txt", 1, 7_000),
        entry("older_edit.txt", 8, 90_000),
    ];
    let pc = vec![
        entry("same.txt", 5, 5_000),
        entry("new.txt", 3, 3_000),
        entry("bigger.txt", 2, 7_000),
        entry("older_edit.txt", 8, 10_000),
    ];
    let base = HashMap::from([("older_edit.txt".to_owned(), (8, 90_000))]);
    let actions = plan_two_way_sync_with_date(&phone, &pc, &base, MODE_PC_TO_PHONE, "MYPC", "20260420");
    assert_eq!(
        actions,
        vec![
            SyncAction::PushToPhone { rel_path: "new.txt".into() },
            SyncAction::PushToPhone { rel_path: "bigger.txt".into() },
            SyncAction::PushToPhone { rel_path: "older_edit.txt".into() },
        ]
    );
}

#[test]
fn a_rule_saved_before_the_removal_option_keeps_files() {
    let rule: FolderSyncRule = serde_json::from_str(
        r#"{"id":"r","phoneId":"p","phoneFolder":"Download","pcFolder":"d","mode":"two_way","enabled":true}"#,
    )
    .unwrap();
    assert!(!rule.remove_deleted);
}

#[test]
fn wifi_only_holds_back_the_relay_and_tailscale_and_nothing_else() {
    let on = |path| LinkState::Online { path, rtt_ms: 5 };
    assert!(!link_allows_sync(&on(ConnectionPath::Relay), true));
    assert!(!link_allows_sync(&on(ConnectionPath::Tailscale), true), "Tailscale counts as away");
    assert!(link_allows_sync(&on(ConnectionPath::Tailscale), false));
    assert!(link_allows_sync(&on(ConnectionPath::Lan), true));
    assert!(link_allows_sync(&on(ConnectionPath::Usb), true));
    assert!(link_allows_sync(&LinkState::Connecting, true));
    assert!(link_allows_sync(&on(ConnectionPath::Relay), false));
}

#[test]
fn conflict_file_name_inserts_suffix_before_extension() {
    assert_eq!(
        conflict_file_name("notes/todo.txt", "20260420", "DESKTOP-1"),
        "notes/todo (conflict-20260420-DESKTOP-1).txt"
    );
    assert_eq!(conflict_file_name("README", "20260420", "MYPC"), "README (conflict-20260420-MYPC)");
}

#[test]
fn a_conflict_name_that_would_be_too_long_is_shortened() {
    let host = "H".repeat(60);
    let suffix = format!(" (conflict-20260420-{})", "H".repeat(32));
    let long = [
        format!("{}.txt", "a".repeat(251)),
        // Two bytes for each letter, so the limit falls inside of one.
        format!("{}.txt", "\u{fc}".repeat(125)),
        format!("x{}.txt", "\u{fc}".repeat(125)),
        "b".repeat(255),
        // What follows the dot is no extension.
        format!("Notes. {}", "c".repeat(248)),
    ];
    for name in &long {
        assert!(name.len() > 250 && name.len() <= MAX_NAME_BYTES);
        let conflict = conflict_file_name(&format!("sub/{name}"), "20260420", &host);
        let conflict = conflict.strip_prefix("sub/").unwrap();
        // With room for the number of a later copy.
        assert!((249..=251).contains(&conflict.len()), "{conflict}");
        let (start, rest) = conflict.split_once(&suffix).unwrap();
        assert!(start.len() > 150 && name.starts_with(start), "{conflict}");
        assert!(rest.is_empty() || rest == ".txt", "{conflict}");
    }
    assert!(conflict_file_name(&long[0], "20260420", &host).ends_with(".txt"));
    // One that just fits is left as it is.
    let fits = format!("{}.txt", "a".repeat(247 - suffix.len()));
    assert_eq!(conflict_file_name(&fits, "20260420", &host), fits.replace(".txt", &format!("{suffix}.txt")));
}

#[test]
fn one_way_phone_to_pc_pulls_new_and_updated_files() {
    let phone = vec![
        SyncEntry { rel_path: "IMG_001.jpg".into(), size: 1200, modified_ms: 10_000 },
        SyncEntry { rel_path: "IMG_002.jpg".into(), size: 2500, modified_ms: 20_000 },
    ];
    let pc = vec![
        SyncEntry { rel_path: "IMG_001.jpg".into(), size: 1200, modified_ms: 10_000 },
        SyncEntry { rel_path: "PC_ONLY.png".into(), size: 900, modified_ms: 30_000 },
    ];
    let actions =
        plan_two_way_sync_with_date(&phone, &pc, &HashMap::new(), "one_way_phone_to_pc", "MYPC", "20260420");
    assert_eq!(actions, vec![SyncAction::PullToPc { rel_path: "IMG_002.jpg".into() }]);
}

#[test]
fn two_way_sync_pushes_pc_only_and_pulls_phone_only() {
    let phone = vec![SyncEntry { rel_path: "from_phone.txt".into(), size: 100, modified_ms: 5_000 }];
    let pc = vec![SyncEntry { rel_path: "from_pc.txt".into(), size: 200, modified_ms: 6_000 }];
    let actions = plan_two_way_sync_with_date(&phone, &pc, &HashMap::new(), "two_way", "MYPC", "20260420");
    assert_eq!(
        actions,
        vec![
            SyncAction::PullToPc { rel_path: "from_phone.txt".into() },
            SyncAction::PushToPhone { rel_path: "from_pc.txt".into() },
        ]
    );
}

#[test]
fn two_way_sync_resolves_simultaneous_edits_with_conflict_copy() {
    let mut baseline = HashMap::new();
    baseline.insert("shared.txt".to_owned(), (100u64, 1_000i64));

    let phone = vec![SyncEntry { rel_path: "shared.txt".into(), size: 150, modified_ms: 8_000 }];
    let pc = vec![SyncEntry { rel_path: "shared.txt".into(), size: 180, modified_ms: 9_000 }];

    let actions = plan_two_way_sync_with_date(&phone, &pc, &baseline, "two_way", "OFFICEPC", "20260420");
    assert_eq!(
        actions,
        vec![SyncAction::ConflictRenamePcAndPull {
            rel_path: "shared.txt".into(),
            conflict_rel_path: "shared (conflict-20260420-OFFICEPC).txt".into(),
        }]
    );
}

#[test]
fn read_pc_entries_scans_subfolders_and_skips_part_files() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("albums").join("2026");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(dir.path().join("root.txt"), b"root").unwrap();
    std::fs::write(sub.join("photo.jpg"), b"123456").unwrap();
    std::fs::write(sub.join(".photo.jpg.g7link.part"), b"partial").unwrap();

    let entries = read_pc_entries(dir.path());
    let paths: Vec<&str> = entries.files.iter().map(|e| e.rel_path.as_str()).collect();
    assert_eq!(paths, vec!["albums/2026/photo.jpg", "root.txt"]);
}

#[tokio::test]
async fn streaming_part_file_verifies_size_and_blake3_and_cleans_up_on_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let payload = vec![0x5Au8; 150_000];
    let expected_hash = blake3::hash(&payload);
    let (root, len) = (dir.path(), payload.len() as u64);
    let nested = root.join("nested");

    let hash = write_verified_part_file(&payload[..], len, root, "nested/video.mp4").await.unwrap();
    assert_eq!(hash, expected_hash);
    assert_eq!(std::fs::read(nested.join("video.mp4")).unwrap(), payload);
    assert!(!nested.join(".video.mp4.g7link.part").exists());

    // Truncated stream must fail and remove the `.g7link.part` file.
    let res = write_verified_part_file(&payload[..1024], len, root, "nested/truncated.mp4").await;
    assert!(res.is_err());
    assert!(!nested.join("truncated.mp4").exists());
    assert!(!nested.join(".truncated.mp4.g7link.part").exists());
}

#[test]
fn a_received_file_stays_inside_its_folder() {
    use std::io::Write;

    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let sentinel = outside.path().join("sentinel.txt");
    std::fs::write(&sentinel, b"keep").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("work")).unwrap();

    // A folder link under the sync folder is refused, however deep the file.
    assert!(PartFile::create(root.path(), "work/sentinel.txt").is_err());
    assert!(PartFile::create(root.path(), "work/new/sentinel.txt").is_err());
    assert!(PartFile::create(root.path(), "../sentinel.txt").is_err());
    assert!(move_aside(root.path(), "work/sentinel.txt", Some((4, 0)), "work/moved.txt").is_err());
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1);

    // A link left at the part's name is replaced rather than written through. One to a
    // file stays.
    let note = root.path().join("note.txt");
    for linked in [false, true] {
        std::os::unix::fs::symlink(&sentinel, root.path().join(".note.txt.g7link.part")).unwrap();
        if linked {
            std::fs::remove_file(&note).unwrap();
            std::os::unix::fs::symlink(&sentinel, &note).unwrap();
        }
        let (part, mut file) = PartFile::create(root.path(), "note.txt").unwrap();
        file.write_all(b"new").unwrap();
        let placed = part.place(file, 3, blake3::hash(b"new"), 1_700_000_000_000, None);
        assert_eq!(placed.is_ok(), !linked);
        assert_eq!(std::fs::symlink_metadata(&note).unwrap().is_file(), !linked);
        assert_eq!(std::fs::read(&note).unwrap(), if linked { b"keep".as_slice() } else { b"new" });
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
        assert!(!root.path().join(".note.txt.g7link.part").exists());
    }
}

#[test]
fn sync_now_says_when_it_could_not_do_everything() {
    let up_to_date = sync_message(&SyncReport::default());
    assert_eq!(up_to_date, "Folders are up to date.");
    let unsaved = sync_message(&SyncReport { unsaved: 1, ..SyncReport::default() });
    assert!(unsaved.starts_with("Couldn't save on this PC"), "{unsaved}");
    // Files another rule copied don't hide it.
    assert_eq!(sync_message(&SyncReport { copied: 3, unsaved: 1, ..SyncReport::default() }), unsaved);
    assert_eq!(sync_message(&SyncReport { copied: 3, ..SyncReport::default() }), "Synced 3 file(s).");
    for stopped in [
        SyncReport { unreadable: 1, ..SyncReport::default() },
        SyncReport { pc_unreadable: 1, ..SyncReport::default() },
        SyncReport { held_back: 1, ..SyncReport::default() },
        SyncReport { refused: 1, ..SyncReport::default() },
    ] {
        assert_ne!(sync_message(&stopped), up_to_date, "{stopped:?}");
    }
}

#[test]
fn phone_folders_are_tidied_and_kept_inside_storage() {
    assert_eq!(phone_folder_path("DCIM/Camera").as_deref(), Some("DCIM/Camera"));
    assert_eq!(phone_folder_path(" /Download/ ").as_deref(), Some("Download"));
    assert_eq!(phone_folder_path(r"Documents\Notes\.").as_deref(), Some("Documents/Notes"));
    assert_eq!(
        phone_folder_path("WhatsApp/Media/ WhatsApp Images ").as_deref(),
        Some("WhatsApp/Media/WhatsApp Images")
    );
    assert_eq!(phone_folder_path(""), None);
    assert_eq!(phone_folder_path(" / "), None);
    assert_eq!(phone_folder_path("Download/../../data"), None);
}

#[test]
fn suggested_folders_follow_the_kind_of_folder() {
    let Some(pictures) = dirs::picture_dir() else { return };
    assert_eq!(suggested_pc_folder("DCIM/Camera"), Some(pictures.join("Phone Camera")));
    assert_eq!(suggested_pc_folder("Pictures/Screenshots"), Some(pictures.join("Phone Screenshots")));
    if let Some(documents) = dirs::document_dir() {
        assert_eq!(suggested_pc_folder("Download"), Some(documents.join("Phone Download")));
    }
    assert_eq!(suggested_pc_folder(".."), None);
}

fn rule(mode: &str) -> FolderSyncRule {
    FolderSyncRule {
        id: "r".into(),
        phone_id: "p".into(),
        phone_folder: "Documents".into(),
        pc_folder: "/home/me/Documents".into(),
        mode: mode.into(),
        enabled: true,
        remove_deleted: true,
    }
}

/// A side of which everything was read.
fn listing(files: &[SyncEntry]) -> Listing {
    let mut out = Listing { files: files.to_vec(), ..Listing::default() };
    out.sort();
    out
}

fn synced(files: &[SyncEntry]) -> Baseline {
    files.iter().map(|file| (file.rel_path.clone(), (file.size, file.modified_ms))).collect()
}

fn pull(rel_path: &str) -> SyncAction {
    SyncAction::PullToPc { rel_path: rel_path.into() }
}

/// Reads `dir` while its folder `sub`, which holds an `a.txt`, has `mode`. `None`
/// for root, who gets into it all the same.
fn read_with_mode(dir: &Path, sub: &str, mode: u32) -> Option<Listing> {
    use std::os::unix::fs::PermissionsExt;

    let sub = dir.join(sub);
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(mode)).unwrap();
    let locked_out = std::fs::metadata(sub.join("a.txt")).is_err();
    let read = read_pc_entries(dir);
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).unwrap();
    locked_out.then_some(read)
}

#[test]
fn what_is_in_an_unreadable_pc_folder_is_left_alone_on_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    for file in ["locked/a.txt", "open/b.txt", "open/deleted.txt"] {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file).unwrap();
    }
    let before = read_pc_entries(dir.path());
    assert!(before.unread.is_empty());
    std::fs::remove_file(dir.path().join("open/deleted.txt")).unwrap();
    let Some(pc) = read_with_mode(dir.path(), "locked", 0o000) else { return };
    assert_eq!(pc.unread, ["locked"]);
    assert!(pc.error.is_some());

    let mut phone = before.files.clone();
    phone.extend([entry("locked/new.txt", 1, 1_000), entry("open/new.txt", 1, 1_000)]);
    let base = synced(&before.files);
    for moved in [None, Some([].as_slice())] {
        let pc = Listing { unread: pc.unread.clone(), ..listing(&pc.files) };
        let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, base.clone(), moved, "MYPC");
        assert_eq!(plan.phone_removals, ["open/deleted.txt"], "only what's known to be gone");
        assert!(plan.removals.is_empty());
        assert_eq!(plan.actions, [pull("open/new.txt")]);
        assert_eq!(plan.baseline, base, "still waiting to be read again");
        assert!(!plan.starts_over);
    }
    assert!(read_pc_entries(dir.path()).unread.is_empty());
}

#[test]
fn a_pc_file_whose_details_cannot_be_read_is_not_gone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/a.txt"), b"a").unwrap();
    std::fs::write(dir.path().join("b.txt"), b"b").unwrap();
    let before = read_pc_entries(dir.path()).files;
    // Its names can be read, and nothing else.
    let Some(pc) = read_with_mode(dir.path(), "sub", 0o400) else { return };
    assert_eq!(pc.unread, ["sub/a.txt"]);
    let base = synced(&before);
    let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&before), pc, base.clone(), None, "MYPC");
    assert_eq!((plan.actions, plan.phone_removals), (vec![], vec![]));
    assert_eq!(plan.baseline, base);
}

#[test]
fn a_pc_folder_that_cannot_be_read_at_all_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let phone = [entry("a.txt", 1, 1_000), entry("sub/b.txt", 2, 2_000)];
    for mode in [MODE_TWO_WAY, MODE_PHONE_TO_PC, MODE_PC_TO_PHONE] {
        for moved in [None, Some([].as_slice())] {
            let pc = read_pc_entries(&missing);
            assert_eq!(pc.unread, [""]);
            let base = synced(&phone);
            let plan = plan_pass(&rule(mode), listing(&phone), pc, base.clone(), moved, "MYPC");
            assert_eq!((plan.actions, plan.removals, plan.phone_removals), (vec![], vec![], vec![]));
            assert_eq!(plan.baseline, base);
        }
    }
    // A folder in it that was deleted since the one above was read is just gone.
    let mut out = Listing::default();
    read_pc_entries_inner(&missing, "missing", 1, &mut out);
    assert!(out.unread.is_empty() && out.files.is_empty());
}

#[test]
fn what_was_replaced_by_a_link_on_the_pc_is_not_gone() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("a.txt"), b"a").unwrap();
    let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, dir.path().join(name)).unwrap();
    link(elsewhere.path(), "albums");
    link(&elsewhere.path().join("unplugged"), "nowhere");
    link(&elsewhere.path().join("a.txt"), "file.txt");
    std::fs::write(dir.path().join("kept.txt"), b"kept").unwrap();

    let mut pc = read_pc_entries(dir.path());
    pc.unread.sort();
    assert_eq!(pc.unread, ["albums", "file.txt", "nowhere"]);
    let elsewhere =
        [entry("albums/a.txt", 1, 1_000), entry("file.txt", 1, 1_000), entry("nowhere/b.txt", 1, 1_000)];
    let phone = [&pc.files[..], &elsewhere].concat();
    assert_eq!(phone[0].rel_path, "kept.txt");
    for (moved, mode) in [(None, MODE_TWO_WAY), (Some([].as_slice()), MODE_TWO_WAY), (None, MODE_PHONE_TO_PC)]
    {
        let pc = Listing { unread: pc.unread.clone(), ..listing(&pc.files) };
        let base = synced(&phone);
        let plan = plan_pass(&rule(mode), listing(&phone), pc, base.clone(), moved, "MYPC");
        assert_eq!((plan.actions, plan.phone_removals), (vec![], vec![]));
        assert_eq!(plan.baseline, base);
    }
    // Nor is one put there during the pass.
    for name in ["albums", "file.txt", "nowhere"] {
        let path = dir.path().join(name);
        assert!(pc_file_now(&path).is_err() && check_planned(&path, None).is_err(), "{name}");
    }
}

#[test]
fn a_file_is_removed_only_while_the_pc_has_what_was_planned() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, b"as synced").unwrap();
    let planned = pc_file_now(&path).unwrap();
    assert!(planned.is_some() && check_planned(&path, planned).is_ok());
    // Edited after it was listed, so it stays on the PC.
    std::fs::write(&path, b"edited since").unwrap();
    assert!(check_planned(&path, planned).is_err());
    // Back on the PC after it was found gone, so it stays on the phone.
    assert!(check_planned(&path, None).is_err());
    std::fs::remove_file(&path).unwrap();
    assert!(check_planned(&path, None).is_ok());
    std::fs::create_dir(&path).unwrap();
    assert!(check_planned(&path, None).is_err());
}

#[test]
fn an_unmounted_pc_folder_never_empties_the_phones() {
    let dir = tempfile::tempdir().unwrap();
    let phone: Vec<SyncEntry> = (0..8).map(|i| entry(&format!("{i}.txt"), 1, 1_000)).collect();
    for moved in [None, Some([].as_slice())] {
        let pc = read_pc_entries(dir.path());
        assert!(pc.files.is_empty() && pc.unread.is_empty());
        let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, synced(&phone), moved, "MYPC");
        assert!(plan.phone_removals.is_empty());
        assert_eq!(plan.actions.len(), 8);
        assert!(plan.starts_over && plan.baseline.values().all(|state| *state == UNKNOWN));

        // Only one came back before the phone left. The others weren't deleted.
        let back = &phone[..1];
        let mut base = plan.baseline;
        base.extend(synced(back));
        let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), listing(back), base, moved, "MYPC");
        assert!(plan.phone_removals.is_empty());
        assert!(plan.starts_over, "that may not have been saved yet");
        assert_eq!(plan.actions.len(), 7);
    }
}

#[test]
fn what_a_disk_was_mounted_over_is_not_what_is_left_of_it() {
    let phone = [entry("a.txt", 1, 1_000), entry("b.txt", 2, 2_000)];
    let two_way = rule(MODE_TWO_WAY);
    let base = synced(&phone);
    // Something else entirely, whether the app saw the disk go or started without it.
    let other = [entry("not mounted.txt", 3, 3_000)];
    for moved in [None, Some([String::new()].as_slice())] {
        let plan = plan_pass(&two_way, listing(&phone), listing(&other), base.clone(), moved, "MYPC");
        assert!(plan.phone_removals.is_empty() && plan.starts_over);
        assert_eq!(plan.actions.len(), 3);
    }
    // One of the files, copied there while the disk was away.
    let moved = [String::new()];
    let plan = plan_pass(&two_way, listing(&phone), listing(&phone[..1]), base.clone(), Some(&moved), "MYPC");
    assert!(plan.phone_removals.is_empty());
    assert_eq!(plan.actions, [pull("b.txt")]);
    // On the same disk as ever, it was deleted.
    let plan = plan_pass(&two_way, listing(&phone), listing(&phone[..1]), base, Some(&[]), "MYPC");
    assert_eq!(plan.phone_removals, ["b.txt"]);
    assert!(plan.actions.is_empty());
}

#[test]
fn a_disk_mounted_inside_the_pc_folder_can_go_too() {
    let phone = [entry("a.txt", 1, 1_000), entry("usb/b.txt", 2, 2_000), entry("usb/c/d.txt", 3, 3_000)];
    let two_way = rule(MODE_TWO_WAY);
    let left = &phone[..1];
    let usb = ["usb".to_owned()];
    let plan = plan_pass(&two_way, listing(&phone), listing(left), synced(&phone), Some(&usb), "MYPC");
    assert!(plan.phone_removals.is_empty() && plan.starts_over);
    assert_eq!(plan.actions, [pull("usb/b.txt"), pull("usb/c/d.txt")]);
    assert_eq!(plan.baseline["a.txt"], (1, 1_000));
    assert_eq!((plan.baseline["usb/b.txt"], plan.baseline["usb/c/d.txt"]), (UNKNOWN, UNKNOWN));
    // Deleted, while the app was running or before it started.
    for moved in [None, Some([].as_slice())] {
        let plan = plan_pass(&two_way, listing(&phone), listing(left), synced(&phone), moved, "MYPC");
        assert_eq!(plan.phone_removals, ["usb/b.txt", "usb/c/d.txt"]);
        assert!(plan.actions.is_empty() && !plan.starts_over);
    }
}

#[test]
fn an_empty_pc_folder_at_the_first_pass_may_be_a_disk_that_is_not_mounted() {
    let dir = tempfile::tempdir().unwrap();
    for file in ["a.txt", "usb/b.txt", "usb/c/d.txt", "docs/e.txt", "docs/f.txt"] {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, file).unwrap();
    }
    let phone = read_pc_entries(dir.path());
    assert!(phone.empty_folders.is_empty());
    let (phone, base) = (phone.files.clone(), synced(&phone.files));
    let plan = |moved: Option<&[String]>| {
        let pc = read_pc_entries(dir.path());
        plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, base.clone(), moved, "MYPC")
    };
    std::fs::remove_dir_all(dir.path().join("usb")).unwrap();
    std::fs::remove_file(dir.path().join("docs/f.txt")).unwrap();
    // The folder is gone, so it was deleted.
    for moved in [None, Some([].as_slice())] {
        let plan = plan(moved);
        assert_eq!(plan.phone_removals, ["docs/f.txt", "usb/b.txt", "usb/c/d.txt"]);
        assert!(plan.actions.is_empty() && !plan.starts_over);
    }
    // The empty folder a disk is mounted on is still there.
    std::fs::create_dir(dir.path().join("usb")).unwrap();
    assert_eq!(read_pc_entries(dir.path()).empty_folders, ["usb"]);
    let first = plan(None);
    assert_eq!(first.phone_removals, ["docs/f.txt"], "deleted from a folder that has others");
    assert_eq!(first.actions, [pull("usb/b.txt"), pull("usb/c/d.txt")]);
    assert!(first.starts_over && first.baseline["usb/b.txt"] == UNKNOWN);
    // The next pass doesn't take the ones that didn't come back yet for deleted either.
    let pc = read_pc_entries(dir.path());
    let next = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, first.baseline, Some(&[]), "MYPC");
    assert_eq!(next.phone_removals, ["docs/f.txt"]);
    // Emptied while the app was running.
    assert_eq!(plan(Some(&[])).phone_removals, ["docs/f.txt", "usb/b.txt", "usb/c/d.txt"]);
}

#[test]
fn a_pc_folder_on_a_disk_that_is_not_mounted_is_not_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("disk/Photos");
    assert!(make_pc_folder(&folder, true).is_err());
    assert!(!dir.path().join("disk").exists());
    // A new rule makes it all.
    make_pc_folder(&folder, false).unwrap();
    assert!(folder.is_dir());
    make_pc_folder(&folder, true).unwrap();
    // Only the folder itself was deleted.
    std::fs::remove_dir(&folder).unwrap();
    make_pc_folder(&folder, true).unwrap();
    assert!(folder.is_dir());
}

#[test]
fn a_phone_folder_that_could_not_be_listed_is_left_alone_on_both_sides() {
    let pc = [entry("a.txt", 1, 1_000), entry("gone from phone.txt", 2, 2_000), entry("sub/x.txt", 3, 3_000)];
    let mut base = synced(&pc);
    // Deleted on the PC. Whether the phone still has it isn't known.
    base.insert("sub/deleted.txt".into(), (4, 4_000));
    for mode in [MODE_TWO_WAY, MODE_PHONE_TO_PC] {
        let mut phone = listing(&[entry("a.txt", 1, 1_000), entry("new.txt", 5, 5_000)]);
        phone.got_no_answer("sub", "the operation timed out");
        let plan = plan_pass(&rule(mode), phone, listing(&pc), base.clone(), Some(&[]), "MYPC");
        assert_eq!(plan.actions, [pull("new.txt")], "{mode}");
        // The one that is known to be gone waits too, and isn't copied back.
        assert_eq!((plan.removals, plan.phone_removals), (vec![], vec![]), "{mode}");
        assert_eq!(plan.baseline, base, "{mode}");
    }
    let mut phone = listing(&pc[..2]);
    phone.got_no_answer("sub", "the operation timed out");
    let plan = plan_pass(&rule(MODE_PC_TO_PHONE), phone, listing(&pc), base.clone(), Some(&[]), "MYPC");
    assert!(plan.actions.is_empty(), "the phone's sub/x.txt could be newer");
    assert_eq!(plan.baseline, base);
}

#[test]
fn a_deletion_waits_even_when_all_that_is_left_could_not_be_compared() {
    let base = synced(&[entry("deleted.txt", 1, 1_000), entry("sub/x.txt", 3, 3_000)]);
    for moved in [None, Some([].as_slice())] {
        let mut phone = listing(&[entry("deleted.txt", 1, 1_000)]);
        phone.got_no_answer("sub", "the operation timed out");
        let pc = listing(&[entry("sub/x.txt", 3, 3_000)]);
        let plan = plan_pass(&rule(MODE_TWO_WAY), phone, pc, base.clone(), moved, "MYPC");
        assert!(plan.actions.is_empty(), "it isn't copied back either");
        assert!(plan.removals.is_empty() && plan.phone_removals.is_empty());
        assert_eq!(plan.baseline, base);
    }
}

/// What the phone lists in `rel_dir`, a file for each of `files`, added to `phone`.
fn list_folder(phone: &mut Listing, rel_dir: &str, files: &[(&str, u64)], incomplete: bool) {
    let named = |&(name, size): &(&str, u64)| StorageEntry {
        name: name.into(),
        size,
        modified: 1_000,
        is_dir: false,
    };
    let listing = StorageListing { entries: files.iter().map(named).collect(), incomplete };
    assert!(add_phone_entries(phone, rel_dir, listing).is_empty());
    phone.sort();
}

#[test]
fn what_an_incomplete_phone_folder_leaves_out_is_not_gone() {
    let pc = [
        entry("deleted on phone.txt", 1, 1_000),
        entry("sub/changed.txt", 1, 1_000),
        entry("sub/deep/unlisted.txt", 1, 1_000),
        entry("sub/unlisted.txt", 1, 1_000),
        entry("synced.txt", 1, 1_000),
    ];
    let mut base = synced(&pc);
    for deleted in ["deleted on pc.txt", "sub/deleted on pc.txt", "sub/unlisted too.txt"] {
        base.insert(deleted.into(), (1, 1_000));
    }
    let mut phone = Listing::default();
    list_folder(&mut phone, "", &[("synced.txt", 1), ("deleted on pc.txt", 1)], false);
    let listed = [("changed.txt", 2), ("deleted on pc.txt", 1), ("new.txt", 1)];
    list_folder(&mut phone, "sub", &listed, true);
    list_folder(&mut phone, "sub/deep", &[], false);
    assert_eq!(phone.unread, ["sub"]);
    assert!(!phone.out_of_reach);

    let plan = plan_pass(&rule(MODE_TWO_WAY), phone, listing(&pc), base.clone(), Some(&[]), "MYPC");
    // What was listed there is certain, and nothing is sent over what wasn't.
    assert_eq!(plan.actions, [pull("sub/changed.txt"), pull("sub/new.txt")]);
    assert_eq!(plan.phone_removals, ["deleted on pc.txt", "sub/deleted on pc.txt"]);
    assert_eq!(plan.removals, ["deleted on phone.txt"], "the rest goes on as ever");
    for unlisted in ["sub/deep/unlisted.txt", "sub/unlisted.txt", "sub/unlisted too.txt"] {
        assert_eq!(plan.baseline.get(unlisted), Some(&(1, 1_000)), "{unlisted}");
    }
}

#[test]
fn an_incomplete_synced_folder_on_the_phone_removes_only_what_it_lists() {
    let pc = [entry("a.txt", 1, 1_000), entry("sub/b.txt", 1, 1_000), entry("unlisted.txt", 1, 1_000)];
    let mut base = synced(&pc);
    base.insert("deleted on pc.txt".into(), (1, 1_000));
    for (mode, removed) in [(MODE_TWO_WAY, vec!["deleted on pc.txt"]), (MODE_PHONE_TO_PC, vec![])] {
        let mut phone = Listing::default();
        list_folder(&mut phone, "", &[("a.txt", 1), ("deleted on pc.txt", 1), ("new.txt", 1)], true);
        assert_eq!(phone.unread, [""]);
        let plan = plan_pass(&rule(mode), phone, listing(&pc), base.clone(), Some(&[]), "MYPC");
        assert!(plan.removals.is_empty(), "{mode}");
        assert_eq!(plan.phone_removals, removed, "{mode}");
        assert!(plan.actions.contains(&pull("new.txt")), "{mode}");
        assert!(!plan.actions.iter().any(|a| matches!(a, SyncAction::PushToPhone { .. })), "{mode}");
        assert!(base.keys().all(|rel| plan.baseline.contains_key(rel)), "{mode}");
    }
    // It listed nothing at all.
    let mut phone = Listing::default();
    list_folder(&mut phone, "", &[], true);
    let plan = plan_pass(&rule(MODE_TWO_WAY), phone, listing(&pc), base.clone(), None, "MYPC");
    assert!(plan.actions.is_empty() && plan.removals.is_empty() && plan.phone_removals.is_empty());
    assert_eq!(plan.baseline, base);
}

#[test]
fn a_change_of_disk_never_costs_a_version_of_a_file() {
    let base = synced(&[entry("a.txt", 5, 10_000)]);
    let moved = [String::new()];
    let plan = |phone: &[SyncEntry], pc: &[SyncEntry]| {
        plan_pass(&rule(MODE_TWO_WAY), listing(phone), listing(pc), base.clone(), Some(&moved), "MYPC")
    };
    // Edited on both sides without a change of size, or something else under the same name.
    for (phone, pc) in [(50_000, 40_000), (40_000, 50_000), (10_000, 1_000), (10_000, 50_000)] {
        let plan = plan(&[entry("a.txt", 5, phone)], &[entry("a.txt", 5, pc)]);
        assert!(matches!(plan.actions[..], [SyncAction::ConflictRenamePcAndPull { .. }]), "{phone} {pc}");
    }
    // What's on the PC is what was synced, so it's a change on the phone like any other.
    let same = [entry("a.txt", 5, 10_000), entry("b.txt", 1, 1_000)];
    assert_eq!(plan(&[entry("a.txt", 5, 50_000)], &same[..1]).actions, [pull("a.txt")]);
    assert_eq!(plan(&same[1..], &same).removals, ["a.txt"]);
}

#[test]
fn a_conflict_that_was_left_alone_is_found_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, b"the PC's edit").unwrap();
    let phone = [entry("a.txt", 3, 3_000)];
    let base = synced(&[entry("a.txt", 1, 1_000)]);
    for newer in ["the PC's newer edit", "and one more"] {
        let pc = read_pc_entries(dir.path());
        let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, base.clone(), Some(&[]), "MYPC");
        let [SyncAction::ConflictRenamePcAndPull { rel_path, conflict_rel_path }] = &plan.actions[..] else {
            panic!("{:?}", plan.actions);
        };
        let planned = plan.pc_files.get(rel_path).copied();
        assert!(planned.is_some());
        // Edited during the pass.
        std::fs::write(&path, newer).unwrap();
        assert!(move_aside(dir.path(), rel_path, planned, conflict_rel_path).is_err());
        assert_eq!(plan.baseline, base);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
    }
}

#[test]
fn a_conflict_never_replaces_the_phones_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), b"the PC's edit").unwrap();
    let phone = [entry("a.txt", 5, 5_000)];
    let unknown = Baseline::from([("a.txt".to_owned(), UNKNOWN)]);
    // Whether or not it's known what was synced last.
    for base in [synced(&[entry("a.txt", 1, 1_000)]), Baseline::new(), unknown] {
        let pc = read_pc_entries(dir.path());
        let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, base, Some(&[]), "MYPC");
        assert!(matches!(plan.actions[..], [SyncAction::ConflictRenamePcAndPull { .. }]));
    }
    // The copy the PC keeps isn't sent either.
    let planned = pc_file_now(&dir.path().join("a.txt")).unwrap();
    for copy in ["a (conflict-20260420-MYPC).txt", "a (conflict-20260420-MYPC) 2.txt"] {
        std::fs::write(dir.path().join(copy), b"an earlier edit").unwrap();
    }
    move_aside(dir.path(), "a.txt", planned, "a (conflict-20260420-MYPC).txt").unwrap();
    std::fs::write(dir.path().join("b.txt"), b"b").unwrap();
    let pc = read_pc_entries(dir.path());
    let plan = plan_pass(&rule(MODE_TWO_WAY), listing(&phone), pc, Baseline::new(), Some(&[]), "MYPC");
    assert_eq!(plan.actions, [pull("a.txt"), SyncAction::PushToPhone { rel_path: "b.txt".into() }]);
}

#[test]
fn a_file_on_the_phone_is_replaced_only_as_it_was_planned() {
    use g7link_core::Error;

    let planned = Some((5, 5_000));
    assert!(is_as_planned(Ok((5, 5_000)), planned));
    assert!(!is_as_planned(Ok((5, 5_001)), planned), "edited, and as long as before");
    assert!(!is_as_planned(Ok((6, 5_000)), planned), "edited");
    assert!(!is_as_planned(Err(Error::NotFound), planned), "deleted");
    assert!(!is_as_planned(Ok((5, 5_000)), None), "made meanwhile");
    assert!(is_as_planned(Err(Error::NotFound), None));
    assert!(!is_as_planned(Err(Error::Timeout), None));
    assert!(!is_as_planned(Err(Error::Timeout), planned));
}
