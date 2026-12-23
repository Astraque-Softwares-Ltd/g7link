// SPDX-License-Identifier: MPL-2.0

use super::{serve::listed, *};

#[test]
fn folders_come_first_then_names_whatever_their_case() {
    let entry = |name: &str, is_dir| StorageEntry { name: name.into(), size: 1, modified: 0, is_dir };
    let names = |offset| {
        let all = vec![
            entry("b.txt", false),
            entry("Zoo", true),
            entry("A.txt", false),
            entry("art", true),
            entry("a.txt", false),
        ];
        listed(all, offset).into_iter().map(|e| e.name).collect::<Vec<_>>()
    };
    assert_eq!(names(0), ["art", "Zoo", "A.txt", "a.txt", "b.txt"]);
    assert_eq!(names(3), ["a.txt", "b.txt"]);
    assert!(names(9).is_empty());
}

/// A phone whose folder `Documents` holds `notes.txt`, and which lets
/// everything be written and deleted.
struct OneFile {
    incomplete: bool,
}

impl Platform for OneFile {
    fn storage_listing(&self, path: &str) -> std::result::Result<StorageListing, StorageError> {
        if path != "Documents" {
            return Err(StorageError::NotFound);
        }
        let notes = StorageEntry { name: "notes.txt".into(), size: 5, modified: 1_000, is_dir: false };
        Ok(StorageListing { entries: vec![notes], incomplete: self.incomplete })
    }
    fn storage_write(
        &self,
        _path: &str,
        _staged: &std::path::Path,
        _modified: Option<i64>,
    ) -> std::result::Result<StorageWriteDone, StorageError> {
        Ok(StorageWriteDone { size: 7, modified: 2_000 })
    }
    fn storage_delete(&self, _path: &str, _confirmed: bool) -> std::result::Result<(), StorageError> {
        Ok(())
    }
}

#[test]
fn only_what_is_expected_is_written_over_or_deleted() {
    let as_listed = StorageExpect::file(5, 1_000);
    let write = |phone: &OneFile, path: &str, expect| {
        phone.storage_write_expecting(path, std::path::Path::new("staged"), None, expect).map(|_| ())
    };
    let phone = OneFile { incomplete: false };
    let notes = "Documents/notes.txt";
    assert_eq!(write(&phone, notes, as_listed), Ok(()));
    assert_eq!(phone.storage_delete_expecting(notes, true, as_listed), Ok(()));
    for expect in [StorageExpect::file(6, 1_000), StorageExpect::file(5, 0), StorageExpect::NOTHING] {
        assert_eq!(write(&phone, notes, expect), Err(StorageError::Conflict));
        assert_eq!(phone.storage_delete_expecting(notes, true, expect), Err(StorageError::Conflict));
    }

    // Nothing there, nor sometimes the folder it would be in.
    for path in ["Documents/new.txt", "New/new.txt"] {
        assert_eq!(write(&phone, path, StorageExpect::NOTHING), Ok(()));
        assert_eq!(write(&phone, path, as_listed), Err(StorageError::Conflict));
        assert_eq!(phone.storage_delete_expecting(path, true, as_listed), Err(StorageError::NotFound));
    }

    // It may be what couldn't be read.
    let phone = OneFile { incomplete: true };
    assert_eq!(write(&phone, notes, as_listed), Ok(()));
    assert!(matches!(
        write(&phone, "Documents/new.txt", StorageExpect::NOTHING),
        Err(StorageError::Failed(_))
    ));
}
