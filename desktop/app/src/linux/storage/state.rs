// SPDX-License-Identifier: GPL-3.0-or-later
//! What a mount knows of the phone's files: its inodes, the folders it has listed, and
//! the files open for writing.

use std::{
    collections::HashMap,
    fs,
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use g7link_core::{DeviceId, StorageEntry};

use super::protocol::{FUSE_ROOT_ID, FuseAttr, FuseAttrOut, FuseEntryOut};

#[derive(Debug, Clone)]
pub(super) struct InodeMeta {
    pub(super) is_dir: bool,
    pub(super) size: u64,
    pub(super) modified_ms: i64,
}

/// A file being written through the mount, kept on disk until it's uploaded:
/// a phone holds videos larger than this PC's memory.
#[derive(Debug)]
pub(super) struct Spool {
    file: fs::File,
    pub(super) path: PathBuf,
    pub(super) len: u64,
}

impl Spool {
    pub(super) fn create(dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let seq = STAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("upload-{}-{seq}.tmp", std::process::id()));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        Ok(Self { file, path, len: 0 })
    }

    pub(super) fn write_at(&mut self, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
        self.file.write_all_at(bytes, offset)?;
        self.len = self.len.max(offset.saturating_add(bytes.len() as u64));
        Ok(())
    }

    /// Up to `want` bytes at `offset`; fewer at the end of the file.
    pub(super) fn read_at(&self, offset: u64, want: usize) -> std::io::Result<Vec<u8>> {
        let want = (want as u64).min(self.len.saturating_sub(offset)) as usize;
        let mut out = vec![0; want];
        self.file.read_exact_at(&mut out, offset)?;
        Ok(out)
    }

    pub(super) fn set_len(&mut self, len: u64) -> std::io::Result<()> {
        self.file.set_len(len)?;
        self.len = len;
        Ok(())
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug)]
pub(super) struct OpenFileHandle {
    pub(super) nodeid: u64,
    pub(super) rel_path: String,
    pub(super) dirty: bool,
    /// The file's contents once it has been truncated or written to.
    pub(super) spool: Option<Spool>,
    pub(super) read_cache_offset: u64,
    pub(super) read_cache_data: Vec<u8>,
}

pub(super) struct FuseState {
    pub(super) device: DeviceId,
    uid: u32,
    gid: u32,
    next_ino: u64,
    pub(super) next_fh: u64,
    pub(super) ino_to_path: HashMap<u64, String>,
    pub(super) path_to_ino: HashMap<String, u64>,
    pub(super) meta_by_ino: HashMap<u64, InodeMeta>,
    pub(super) dir_cache: HashMap<String, (Instant, Vec<StorageEntry>)>,
    /// Counts what made `dir_cache` old: a list asked for before isn't kept.
    pub(super) changes: u64,
    pub(super) handles: HashMap<u64, OpenFileHandle>,
}

impl FuseState {
    pub(super) fn new(device: DeviceId) -> Self {
        // SAFETY: `geteuid` and `getegid` are always safe.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let mut ino_to_path = HashMap::new();
        let mut path_to_ino = HashMap::new();
        let mut meta_by_ino = HashMap::new();
        ino_to_path.insert(FUSE_ROOT_ID, String::new());
        path_to_ino.insert(String::new(), FUSE_ROOT_ID);
        meta_by_ino.insert(FUSE_ROOT_ID, InodeMeta { is_dir: true, size: 4096, modified_ms: 0 });
        Self {
            device,
            uid,
            gid,
            next_ino: 2,
            next_fh: 1,
            ino_to_path,
            path_to_ino,
            meta_by_ino,
            dir_cache: HashMap::new(),
            changes: 0,
            handles: HashMap::new(),
        }
    }

    pub(super) fn invalidate_all(&mut self) {
        self.changes += 1;
        self.dir_cache.clear();
    }

    pub(super) fn invalidate_dir(&mut self, dir_rel: &str) {
        self.changes += 1;
        self.dir_cache.remove(dir_rel);
    }

