// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's requests, one by one, and their replies.

use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use super::{
    lock,
    phone_files::{
        fetch_dir_entries, io_errno, load_for_writing, new_spool, read_remote_slice, refresh_inode_meta,
        truncate_file, upload_file,
    },
    protocol::{
        DT_DIR, DT_REG, FATTR_SIZE, FUSE_ACCESS, FUSE_ASYNC_READ, FUSE_ATOMIC_O_TRUNC, FUSE_BATCH_FORGET,
        FUSE_BIG_WRITES, FUSE_CREATE, FUSE_DESTROY, FUSE_FLUSH, FUSE_FORGET, FUSE_FSYNC, FUSE_FSYNCDIR,
        FUSE_GETATTR, FUSE_INIT, FUSE_KERNEL_MINOR_VERSION, FUSE_KERNEL_VERSION, FUSE_LOOKUP, FUSE_MKDIR,
        FUSE_MKNOD, FUSE_OPEN, FUSE_OPENDIR, FUSE_READ, FUSE_READDIR, FUSE_RELEASE, FUSE_RELEASEDIR,
        FUSE_RENAME, FUSE_RENAME2, FUSE_RMDIR, FUSE_ROOT_ID, FUSE_SETATTR, FUSE_STATFS, FUSE_UNLINK,
        FUSE_WRITE, FuseCreateIn, FuseEntryOut, FuseFlushIn, FuseFsyncIn, FuseInHeader, FuseInitIn,
        FuseInitOut, FuseKStatfs, FuseMkdirIn, FuseMknodIn, FuseOpenIn, FuseOpenOut, FuseOutHeader,
        FuseReadIn, FuseReleaseIn, FuseRename2In, FuseRenameIn, FuseSetAttrIn, FuseWriteIn, FuseWriteOut,
        as_bytes, pack_fuse_dirents, parse_cstr, parse_two_cstrs, read_struct,
    },
    state::{FuseState, InodeMeta, OpenFileHandle, join_rel_path, parent_and_name},
};
use crate::core_host;

fn send_fuse_reply(fuse_fd: i32, unique: u64, error: i32, payload: &[u8]) {
    let hdr =
        FuseOutHeader { len: (std::mem::size_of::<FuseOutHeader>() + payload.len()) as u32, error, unique };
    let hdr_bytes = as_bytes(&hdr);
    let mut iov = [
        libc::iovec { iov_base: hdr_bytes.as_ptr().cast_mut().cast(), iov_len: hdr_bytes.len() },
        libc::iovec { iov_base: payload.as_ptr().cast_mut().cast(), iov_len: payload.len() },
    ];
    let iovcnt = if payload.is_empty() { 1 } else { 2 };
    // SAFETY: `iov` points to live slices (`hdr_bytes` and `payload`) for the duration of `writev`.
    unsafe {
        let _ = libc::writev(fuse_fd, iov.as_mut_ptr(), iovcnt);
    }
}

