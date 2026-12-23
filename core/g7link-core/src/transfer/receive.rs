// SPDX-License-Identifier: MPL-2.0
//! Receiving files: the offer, resuming, and writing what comes to part files.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        FilesAccept, FilesOffer,
        files::{self, RECORDER},
    },
    read_frame, write_frame,
};
use iroh::endpoint::{ReadError, RecvStream, SendStream, VarInt};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::{
    Direction, RECORDINGS_TOGGLE, REPLY_TIMEOUT, Reporter, TOGGLE, Transfer, TransferFailure, TransferState,
    items,
    saving::{SPACE_MARGIN, free_space, store},
    send::wait_paused,
    take_photo_transfer, take_quiet_transfer, transfer_timeline_detail, transfer_timeline_title,
};
use crate::node::Shared;

const CHUNK: usize = 256 * 1024;
/// The receiver writes the disk in pieces this large (QUIC delivers a few
/// kilobytes at a time).
const WRITE_BUFFER: usize = 4 * 1024 * 1024;

async fn refuse(send: &mut SendStream, code: ErrorCode, msg: &str) {
    let _ = write_frame(send, &Envelope::error(code, msg).to_cbor()).await;
    let _ = send.finish();
}

fn hash_file_prefix(path: &Path, mut left: u64) -> std::io::Result<blake3::Hasher> {
    use std::io::Read;
    let mut hasher = blake3::Hasher::new();
    if left == 0 {
        return Ok(hasher);
    }
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    while left > 0 {
        let to_read = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = f.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "part file shorter than expected",
            ));
        }
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(hasher)
}

/// Holds an incoming transfer's turn on its part files (`Shared::incoming_turn`).
pub(crate) struct IncomingTurn {
    pub(crate) shared: Arc<Shared>,
    pub(crate) id: String,
    /// Fires when a newer attempt at this transfer arrives.
    pub(crate) stop: CancellationToken,
    pub(crate) held: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for IncomingTurn {
    fn drop(&mut self) {
        let mut turns = self.shared.incoming_turns.lock().unwrap_or_else(|e| e.into_inner());
        self.held = None;
        // Nobody else holds or waits for it: the entry can go.
        if turns.get(&self.id).is_some_and(|(lock, _)| Arc::strong_count(lock) == 1) {
            turns.remove(&self.id);
        }
    }
}

/// The newest transfers that arrived whole. A sender that didn't hear so (its
/// `files.done` got lost, or took too long) offers the same one again: it's
/// told, and nothing is saved twice.
#[derive(Debug, Default)]
pub(crate) struct Received(pub(super) std::collections::VecDeque<(DeviceId, String, blake3::Hash)>);

impl Received {
    pub(super) const MAX: usize = 512;

    pub(super) fn add(&mut self, peer: DeviceId, offer: &FilesOffer) {
        if self.0.len() == Self::MAX {
            self.0.pop_front();
        }
        self.0.push_back((peer, offer.id.clone(), Self::names_and_sizes(offer)));
    }

    pub(super) fn has(&self, peer: DeviceId, offer: &FilesOffer) -> bool {
        self.0.iter().any(|(from, id, files)| {
            *from == peer && *id == offer.id && *files == Self::names_and_sizes(offer)
        })
    }

    /// An `id` names the same files every time; one that doesn't is another transfer.
    fn names_and_sizes(offer: &FilesOffer) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new();
        for file in &offer.files {
            for part in [file.folder.as_deref().unwrap_or_default(), file.name.as_str()] {
                hasher.update(&(part.len() as u64).to_le_bytes()).update(part.as_bytes());
            }
            hasher.update(&file.size.to_le_bytes());
        }
        hasher.finalize()
    }
}

/// Answers an offer of files that are already here: nothing to send, done.
async fn already_received(offer: &FilesOffer, send: &mut SendStream, recv: &mut RecvStream) {
    let have = offer.files.iter().map(|f| f.size).collect();
    let Ok(accept) = Envelope::new(files::ACCEPT, &FilesAccept { have }) else { return };
    if write_frame(send, &accept.to_cbor()).await.is_err() {
        return;
    }
    // The sender ends its side with nothing on it.
    let _ = tokio::time::timeout(REPLY_TIMEOUT, recv.read_to_end(0)).await;
    let _ = write_frame(send, &Envelope::empty(files::DONE).to_cbor()).await;
    let _ = send.finish();
    let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
}

