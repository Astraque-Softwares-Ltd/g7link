// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether anything changed in a rule's PC folders since they were last looked at
//! (inotify). Nothing waits for it: the kernel holds the answer until the next tick
//! asks, so it takes no thread and no wake-up of its own.

#![allow(unsafe_code)]

use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{ErrorKind, Read},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
    sync::Arc,
};

use super::listing::MAX_SUBFOLDER_DEPTH;

/// Most folders watched for one rule.
const PC_WATCH_LIMIT: usize = 256;

/// Everything that can change a file's name, size or date. One event per folder is
/// enough, and keeps a busy folder from filling the queue: the next pass watches it again.
const EVENTS: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_CLOSE_WRITE
    | libc::IN_MODIFY
    | libc::IN_ATTRIB
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF
    | libc::IN_ONLYDIR
    | libc::IN_ONESHOT;

/// File systems that only this PC writes to, so that every change is an event. On a
/// network drive or a phone's storage only the ones made here are. Any file system
/// not listed is taken for one of those.
const LOCAL_FILE_SYSTEMS: [u32; 11] = [
    0xEF53,      // ext2, ext3 and ext4
    0x9123_683E, // Btrfs
    0x5846_5342, // XFS
    0xF2F5_2010, // F2FS
    0x2FC1_2FC1, // ZFS
    0xCA45_1A4E, // bcachefs
    0x0102_1994, // tmpfs
    0x794C_7630, // overlayfs
    0x4D44,      // FAT
    0x2011_BAB0, // exFAT
    0x7366_746E, // NTFS
];

#[derive(Debug)]
pub struct PcWatch {
    /// `None` when the system wouldn't give one, which counts as nothing being watched.
    inotify: Option<Arc<File>>,
}

impl PcWatch {
    pub fn open() -> Self {
        // SAFETY: `inotify_init1` takes only flags.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "can't watch synced folders");
            return Self { inotify: None };
        }
        // SAFETY: `fd` is a new descriptor that nothing else owns.
        let inotify = unsafe { OwnedFd::from_raw_fd(fd) };
        Self { inotify: Some(Arc::new(File::from(inotify))) }
    }

    /// Watches `root` and the folders in it that a pass reads, until something changes
    /// in them. Whether every change in all of them will be noticed.
    pub async fn cover(&self, root: &Path) -> bool {
        let Some(inotify) = self.inotify.clone() else { return false };
        let root = root.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut left = PC_WATCH_LIMIT;
            watch_folder(&inotify, &root, 0, &mut left)
        })
        .await
        .unwrap_or(false)
    }

    /// Whether something changed since this was last asked.
    pub fn take_changed(&self) -> bool {
        let Some(inotify) = &self.inotify else { return false };
        let mut inotify: &File = inotify;
        let mut buf = [0u8; 4096];
        let mut changed = false;
        loop {
            match inotify.read(&mut buf) {
                Ok(0) => return changed,
                Ok(_) => changed = true,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return changed,
                Err(error) => {
                    tracing::warn!(%error, "can't tell whether a synced folder changed");
                    return true;
                }
            }
        }
    }
}

/// Each folder is watched before it's read, so one made in it meanwhile is an event.
fn watch_folder(inotify: &File, dir: &Path, depth: usize, left: &mut usize) -> bool {
    if *left == 0 || !add_watch(inotify, dir) {
        return false;
    }
    *left -= 1;
    if depth == MAX_SUBFOLDER_DEPTH {
        return true;
    }
    let Ok(items) = std::fs::read_dir(dir) else { return false };
    items.flatten().all(|item| {
        let hidden = item.file_name().as_encoded_bytes().starts_with(b".");
        let is_dir = item.file_type().is_ok_and(|kind| kind.is_dir());
        hidden || !is_dir || watch_folder(inotify, &item.path(), depth + 1, left)
    })
}

fn add_watch(inotify: &File, dir: &Path) -> bool {
    let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else { return false };
    if !is_local(&path) {
        return false;
    }
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    unsafe { libc::inotify_add_watch(inotify.as_raw_fd(), path.as_ptr(), EVENTS) >= 0 }
}

