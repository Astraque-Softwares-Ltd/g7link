// SPDX-License-Identifier: GPL-3.0-or-later
//! The phone's side of each request: listing its folders, reading its files and saving
//! them.

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use g7link_core::{DeviceId, StorageEntry};

use super::{
    lock,
    protocol::FUSE_ROOT_ID,
    state::{FuseState, InodeMeta, Spool, parent_and_name},
};
use crate::core_host;

const DIR_CACHE_TTL: Duration = Duration::from_secs(3);
const STREAM_READ_CHUNK_BYTES: usize = 64 * 1024;

/// What's in a folder of the phone. Nothing is locked while the phone is
/// asked: [`on_event`] takes the same lock, and everything else in the app
/// waits for it.
pub(super) fn fetch_dir_entries(
    state_arc: &Arc<Mutex<FuseState>>,
    dir_rel: &str,
) -> Result<Vec<StorageEntry>, i32> {
    let (device, asked_at) = {
        let state = lock(state_arc);
        if let Some((fetched_at, entries)) = state.dir_cache.get(dir_rel)
            && fetched_at.elapsed() < DIR_CACHE_TTL
        {
            return Ok(entries.clone());
        }
        (state.device, state.changes)
    };
    let Some(node) = core_host::node() else {
        return Err(-libc::ENOTCONN);
    };
    let rel_owned = dir_rel.to_owned();
    let entries = core_host::host()
        .runtime
        .block_on(async move { node.storage_list(device, &rel_owned).await })
        .map_err(|e| storage_errno(&e))?;
    lock(state_arc).listed(dir_rel, asked_at, &entries);
    Ok(entries)
}

pub(super) fn refresh_inode_meta(state_arc: &Arc<Mutex<FuseState>>, ino: u64) -> Result<InodeMeta, i32> {
    if ino == FUSE_ROOT_ID {
        return Ok(InodeMeta { is_dir: true, size: 4096, modified_ms: 0 });
    }
    let Some(rel_path) = lock(state_arc).ino_to_path.get(&ino).cloned() else {
        return Err(-libc::ENOENT);
    };
    let (parent_rel, file_name) = parent_and_name(&rel_path);
    let entries = fetch_dir_entries(state_arc, parent_rel);
    let mut state = lock(state_arc);
    if let Ok(entries) = entries
        && let Some(found) = entries.iter().find(|e| e.name.trim_matches('/') == file_name)
    {
        let size = state.unsaved_len(ino).unwrap_or(found.size);
        let meta = InodeMeta { is_dir: found.is_dir, size, modified_ms: found.modified };
        state.meta_by_ino.insert(ino, meta.clone());
        return Ok(meta);
    }
    state.meta_by_ino.get(&ino).cloned().ok_or(-libc::ENOENT)
}

