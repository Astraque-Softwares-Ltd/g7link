// SPDX-License-Identifier: MPL-2.0
//! What a PC expects at a path in a phone's storage when it writes or deletes
//! there (`expect`, `docs/protocol/storage.md` §3.6), so an edit made on the
//! phone meanwhile isn't lost.

use serde::{Deserialize, Serialize};

use super::StorageEntry;

/// The `expect` of a `storage.write` or `storage.delete`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageExpect {
    /// The file there. Absent: nothing is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<StorageStamp>,
}

/// What tells one state of a file from another, as `storage.list` gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStamp {
    pub size: u64,
    /// Unix milliseconds; 0 when the phone doesn't know the time.
    pub modified: i64,
}

impl StorageExpect {
    /// Nothing is there.
    pub const NOTHING: Self = Self { file: None };

    /// The file whose [`StorageEntry`] has this `size` and `modified`.
    pub fn file(size: u64, modified: i64) -> Self {
        Self { file: Some(StorageStamp { size, modified: modified.max(0) }) }
    }

    pub fn is_valid(&self) -> bool {
        self.file.is_none_or(|file| file.modified >= 0)
    }

    /// Whether `found`, what `storage.list` gives for the path now, is what's
    /// expected. A folder never is.
    pub fn matches(&self, found: Option<&StorageEntry>) -> bool {
        match (self.file, found) {
            (None, None) => true,
            (Some(file), Some(found)) => {
                !found.is_dir && found.size == file.size && found.modified.max(0) == file.modified
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Envelope,
        messages::{StorageDelete, StorageWriteOffer, types},
    };

    fn entry(size: u64, modified: i64, is_dir: bool) -> StorageEntry {
        StorageEntry { name: "notes.txt".into(), size, modified, is_dir }
    }

    #[test]
    fn only_the_file_as_it_was_listed_matches() {
        let expect = StorageExpect::file(5, 1_000);
        assert!(expect.matches(Some(&entry(5, 1_000, false))));
        for (what, found) in [
            ("another size", Some(entry(6, 1_000, false))),
            ("another time", Some(entry(5, 1_001, false))),
            ("no known time", Some(entry(5, 0, false))),
            ("a folder", Some(entry(5, 1_000, true))),
            ("nothing", None),
        ] {
            assert!(!expect.matches(found.as_ref()), "{what}");
        }
        assert!(StorageExpect::NOTHING.matches(None));
        assert!(!StorageExpect::NOTHING.matches(Some(&entry(0, 0, false))));

        // Listed without a time, it matches only while it still has none.
        let timeless = StorageExpect::file(5, 0);
        assert!(timeless.matches(Some(&entry(5, 0, false))));
        assert!(!timeless.matches(Some(&entry(5, 1_000, false))));
        // A time before 1970 is listed as 0.
        assert_eq!(StorageExpect::file(5, -7), timeless);
        assert!(timeless.matches(Some(&entry(5, -7, false))));
    }

    #[test]
    fn older_devices_neither_send_nor_mind_it() {
        // As they were before `expect`.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        struct OfferBefore {
            id: String,
            path: String,
            size: u64,
        }
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        struct DeleteBefore {
            path: String,
            confirmed: bool,
        }
        let offer = OfferBefore { id: "up-1".into(), path: "a.txt".into(), size: 5 };
        let delete = DeleteBefore { path: "a.txt".into(), confirmed: true };

        for expect in [None, Some(StorageExpect::NOTHING), Some(StorageExpect::file(5, 1_000))] {
            let new = StorageWriteOffer {
                id: "up-1".into(),
                path: "a.txt".into(),
                size: 5,
                modified: None,
                blake3: None,
                expect,
            };
            assert!(new.is_valid());
            let sent = Envelope::new(types::STORAGE_WRITE, &new).unwrap().to_cbor();
            let env = Envelope::from_cbor(&sent).unwrap();
            assert_eq!(env.body::<StorageWriteOffer>().unwrap(), new);
            assert_eq!(env.body::<OfferBefore>().unwrap(), offer);
            let sent_before = Envelope::new(types::STORAGE_WRITE, &offer).unwrap().to_cbor();
            assert_eq!(sent == sent_before, expect.is_none());

            let new = StorageDelete { path: "a.txt".into(), confirmed: true, expect };
            assert!(new.is_valid());
            let sent = Envelope::new(types::STORAGE_DELETE, &new).unwrap().to_cbor();
            let env = Envelope::from_cbor(&sent).unwrap();
            assert_eq!(env.body::<StorageDelete>().unwrap(), new);
            assert_eq!(env.body::<DeleteBefore>().unwrap(), delete);
            let sent_before = Envelope::new(types::STORAGE_DELETE, &delete).unwrap().to_cbor();
            assert_eq!(sent == sent_before, expect.is_none());
        }

        let odd = StorageExpect { file: Some(StorageStamp { size: 5, modified: -1 }) };
        assert!(!StorageDelete { path: "a.txt".into(), confirmed: true, expect: Some(odd) }.is_valid());
    }
}
