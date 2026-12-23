// SPDX-License-Identifier: MPL-2.0
//! Sending files: from what the user picked to the last byte, over dropped
//! connections.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;
use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        ErrorBody, FileEntry, FilesAccept, FilesOffer, RecordingMarker, StreamHeader, files, is_valid_folder,
        types,
    },
    read_frame, write_frame,
};
use iroh::endpoint::{ReadError, RecvStream, VarInt, WriteError};
use tokio_util::sync::CancellationToken;

use super::{
    Direction, FileSource, OutgoingFile, RECORDINGS_TOGGLE, REPLY_TIMEOUT, RETRY_FOR, Reporter, TOGGLE,
    Transfer, TransferFailure, TransferState, items, names::safe_file_name, new_id, queue::enqueue_outgoing,
    transfer_timeline_detail, transfer_timeline_title,
};
use crate::{Error, Result, events::NodeEvent, node::Shared, session::Session};

/// The sender reads ahead in blocks of this size, this many at a time, so
/// the disk is read while the network sends.
pub(super) const BLOCK: usize = 1024 * 1024;
const READ_AHEAD: usize = 8;

/// Starts sending files; progress and the outcome arrive as
/// [`NodeEvent::Transfer`]. Returns the transfer's ID.
pub(crate) async fn send(shared: &Arc<Shared>, peer: DeviceId, files: Vec<OutgoingFile>) -> Result<String> {
    enqueue_outgoing(shared, peer, files, false, Vec::new(), false).await
}

/// Starts sending a handed-off document that should open with the default app
/// on the receiving device once it arrives (`docs/protocol/files.md`).
pub(crate) async fn send_handoff(
    shared: &Arc<Shared>,
    peer: DeviceId,
    files: Vec<OutgoingFile>,
) -> Result<String> {
    let open_on_arrival = files.len() == 1
        && files[0].folder.is_none()
        && crate::handoff::is_safe_handoff_document(&files[0].name);
    enqueue_outgoing(shared, peer, files, false, Vec::new(), open_on_arrival).await
}

/// Starts sending photos requested via `photos.get`.
pub(crate) async fn send_photos_files(
    shared: &Arc<Shared>,
    peer: DeviceId,
    files: Vec<OutgoingFile>,
) -> Result<String> {
    send_inner(shared, peer, files, false, true, Vec::new(), false).await
}

/// Starts sending a voice recording and its markers (`docs/protocol/recorder.md`);
/// progress and the outcome arrive as [`NodeEvent::Transfer`]. Returns the transfer's ID.
pub(crate) async fn send_recording(
    shared: &Arc<Shared>,
    peer: DeviceId,
    mut file: OutgoingFile,
    markers: Vec<RecordingMarker>,
) -> Result<String> {
    file.folder = None;
    let clean_markers = sanitize_markers(markers);
    enqueue_outgoing(shared, peer, vec![file], true, clean_markers, false).await
}

fn sanitize_markers(markers: Vec<RecordingMarker>) -> Vec<RecordingMarker> {
    markers
        .into_iter()
        .take(files::MAX_MARKERS)
        .map(|m| {
            let label = m.label.and_then(|raw| {
                let mut clean: String = raw
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect::<String>()
                    .trim()
                    .to_owned();
                while clean.len() > files::MAX_MARKER_LABEL_BYTES {
                    clean.pop();
                }
                let trimmed = clean.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            });
            RecordingMarker { at_ms: m.at_ms, label }
        })
        .collect()
}

pub(crate) fn outgoing_target_path(path: &Path, folder: Option<&str>) -> String {
    if let Some(f) = folder {
        let depth = f.split('/').filter(|s| !s.is_empty()).count();
        let mut p = path;
        for _ in 0..depth {
            if let Some(parent) = p.parent() {
                p = parent;
            }
        }
        p.to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().into_owned()
    }
}

