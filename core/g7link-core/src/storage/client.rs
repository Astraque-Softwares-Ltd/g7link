// SPDX-License-Identifier: MPL-2.0
//! Browsing the other device's storage: listing, reading, uploading, and
//! changing entries.

use std::{
    io::{Read, Seek, SeekFrom},
    sync::Arc,
    time::UNIX_EPOCH,
};

use bytes::Bytes;
use g7link_protocol::{
    Envelope,
    messages::{
        StorageDelete, StorageEntries, StorageEntry, StorageExpect, StorageList, StorageMkdir, StorageRead,
        StorageReadMeta, StorageRename, StorageWriteAccept, StorageWriteDone, StorageWriteOffer,
        StreamHeader, is_valid_storage_dir_path, is_valid_storage_id, is_valid_storage_path,
        storage::{self, READ as STORAGE_READ, WRITE as STORAGE_WRITE},
        types,
    },
    read_frame, write_frame,
};
use iroh::endpoint::RecvStream;

use super::{CHUNK_SIZE, STREAM_TIMEOUT, StorageListing, pc_allows, peer_offers};
use crate::{
    Error, Result,
    node::Shared,
    session::{REQUEST_TIMEOUT, Session},
    transfer::FileSource,
};

/// Most entries read from one folder (page after page).
const MAX_LISTED: usize = 100_000;

pub(crate) fn new_upload_id() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..24).map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char).collect()
}

pub(crate) async fn list(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    path: String,
) -> Result<StorageListing> {
    if !is_valid_storage_dir_path(&path) {
        return Err(Error::Protocol("invalid storage directory path".into()));
    }
    if !peer_offers(shared, &session.peer, STORAGE_READ)? {
        return Err(Error::Unsupported);
    }
    if !pc_allows(shared, &session.peer)? {
        return Err(Error::Denied);
    }
    // Page by page: a folder of thousands of photos doesn't fit one answer.
    let mut all = StorageListing::default();
    loop {
        let offset = all.entries.len() as u64;
        let req = Envelope::new(types::STORAGE_LIST, &StorageList { path: path.clone(), offset })?;
        let body: StorageEntries = session.request_paged(req, REQUEST_TIMEOUT).await?;
        let got = body.entries.len();
        all.entries.extend(body.entries);
        all.incomplete |= body.incomplete;
        if !body.more || got == 0 || all.entries.len() >= MAX_LISTED {
            // What it stops short of isn't in the list either.
            all.incomplete |= body.more;
            break;
        }
    }
    all.entries = all.entries.into_iter().filter_map(StorageEntry::sanitized).collect();
    Ok(all)
}

pub(crate) async fn mkdir(shared: &Arc<Shared>, session: &Arc<Session>, path: String) -> Result<()> {
    if !is_valid_storage_path(&path) {
        return Err(Error::Protocol("invalid storage path".into()));
    }
    if !peer_offers(shared, &session.peer, STORAGE_WRITE)? {
        return Err(Error::Unsupported);
    }
    if !pc_allows(shared, &session.peer)? {
        return Err(Error::Denied);
    }
    let req = Envelope::new(types::STORAGE_MKDIR, &StorageMkdir { path })?;
    session.request(req, REQUEST_TIMEOUT).await?.expect(types::OK)?;
    Ok(())
}

pub(crate) async fn rename(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    from: String,
    to: String,
) -> Result<()> {
    let body = StorageRename { from, to };
    if !body.is_valid() {
        return Err(Error::Protocol("invalid storage rename path".into()));
    }
    if !peer_offers(shared, &session.peer, STORAGE_WRITE)? {
        return Err(Error::Unsupported);
    }
    if !pc_allows(shared, &session.peer)? {
        return Err(Error::Denied);
    }
    let req = Envelope::new(types::STORAGE_RENAME, &body)?;
    session.request(req, REQUEST_TIMEOUT).await?.expect(types::OK)?;
    Ok(())
}

pub(crate) async fn delete(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    path: String,
    confirmed: bool,
    expect: Option<StorageExpect>,
) -> Result<()> {
    let body = StorageDelete { path, confirmed, expect };
    if !body.is_valid() {
        return Err(Error::Protocol("invalid storage delete path".into()));
    }
    if !peer_offers(shared, &session.peer, STORAGE_WRITE)? {
        return Err(Error::Unsupported);
    }
    if !pc_allows(shared, &session.peer)? {
        return Err(Error::Denied);
    }
    let req = Envelope::new(types::STORAGE_DELETE, &body)?;
    session.request(req, REQUEST_TIMEOUT).await?.expect(types::OK)?;
    Ok(())
}