    /// Takes in the phone's list of a folder, asked for when `changes` was `asked_at`.
    pub(super) fn listed(&mut self, dir_rel: &str, asked_at: u64, entries: &[StorageEntry]) {
        for entry in entries {
            let name = entry.name.trim_matches('/');
            if !name.is_empty() && name != "." && name != ".." && !name.contains('/') {
                self.intern_path(
                    &join_rel_path(dir_rel, name),
                    InodeMeta { is_dir: entry.is_dir, size: entry.size, modified_ms: entry.modified },
                );
            }
        }
        if asked_at == self.changes {
            self.dir_cache.insert(dir_rel.to_owned(), (Instant::now(), entries.to_vec()));
        }
    }

    pub(super) fn intern_path(&mut self, rel_path: &str, meta: InodeMeta) -> u64 {
        let ino = if let Some(&existing) = self.path_to_ino.get(rel_path) {
            existing
        } else {
            let id = self.next_ino;
            self.next_ino += 1;
            self.path_to_ino.insert(rel_path.to_owned(), id);
            self.ino_to_path.insert(id, rel_path.to_owned());
            id
        };
        self.meta_by_ino.insert(ino, meta);
        ino
    }

    /// Moves a renamed file or folder, and everything under it, to its new path,
    /// so open files and paths the kernel still holds keep working.
    pub(super) fn rename_path(&mut self, old_rel: &str, new_rel: &str) {
        if let Some(replaced) = self.path_to_ino.remove(new_rel) {
            self.ino_to_path.remove(&replaced);
            self.meta_by_ino.remove(&replaced);
        }
        let moved = |path: &str| {
            let rest = path.strip_prefix(old_rel)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{new_rel}{rest}"))
        };
        let renames: Vec<(String, u64, String)> = self
            .path_to_ino
            .iter()
            .filter_map(|(path, ino)| moved(path).map(|new_path| (path.clone(), *ino, new_path)))
            .collect();
        for (path, ino, new_path) in renames {
            self.path_to_ino.remove(&path);
            self.ino_to_path.insert(ino, new_path.clone());
            self.path_to_ino.insert(new_path, ino);
        }
        for handle in self.handles.values_mut() {
            if let Some(new_path) = moved(&handle.rel_path) {
                handle.rel_path = new_path;
            }
        }
    }

    /// The size of a file with unsaved writes, which the phone doesn't know yet.
    pub(super) fn unsaved_len(&self, ino: u64) -> Option<u64> {
        self.handles
            .values()
            .filter(|h| h.nodeid == ino && h.dirty)
            .find_map(|h| h.spool.as_ref().map(|spool| spool.len))
    }

    fn build_attr(&self, ino: u64, meta: &InodeMeta) -> FuseAttr {
        let (sec, nsec) = if meta.modified_ms > 0 {
            let ms = meta.modified_ms as u64;
            (ms / 1000, ((ms % 1000) * 1_000_000) as u32)
        } else {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            (now.as_secs(), now.subsec_nanos())
        };
        let (mode, nlink, size) = if meta.is_dir {
            (libc::S_IFDIR | 0o755, 2, 4096)
        } else {
            (libc::S_IFREG | 0o644, 1, meta.size)
        };
        FuseAttr {
            ino,
            size,
            blocks: size.div_ceil(512),
            atime: sec,
            mtime: sec,
            ctime: sec,
            atimensec: nsec,
            mtimensec: nsec,
            ctimensec: nsec,
            mode,
            nlink,
            uid: self.uid,
            gid: self.gid,
            rdev: 0,
            blksize: 4096,
            padding: 0,
        }
    }

    pub(super) fn entry_out(&self, ino: u64, meta: &InodeMeta) -> FuseEntryOut {
        FuseEntryOut {
            nodeid: ino,
            generation: 1,
            entry_valid: 2,
            attr_valid: 2,
            entry_valid_nsec: 0,
            attr_valid_nsec: 0,
            attr: self.build_attr(ino, meta),
        }
    }

    pub(super) fn attr_out(&self, ino: u64, meta: &InodeMeta) -> FuseAttrOut {
        FuseAttrOut { attr_valid: 2, attr_valid_nsec: 0, dummy: 0, attr: self.build_attr(ino, meta) }
    }
}

pub(super) fn join_rel_path(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_owned() } else { format!("{parent}/{name}") }
}

pub(super) fn parent_and_name(rel_path: &str) -> (&str, &str) {
    match rel_path.rsplit_once('/') {
        Some((p, n)) => (p, n),
        None => ("", rel_path),
    }
}
static STAGE_COUNTER: AtomicU64 = AtomicU64::new(1);