pub(super) async fn receive(shared: Arc<Shared>, peer: DeviceId, mut send: SendStream, mut recv: RecvStream) {
    let offer = match tokio::time::timeout(REPLY_TIMEOUT, read_frame(&mut recv)).await {
        Ok(Ok(Some(bytes))) => {
            Envelope::from_cbor(&bytes).ok().and_then(|e| e.expect_body::<FilesOffer>(files::OFFER).ok())
        }
        _ => None,
    };
    let Some(offer) = offer.filter(FilesOffer::is_valid) else {
        return refuse(&mut send, ErrorCode::BadMessage, "invalid offer").await;
    };
    if offer.recording {
        if !shared.we_offer(RECORDER) {
            return refuse(&mut send, ErrorCode::Unsupported, "recordings aren't supported").await;
        }
        if !shared.toggle_on(&peer, RECORDINGS_TOGGLE) {
            return refuse(&mut send, ErrorCode::Denied, "recordings are off for this device").await;
        }
    } else if !shared.toggle_on(&peer, TOGGLE) {
        return refuse(&mut send, ErrorCode::Denied, "files are off for this device").await;
    }
    // Before looking at what's on disk: the attempt before this one may still be writing.
    let turn = shared.incoming_turn(&offer.id).await;
    let received = shared.received.lock().unwrap_or_else(|e| e.into_inner()).has(peer, &offer);
    if received {
        tracing::debug!(id = %offer.id, "offered again after it arrived");
        return already_received(&offer, &mut send, &mut recv).await;
    }
    let dir = shared.incoming_dir().join(peer.to_string()).join(&offer.id);
    if let Err(e) = tokio::fs::create_dir_all(&dir).await {
        tracing::warn!(error = %e, "can't store incoming files");
        return refuse(&mut send, ErrorCode::Internal, "can't store files").await;
    }
    let part = |i: usize| dir.join(format!("{i}.part"));
    let mut have = Vec::with_capacity(offer.files.len());
    for (i, file) in offer.files.iter().enumerate() {
        let p = part(i);
        let len = tokio::fs::metadata(&p).await.map(|m| m.len()).unwrap_or(0);
        let valid_len = if len == file.size && file.size > 0 {
            if let Some(expected) = file.blake3.clone() {
                let matches = tokio::task::spawn_blocking(move || {
                    hash_file_prefix(&p, len).map(|h| h.finalize().to_hex().to_string())
                })
                .await
                .ok()
                .and_then(std::result::Result::ok)
                .is_some_and(|actual| actual.eq_ignore_ascii_case(&expected));
                if matches { file.size } else { 0 }
            } else {
                file.size
            }
        } else {
            len.min(file.size)
        };
        have.push(valid_len);
    }
    // What's still to come has to fit where it's received and where it's
    // saved; a transfer that runs out of room partway helps nobody. The
    // sender reads Busy as "not enough space" (TransferFailure::NoSpace).
    let to_come = offer.total_size().saturating_sub(have.iter().sum());
    let fits = |at: &Path| free_space(at).is_none_or(|free| free >= to_come.saturating_add(SPACE_MARGIN));
    if !fits(&dir) || !fits(&shared.downloads_dir) {
        tracing::warn!(bytes = to_come, "not enough space for incoming files");
        return refuse(&mut send, ErrorCode::Busy, "not enough space").await;
    }
    let Ok(accept) = Envelope::new(files::ACCEPT, &FilesAccept { have: have.clone() }) else { return };
    if write_frame(&mut send, &accept.to_cbor()).await.is_err() {
        return;
    }

    let cancel = CancellationToken::new();
    let mut pause_rx = shared.register_transfer_control(&offer.id, peer, Direction::Incoming, cancel.clone());
    let open_on_arrival = offer.open_on_arrival
        && !offer.recording
        && offer.files.len() == 1
        && offer.files[0].folder.is_none()
        && crate::handoff::is_safe_handoff_document(&offer.files[0].name);
    let transfer = Transfer {
        id: offer.id.clone(),
        device: peer,
        direction: Direction::Incoming,
        names: items(&offer.files),
        files: offer.files.len(),
        total: offer.total_size(),
        done: have.iter().sum(),
        state: TransferState::Running,
        recording: offer.recording,
        markers: offer.markers.clone(),
        open_on_arrival,
    };
    let mut reporter = Reporter::new(shared.clone(), transfer);
    reporter.set(TransferState::Running);
    let state = match receive_bytes(
        &mut reporter,
        &offer,
        &have,
        &part,
        &mut send,
        &mut recv,
        &cancel,
        &mut pause_rx,
        &turn.stop,
    )
    .await
    {
        // Paused just as the last bytes came in: tell the sender, which is
        // waiting for the confirmation, as any other pause does.
        Ok(()) if *pause_rx.borrow() => {
            let _ = recv.stop(VarInt::from_u32(files::PAUSED));
            let _ = send.reset(VarInt::from_u32(files::PAUSED));
            TransferState::Paused
        }
        Ok(()) => match store(&shared, &offer, &part, &dir).await {
            Ok(saved) => {
                shared.received.lock().unwrap_or_else(|e| e.into_inner()).add(peer, &offer);
                let _ = write_frame(&mut send, &Envelope::empty(files::DONE).to_cbor()).await;
                let _ = send.finish();
                // Let the confirmation reach the sender before the stream goes.
                let _ = tokio::time::timeout(Duration::from_secs(2), send.stopped()).await;
                let kind = if offer.recording {
                    crate::TimelineKind::Recording
                } else if take_photo_transfer(&offer.id) {
                    crate::TimelineKind::Photo
                } else {
                    crate::TimelineKind::File
                };
                let detail = if kind == crate::TimelineKind::Photo {
                    match offer.files.len() {
                        1 => "Photo".into(),
                        n => format!("{n} photos"),
                    }
                } else if open_on_arrival {
                    "Handoff".into()
                } else {
                    transfer_timeline_detail(&offer.files, offer.recording, &offer.markers)
                };
                let target =
                    saved.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
                if !take_quiet_transfer(&offer.id) {
                    let _ = shared.record_timeline(crate::timeline::NewTimelineEntry {
                        kind,
                        device_id: peer,
                        device_name: shared.peer_name(&peer),
                        incoming: true,
                        timestamp: crate::now_unix(),
                        title: transfer_timeline_title(&reporter.transfer.names),
                        detail,
                        target,
                        size_bytes: reporter.transfer.total,
                        duration_secs: 0,
                        ref_id: Some(offer.id.clone()),
                    });
                }
                TransferState::Done { saved }
            }
            Err(e) => {
                tracing::warn!(error = %e, "can't save received files");
                refuse(&mut send, ErrorCode::Internal, "can't save files").await;
                TransferState::Failed(TransferFailure::Other(format!("can't save: {}", e.kind())))
            }
        },
        Err(state) => {
            if state == TransferState::Cancelled {
                let _ = take_photo_transfer(&offer.id);
                let _ = take_quiet_transfer(&offer.id);
                let _ = tokio::fs::remove_dir_all(&dir).await;
                if let Some(parent) = dir.parent() {
                    let _ = tokio::fs::remove_dir(parent).await;
                }
            }
            state
        }
    };
    if state == TransferState::Paused {
        reporter.transfer.state = TransferState::Paused;
        shared.mark_transfer_paused(&offer.id, reporter.transfer.clone());
        reporter.set(TransferState::Paused);
        return;
    }
    reporter.set(state);
    shared.unregister_transfer(&offer.id);
}