fn is_local(path: &CStr) -> bool {
    // SAFETY: `statfs` is made of plain numbers, for which all zeroes is a valid value.
    let mut found: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is NUL-terminated and `found` is writable; both outlive the call.
    let asked = unsafe { libc::statfs(path.as_ptr(), &mut found) };
    asked == 0 && LOCAL_FILE_SYSTEMS.contains(&(found.f_type as u32))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[tokio::test]
    async fn each_kind_of_change_is_noticed_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let nested = root.join("2026").join("trip");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("a.txt"), b"a").unwrap();
        let watch = PcWatch::open();

        let changes: [(&str, &dyn Fn()); 6] = [
            ("a new file", &|| fs::write(root.join("b.txt"), b"b").unwrap()),
            ("a new file further down", &|| fs::write(nested.join("c.txt"), b"c").unwrap()),
            ("an edit", &|| fs::write(root.join("a.txt"), b"longer").unwrap()),
            ("a new name", &|| fs::rename(root.join("b.txt"), root.join("d.txt")).unwrap()),
            ("a removal", &|| fs::remove_file(nested.join("c.txt")).unwrap()),
            ("a new folder", &|| fs::create_dir(root.join("2027")).unwrap()),
        ];
        for (what, change) in changes {
            assert!(watch.cover(root).await);
            assert!(!watch.take_changed(), "before {what}");
            change();
            assert!(watch.take_changed(), "{what}");
            assert!(!watch.take_changed(), "{what}, asked again");
        }
    }

    #[tokio::test]
    async fn a_file_still_being_written_and_a_new_date_count() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let watch = PcWatch::open();
        let mut file = File::create(dir.path().join("log.txt")).unwrap();
        assert!(watch.cover(dir.path()).await);
        file.write_all(b"line").unwrap();
        assert!(watch.take_changed(), "written and still open");

        assert!(watch.cover(dir.path()).await);
        file.set_modified(std::time::UNIX_EPOCH).unwrap();
        assert!(watch.take_changed(), "only its date");
    }

    #[tokio::test]
    async fn reading_the_folders_is_not_a_change() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("a.txt"), b"a").unwrap();
        let watch = PcWatch::open();
        assert!(watch.cover(dir.path()).await);
        assert_eq!(super::super::read_pc_entries(dir.path()).files.len(), 1);
        assert_eq!(fs::read(dir.path().join("sub").join("a.txt")).unwrap(), b"a");
        assert!(watch.cover(dir.path()).await);
        assert!(!watch.take_changed());
    }

    #[tokio::test]
    async fn a_folder_that_cannot_all_be_watched_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let watch = PcWatch::open();
        assert!(!watch.cover(&dir.path().join("missing")).await);
        // Changes there aren't all events, as on a network drive.
        assert!(!watch.cover(Path::new("/proc/self/task")).await);
        for i in 0..PC_WATCH_LIMIT {
            fs::create_dir(dir.path().join(i.to_string())).unwrap();
        }
        // One too many, with the folder itself.
        assert!(!watch.cover(dir.path()).await);
        fs::remove_dir(dir.path().join("0")).unwrap();
        assert!(watch.cover(dir.path()).await);
    }

    #[tokio::test]
    async fn a_folder_that_cannot_be_read_is_not_watched() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let locked_out = fs::read_dir(&locked).is_err();
        let watched = PcWatch::open().cover(dir.path()).await;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        // Root reads it all the same.
        assert_eq!(watched, !locked_out);
    }

    #[tokio::test]
    async fn folders_a_pass_does_not_read_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let hidden = dir.path().join(".thumbnails");
        let read = dir.path().join("1").join("2").join("3");
        let too_deep = read.join("4");
        fs::create_dir(&hidden).unwrap();
        fs::create_dir_all(&too_deep).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        let watch = PcWatch::open();
        assert!(watch.cover(dir.path()).await);
        for folder in [hidden.as_path(), too_deep.as_path(), outside.path()] {
            fs::write(folder.join("a.txt"), b"a").unwrap();
        }
        assert!(!watch.take_changed());
        fs::write(read.join("a.txt"), b"a").unwrap();
        assert!(watch.take_changed());
    }
}
