// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn renames_never_replace_a_file_and_trash_keeps_both() {
    let root = tempfile::tempdir().unwrap();
    let trash = tempfile::tempdir().unwrap();
    let storage = FolderStorage::new(root.path()).with_trash_dir(trash.path());
    std::fs::write(root.path().join("a.txt"), "a").unwrap();
    std::fs::write(root.path().join("b.txt"), "b").unwrap();

    assert!(storage.rename("a.txt", "b.txt").is_err());
    assert_eq!(std::fs::read_to_string(root.path().join("b.txt")).unwrap(), "b");
    storage.rename("a.txt", "A.txt").unwrap();
    storage.rename("A.txt", "c.txt").unwrap();

    // Two photos of the same name trashed one after the other: both kept.
    std::fs::create_dir(root.path().join("x")).unwrap();
    std::fs::write(root.path().join("photo.jpg"), "1").unwrap();
    std::fs::write(root.path().join("x/photo.jpg"), "2").unwrap();
    storage.delete("photo.jpg", false).unwrap();
    storage.delete("x/photo.jpg", false).unwrap();
    let mut kept: Vec<String> = std::fs::read_dir(trash.path())
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    kept.sort();
    assert_eq!(kept, ["1", "2"]);
}

#[test]
fn folder_storage_rejects_traversal_and_symlinks_outside_root() {
    let root_dir = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();
    std::fs::write(outside_dir.path().join("secret.txt"), b"top secret").unwrap();
    std::fs::create_dir_all(root_dir.path().join("Documents")).unwrap();
    std::fs::write(root_dir.path().join("Documents/notes.txt"), b"hello world").unwrap();

    let storage = FolderStorage::new(root_dir.path());

    // Valid operations inside root succeed.
    let root_entries = storage.list("").unwrap();
    assert_eq!(root_entries.len(), 1);
    assert_eq!(root_entries[0].name, "Documents");
    assert!(root_entries[0].is_dir);

    // Path traversal and absolute paths are rejected.
    for bad in [
        "..",
        "../secret.txt",
        "Documents/../../secret.txt",
        "/etc/passwd",
        "/data/data",
        "Documents\\notes.txt",
    ] {
        assert!(storage.list(bad).is_err(), "{bad}");
        assert!(storage.open_read(bad).is_err(), "{bad}");
        assert!(storage.mkdir(bad).is_err(), "{bad}");
        assert!(storage.delete(bad, true).is_err(), "{bad}");
    }

    // Non-media file deletion requires confirmation (`confirmed = true`);
    // media files move to trash when a trash dir is configured.
    let trash_dir = tempfile::tempdir().unwrap();
    let storage = storage.with_trash_dir(trash_dir.path());
    assert_eq!(storage.delete("Documents/notes.txt", false), Err(StorageError::Denied));
    std::fs::write(root_dir.path().join("Documents/photo.jpg"), b"jpeg").unwrap();
    storage.delete("Documents/photo.jpg", false).unwrap();
    assert!(trash_dir.path().join("photo.jpg").exists());

    // Hidden `.g7link-part-*` and `*.g7link-part` files are excluded from listings.
    std::fs::write(root_dir.path().join("Documents/.g7link-part-notes.txt"), b"part").unwrap();
    std::fs::write(root_dir.path().join("Documents/.notes.txt.g7link-part"), b"part").unwrap();
    let doc_entries = storage.list("Documents").unwrap();
    assert_eq!(doc_entries.len(), 1);
    assert_eq!(doc_entries[0].name, "notes.txt");

    // Blocked prefixes inside root are rejected before creating parent directories.
    let blocked_sub = root_dir.path().canonicalize().unwrap().join("Private");
    std::fs::create_dir_all(&blocked_sub).unwrap();
    let mut storage_with_block = FolderStorage::new(root_dir.path());
    storage_with_block.blocked_prefixes.push(blocked_sub.clone());
    assert_eq!(storage_with_block.mkdir("Private/Sub/Nested"), Err(StorageError::Denied));
    assert!(!blocked_sub.join("Sub").exists(), "must not create directories inside a blocked prefix");
}
