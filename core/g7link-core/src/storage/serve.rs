// SPDX-License-Identifier: MPL-2.0
//! Answering the other device: the control messages, and the streams for
//! reading and uploading.

use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        StorageChanged, StorageDelete, StorageEntries, StorageEntry, StorageList, StorageMkdir, StorageRead,
        StorageReadMeta, StorageRename, StorageWriteAccept, StorageWriteOffer,
        storage::{READ as STORAGE_READ, WRITE as STORAGE_WRITE},
        types,
    },
    read_frame, write_frame,
};
use iroh::endpoint::{RecvStream, SendStream};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use super::{
    CHUNK_SIZE, STREAM_TIMEOUT, StorageError, check_phone_allowed, notify_parent_changed, parent_dir_of,
    pc_allows,
};
use crate::{NodeEvent, Result, dispatch::Responder, node::Shared, session::Session, transfer::FileSource};

/// A folder's `entries` as they're sent, from `offset` on (a long list goes in
/// parts): folders first, then by name whatever its case.
pub(super) fn listed(entries: Vec<StorageEntry>, offset: usize) -> Vec<StorageEntry> {
    let mut entries: Vec<StorageEntry> = entries.into_iter().filter_map(StorageEntry::sanitized).collect();
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
    entries.into_iter().skip(offset).collect()
}