pub(super) fn read_remote_slice(
    device: DeviceId,
    rel_path: &str,
    offset: u64,
    size: usize,
) -> Result<Vec<u8>, i32> {
    if size == 0 {
        return Ok(Vec::new());
    }
    let Some(node) = core_host::node() else {
        return Err(-libc::ENOTCONN);
    };
    let rel_owned = rel_path.to_owned();
    let max_len = size as u64;
    core_host::host().runtime.block_on(async move {
        let (_, mut recv) = node
            .storage_read_stream(device, &rel_owned, offset, Some(max_len))
            .await
            .map_err(|e| storage_errno(&e))?;
        let mut out = Vec::with_capacity(size.min(128 * 1024));
        while out.len() < size {
            let want = (size - out.len()).min(STREAM_READ_CHUNK_BYTES);
            match recv.read_chunk(want).await {
                Ok(Some(chunk)) => {
                    if chunk.is_empty() {
                        break;
                    }
                    out.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => return Err(-libc::EIO),
            }
        }
        if out.len() > size {
            out.truncate(size);
        }
        Ok(out)
    })
}

pub(super) fn io_errno(error: &std::io::Error) -> i32 {
    -error.raw_os_error().unwrap_or(libc::EIO)
}

/// The errno a failed phone request reports to the file manager, so "the
/// phone is offline" and "the phone refused" don't both read as an I/O error.
/// Logs only the kind of failure, never a path or file name.
pub(super) fn storage_errno(error: &g7link_core::Error) -> i32 {
    use g7link_core::Error;
    let (errno, kind) = match error {
        Error::Offline | Error::NotPaired => (libc::ENOTCONN, "offline"),
        Error::Denied | Error::Declined => (libc::EACCES, "denied"),
        // The phone has too many requests in flight: worth another try.
        Error::Busy => (libc::EBUSY, "busy"),
        Error::NotFound => (libc::ENOENT, "not found"),
        Error::Timeout => (libc::ETIMEDOUT, "timed out"),
        Error::Unsupported => (libc::EOPNOTSUPP, "unsupported"),
        Error::TooLarge => (libc::EFBIG, "too large"),
        Error::Io(e) => (e.raw_os_error().unwrap_or(libc::EIO), "i/o"),
        _ => (libc::EIO, "other"),
    };
    tracing::debug!(errno, kind, "phone storage request failed");
    -errno
}

pub(super) fn new_spool() -> Result<Spool, i32> {
    Spool::create(&core_host::host().data_dir.join("fuse-stage")).map_err(|e| io_errno(&e))
}

pub(super) fn upload_file(device: DeviceId, rel_path: &str, source: &Path) -> Result<(), i32> {
    let Some(node) = core_host::node() else {
        return Err(-libc::ENOTCONN);
    };
    let rel_owned = rel_path.to_owned();
    let source = source.to_owned();
    let res = core_host::host()
        .runtime
        .block_on(async move { node.storage_write(device, &rel_owned, &source).await });
    res.map(|_| ()).map_err(|e| storage_errno(&e))
}

/// The phone's copy of a file, on disk. A failed read is an error rather than an
/// empty file, which an upload would then save over the real one.
fn download_to_spool(device: DeviceId, rel_path: &str) -> Result<Spool, i32> {
    let Some(node) = core_host::node() else {
        return Err(-libc::ENOTCONN);
    };
    let mut spool = new_spool()?;
    let rel_owned = rel_path.to_owned();
    core_host::host().runtime.block_on(async {
        let (_, mut recv) =
            node.storage_read_stream(device, &rel_owned, 0, None).await.map_err(|e| storage_errno(&e))?;
        loop {
            match recv.read_chunk(STREAM_READ_CHUNK_BYTES).await {
                Ok(Some(chunk)) if chunk.is_empty() => return Ok(()),
                Ok(Some(chunk)) => spool.write_at(spool.len, &chunk).map_err(|e| io_errno(&e))?,
                Ok(None) => return Ok(()),
                Err(_) => return Err(-libc::EIO),
            }
        }
    })?;
    Ok(spool)
}

/// Gives an open file its spool, starting from the phone's copy, before the first
/// change that keeps what's already there.
pub(super) fn load_for_writing(state_arc: &Arc<Mutex<FuseState>>, fh: u64) -> Result<(), i32> {
    let (device, rel_path, size) = {
        let state = lock(state_arc);
        let Some(h) = state.handles.get(&fh) else {
            return Err(-libc::EBADF);
        };
        if h.spool.is_some() {
            return Ok(());
        }
        let size = state.meta_by_ino.get(&h.nodeid).map_or(0, |m| m.size);
        (state.device, h.rel_path.clone(), size)
    };
    let spool = if size > 0 { download_to_spool(device, &rel_path)? } else { new_spool()? };
    let mut state = lock(state_arc);
    let Some(h) = state.handles.get_mut(&fh) else {
        return Err(-libc::EBADF);
    };
    h.spool = Some(spool);
    Ok(())
}

/// Resizes `ino`'s open handles or, with none open, the phone's file itself.
pub(super) fn truncate_file(
    state_arc: &Arc<Mutex<FuseState>>,
    ino: u64,
    rel_path: &str,
    size: u64,
) -> Result<(), i32> {
    let (device, handles) = {
        let state = lock(state_arc);
        let handles: Vec<u64> =
            state.handles.iter().filter(|(_, h)| h.nodeid == ino).map(|(fh, _)| *fh).collect();
        (state.device, handles)
    };
    if handles.is_empty() {
        let mut spool = if size == 0 { new_spool()? } else { download_to_spool(device, rel_path)? };
        spool.set_len(size).map_err(|e| io_errno(&e))?;
        upload_file(device, rel_path, &spool.path)?;
        let (parent_rel, _) = parent_and_name(rel_path);
        lock(state_arc).invalidate_dir(parent_rel);
        return Ok(());
    }
    for fh in handles {
        if size == 0 {
            let spool = new_spool()?;
            if let Some(h) = lock(state_arc).handles.get_mut(&fh) {
                h.spool = Some(spool);
            }
        } else {
            load_for_writing(state_arc, fh)?;
        }
        if let Some(h) = lock(state_arc).handles.get_mut(&fh)
            && let Some(spool) = h.spool.as_mut()
        {
            spool.set_len(size).map_err(|e| io_errno(&e))?;
            h.dirty = true;
        }
    }
    Ok(())
}