pub(super) fn handle_fuse_request(
    fuse_fd: i32,
    state_arc: &Arc<Mutex<FuseState>>,
    hdr: FuseInHeader,
    body: &[u8],
) -> bool {
    match hdr.opcode {
        FUSE_INIT => {
            let Some(init_in) = read_struct::<FuseInitIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let reply = FuseInitOut {
                major: FUSE_KERNEL_VERSION,
                minor: init_in.minor.min(FUSE_KERNEL_MINOR_VERSION),
                max_readahead: init_in.max_readahead.max(128 * 1024),
                flags: (init_in.flags & (FUSE_ASYNC_READ | FUSE_BIG_WRITES | FUSE_ATOMIC_O_TRUNC)),
                max_background: 16,
                congestion_threshold: 12,
                max_write: 128 * 1024,
                time_gran: 1_000_000_000,
                unused: [0; 9],
            };
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&reply));
        }
        FUSE_DESTROY => {
            send_fuse_reply(fuse_fd, hdr.unique, 0, &[]);
            return false;
        }
        FUSE_FORGET | FUSE_BATCH_FORGET => {
            // No reply for FORGET notifications.
        }
        FUSE_ACCESS | FUSE_FSYNCDIR | FUSE_RELEASEDIR => {
            send_fuse_reply(fuse_fd, hdr.unique, 0, &[]);
        }
        FUSE_STATFS => {
            let kstat = FuseKStatfs {
                blocks: 16 * 1024 * 1024,
                bfree: 8 * 1024 * 1024,
                bavail: 8 * 1024 * 1024,
                files: 1_000_000,
                ffree: 900_000,
                bsize: 4096,
                namelen: 255,
                frsize: 4096,
                padding: 0,
                spare: [0; 6],
            };
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&kstat));
        }
        FUSE_LOOKUP => {
            let Some(child_name) = parse_cstr(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            let Some(parent_rel) = lock(state_arc).ino_to_path.get(&hdr.nodeid).cloned() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            let entries = match fetch_dir_entries(state_arc, &parent_rel) {
                Ok(e) => e,
                Err(err) => {
                    send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                    return true;
                }
            };
            let mut state = lock(state_arc);
            let child_rel = join_rel_path(&parent_rel, child_name);
            if let Some(found) = entries.iter().find(|e| e.name.trim_matches('/') == child_name) {
                let mut meta =
                    InodeMeta { is_dir: found.is_dir, size: found.size, modified_ms: found.modified };
                if let Some(&ino) = state.path_to_ino.get(&child_rel)
                    && let Some(len) = state.unsaved_len(ino)
                {
                    meta.size = len;
                }
                let ino = state.intern_path(&child_rel, meta.clone());
                let out = state.entry_out(ino, &meta);
                send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
            } else if let Some(&ino) = state.path_to_ino.get(&child_rel)
                && state.handles.values().any(|h| h.nodeid == ino)
                && let Some(meta) = state.meta_by_ino.get(&ino).cloned()
            {
                let out = state.entry_out(ino, &meta);
                send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
            } else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
            }
        }
        FUSE_GETATTR => match refresh_inode_meta(state_arc, hdr.nodeid) {
            Ok(meta) => {
                let out = lock(state_arc).attr_out(hdr.nodeid, &meta);
                send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
            }
            Err(err) => send_fuse_reply(fuse_fd, hdr.unique, err, &[]),
        },
        FUSE_SETATTR => {
            let Some(setattr_in) = read_struct::<FuseSetAttrIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let Some(rel_path) = lock(state_arc).ino_to_path.get(&hdr.nodeid).cloned() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            if (setattr_in.valid & FATTR_SIZE) != 0 {
                if let Err(err) = truncate_file(state_arc, hdr.nodeid, &rel_path, setattr_in.size) {
                    send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                    return true;
                }
                if let Some(meta) = lock(state_arc).meta_by_ino.get_mut(&hdr.nodeid) {
                    meta.size = setattr_in.size;
                }
            }
            let state = lock(state_arc);
            let meta = state.meta_by_ino.get(&hdr.nodeid).cloned().unwrap_or(InodeMeta {
                is_dir: false,
                size: 0,
                modified_ms: 0,
            });
            let out = state.attr_out(hdr.nodeid, &meta);
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
        }
        FUSE_OPENDIR => {
            let mut state = lock(state_arc);
            if !state.ino_to_path.contains_key(&hdr.nodeid) {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            }
            let fh = state.next_fh;
            state.next_fh += 1;
            let out = FuseOpenOut { fh, open_flags: 0, padding: 0 };
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
        }
        FUSE_READDIR => {
            let Some(read_in) = read_struct::<FuseReadIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let Some(dir_rel) = lock(state_arc).ino_to_path.get(&hdr.nodeid).cloned() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            let entries = match fetch_dir_entries(state_arc, &dir_rel) {
                Ok(e) => e,
                Err(err) => {
                    send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                    return true;
                }
            };
            let mut state = lock(state_arc);
            let mut dirents: Vec<(u64, u32, String)> = Vec::with_capacity(entries.len() + 2);
            dirents.push((hdr.nodeid, DT_DIR, ".".into()));
            let parent_ino = state.path_to_ino.get(parent_and_name(&dir_rel).0).copied();
            dirents.push((parent_ino.unwrap_or(FUSE_ROOT_ID), DT_DIR, "..".into()));
            for entry in entries {
                let name = entry.name.trim_matches('/');
                if name.is_empty() || name == "." || name == ".." || name.contains('/') {
                    continue;
                }
                let child_rel = join_rel_path(&dir_rel, name);
                let ino = state.intern_path(
                    &child_rel,
                    InodeMeta { is_dir: entry.is_dir, size: entry.size, modified_ms: entry.modified },
                );
                let dt = if entry.is_dir { DT_DIR } else { DT_REG };
                dirents.push((ino, dt, name.to_owned()));
            }
            let packed = pack_fuse_dirents(&dirents, read_in.offset, read_in.size as usize);
            send_fuse_reply(fuse_fd, hdr.unique, 0, &packed);
        }
        FUSE_OPEN => {
            let Some(open_in) = read_struct::<FuseOpenIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let mut state = lock(state_arc);
            let Some(rel_path) = state.ino_to_path.get(&hdr.nodeid).cloned() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            let truncate = (open_in.flags as i32 & libc::O_TRUNC) != 0;
            if truncate && let Some(meta) = state.meta_by_ino.get_mut(&hdr.nodeid) {
                meta.size = 0;
            }
            let spool = if truncate {
                match new_spool() {
                    Ok(spool) => Some(spool),
                    Err(err) => {
                        send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                        return true;
                    }
                }
            } else {
                None
            };
            let fh = state.next_fh;
            state.next_fh += 1;
            state.handles.insert(
                fh,
                OpenFileHandle {
                    nodeid: hdr.nodeid,
                    rel_path,
                    dirty: truncate,
                    spool,
                    read_cache_offset: 0,
                    read_cache_data: Vec::new(),
                },
            );
            let out = FuseOpenOut { fh, open_flags: 0, padding: 0 };
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
        }
        FUSE_READ => {
            let Some(read_in) = read_struct::<FuseReadIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let want = read_in.size as usize;
            let offset = read_in.offset;
            let state = lock(state_arc);
            let device = state.device;
            if let Some(h) = state.handles.get(&read_in.fh) {
                if let Some(spool) = &h.spool {
                    let read = spool.read_at(offset, want);
                    drop(state);
                    match read {
                        Ok(slice) => send_fuse_reply(fuse_fd, hdr.unique, 0, &slice),
                        Err(e) => send_fuse_reply(fuse_fd, hdr.unique, io_errno(&e), &[]),
                    }
                    return true;
                }
                if offset >= h.read_cache_offset {
                    let rel_off = (offset - h.read_cache_offset) as usize;
                    if rel_off + want <= h.read_cache_data.len() {
                        let slice = h.read_cache_data[rel_off..rel_off + want].to_vec();
                        drop(state);
                        send_fuse_reply(fuse_fd, hdr.unique, 0, &slice);
                        return true;
                    }
                }
            }
            let Some(rel_path) = state
                .handles
                .get(&read_in.fh)
                .map(|h| h.rel_path.clone())
                .or_else(|| state.ino_to_path.get(&hdr.nodeid).cloned())
            else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            drop(state);

            let prefetch_len = want.max(256 * 1024);
            match read_remote_slice(device, &rel_path, offset, prefetch_len) {
                Ok(data) => {
                    let ret_len = want.min(data.len());
                    let ret_slice = data[..ret_len].to_vec();
                    let mut state = lock(state_arc);
                    if let Some(h) = state.handles.get_mut(&read_in.fh) {
                        h.read_cache_offset = offset;
                        h.read_cache_data = data;
                    }
                    drop(state);
                    send_fuse_reply(fuse_fd, hdr.unique, 0, &ret_slice);
                }
                Err(err) => send_fuse_reply(fuse_fd, hdr.unique, err, &[]),
            }
        }
        FUSE_CREATE | FUSE_MKNOD => {
            let (name_offset, is_create) = if hdr.opcode == FUSE_CREATE {
                (std::mem::size_of::<FuseCreateIn>(), true)
            } else {
                (std::mem::size_of::<FuseMknodIn>(), false)
            };
            if body.len() <= name_offset {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            }
            let Some(child_name) = parse_cstr(&body[name_offset..]) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let mut state = lock(state_arc);
            let Some(parent_rel) = state.ino_to_path.get(&hdr.nodeid).cloned() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                return true;
            };
            let child_rel = join_rel_path(&parent_rel, child_name);
            let now_ms =
                SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let meta = InodeMeta { is_dir: false, size: 0, modified_ms: now_ms };
            let ino = state.intern_path(&child_rel, meta.clone());
            let entry = state.entry_out(ino, &meta);

            if is_create {
                let spool = match new_spool() {
                    Ok(spool) => spool,
                    Err(err) => {
                        send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                        return true;
                    }
                };
                let fh = state.next_fh;
                state.next_fh += 1;
                state.handles.insert(
                    fh,
                    OpenFileHandle {
                        nodeid: ino,
                        rel_path: child_rel,
                        dirty: true,
                        spool: Some(spool),
                        read_cache_offset: 0,
                        read_cache_data: Vec::new(),
                    },
                );
                let open_out = FuseOpenOut { fh, open_flags: 0, padding: 0 };
                let mut payload = Vec::with_capacity(
                    std::mem::size_of::<FuseEntryOut>() + std::mem::size_of::<FuseOpenOut>(),
                );
                payload.extend_from_slice(as_bytes(&entry));
                payload.extend_from_slice(as_bytes(&open_out));
                send_fuse_reply(fuse_fd, hdr.unique, 0, &payload);
            } else {
                let dev = state.device;
                state.invalidate_dir(&parent_rel);
                drop(state);
                let saved = new_spool().and_then(|empty| upload_file(dev, &child_rel, &empty.path));
                if let Err(err) = saved {
                    send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                    return true;
                }
                send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&entry));
            }
        }
        FUSE_WRITE => {
            let Some(write_in) = read_struct::<FuseWriteIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let data_offset = std::mem::size_of::<FuseWriteIn>();
            let write_len = write_in.size as usize;
            if body.len() < data_offset + write_len {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            }
            let write_bytes = &body[data_offset..data_offset + write_len];

            if let Err(err) = load_for_writing(state_arc, write_in.fh) {
                send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                return true;
            }
            let mut state = lock(state_arc);
            let Some(h) = state.handles.get_mut(&write_in.fh) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EBADF, &[]);
                return true;
            };
            let Some(spool) = h.spool.as_mut() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EBADF, &[]);
                return true;
            };
            if let Err(e) = spool.write_at(write_in.offset, write_bytes) {
                send_fuse_reply(fuse_fd, hdr.unique, io_errno(&e), &[]);
                return true;
            }
            let new_len = spool.len;
            h.dirty = true;
            let ino = h.nodeid;
            if let Some(meta) = state.meta_by_ino.get_mut(&ino) {
                meta.size = new_len;
            }
            let out = FuseWriteOut { size: write_in.size, padding: 0 };
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&out));
        }
        FUSE_FLUSH | FUSE_FSYNC => {
            let fh = if hdr.opcode == FUSE_FLUSH {
                read_struct::<FuseFlushIn>(body).map(|f| f.fh)
            } else {
                read_struct::<FuseFsyncIn>(body).map(|f| f.fh)
            };
            let Some(fh) = fh else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let mut state = lock(state_arc);
            let dev = state.device;
            let pending = state.handles.get_mut(&fh).and_then(|h| {
                let path = h.spool.as_ref().filter(|_| h.dirty)?.path.clone();
                h.dirty = false;
                Some((dev, h.rel_path.clone(), path))
            });
            drop(state);
            // Requests are handled one at a time, so nothing writes to the spool
            // while it uploads.
            if let Some((dev, rel_path, path)) = pending {
                if let Err(err) = upload_file(dev, &rel_path, &path) {
                    let mut st = lock(state_arc);
                    if let Some(h) = st.handles.get_mut(&fh) {
                        h.dirty = true;
                    }
                    send_fuse_reply(fuse_fd, hdr.unique, err, &[]);
                    return true;
                }
                let (parent_rel, _) = parent_and_name(&rel_path);
                lock(state_arc).invalidate_dir(parent_rel);
            }
            send_fuse_reply(fuse_fd, hdr.unique, 0, &[]);
        }
        FUSE_RELEASE => {
            let Some(rel_in) = read_struct::<FuseReleaseIn>(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let mut state = lock(state_arc);
            let removed = state.handles.remove(&rel_in.fh);
            let dev = state.device;
            drop(state);
            if let Some(h) = removed
                && h.dirty
                && let Some(spool) = &h.spool
            {
                // Nothing can receive an error by now: the file has been closed.
                if let Err(err) = upload_file(dev, &h.rel_path, &spool.path) {
                    tracing::warn!(err, "couldn't save a file to the phone");
                }
                let (parent_rel, _) = parent_and_name(&h.rel_path);
                lock(state_arc).invalidate_dir(parent_rel);
            }
            send_fuse_reply(fuse_fd, hdr.unique, 0, &[]);
        }
        FUSE_MKDIR => {
            let name_offset = std::mem::size_of::<FuseMkdirIn>();
            if body.len() <= name_offset {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            }
            let Some(dir_name) = parse_cstr(&body[name_offset..]) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let (dev, parent_rel, child_rel) = {
                let state = lock(state_arc);
                let Some(parent_rel) = state.ino_to_path.get(&hdr.nodeid).cloned() else {
                    send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                    return true;
                };
                let child_rel = join_rel_path(&parent_rel, dir_name);
                (state.device, parent_rel, child_rel)
            };
            let Some(node) = core_host::node() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOTCONN, &[]);
                return true;
            };
            let child_clone = child_rel.clone();
            let res = core_host::host()
                .runtime
                .block_on(async move { node.storage_mkdir(dev, &child_clone).await });
            if res.is_err() {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EIO, &[]);
                return true;
            }
            let now_ms =
                SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let mut state = lock(state_arc);
            state.invalidate_dir(&parent_rel);
            let meta = InodeMeta { is_dir: true, size: 4096, modified_ms: now_ms };
            let ino = state.intern_path(&child_rel, meta.clone());
            let entry = state.entry_out(ino, &meta);
            send_fuse_reply(fuse_fd, hdr.unique, 0, as_bytes(&entry));
        }
        FUSE_UNLINK | FUSE_RMDIR => {
            let Some(child_name) = parse_cstr(body) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let (dev, parent_rel, child_rel) = {
                let state = lock(state_arc);
                let Some(parent_rel) = state.ino_to_path.get(&hdr.nodeid).cloned() else {
                    send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                    return true;
                };
                let child_rel = join_rel_path(&parent_rel, child_name);
                (state.device, parent_rel, child_rel)
            };
            let Some(node) = core_host::node() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOTCONN, &[]);
                return true;
            };
            let child_clone = child_rel.clone();
            let res = core_host::host()
                .runtime
                .block_on(async move { node.storage_delete(dev, &child_clone, true).await });
            if res.is_err() {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EIO, &[]);
                return true;
            }
            let mut state = lock(state_arc);
            state.invalidate_dir(&parent_rel);
            if let Some(ino) = state.path_to_ino.remove(&child_rel) {
                state.ino_to_path.remove(&ino);
                state.meta_by_ino.remove(&ino);
            }
            send_fuse_reply(fuse_fd, hdr.unique, 0, &[]);
        }
        FUSE_RENAME | FUSE_RENAME2 => {
            let (newdir, names_offset) = if hdr.opcode == FUSE_RENAME {
                let Some(r) = read_struct::<FuseRenameIn>(body) else {
                    send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                    return true;
                };
                (r.newdir, std::mem::size_of::<FuseRenameIn>())
            } else {
                let Some(r) = read_struct::<FuseRename2In>(body) else {
                    send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                    return true;
                };
                (r.newdir, std::mem::size_of::<FuseRename2In>())
            };
            if body.len() <= names_offset {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            }
            let Some((old_name, new_name)) = parse_two_cstrs(&body[names_offset..]) else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EINVAL, &[]);
                return true;
            };
            let (dev, old_parent, new_parent, old_rel, new_rel) = {
                let state = lock(state_arc);
                let Some(old_parent) = state.ino_to_path.get(&hdr.nodeid).cloned() else {
                    send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                    return true;
                };
                let Some(new_parent) = state.ino_to_path.get(&newdir).cloned() else {
                    send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOENT, &[]);
                    return true;
                };
                let old_rel = join_rel_path(&old_parent, old_name);
                let new_rel = join_rel_path(&new_parent, new_name);
                (state.device, old_parent, new_parent, old_rel, new_rel)
            };
            let Some(node) = core_host::node() else {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOTCONN, &[]);
                return true;
            };
            let old_clone = old_rel.clone();
            let new_clone = new_rel.clone();
            let res = core_host::host()
                .runtime
                .block_on(async move { node.storage_rename(dev, &old_clone, &new_clone).await });
            if res.is_err() {
                send_fuse_reply(fuse_fd, hdr.unique, -libc::EIO, &[]);
                return true;
            }
            let mut state = lock(state_arc);
            state.invalidate_dir(&old_parent);
            state.invalidate_dir(&new_parent);
            state.rename_path(&old_rel, &new_rel);
            send_fuse_reply(fuse_fd, hdr.unique, 0, &[]);
        }
        _ => {
            send_fuse_reply(fuse_fd, hdr.unique, -libc::ENOSYS, &[]);
        }
    }
    true
}
