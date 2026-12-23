// SPDX-License-Identifier: GPL-3.0-or-later
//! What's in a rule's folder on the PC and on the phone, and what couldn't be read there.

use std::{
    collections::{BTreeSet, HashMap},
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::Mutex,
    time::UNIX_EPOCH,
};

use g7link_core::{DeviceId, Node, StorageListing};

use super::{SyncEntry, is_in_folder};

/// Maximum subfolder nesting depth traversed during folder synchronization.
pub const MAX_SUBFOLDER_DEPTH: usize = 3;

/// The files on one side, and what couldn't be read there. A file that isn't listed is
/// gone only when [`tells_about`](Self::tells_about) it says so.
#[derive(Debug, Default)]
pub(super) struct Listing {
    /// Sorted by path.
    pub(super) files: Vec<SyncEntry>,
    /// Files and folders that couldn't be read, or not all of them.
    pub(super) unread: Vec<String>,
    /// Why the first of them couldn't.
    pub(super) error: Option<String>,
    /// The phone gave no answer about one of its folders, so it may be going out of reach.
    pub(super) out_of_reach: bool,
    /// The folders read on the PC, each with the disk it's on. The synced one is "".
    pub(super) folders: HashMap<String, u64>,
    /// Those of them that hold nothing at all.
    pub(super) empty_folders: Vec<String>,
}

impl Listing {
    pub(super) fn cannot_read(&mut self, rel_path: &str, error: impl std::fmt::Display) {
        self.unread.push(rel_path.to_owned());
        self.error.get_or_insert_with(|| error.to_string());
    }

    pub(super) fn got_no_answer(&mut self, rel_dir: &str, error: impl std::fmt::Display) {
        self.cannot_read(rel_dir, error);
        self.out_of_reach = true;
    }

    pub(super) fn is_unread(&self, rel_path: &str) -> bool {
        self.unread.iter().any(|place| is_in_folder(rel_path, place))
    }

    /// Whether it's known if there is a file `rel_path`.
    pub(super) fn tells_about(&self, rel_path: &str) -> bool {
        !self.is_unread(rel_path)
            || self.files.binary_search_by(|file| file.rel_path.as_str().cmp(rel_path)).is_ok()
    }

    pub(super) fn sort(&mut self) {
        self.files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    }
}

/// Makes sure the PC folder of a rule is there. When the one it's in is gone as well, and
/// files `were_synced` before, its disk most likely isn't mounted. Everything would then
/// be copied to the disk below.
pub(super) fn make_pc_folder(dir: &Path, were_synced: bool) -> std::io::Result<()> {
    if were_synced && !dir.exists() && !dir.parent().is_some_and(Path::exists) {
        return Err(std::io::Error::new(ErrorKind::NotFound, "it's gone, and so is the folder it was in"));
    }
    std::fs::create_dir_all(dir)
}

pub(super) fn read_pc_entries(dir: &Path) -> Listing {
    let mut out = Listing::default();
    read_pc_entries_inner(dir, "", 0, &mut out);
    out.sort();
    out
}

