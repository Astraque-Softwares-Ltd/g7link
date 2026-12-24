// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn storage_paths_and_messages_validate_and_round_trip() {
    assert!(is_valid_storage_dir_path(""));
    assert!(!is_valid_storage_path(""));
    for good in ["DCIM", "DCIM/Camera/IMG_001.jpg", "Download/Report (2026) ✓.pdf", ".hidden/file.txt"] {
        assert!(is_valid_storage_path(good), "{good}");
        assert!(is_valid_storage_dir_path(good), "{good}");
    }
    for bad in [
        "/",
        "/DCIM",
        "DCIM/",
        "DCIM//Camera",
        ".",
        "..",
        "../etc/passwd",
        "DCIM/../secret",
        "DCIM/.",
        "DCIM\\Camera",
        "bad\0name",
        "bad\nname",
    ] {
        assert!(!is_valid_storage_path(bad), "{bad}");
        assert!(!is_valid_storage_dir_path(bad), "{bad}");
    }
    let deep = vec!["a"; storage::MAX_SEGMENTS + 1].join("/");
    assert!(!is_valid_storage_path(&deep));
    let long_seg = "x".repeat(storage::MAX_NAME_BYTES + 1);
    assert!(!is_valid_storage_path(&long_seg));

    let entry =
        StorageEntry { name: "photo.jpg".into(), size: 123_456, modified: 1_750_000_000_000, is_dir: false };
    assert!(entry.is_valid());
    assert!(!format!("{entry:?}").contains("photo.jpg"));
    let dir_entry =
        StorageEntry { name: "DCIM".into(), size: 999, modified: -5, is_dir: true }.sanitized().unwrap();
    assert_eq!(dir_entry.size, 0);
    assert_eq!(dir_entry.modified, 0);

    // As it was before `incomplete`.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct EntriesBefore {
        entries: Vec<StorageEntry>,
    }
    for incomplete in [false, true] {
        let entries = StorageEntries {
            entries: vec![entry.clone(), dir_entry.clone()],
            incomplete,
            ..Default::default()
        };
        let sent = Envelope::new(types::OK, &entries).unwrap().to_cbor();
        let env = Envelope::from_cbor(&sent).unwrap();
        assert_eq!(env.body::<StorageEntries>().unwrap(), entries);
        let before: EntriesBefore = env.body().unwrap();
        assert_eq!(before.entries, entries.entries);
        // A whole listing is sent, and understood, just as it was.
        let sent_before = Envelope::new(types::OK, &before).unwrap().to_cbor();
        assert_eq!(sent == sent_before, !incomplete);
        let back: StorageEntries = Envelope::from_cbor(&sent_before).unwrap().body().unwrap();
        assert!(!back.incomplete);
    }

    let read = StorageRead { path: "DCIM/photo.jpg".into(), offset: 4096, length: Some(65536) };
    assert!(read.is_valid());
    assert!(!format!("{read:?}").contains("photo.jpg"));
    let env = Envelope::new(types::STORAGE_READ, &read).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<StorageRead>().unwrap(), read);

    let write = StorageWriteOffer {
        id: "up-1".into(),
        path: "Download/notes.txt".into(),
        size: 512,
        modified: Some(1_750_000_000_000),
        blake3: None,
        expect: None,
    };
    assert!(write.is_valid());
    assert!(!format!("{write:?}").contains("notes.txt"));
    let env = Envelope::new(types::STORAGE_WRITE, &write).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<StorageWriteOffer>().unwrap(), write);

    let rename = StorageRename { from: "a.txt".into(), to: "b.txt".into() };
    assert!(rename.is_valid());
    assert!(!StorageRename { from: "a.txt".into(), to: "a.txt".into() }.is_valid());
}