#[allow(clippy::too_many_arguments)]
async fn receive_bytes(
    reporter: &mut Reporter,
    offer: &FilesOffer,
    have: &[u64],
    part: &impl Fn(usize) -> PathBuf,
    send: &mut SendStream,
    recv: &mut RecvStream,
    cancel: &CancellationToken,
    pause_rx: &mut tokio::sync::watch::Receiver<bool>,
    superseded: &CancellationToken,
) -> std::result::Result<(), TransferState> {
    let mut done: u64 = have.iter().sum();
    for (i, (file, have)) in offer.files.iter().zip(have).enumerate() {
        let part_path = part(i);
        let mut out =
            tokio::fs::OpenOptions::new().create(true).append(true).open(&part_path).await.map_err(|e| {
                TransferState::Failed(TransferFailure::Other(format!("can't write: {}", e.kind())))
            })?;
        // A part file longer than `have` (it changed or failed a prior check) starts from `have`.
        if *have < out.metadata().await.map(|m| m.len()).unwrap_or(0) {
            // Appending after leftover bytes would put this file's data in the wrong place.
            out.set_len(*have).await.map_err(|e| {
                TransferState::Failed(TransferFailure::Other(format!("can't truncate: {}", e.kind())))
            })?;
        }
        let mut hasher = if file.blake3.is_some() {
            let have_bytes = *have;
            let p = part_path.clone();
            let seeded = tokio::task::spawn_blocking(move || hash_file_prefix(&p, have_bytes))
                .await
                .map_err(|e| TransferState::Failed(TransferFailure::Other(e.to_string())))?
                .map_err(|e| {
                    TransferState::Failed(TransferFailure::Other(format!("can't read part: {}", e.kind())))
                })?;
            Some(seeded)
        } else {
            None
        };
        // Gathered in memory and written in large pieces. Progress counts
        // what's on disk, which is also where a resumed transfer continues.
        let mut pending: Vec<u8> = Vec::with_capacity(WRITE_BUFFER);
        let mut left = file.size - have;
        while left > 0 {
            if *pause_rx.borrow_and_update() {
                if write_out(&mut out, &mut pending, recv).await.is_ok() {
                    reporter.progress(done);
                }
                let _ = recv.stop(VarInt::from_u32(files::PAUSED));
                let _ = send.reset(VarInt::from_u32(files::PAUSED));
                return Err(TransferState::Paused);
            }
            let max = CHUNK.min(usize::try_from(left).unwrap_or(usize::MAX));
            let chunk = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = recv.stop(VarInt::from_u32(files::CANCELLED));
                    let _ = send.reset(VarInt::from_u32(files::CANCELLED));
                    return Err(TransferState::Cancelled);
                }
                // A newer attempt at this transfer is waiting for the part file.
                _ = superseded.cancelled() => {
                    if write_out(&mut out, &mut pending, recv).await.is_ok() {
                        reporter.progress(done);
                    }
                    return Err(TransferState::Waiting);
                }
                _ = wait_paused(pause_rx) => {
                    if write_out(&mut out, &mut pending, recv).await.is_ok() {
                        reporter.progress(done);
                    }
                    let _ = recv.stop(VarInt::from_u32(files::PAUSED));
                    let _ = send.reset(VarInt::from_u32(files::PAUSED));
                    return Err(TransferState::Paused);
                }
                chunk = recv.read_chunk(max) => chunk,
            };
            let bytes = match chunk {
                Ok(Some(bytes)) => bytes,
                Err(ReadError::Reset(code)) if code.into_inner() == u64::from(files::CANCELLED) => {
                    return Err(TransferState::Cancelled);
                }
                Err(ReadError::Reset(code)) if code.into_inner() == u64::from(files::PAUSED) => {
                    if write_out(&mut out, &mut pending, recv).await.is_ok() {
                        reporter.progress(done);
                    }
                    return Err(TransferState::Paused);
                }
                // The stream or connection ended early: keep what arrived;
                // the sender resumes from there when it's back.
                Ok(None) | Err(_) => {
                    if write_out(&mut out, &mut pending, recv).await.is_ok() {
                        reporter.progress(done);
                    }
                    return Err(TransferState::Waiting);
                }
            };
            if let Some(ref mut h) = hasher {
                h.update(&bytes);
            }
            left -= bytes.len() as u64;
            done += bytes.len() as u64;
            pending.extend_from_slice(&bytes);
            if pending.len() >= WRITE_BUFFER || left == 0 {
                write_out(&mut out, &mut pending, recv).await?;
                reporter.progress(done);
            }
        }
        if let (Some(expected), Some(h)) = (file.blake3.as_deref(), hasher.take()) {
            let actual = h.finalize().to_hex();
            if !actual.as_str().eq_ignore_ascii_case(expected) {
                refuse(send, ErrorCode::BadMessage, "blake3 integrity check failed").await;
                return Err(TransferState::Failed(TransferFailure::Integrity));
            }
            // A resumed file was hashed partly from disk and partly as it
            // arrived: check what's actually there before it's saved.
            if *have > 0 {
                let (p, size, want) = (part_path.clone(), file.size, expected.to_owned());
                let on_disk = tokio::task::spawn_blocking(move || {
                    hash_file_prefix(&p, size).map(|h| h.finalize().to_hex().to_string())
                })
                .await
                .ok()
                .and_then(std::result::Result::ok)
                .is_some_and(|actual| actual.eq_ignore_ascii_case(&want));
                if !on_disk {
                    refuse(send, ErrorCode::BadMessage, "blake3 integrity check failed").await;
                    return Err(TransferState::Failed(TransferFailure::Integrity));
                }
            }
        }
    }
    Ok(())
}

/// Writes what's gathered; a failure stops the stream and says why.
async fn write_out(
    out: &mut tokio::fs::File,
    pending: &mut Vec<u8>,
    recv: &mut RecvStream,
) -> std::result::Result<(), TransferState> {
    let written = out.write_all(pending).await;
    let written = match written {
        Ok(()) => out.flush().await,
        Err(e) => Err(e),
    };
    pending.clear();
    written.map_err(|e| {
        let no_space = e.kind() == std::io::ErrorKind::StorageFull;
        let code = if no_space { ErrorCode::Busy } else { ErrorCode::Internal };
        let _ = recv.stop(VarInt::from_u32(code.close_code()));
        TransferState::Failed(if no_space {
            TransferFailure::NoSpace
        } else {
            TransferFailure::Other(format!("can't write: {}", e.kind()))
        })
    })
}