pub(super) fn read_pc_entries_inner(dir: &Path, prefix: &str, depth: usize, out: &mut Listing) {
    let disk_of = |dir: &Path| std::fs::metadata(dir).map(|found| found.dev());
    let (rd, disk) = match std::fs::read_dir(dir).and_then(|rd| Ok((rd, disk_of(dir)?))) {
        Ok(opened) => opened,
        // Deleted just now. Nothing above the synced folder itself told that it was there.
        Err(error) if error.kind() == ErrorKind::NotFound && !prefix.is_empty() => return,
        Err(error) => return out.cannot_read(prefix, error),
    };
    out.folders.insert(prefix.to_owned(), disk);
    let mut is_empty = true;
    for item in rd {
        is_empty = false;
        let item = match item {
            Ok(item) => item,
            Err(error) => return out.cannot_read(prefix, error),
        };
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') || name.ends_with(".g7link.part") || name.contains(" (conflict-") {
            continue;
        }
        let rel_path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let ft = match item.file_type() {
            Ok(ft) => ft,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                out.cannot_read(&rel_path, error);
                continue;
            }
        };
        if ft.is_symlink() {
            // What was moved and linked to isn't gone. Links aren't followed, so what's
            // there now isn't known.
            out.cannot_read(&rel_path, "it's a link");
            continue;
        }
        if ft.is_dir() {
            if depth < MAX_SUBFOLDER_DEPTH {
                read_pc_entries_inner(&item.path(), &rel_path, depth + 1, out);
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let meta = match item.metadata() {
            Ok(meta) => meta,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                out.cannot_read(&rel_path, error);
                continue;
            }
        };
        out.files.push(SyncEntry { rel_path, size: meta.len(), modified_ms: modified_ms(&meta) });
    }
    if is_empty {
        out.empty_folders.push(prefix.to_owned());
    }
    // When a disk is pulled out meanwhile, what was still to be read isn't found.
    if disk_of(dir).ok() != Some(disk) {
        out.cannot_read(prefix, "it went away while it was read");
    }
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// The size and date [`read_pc_entries`] would list the file at `path` with now; `None`
/// when it would list none there.
pub(super) fn pc_file_now(path: &Path) -> std::io::Result<Option<(u64, i64)>> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_file() => Ok(Some((found.len(), modified_ms(&found)))),
        Ok(_) => Err(std::io::Error::other("something other than a file has its name")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn join_phone_path(folder: &str, rel_path: &str) -> String {
    let trimmed = folder.trim_matches('/');
    if trimmed.is_empty() {
        rel_path.to_owned()
    } else if rel_path.is_empty() {
        trimmed.to_owned()
    } else {
        format!("{trimmed}/{rel_path}")
    }
}

/// A phone folder's files, and how many folders were listed for them.
pub(super) async fn list_phone_entries(
    node: &Node,
    peer: DeviceId,
    base_folder: &str,
) -> g7link_core::Result<(Listing, usize)> {
    let mut folders = 0;
    let mut out = Listing::default();
    let mut queue = std::collections::VecDeque::new();
    queue.push_back((String::new(), 0usize));

    while let Some((rel_dir, depth)) = queue.pop_front() {
        folders += 1;
        let remote_dir = join_phone_path(base_folder, &rel_dir);
        let listing = match node.storage_listing(peer, &remote_dir).await {
            Ok(listing) => listing,
            Err(err) if rel_dir.is_empty() => return Err(err),
            // Even "not found" may be a folder the phone couldn't look into.
            Err(err) => {
                out.got_no_answer(&rel_dir, err);
                continue;
            }
        };
        for subfolder in add_phone_entries(&mut out, &rel_dir, listing) {
            if depth < MAX_SUBFOLDER_DEPTH {
                queue.push_back((subfolder, depth + 1));
            }
        }
    }

    out.sort();
    Ok((out, folders))
}

/// Adds what the phone listed in `rel_dir` to `out`, and gives the folders in it.
pub(super) fn add_phone_entries(out: &mut Listing, rel_dir: &str, listing: StorageListing) -> Vec<String> {
    if listing.incomplete {
        out.cannot_read(rel_dir, "the phone couldn't read all of it");
    }
    let mut subfolders = Vec::new();
    for entry in listing.entries {
        if entry.name.starts_with('.')
            || entry.name.ends_with(".g7link.part")
            || entry.name.contains(" (conflict-")
        {
            continue;
        }
        let rel_path =
            if rel_dir.is_empty() { entry.name.clone() } else { format!("{rel_dir}/{}", entry.name) };
        if entry.is_dir {
            subfolders.push(rel_path);
        } else {
            out.files.push(SyncEntry { rel_path, size: entry.size, modified_ms: entry.modified });
        }
    }
    subfolders
}

/// Says that part of a rule's folder can't be read, once for each side while the app runs.
pub(super) fn warn_unread(rule_id: &str, side: &'static str, listing: &Listing) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let Some(error) = &listing.error else { return };
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).insert(format!("{side} {rule_id}")) {
        tracing::warn!(
            rule = rule_id,
            side,
            places = listing.unread.len(),
            %error,
            "can't read all of a synced folder; what's in there is left as it is on both sides"
        );
    }
}