/// Opens a ranged read stream for `path` on `session`, returning the
/// [`StorageReadMeta`] and the raw QUIC [`RecvStream`].
pub(crate) async fn open_read_stream(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    path: String,
    offset: u64,
    length: Option<u64>,
) -> Result<(StorageReadMeta, RecvStream)> {
    let req = StorageRead { path, offset, length };
    if !req.is_valid() {
        return Err(Error::Protocol("invalid storage read path".into()));
    }
    if !peer_offers(shared, &session.peer, STORAGE_READ)? {
        return Err(Error::Unsupported);
    }
    if !pc_allows(shared, &session.peer)? {
        return Err(Error::Denied);
    }

    let (mut send, mut recv) = session.open_bi().await?;
    let header =
        StreamHeader { svc: storage::SERVICE.into(), op: storage::OP_READ.into(), v: storage::VERSION };
    let header_env = Envelope::new(types::STREAM, &header)?;
    let req_env = Envelope::new(types::STORAGE_READ, &req)?.with_id(1);
    write_frame(&mut send, &header_env.to_cbor()).await?;
    write_frame(&mut send, &req_env.to_cbor()).await?;
    let _ = send.finish();

    let reply_bytes = match tokio::time::timeout(STREAM_TIMEOUT, read_frame(&mut recv)).await {
        Ok(Ok(Some(b))) => b,
        Ok(Ok(None)) => return Err(Error::Offline),
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => return Err(Error::Timeout),
    };
    let reply = Envelope::from_cbor(&reply_bytes)?;
    let meta: StorageReadMeta = reply.expect_body(types::STORAGE_READ_META)?;
    Ok((meta, recv))
}

/// Uploads `source` to `path` on `session` with resumable upload ID `id`, only
/// over what `expect` says when it's given.
/// If `stop_after` is `Some(limit)`, stops sending after `limit` total bytes
/// (used by tests to simulate an interrupted upload before resuming).
pub(crate) async fn write_with_id(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    id: String,
    path: String,
    source: FileSource,
    expect: Option<StorageExpect>,
    stop_after: Option<u64>,
) -> Result<StorageWriteDone> {
    if !is_valid_storage_id(&id) || !is_valid_storage_path(&path) {
        return Err(Error::Protocol("invalid storage write offer".into()));
    }
    if !peer_offers(shared, &session.peer, STORAGE_WRITE)? {
        return Err(Error::Unsupported);
    }
    if !pc_allows(shared, &session.peer)? {
        return Err(Error::Denied);
    }

    let (std_file, size, file_mtime, digest) =
        tokio::task::spawn_blocking(move || -> Result<(std::fs::File, u64, Option<i64>, String)> {
            let f = match source {
                FileSource::Path(p) => std::fs::File::open(&p)?,
                FileSource::File(f) => f,
            };
            let meta = f.metadata()?;
            if !meta.is_file() {
                return Err(Error::Protocol("storage write source must be a regular file".into()));
            }
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_millis()).ok());
            let (f, size, digest) = crate::transfer::hash_whole_file(f)?;
            Ok((f, size, mtime, digest))
        })
        .await
        .map_err(|e| Error::Internal(e.to_string()))??;

    let offer = StorageWriteOffer { id, path, size, modified: file_mtime, blake3: Some(digest), expect };
    if !offer.is_valid() {
        return Err(Error::Protocol("invalid storage write offer".into()));
    }

    let (mut send, mut recv) = session.open_bi().await?;
    let header =
        StreamHeader { svc: storage::SERVICE.into(), op: storage::OP_WRITE.into(), v: storage::VERSION };
    let header_env = Envelope::new(types::STREAM, &header)?;
    let offer_env = Envelope::new(types::STORAGE_WRITE, &offer)?.with_id(1);
    write_frame(&mut send, &header_env.to_cbor()).await?;
    write_frame(&mut send, &offer_env.to_cbor()).await?;

    let accept_bytes = match tokio::time::timeout(STREAM_TIMEOUT, read_frame(&mut recv)).await {
        Ok(Ok(Some(b))) => b,
        Ok(Ok(None)) => return Err(Error::Offline),
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => return Err(Error::Timeout),
    };
    let accept_env = Envelope::from_cbor(&accept_bytes)?;
    let accept: StorageWriteAccept = accept_env.expect_body(types::STORAGE_WRITE_ACCEPT)?;
    let start = accept.have.min(size);
    let target_end = stop_after.map_or(size, |limit| limit.min(size));

    if target_end > start {
        let to_read = target_end - start;
        let (tx, mut rx) = tokio::sync::mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(8);
        tokio::task::spawn_blocking(move || {
            let mut f = std_file;
            if start > 0
                && let Err(e) = f.seek(SeekFrom::Start(start))
            {
                let _ = tx.blocking_send(Err(e));
                return;
            }
            let mut rem = to_read;
            while rem > 0 {
                let want = (rem as usize).min(CHUNK_SIZE);
                let mut buf = vec![0u8; want];
                match f.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.truncate(n);
                        rem -= n as u64;
                        if tx.blocking_send(Ok(Bytes::from(buf))).is_err() {
                            return;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = tx.blocking_send(Err(e));
                        return;
                    }
                }
            }
        });

        while let Some(chunk) = rx.recv().await {
            let bytes = chunk?;
            send.write_chunk(bytes).await.map_err(|_| Error::Offline)?;
        }
    }

    if stop_after.is_some_and(|limit| limit < size) {
        let _ = send.finish();
        return Err(Error::Offline);
    }

    send.finish().map_err(|_| Error::Offline)?;
    let done_bytes = match tokio::time::timeout(STREAM_TIMEOUT, read_frame(&mut recv)).await {
        Ok(Ok(Some(b))) => b,
        Ok(Ok(None)) => return Err(Error::Offline),
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => return Err(Error::Timeout),
    };
    let done_env = Envelope::from_cbor(&done_bytes)?;
    let done: StorageWriteDone = done_env.expect_body(types::STORAGE_WRITE_DONE)?;
    Ok(done)
}
