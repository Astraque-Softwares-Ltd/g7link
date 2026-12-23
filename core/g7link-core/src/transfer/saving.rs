// SPDX-License-Identifier: MPL-2.0
//! Where received files go once they're whole, and the part files left behind.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use g7link_protocol::{
    DeviceId,
    messages::{FileEntry, FilesOffer},
};

use super::names::{claim_unique_dir, claim_unique_file, move_into_claimed, storable_name};
use crate::node::Shared;

/// Partly received files are kept this long for resuming.
pub(super) const KEEP_PARTIAL: Duration = Duration::from_secs(60 * 60);

/// Moves complete files where the user finds them; returns their paths.
pub(super) async fn store(
    shared: &Shared,
    offer: &FilesOffer,
    part: &impl Fn(usize) -> PathBuf,
    dir: &Path,
) -> std::io::Result<Vec<PathBuf>> {
    let target = shared.downloads_dir.clone();
    let entries = offer.files.clone();
    let parts: Vec<PathBuf> = (0..entries.len()).map(part).collect();
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || {
        let saved = save_files(&target, &entries, parts)?;
        let _ = std::fs::remove_dir_all(&dir);
        if let Some(parent) = dir.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        Ok(saved)
    })
    .await
    .map_err(std::io::Error::other)?
}

/// Moves the received part files into `target`, under their own names.
/// When one can't be saved, the ones already moved go back to their part
/// files: the sender hears it failed, and a retry resumes instead of leaving
/// a second copy of each.
pub(super) fn save_files(
    target: &Path,
    entries: &[FileEntry],
    parts: Vec<PathBuf>,
) -> std::io::Result<Vec<PathBuf>> {
    // One at a time: two transfers saving `photo.jpg` together would both
    // find the same free name, and the second would replace the first.
    static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _saving = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(target)?;
    // A sent folder lands under a name of its own: `Trip`, or
    // `Trip (2)` when there already is one.
    let mut folders: HashMap<String, PathBuf> = HashMap::new();
    let mut saved = Vec::with_capacity(entries.len());
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = (|| {
        for (entry, part) in entries.iter().zip(parts) {
            let at = match entry.folder.as_deref() {
                None => target.to_path_buf(),
                Some(folder) => {
                    let mut names = folder.split('/').map(storable_name);
                    let top = names.next().unwrap_or_else(|| "Folder".into());
                    let mut at = match folders.get(&top) {
                        Some(at) => at.clone(),
                        None => {
                            let at = claim_unique_dir(target, &top)?;
                            folders.insert(top, at.clone());
                            saved.push(at.clone());
                            at
                        }
                    };
                    at.extend(names);
                    std::fs::create_dir_all(&at)?;
                    at
                }
            };
            let (to, claimed) = claim_unique_file(&at, &storable_name(&entry.name))?;
            move_into_claimed(&part, &to, claimed)?;
            moved.push((to.clone(), part));
            if entry.folder.is_none() {
                saved.push(to);
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        for (to, part) in moved.iter().rev() {
            if let Err(e) = move_file(to, part) {
                tracing::warn!(error = %e, "can't put a received file back");
            }
        }
        // Folders made here hold nothing of anyone else's.
        for folder in folders.values() {
            let _ = std::fs::remove_dir_all(folder);
        }
        return Err(e);
    }
    Ok(saved)
}

/// Room kept free beyond an incoming transfer's size.
pub(crate) const SPACE_MARGIN: u64 = 64 * 1024 * 1024;

/// Bytes free for this user on the drive holding `path` (`None` when it
/// can't tell, which never blocks a transfer).
#[allow(unsafe_code)]
pub(crate) fn free_space(path: &Path) -> Option<u64> {
    {
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: statvfs is plain data; zeroed is a valid value for it.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c_path` is NUL-terminated and `stat` is writable.
        if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let block = if stat.f_frsize > 0 { stat.f_frsize as u64 } else { stat.f_bsize as u64 };
        Some((stat.f_bavail as u64).saturating_mul(block))
    }
}

/// Moves `from` to `to`, copying when they're on different volumes.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_err() {
        if let Err(e) = std::fs::copy(from, to) {
            let _ = std::fs::remove_file(to);
            return Err(e);
        }
        std::fs::remove_file(from)?;
    }
    Ok(())
}

/// Removes what `peer` had sent only in part: unpaired, it can't resume it.
pub(crate) async fn forget_incoming(dir: &Path, peer: &DeviceId) {
    let peer = peer.to_string();
    for path in [dir.join(&peer), dir.join("storage").join(&peer)] {
        match tokio::fs::remove_dir_all(&path).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, "can't remove files an unpaired device sent in part");
            }
            _ => {}
        }
    }
}

/// Deletes partly received files nobody resumed in time.
pub(crate) fn clean_incoming(dir: &Path) {
    let is_stale = |entry: &std::fs::DirEntry| {
        entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().unwrap_or_default() > KEEP_PARTIAL)
    };
    let Ok(peers) = std::fs::read_dir(dir) else { return };
    for peer in peers.flatten() {
        let path = peer.path();
        // Writes to the phone's storage from a PC: `incoming/storage/<peer>/<id>.part`,
        // each resumable on its own (the folder's own age says nothing about them).
        if peer.file_name() == "storage" {
            for peer in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                for part in std::fs::read_dir(peer.path()).into_iter().flatten().flatten() {
                    if is_stale(&part) {
                        let _ = std::fs::remove_file(part.path());
                    }
                }
                let _ = std::fs::remove_dir(peer.path());
            }
            let _ = std::fs::remove_dir(&path);
            continue;
        }
        if peer.file_name() == "localsend" {
            for session in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                if is_stale(&session) {
                    let _ = std::fs::remove_dir_all(session.path());
                }
            }
            let _ = std::fs::remove_dir(&path);
            continue;
        }
        // Transfers from before they were kept per peer: `incoming/<offer>`.
        if peer.file_name().to_str().and_then(|n| n.parse::<DeviceId>().ok()).is_none() {
            if is_stale(&peer) {
                let _ = std::fs::remove_dir_all(&path);
            }
            continue;
        }
        if let Ok(offers) = std::fs::read_dir(&path) {
            for offer in offers.flatten() {
                if is_stale(&offer) {
                    let _ = std::fs::remove_dir_all(offer.path());
                }
            }
        }
        let _ = std::fs::remove_dir(&path);
    }
}