async fn send_inner(
    shared: &Arc<Shared>,
    peer: DeviceId,
    files: Vec<OutgoingFile>,
    recording: bool,
    is_photo: bool,
    markers: Vec<RecordingMarker>,
    open_on_arrival: bool,
) -> Result<String> {
    if files.is_empty() || files.len() > files::MAX_FILES || (recording && files.len() != 1) {
        return Err(Error::Protocol("send between 1 and 5000 files".into()));
    }
    if !shared.store.is_paired(&peer)? {
        if !recording && !is_photo && shared.localsend.has_peer(&peer) {
            return crate::localsend::send_files(shared, peer, files).await;
        }
        return Err(Error::NotPaired);
    }
    let toggle = if recording { RECORDINGS_TOGGLE } else { TOGGLE };
    if !shared.toggle_on(&peer, toggle) {
        return Err(Error::Denied);
    }
    let mut opened = Vec::with_capacity(files.len());
    let mut source_targets: Vec<String> = Vec::new();
    for file in files {
        if file.folder.as_deref().is_some_and(|f| !is_valid_folder(f)) {
            return Err(Error::Protocol("invalid folder name".into()));
        }
        let (size, digest, data_source) = match file.source {
            FileSource::Path(path) => {
                let target = outgoing_target_path(&path, file.folder.as_deref());
                if !source_targets.contains(&target) {
                    source_targets.push(target);
                }
                let path_to_hash = path.clone();
                let (size, digest) =
                    tokio::task::spawn_blocking(move || -> std::io::Result<(u64, String)> {
                        let handle = std::fs::File::open(&path_to_hash)?;
                        let (_handle, size, digest) = hash_whole_file(handle)?;
                        Ok((size, digest))
                    })
                    .await
                    .map_err(|e| Error::Internal(e.to_string()))??;
                (size, digest, OutgoingDataSource::Path(path))
            }
            FileSource::File(handle) => {
                let (handle, size, digest) = tokio::task::spawn_blocking(move || hash_whole_file(handle))
                    .await
                    .map_err(|e| Error::Internal(e.to_string()))??;
                (size, digest, OutgoingDataSource::File(tokio::fs::File::from_std(handle)))
            }
        };
        let entry =
            FileEntry { name: safe_file_name(&file.name), size, folder: file.folder, blake3: Some(digest) };
        opened.push((entry, data_source));
    }
    let entries: Vec<FileEntry> = opened.iter().map(|(entry, _)| entry.clone()).collect();
    let id = new_id();
    let open_on_arrival = open_on_arrival
        && !recording
        && entries.len() == 1
        && entries[0].folder.is_none()
        && crate::handoff::is_safe_handoff_document(&entries[0].name);
    // The whole offer has to fit in one frame.
    let offer = Envelope::new(
        files::OFFER,
        &FilesOffer {
            id: id.clone(),
            files: entries.clone(),
            recording,
            markers: markers.clone(),
            open_on_arrival,
        },
    )
    .map_err(|e| Error::Protocol(e.to_string()))?;
    if offer.to_cbor().len() > g7link_protocol::MAX_FRAME_LEN {
        return Err(Error::TooLarge);
    }
    let transfer = Transfer {
        id,
        device: peer,
        direction: Direction::Outgoing,
        names: items(&entries),
        files: entries.len(),
        total: entries.iter().map(|e| e.size).fold(0, u64::saturating_add),
        done: 0,
        state: TransferState::Waiting,
        recording,
        markers,
        open_on_arrival,
    };
    let id = transfer.id.clone();
    let tl_detail = if open_on_arrival {
        "Handoff".into()
    } else {
        transfer_timeline_detail(&entries, recording, &transfer.markers)
    };
    let tl_target = source_targets.join("\n");
    let tl_kind = if recording {
        crate::TimelineKind::Recording
    } else if is_photo {
        crate::TimelineKind::Photo
    } else {
        crate::TimelineKind::File
    };
    // The user's cancel only: shutting down interrupts a transfer (so it
    // can resume later), it doesn't cancel it.
    let cancel = CancellationToken::new();
    let mut pause_rx = shared.register_transfer_control(&id, peer, Direction::Outgoing, cancel.clone());
    let mut reporter = Reporter::new(shared.clone(), transfer);
    reporter.set(TransferState::Waiting);
    tokio::spawn(async move {
        if is_photo {
            // Let the `photos.sending` reply go out on the control stream first
            // so the requester can tag the transfer ID before it finishes.
            tokio::task::yield_now().await;
        }
        let state = send_until_done(&mut reporter, opened, &cancel, &mut pause_rx).await;
        if matches!(state, TransferState::Done { .. }) {
            let _ = reporter.shared.record_timeline(crate::timeline::NewTimelineEntry {
                kind: tl_kind,
                device_id: peer,
                device_name: reporter.shared.peer_name(&peer),
                incoming: false,
                timestamp: crate::now_unix(),
                title: transfer_timeline_title(&reporter.transfer.names),
                detail: tl_detail,
                target: tl_target,
                size_bytes: reporter.transfer.total,
                duration_secs: 0,
                ref_id: Some(reporter.transfer.id.clone()),
            });
        }
        reporter.set(state);
        reporter.shared.unregister_transfer(&reporter.transfer.id);
    });
    Ok(id)
}