/// Handles incoming `storage.*` messages on the control stream.
pub(crate) async fn handle(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<bool> {
    let peer = session.peer;
    match env.t.as_str() {
        types::STORAGE_LIST => {
            let req = match env.body::<StorageList>() {
                Ok(r) if r.is_valid() => r,
                _ => {
                    rsp.send(Envelope::error(ErrorCode::BadMessage, "invalid storage.list path")).await?;
                    return Ok(true);
                }
            };
            if let Err((code, msg)) = check_phone_allowed(shared, &peer, STORAGE_READ) {
                rsp.send(Envelope::error(code, msg)).await?;
                return Ok(true);
            }
            shared.storage.lock().unwrap_or_else(|e| e.into_inner()).record_open_folder(peer, &req.path);
            let platform = shared.platform.clone();
            let path = req.path;
            let offset = usize::try_from(req.offset).unwrap_or(usize::MAX);
            // Sorted there too: a folder of thousands would hold up what else this thread does.
            let res = tokio::task::spawn_blocking(move || {
                platform.storage_listing(&path).map(|listing| StorageEntries {
                    entries: listed(listing.entries, offset),
                    more: false,
                    incomplete: listing.incomplete,
                })
            })
            .await
            .unwrap_or_else(|e| Err(StorageError::Failed(e.to_string())));
            match res {
                Ok(entries) => {
                    rsp.paged(entries).await?;
                }
                Err(err) => {
                    let (code, msg) = err.into_code_and_msg();
                    rsp.send(Envelope::error(code, msg)).await?;
                }
            }
            Ok(true)
        }
        types::STORAGE_MKDIR => {
            let req = match env.body::<StorageMkdir>() {
                Ok(r) if r.is_valid() => r,
                _ => {
                    rsp.send(Envelope::error(ErrorCode::BadMessage, "invalid storage.mkdir path")).await?;
                    return Ok(true);
                }
            };
            if let Err((code, msg)) = check_phone_allowed(shared, &peer, STORAGE_WRITE) {
                rsp.send(Envelope::error(code, msg)).await?;
                return Ok(true);
            }
            let platform = shared.platform.clone();
            let path = req.path.clone();
            let res = tokio::task::spawn_blocking(move || platform.storage_mkdir(&path))
                .await
                .unwrap_or_else(|e| Err(StorageError::Failed(e.to_string())));
            match res {
                Ok(()) => {
                    rsp.send(Envelope::empty(types::OK)).await?;
                    notify_parent_changed(shared, &req.path).await;
                }
                Err(err) => {
                    let (code, msg) = err.into_code_and_msg();
                    rsp.send(Envelope::error(code, msg)).await?;
                }
            }
            Ok(true)
        }
        types::STORAGE_RENAME => {
            let req = match env.body::<StorageRename>() {
                Ok(r) if r.is_valid() => r,
                _ => {
                    rsp.send(Envelope::error(ErrorCode::BadMessage, "invalid storage.rename paths")).await?;
                    return Ok(true);
                }
            };
            if let Err((code, msg)) = check_phone_allowed(shared, &peer, STORAGE_WRITE) {
                rsp.send(Envelope::error(code, msg)).await?;
                return Ok(true);
            }
            let platform = shared.platform.clone();
            let from = req.from.clone();
            let to = req.to.clone();
            let res = tokio::task::spawn_blocking(move || platform.storage_rename(&from, &to))
                .await
                .unwrap_or_else(|e| Err(StorageError::Failed(e.to_string())));
            match res {
                Ok(()) => {
                    rsp.send(Envelope::empty(types::OK)).await?;
                    notify_parent_changed(shared, &req.from).await;
                    if parent_dir_of(&req.from) != parent_dir_of(&req.to) {
                        notify_parent_changed(shared, &req.to).await;
                    }
                }
                Err(err) => {
                    let (code, msg) = err.into_code_and_msg();
                    rsp.send(Envelope::error(code, msg)).await?;
                }
            }
            Ok(true)
        }
        types::STORAGE_DELETE => {
            let req = match env.body::<StorageDelete>() {
                Ok(r) if r.is_valid() => r,
                _ => {
                    rsp.send(Envelope::error(ErrorCode::BadMessage, "invalid storage.delete path")).await?;
                    return Ok(true);
                }
            };
            if let Err((code, msg)) = check_phone_allowed(shared, &peer, STORAGE_WRITE) {
                rsp.send(Envelope::error(code, msg)).await?;
                return Ok(true);
            }
            let platform = shared.platform.clone();
            let path = req.path.clone();
            let confirmed = req.confirmed;
            let expect = req.expect;
            let res = tokio::task::spawn_blocking(move || match expect {
                Some(expect) => platform.storage_delete_expecting(&path, confirmed, expect),
                None => platform.storage_delete(&path, confirmed),
            })
            .await
            .unwrap_or_else(|e| Err(StorageError::Failed(e.to_string())));
            match res {
                Ok(()) => {
                    rsp.send(Envelope::empty(types::OK)).await?;
                    notify_parent_changed(shared, &req.path).await;
                }
                Err(err) => {
                    let (code, msg) = err.into_code_and_msg();
                    rsp.send(Envelope::error(code, msg)).await?;
                }
            }
            Ok(true)
        }
        types::STORAGE_CHANGED => {
            if let Ok(changed) = env.body::<StorageChanged>()
                && changed.is_valid()
                && pc_allows(shared, &peer).unwrap_or(true)
            {
                shared.emit(NodeEvent::StorageChanged { device: peer, path: changed.path });
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Serves an incoming `storage/read` stream on the phone (`docs/protocol/storage.md` §4.1).
pub(crate) async fn serve_read(
    shared: Arc<Shared>,
    peer: DeviceId,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Ok(Ok(Some(bytes))) = tokio::time::timeout(STREAM_TIMEOUT, read_frame(&mut recv)).await else {
        return;
    };
    let Ok(env) = Envelope::from_cbor(&bytes) else {
        return;
    };
    let req = match env.expect_body::<StorageRead>(types::STORAGE_READ) {
        Ok(r) if r.is_valid() => r,
        _ => {
            let reply = Envelope::error(ErrorCode::BadMessage, "invalid storage.read").reply_to(env.id);
            let _ = write_frame(&mut send, &reply.to_cbor()).await;
            let _ = send.finish();
            return;
        }
    };
    if let Err((code, msg)) = check_phone_allowed(&shared, &peer, STORAGE_READ) {
        let reply = Envelope::error(code, msg).reply_to(env.id);
        let _ = write_frame(&mut send, &reply.to_cbor()).await;
        let _ = send.finish();
        return;
    }

    let platform = shared.platform.clone();
    let path = req.path.clone();
    let opened = tokio::task::spawn_blocking(move || platform.storage_open_read(&path))
        .await
        .unwrap_or_else(|e| Err(StorageError::Failed(e.to_string())));

    let file = match opened {
        Ok(f) => f,
        Err(err) => {
            let (code, msg) = err.into_code_and_msg();
            let reply = Envelope::error(code, msg).reply_to(env.id);
            let _ = write_frame(&mut send, &reply.to_cbor()).await;
            let _ = send.finish();
            return;
        }
    };

    let avail = file.size.saturating_sub(req.offset);
    let to_send = req.length.map_or(avail, |l| l.min(avail));
    let meta = StorageReadMeta { size: file.size, modified: file.modified.max(0), length: to_send };
    let Ok(reply) = Envelope::new(types::STORAGE_READ_META, &meta).map(|e| e.reply_to(env.id)) else {
        return;
    };
    if write_frame(&mut send, &reply.to_cbor()).await.is_err() {
        return;
    }
    if to_send == 0 {
        let _ = send.finish();
        return;
    }

    let offset = req.offset;
    let source = file.source;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<std::result::Result<Bytes, String>>(8);
    tokio::task::spawn_blocking(move || {
        let mut std_file: std::fs::File = match source {
            FileSource::Path(p) => match std::fs::File::open(p) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.blocking_send(Err(e.to_string()));
                    return;
                }
            },
            FileSource::File(f) => f,
        };
        if offset > 0 && std_file.seek(SeekFrom::Start(offset)).is_err() {
            let _ = tx.blocking_send(Err("seek failed".into()));
            return;
        }
        let mut remaining = to_send;
        while remaining > 0 {
            let want = (remaining as usize).min(CHUNK_SIZE);
            let mut buf = vec![0u8; want];
            match std_file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    buf.truncate(n);
                    remaining -= n as u64;
                    if tx.blocking_send(Ok(Bytes::from(buf))).is_err() {
                        return;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let _ = tx.blocking_send(Err(e.to_string()));
                    return;
                }
            }
        }
    });

    while let Some(chunk) = rx.recv().await {
        match chunk {
            Ok(bytes) => {
                if send.write_chunk(bytes).await.is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
    let _ = send.finish();
}

fn staging_file_path(shared: &Shared, peer: &DeviceId, offer: &StorageWriteOffer) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    offer.path.hash(&mut hasher);
    offer.size.hash(&mut hasher);
    offer.modified.hash(&mut hasher);
    offer.blake3.as_deref().unwrap_or("").hash(&mut hasher);
    let path_hash = hasher.finish();
    shared
        .incoming_dir()
        .join("storage")
        .join(peer.to_string())
        .join(format!("{}-{path_hash:016x}.part", offer.id))
}

/// Serves an incoming `storage/write` stream on the phone (`docs/protocol/storage.md` §4.2).
pub(crate) async fn serve_write(
    shared: Arc<Shared>,
    peer: DeviceId,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let Ok(Ok(Some(bytes))) = tokio::time::timeout(STREAM_TIMEOUT, read_frame(&mut recv)).await else {
        return;
    };
    let Ok(env) = Envelope::from_cbor(&bytes) else {
        return;
    };
    let offer = match env.expect_body::<StorageWriteOffer>(types::STORAGE_WRITE) {
        Ok(o) if o.is_valid() => o,
        _ => {
            let reply = Envelope::error(ErrorCode::BadMessage, "invalid storage.write").reply_to(env.id);
            let _ = write_frame(&mut send, &reply.to_cbor()).await;
            let _ = send.finish();
            return;
        }
    };
    if let Err((code, msg)) = check_phone_allowed(&shared, &peer, STORAGE_WRITE) {
        let reply = Envelope::error(code, msg).reply_to(env.id);
        let _ = write_frame(&mut send, &reply.to_cbor()).await;
        let _ = send.finish();
        return;
    }

    let part_path = staging_file_path(&shared, &peer, &offer);
    if let Some(parent) = part_path.parent()
        && tokio::fs::create_dir_all(parent).await.is_err()
    {
        let reply = Envelope::error(ErrorCode::Internal, "cannot create staging directory").reply_to(env.id);
        let _ = write_frame(&mut send, &reply.to_cbor()).await;
        let _ = send.finish();
        return;
    }

    let existing_len = tokio::fs::metadata(&part_path).await.map(|m| m.len()).unwrap_or(0);
    let have = if existing_len <= offer.size { existing_len } else { 0 };
    let to_come = offer.size.saturating_sub(have);
    if let Some(parent) = part_path.parent()
        && crate::transfer::free_space(parent)
            .is_some_and(|free| free < to_come.saturating_add(crate::transfer::SPACE_MARGIN))
    {
        let reply = Envelope::error(ErrorCode::Busy, "not enough space").reply_to(env.id);
        let _ = write_frame(&mut send, &reply.to_cbor()).await;
        let _ = send.finish();
        return;
    }

    let mut file = match tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(have == 0)
        .open(&part_path)
        .await
    {
        Ok(f) => f,
        Err(_) => {
            let reply = Envelope::error(ErrorCode::Internal, "cannot open staging file").reply_to(env.id);
            let _ = write_frame(&mut send, &reply.to_cbor()).await;
            let _ = send.finish();
            return;
        }
    };
    if have > 0 && file.seek(SeekFrom::Start(have)).await.is_err() {
        let _ = tokio::fs::remove_file(&part_path).await;
        return;
    }

    let Ok(accept) =
        Envelope::new(types::STORAGE_WRITE_ACCEPT, &StorageWriteAccept { have }).map(|e| e.reply_to(env.id))
    else {
        return;
    };
    if write_frame(&mut send, &accept.to_cbor()).await.is_err() {
        return;
    }

    let mut received = have;
    while received < offer.size {
        match tokio::time::timeout(STREAM_TIMEOUT, recv.read_chunk(CHUNK_SIZE)).await {
            Ok(Ok(Some(chunk))) => {
                if chunk.is_empty() {
                    break;
                }
                let next = received.saturating_add(chunk.len() as u64);
                if next > offer.size {
                    let _ = file.flush().await;
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    let reply = Envelope::error(ErrorCode::BadMessage, "too many bytes sent");
                    let _ = write_frame(&mut send, &reply.to_cbor()).await;
                    let _ = send.finish();
                    return;
                }
                if file.write_all(&chunk).await.is_err() {
                    let _ = file.flush().await;
                    let reply = Envelope::error(ErrorCode::Busy, "write failed");
                    let _ = write_frame(&mut send, &reply.to_cbor()).await;
                    let _ = send.finish();
                    return;
                }
                received = next;
            }
            Ok(Ok(None)) => break,
            _ => {
                let _ = file.flush().await;
                return;
            }
        }
    }

    if file.flush().await.is_err() || file.sync_all().await.is_err() {
        return;
    }
    drop(file);

    if received != offer.size {
        // Keep the partial staging file so a retry with the same `id` resumes.
        return;
    }

    if let Some(expected) = offer.blake3.clone() {
        let check_path = part_path.clone();
        let ok = tokio::task::spawn_blocking(move || {
            std::fs::File::open(&check_path)
                .and_then(crate::transfer::hash_whole_file)
                .map(|(_, _, actual)| actual.eq_ignore_ascii_case(&expected))
        })
        .await
        .ok()
        .and_then(std::result::Result::ok)
        .unwrap_or(false);
        if !ok {
            let _ = tokio::fs::remove_file(&part_path).await;
            let reply = Envelope::error(ErrorCode::BadMessage, "blake3 integrity check failed");
            let _ = write_frame(&mut send, &reply.to_cbor()).await;
            let _ = send.finish();
            return;
        }
    }

    let platform = shared.platform.clone();
    let dest_path = offer.path.clone();
    let staged = part_path.clone();
    let modified = offer.modified;
    let expect = offer.expect;
    let res = tokio::task::spawn_blocking(move || match expect {
        Some(expect) => platform.storage_write_expecting(&dest_path, &staged, modified, expect),
        None => platform.storage_write(&dest_path, &staged, modified),
    })
    .await
    .unwrap_or_else(|e| Err(StorageError::Failed(e.to_string())));
    let _ = tokio::fs::remove_file(&part_path).await;

    match res {
        Ok(done) => {
            if let Ok(env) = Envelope::new(types::STORAGE_WRITE_DONE, &done) {
                let _ = write_frame(&mut send, &env.to_cbor()).await;
            }
            let _ = send.finish();
            // Let the confirmation reach the sender before the stream closes.
            let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
            notify_parent_changed(&shared, &offer.path).await;
        }
        Err(err) => {
            let (code, msg) = err.into_code_and_msg();
            let reply = Envelope::error(code, msg);
            let _ = write_frame(&mut send, &reply.to_cbor()).await;
            let _ = send.finish();
            let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
        }
    }
}