pub(super) enum OutgoingDataSource {
    Path(PathBuf),
    File(tokio::fs::File),
}

pub(super) enum ReadSource {
    Path(PathBuf),
    File(std::fs::File),
}

pub(super) enum Attempt {
    Done,
    Cancelled,
    Paused,
    Fatal(TransferFailure),
    /// The connection failed; try again once it's back.
    Retry,
}

async fn send_until_done(
    reporter: &mut Reporter,
    mut files: Vec<(FileEntry, OutgoingDataSource)>,
    cancel: &CancellationToken,
    pause_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> TransferState {
    let peer = reporter.transfer.device;
    let shutdown = reporter.shared.cancel.clone();
    let mut give_up_at = Instant::now() + RETRY_FOR;
    loop {
        if cancel.is_cancelled() {
            return TransferState::Cancelled;
        }
        if shutdown.is_cancelled() {
            return TransferState::Failed(TransferFailure::Interrupted);
        }
        while *pause_rx.borrow_and_update() {
            if reporter.transfer.state != TransferState::Paused {
                reporter.set(TransferState::Paused);
            }
            tokio::select! {
                _ = cancel.cancelled() => return TransferState::Cancelled,
                _ = shutdown.cancelled() => return TransferState::Failed(TransferFailure::Interrupted),
                res = pause_rx.changed() => {
                    if res.is_err() {
                        return TransferState::Cancelled;
                    }
                }
            }
            give_up_at = Instant::now() + RETRY_FOR;
        }
        // Resumed: as in the queue's loop above.
        if reporter.transfer.state == TransferState::Paused {
            reporter.set(TransferState::Running);
        }
        let Some(session) = reporter.shared.session(&peer) else {
            if Instant::now() >= give_up_at {
                return TransferState::Failed(TransferFailure::Unreachable);
            }
            if reporter.transfer.state != TransferState::Waiting {
                reporter.set(TransferState::Waiting);
            }
            tokio::select! {
                _ = cancel.cancelled() => return TransferState::Cancelled,
                _ = shutdown.cancelled() => return TransferState::Failed(TransferFailure::Interrupted),
                Ok(()) = pause_rx.changed() => continue,
                _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
            }
        };
        let sent_before = reporter.transfer.done;
        match attempt(reporter, &session, &mut files, cancel, pause_rx).await {
            Attempt::Done => return TransferState::Done { saved: Vec::new() },
            Attempt::Cancelled => return TransferState::Cancelled,
            Attempt::Paused => {
                give_up_at = Instant::now() + RETRY_FOR;
                if reporter.shared.transfer_paused_by_attempt(&reporter.transfer.id)
                    && reporter.transfer.state != TransferState::Paused
                {
                    reporter.set(TransferState::Paused);
                }
            }
            Attempt::Fatal(failure) => return TransferState::Failed(failure),
            Attempt::Retry => {
                // Got further: give the device a fresh window to come back. A
                // device that keeps reconnecting without taking any bytes
                // doesn't keep the transfer going forever.
                if reporter.transfer.done > sent_before {
                    give_up_at = Instant::now() + RETRY_FOR;
                } else if Instant::now() >= give_up_at {
                    return TransferState::Failed(TransferFailure::Unreachable);
                }
                tracing::debug!(id = %reporter.transfer.id, "transfer interrupted; will resume");
                reporter.set(TransferState::Waiting);
                tokio::select! {
                    _ = cancel.cancelled() => return TransferState::Cancelled,
                    _ = shutdown.cancelled() => return TransferState::Failed(TransferFailure::Interrupted),
                    Ok(()) = pause_rx.changed() => {}
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
            }
        }
    }
}

pub(super) async fn wait_paused(rx: &mut tokio::sync::watch::Receiver<bool>) {
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

pub(super) async fn attempt(
    reporter: &mut Reporter,
    session: &Session,
    files: &mut [(FileEntry, OutgoingDataSource)],
    cancel: &CancellationToken,
    pause_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Attempt {
    let Ok((mut send, mut recv)) = session.conn.open_bi().await else { return Attempt::Retry };
    let header = StreamHeader { svc: files::SERVICE.into(), op: files::OP_SEND.into(), v: files::VERSION };
    let offer = FilesOffer {
        id: reporter.transfer.id.clone(),
        files: files.iter().map(|(entry, _)| entry.clone()).collect(),
        recording: reporter.transfer.recording,
        markers: reporter.transfer.markers.clone(),
        open_on_arrival: reporter.transfer.open_on_arrival,
    };
    let (Ok(header), Ok(offer)) =
        (Envelope::new(types::STREAM, &header), Envelope::new(files::OFFER, &offer))
    else {
        return Attempt::Fatal(TransferFailure::Other("can't encode the offer".into()));
    };
    if write_frame(&mut send, &header.to_cbor()).await.is_err()
        || write_frame(&mut send, &offer.to_cbor()).await.is_err()
    {
        return Attempt::Retry;
    }
    let have = match read_reply(&mut recv, cancel, pause_rx).await {
        Reply::Envelope(env) if env.t == files::ACCEPT => match env.body::<FilesAccept>() {
            Ok(accept) if accept.have.len() == files.len() => accept.have,
            _ => return Attempt::Fatal(TransferFailure::Other("bad answer to the offer".into())),
        },
        Reply::Envelope(env) => return refused(&env),
        Reply::Cancelled => {
            let _ = send.reset(VarInt::from_u32(files::CANCELLED));
            return Attempt::Cancelled;
        }
        Reply::Paused => {
            let _ = send.reset(VarInt::from_u32(files::PAUSED));
            let _ = recv.stop(VarInt::from_u32(files::PAUSED));
            return Attempt::Paused;
        }
        Reply::Failed => return Attempt::Retry,
    };

    let mut done: u64 = files.iter().zip(&have).map(|((entry, _), have)| (*have).min(entry.size)).sum();
    reporter.transfer.done = done;
    if reporter.update_queue && done > 0 {
        let files_done = reporter.files_completed(done);
        let _ = reporter.shared.store.update_queue_progress(&reporter.transfer.id, done, files_done);
        reporter.shared.emit(NodeEvent::QueueChanged);
    }
    reporter.set(TransferState::Running);
    // What's left of each file, read on a thread of its own that keeps a
    // few blocks ready; it stops when this attempt ends and drops them.
    let mut plan = Vec::with_capacity(files.len());
    for ((entry, source), have) in files.iter().zip(&have) {
        let start = (*have).min(entry.size);
        let read_source = match source {
            OutgoingDataSource::Path(path) => ReadSource::Path(path.clone()),
            OutgoingDataSource::File(file) => {
                let Ok(clone) = file.try_clone().await else {
                    return Attempt::Fatal(TransferFailure::Other("can't read a file".into()));
                };
                ReadSource::File(clone.into_std().await)
            }
        };
        plan.push((read_source, start, entry.size - start));
    }
    let (blocks, mut ready) = tokio::sync::mpsc::channel(READ_AHEAD);
    tokio::task::spawn_blocking(move || read_ahead(plan, &blocks));
    loop {
        if *pause_rx.borrow_and_update() {
            let _ = send.reset(VarInt::from_u32(files::PAUSED));
            let _ = recv.stop(VarInt::from_u32(files::PAUSED));
            return Attempt::Paused;
        }
        let block = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = send.reset(VarInt::from_u32(files::CANCELLED));
                return Attempt::Cancelled;
            }
            _ = wait_paused(pause_rx) => {
                let _ = send.reset(VarInt::from_u32(files::PAUSED));
                let _ = recv.stop(VarInt::from_u32(files::PAUSED));
                return Attempt::Paused;
            }
            block = ready.recv() => block,
        };
        let block = match block {
            None => break,
            Some(Ok(block)) => block,
            Some(Err(failure)) => return Attempt::Fatal(failure),
        };
        let n = block.len() as u64;
        let written = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = send.reset(VarInt::from_u32(files::CANCELLED));
                return Attempt::Cancelled;
            }
            _ = wait_paused(pause_rx) => {
                let _ = send.reset(VarInt::from_u32(files::PAUSED));
                let _ = recv.stop(VarInt::from_u32(files::PAUSED));
                return Attempt::Paused;
            }
            written = send.write_chunk(block) => written,
        };
        if let Err(e) = written {
            return match e {
                WriteError::Stopped(code) => stopped(code),
                _ => Attempt::Retry,
            };
        }
        done += n;
        reporter.progress(done);
    }
    if *pause_rx.borrow_and_update() {
        let _ = send.reset(VarInt::from_u32(files::PAUSED));
        let _ = recv.stop(VarInt::from_u32(files::PAUSED));
        return Attempt::Paused;
    }
    if send.finish().is_err() {
        return Attempt::Retry;
    }
    // Written isn't sent: QUIC holds megabytes, which take minutes on a slow link.
    // The receiver's answer can only be due once it has them. A connection
    // that dies ends this wait, as does the receiver stopping the stream.
    tokio::select! {
        _ = cancel.cancelled() => {
            let _ = send.reset(VarInt::from_u32(files::CANCELLED));
            return Attempt::Cancelled;
        }
        _ = wait_paused(pause_rx) => {
            let _ = send.reset(VarInt::from_u32(files::PAUSED));
            let _ = recv.stop(VarInt::from_u32(files::PAUSED));
            return Attempt::Paused;
        }
        _ = send.stopped() => {}
    }
    match read_reply(&mut recv, cancel, pause_rx).await {
        Reply::Envelope(env) if env.t == files::DONE => Attempt::Done,
        Reply::Envelope(env) => refused(&env),
        Reply::Cancelled => Attempt::Cancelled,
        Reply::Paused => {
            let _ = send.reset(VarInt::from_u32(files::PAUSED));
            let _ = recv.stop(VarInt::from_u32(files::PAUSED));
            Attempt::Paused
        }
        Reply::Failed => Attempt::Retry,
    }
}

/// What a stream reset with `code` by the receiver means.
fn stopped(code: VarInt) -> Attempt {
    match u32::try_from(code.into_inner()).unwrap_or(u32::MAX) {
        files::CANCELLED => Attempt::Cancelled,
        files::PAUSED => Attempt::Paused,
        c if c == ErrorCode::Busy.close_code() => Attempt::Fatal(TransferFailure::NoSpace),
        c if c == ErrorCode::Denied.close_code() => Attempt::Fatal(TransferFailure::Denied),
        _ => Attempt::Retry,
    }
}

/// What a refusal from the receiver means for this attempt. A receiver with
/// too many streams open at once says BUSY too, but that passes: it's tried
/// again, never taken for a full disk.
fn refused(env: &Envelope) -> Attempt {
    match env.body::<ErrorBody>() {
        Ok(ErrorBody { code: ErrorCode::Busy, msg: Some(msg) })
            if msg == crate::session::TOO_MANY_STREAMS =>
        {
            Attempt::Retry
        }
        _ => Attempt::Fatal(refusal(env)),
    }
}

fn refusal(env: &Envelope) -> TransferFailure {
    match env.body::<ErrorBody>() {
        Ok(ErrorBody { code: ErrorCode::Denied, .. }) => TransferFailure::Denied,
        Ok(ErrorBody { code: ErrorCode::Busy, .. }) => TransferFailure::NoSpace,
        Ok(ErrorBody { code: ErrorCode::BadMessage, msg: Some(m) })
            if m.to_ascii_lowercase().contains("integrity") =>
        {
            TransferFailure::Integrity
        }
        Ok(ErrorBody { code, .. }) => TransferFailure::Other(format!("refused: {code}")),
        Err(_) => TransferFailure::Other(format!("unexpected {}", env.t)),
    }
}

enum Reply {
    Envelope(Envelope),
    Cancelled,
    Paused,
    Failed,
}

async fn read_reply(
    recv: &mut RecvStream,
    cancel: &CancellationToken,
    pause_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Reply {
    if *pause_rx.borrow_and_update() {
        return Reply::Paused;
    }
    let frame = tokio::select! {
        _ = cancel.cancelled() => return Reply::Cancelled,
        _ = wait_paused(pause_rx) => return Reply::Paused,
        frame = tokio::time::timeout(REPLY_TIMEOUT, read_frame(recv)) => frame,
    };
    match frame {
        Ok(Ok(Some(bytes))) => Envelope::from_cbor(&bytes).map_or(Reply::Failed, Reply::Envelope),
        Ok(Err(g7link_protocol::ProtocolError::Io(e))) if is_cancel(&e) => Reply::Cancelled,
        Ok(Err(g7link_protocol::ProtocolError::Io(e))) if is_pause(&e) => Reply::Paused,
        _ => Reply::Failed,
    }
}

/// Whether an I/O error from a stream is the other side cancelling.
fn is_cancel(e: &std::io::Error) -> bool {
    e.get_ref().and_then(|inner| inner.downcast_ref::<ReadError>()).is_some_and(
        |r| matches!(r, ReadError::Reset(code) if code.into_inner() == u64::from(files::CANCELLED)),
    )
}

/// Whether an I/O error from a stream is the other side pausing.
fn is_pause(e: &std::io::Error) -> bool {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<ReadError>())
        .is_some_and(|r| matches!(r, ReadError::Reset(code) if code.into_inner() == u64::from(files::PAUSED)))
}

/// A file's size and BLAKE3 digest (hex), read from the start; the file is
/// handed back rewound, ready to send.
pub(crate) fn hash_whole_file(mut f: std::fs::File) -> std::io::Result<(std::fs::File, u64, String)> {
    use std::io::{Seek, SeekFrom};
    let size = f.metadata()?.len();
    f.seek(SeekFrom::Start(0))?;
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(&mut f)?;
    f.seek(SeekFrom::Start(0))?;
    Ok((f, size, hasher.finalize().to_hex().to_string()))
}

#[allow(clippy::too_many_arguments)]
/// Reads each file's remaining bytes, from where the receiver is, in
/// blocks; stops early when the sending side is gone.
pub(super) fn read_ahead(
    plan: Vec<(ReadSource, u64, u64)>,
    blocks: &tokio::sync::mpsc::Sender<std::result::Result<Bytes, TransferFailure>>,
) {
    for (source, mut at, mut left) in plan {
        // Read by position (never through a shared cursor): an older attempt's
        // reader may still hold the same open file.
        let file = match source {
            ReadSource::Path(path) => match std::fs::File::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    let failure = TransferFailure::Other(format!("can't read a file: {}", e.kind()));
                    let _ = blocks.blocking_send(Err(failure));
                    return;
                }
            },
            ReadSource::File(f) => f,
        };
        while left > 0 {
            let mut block = vec![0u8; BLOCK.min(usize::try_from(left).unwrap_or(usize::MAX))];
            if let Err(e) = read_exact_at(&file, &mut block, at) {
                let failure = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    TransferFailure::Other("a file got shorter while sending".into())
                } else {
                    TransferFailure::Other(format!("can't read a file: {}", e.kind()))
                };
                let _ = blocks.blocking_send(Err(failure));
                return;
            }
            at += block.len() as u64;
            left -= block.len() as u64;
            if blocks.blocking_send(Ok(Bytes::from(block))).is_err() {
                return;
            }
        }
    }
}

/// Fills `block` from `at`, whatever the file's position is. Handles from
/// `try_clone` share one position, and a reader from an attempt that just ended
/// can still be going: moving it under the next one would send the wrong bytes.
fn read_exact_at(file: &std::fs::File, block: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, block, at)
}
