// SPDX-License-Identifier: MPL-2.0
//! The files waiting to be sent: queued until their device is there, then
//! delivered.

use std::{sync::Arc, time::Duration};

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{FileEntry, FilesControl, FilesOffer, RecordingMarker, files, is_valid_folder, types},
};
use tokio_util::sync::CancellationToken;

use super::{
    Direction, FileSource, OutgoingFile, RECORDINGS_TOGGLE, Reporter, TOGGLE, Transfer, TransferFailure,
    TransferState, cleanup_staging_id, items,
    names::{safe_file_name, storable_name},
    new_id,
    send::{Attempt, OutgoingDataSource, attempt, hash_whole_file, outgoing_target_path},
    transfer_timeline_detail, transfer_timeline_title,
};
use crate::{Error, Result, events::NodeEvent, node::Shared};

pub(super) async fn enqueue_outgoing(
    shared: &Arc<Shared>,
    peer: DeviceId,
    files: Vec<OutgoingFile>,
    recording: bool,
    markers: Vec<RecordingMarker>,
    open_on_arrival: bool,
) -> Result<String> {
    if files.is_empty() || files.len() > files::MAX_FILES || (recording && files.len() != 1) {
        return Err(Error::Protocol("send between 1 and 5000 files".into()));
    }
    if !shared.store.is_paired(&peer)? {
        if !recording && shared.localsend.has_peer(&peer) {
            return crate::localsend::send_files(shared, peer, files).await;
        }
        return Err(Error::NotPaired);
    }
    let toggle = if recording { RECORDINGS_TOGGLE } else { TOGGLE };
    if !shared.toggle_on(&peer, toggle) {
        return Err(Error::Denied);
    }

    let id = new_id();
    let mut specs = Vec::with_capacity(files.len());
    let mut entries = Vec::with_capacity(files.len());

    for (idx, file) in files.into_iter().enumerate() {
        if file.folder.as_deref().is_some_and(|f| !is_valid_folder(f)) {
            cleanup_staging_id(shared, &id);
            return Err(Error::Protocol("invalid folder name".into()));
        }
        let clean_name = safe_file_name(&file.name);
        match file.source {
            FileSource::Path(path) => {
                let path_for_meta = path.clone();
                let meta_res = tokio::task::spawn_blocking(move || -> std::io::Result<(u64, i64)> {
                    let opened_file = std::fs::File::open(&path_for_meta)?;
                    let meta = opened_file.metadata()?;
                    Ok((meta.len(), crate::file_mtime_ms(&meta)))
                })
                .await
                .map_err(|e| Error::Internal(e.to_string()));
                let (size, mtime_ms) = match meta_res {
                    Ok(Ok(v)) => v,
                    Ok(Err(e)) => {
                        cleanup_staging_id(shared, &id);
                        return Err(e.into());
                    }
                    Err(e) => {
                        cleanup_staging_id(shared, &id);
                        return Err(e);
                    }
                };
                specs.push(crate::QueuedFileSpec {
                    path,
                    name: clean_name.clone(),
                    folder: file.folder.clone(),
                    size,
                    mtime_ms,
                    staged: false,
                });
                entries.push(FileEntry {
                    name: clean_name,
                    size,
                    folder: file.folder,
                    blake3: Some("0".repeat(64)),
                });
            }
            FileSource::File(handle) => {
                let stage_dir = shared.queue_staging_dir().join(&id);
                let stage_path = stage_dir.join(format!("{idx}_{}", storable_name(&clean_name)));
                let stage_path_clone = stage_path.clone();
                let staged_res = tokio::task::spawn_blocking(move || -> std::io::Result<(u64, i64)> {
                    use std::io::{Seek, SeekFrom, Write};
                    std::fs::create_dir_all(&stage_dir)?;
                    let mut src = handle;
                    let _ = src.seek(SeekFrom::Start(0));
                    let mut dst = std::fs::File::create(&stage_path_clone)?;
                    std::io::copy(&mut src, &mut dst)?;
                    dst.flush()?;
                    let meta = dst.metadata()?;
                    Ok((meta.len(), crate::file_mtime_ms(&meta)))
                })
                .await
                .map_err(|e| Error::Internal(e.to_string()));
                let (size, mtime_ms) = match staged_res {
                    Ok(Ok(v)) => v,
                    Ok(Err(e)) => {
                        cleanup_staging_id(shared, &id);
                        return Err(e.into());
                    }
                    Err(e) => {
                        cleanup_staging_id(shared, &id);
                        return Err(e);
                    }
                };
                specs.push(crate::QueuedFileSpec {
                    path: stage_path,
                    name: clean_name.clone(),
                    folder: file.folder.clone(),
                    size,
                    mtime_ms,
                    staged: true,
                });
                entries.push(FileEntry {
                    name: clean_name,
                    size,
                    folder: file.folder,
                    blake3: Some("0".repeat(64)),
                });
            }
        }
    }

    let open_on_arrival = open_on_arrival
        && !recording
        && entries.len() == 1
        && entries[0].folder.is_none()
        && crate::handoff::is_safe_handoff_document(&entries[0].name);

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
    .map_err(|e| {
        cleanup_staging_id(shared, &id);
        Error::Protocol(e.to_string())
    })?;
    if offer.to_cbor().len() > g7link_protocol::MAX_FRAME_LEN {
        cleanup_staging_id(shared, &id);
        return Err(Error::TooLarge);
    }

    let payload = if recording {
        let spec =
            specs.into_iter().next().ok_or_else(|| Error::Protocol("missing recording file".into()))?;
        crate::QueuePayload::Recording { file: spec, markers: markers.clone() }
    } else if open_on_arrival {
        let spec = specs.into_iter().next().ok_or_else(|| Error::Protocol("missing handoff file".into()))?;
        crate::QueuePayload::HandoffDocument { file: spec, position_json: None }
    } else if specs.iter().any(|s| s.folder.is_some()) {
        let root_name = specs
            .iter()
            .find_map(|s| s.folder.as_deref().map(|f| f.split('/').next().unwrap_or(f).to_owned()))
            .unwrap_or_else(|| "Folder".into());
        crate::QueuePayload::Folder { root_name, files: specs }
    } else {
        crate::QueuePayload::Files { files: specs }
    };

    if let Err(e) = shared.store.enqueue_send_item(&id, &peer, &payload, None, crate::now_unix_ms()) {
        cleanup_staging_id(shared, &id);
        return Err(e);
    }

    let cancel = CancellationToken::new();
    let _ = shared.register_transfer_control(&id, peer, Direction::Outgoing, cancel);

    let transfer = Transfer {
        id: id.clone(),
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
    shared.emit(NodeEvent::QueueChanged);
    shared.emit(NodeEvent::Transfer(transfer));
    shared.queue_notify.notify_waiters();
    Ok(id)
}

fn failure_reason_string(failure: &TransferFailure) -> String {
    match failure {
        TransferFailure::Denied => "Refused by receiving device".into(),
        TransferFailure::Unreachable => "Device unreachable".into(),
        TransferFailure::NoSpace => "Not enough storage space on receiving device".into(),
        TransferFailure::Interrupted => "Interrupted by shutdown".into(),
        TransferFailure::Integrity => "BLAKE3 integrity check failed".into(),
        TransferFailure::Other(msg) => msg.clone(),
    }
}

pub(crate) async fn deliver_queued_files(
    shared: &Arc<Shared>,
    item: &crate::QueueItem,
    payload: &crate::QueuePayload,
) {
    let (specs, recording, markers, open_on_arrival) = match payload {
        crate::QueuePayload::Files { files } => (files.clone(), false, Vec::new(), false),
        crate::QueuePayload::Folder { files, .. } => (files.clone(), false, Vec::new(), false),
        crate::QueuePayload::HandoffDocument { file, .. } => (vec![file.clone()], false, Vec::new(), true),
        crate::QueuePayload::Recording { file, markers } => {
            (vec![file.clone()], true, markers.clone(), false)
        }
        _ => return,
    };

    let peer = item.peer;
    let prelim_entries: Vec<FileEntry> = specs
        .iter()
        .map(|s| FileEntry {
            name: safe_file_name(&s.name),
            size: s.size,
            folder: s.folder.clone(),
            blake3: None,
        })
        .collect();
    let file_sizes: Vec<u64> = specs.iter().map(|s| s.size).collect();
    let transfer = Transfer {
        id: item.id.clone(),
        device: peer,
        direction: Direction::Outgoing,
        names: items(&prelim_entries),
        files: prelim_entries.len(),
        total: file_sizes.iter().copied().fold(0, u64::saturating_add),
        done: item.bytes_done,
        state: TransferState::Waiting,
        recording,
        markers: markers.clone(),
        open_on_arrival,
    };

    let (cancel, mut pause_rx) = shared.ensure_transfer_control(&item.id, peer, Direction::Outgoing);
    if cancel.is_cancelled() {
        let _ = shared.store.remove_queue_item(&item.id);
        cleanup_staging_id(shared, &item.id);
        shared.emit(NodeEvent::QueueChanged);
        let mut t = transfer;
        t.state = TransferState::Cancelled;
        shared.emit(NodeEvent::Transfer(t));
        shared.unregister_transfer(&item.id);
        return;
    }

    let specs_to_verify = specs.clone();
    let verify_err = tokio::task::spawn_blocking(move || {
        for spec in &specs_to_verify {
            if let Err(reason) = spec.verify_integrity() {
                return Some(reason);
            }
        }
        None
    })
    .await
    .unwrap_or_else(|e| Some(e.to_string()));
    if let Some(reason) = verify_err {
        let _ = shared.store.mark_queue_failed(&item.id, &reason);
        shared.emit(NodeEvent::QueueChanged);
        let mut t = transfer;
        t.state = TransferState::Failed(TransferFailure::Other(reason));
        shared.emit(NodeEvent::Transfer(t));
        shared.unregister_transfer(&item.id);
        return;
    }

    let toggle = if recording { RECORDINGS_TOGGLE } else { TOGGLE };
    if !shared.toggle_on(&peer, toggle) {
        let reason = "File sharing is disabled for this device".to_owned();
        let _ = shared.store.mark_queue_failed(&item.id, &reason);
        shared.emit(NodeEvent::QueueChanged);
        let mut t = transfer;
        t.state = TransferState::Failed(TransferFailure::Denied);
        shared.emit(NodeEvent::Transfer(t));
        shared.unregister_transfer(&item.id);
        return;
    }

    let _ = shared.store.mark_queue_sending(&item.id);
    shared.emit(NodeEvent::QueueChanged);

    let mut opened = Vec::with_capacity(specs.len());
    let mut source_targets: Vec<String> = Vec::new();
    for spec in &specs {
        let path = &spec.path;
        if !spec.staged {
            let target = outgoing_target_path(path, spec.folder.as_deref());
            if !source_targets.contains(&target) {
                source_targets.push(target);
            }
        }
        let path_to_hash = path.clone();
        let name_for_err = spec.name.clone();
        let res = tokio::task::spawn_blocking(move || -> std::result::Result<(u64, String), String> {
            let handle = std::fs::File::open(&path_to_hash)
                .map_err(|_| format!("File was deleted before sending: {name_for_err}"))?;
            let (_handle, size, digest) =
                hash_whole_file(handle).map_err(|_| format!("Cannot read source file: {name_for_err}"))?;
            Ok((size, digest))
        })
        .await;
        let (size, digest) = match res {
            Ok(Ok(v)) => v,
            Ok(Err(reason)) => {
                let _ = shared.store.mark_queue_failed(&item.id, &reason);
                shared.emit(NodeEvent::QueueChanged);
                let mut t = transfer;
                t.state = TransferState::Failed(TransferFailure::Other(reason));
                shared.emit(NodeEvent::Transfer(t));
                shared.unregister_transfer(&item.id);
                return;
            }
            Err(_) => {
                let reason = format!("Cannot read source file: {}", spec.name);
                let _ = shared.store.mark_queue_failed(&item.id, &reason);
                shared.emit(NodeEvent::QueueChanged);
                let mut t = transfer;
                t.state = TransferState::Failed(TransferFailure::Other(reason));
                shared.emit(NodeEvent::Transfer(t));
                shared.unregister_transfer(&item.id);
                return;
            }
        };
        let entry = FileEntry {
            name: safe_file_name(&spec.name),
            size,
            folder: spec.folder.clone(),
            blake3: Some(digest),
        };
        opened.push((entry, OutgoingDataSource::Path(path.clone())));
    }

    let entries: Vec<FileEntry> = opened.iter().map(|(e, _)| e.clone()).collect();
    let tl_detail = if open_on_arrival {
        "Handoff".into()
    } else {
        transfer_timeline_detail(&entries, recording, &markers)
    };
    let tl_target = source_targets.join("\n");
    let tl_kind = if recording { crate::TimelineKind::Recording } else { crate::TimelineKind::File };

    let mut reporter = Reporter::with_queue(shared.clone(), transfer, &file_sizes);
    let shutdown = shared.cancel.clone();
    let mut attempts = item.attempts;
    let mut furthest = 0;
    const RETRY_BACKOFF_MS: [i64; 5] = [1_000, 2_000, 4_000, 8_000, 15_000];

    let mut store_errors = 0u32;
    let state = loop {
        if cancel.is_cancelled() {
            break TransferState::Cancelled;
        }
        if shutdown.is_cancelled() {
            break TransferState::Failed(TransferFailure::Interrupted);
        }
        let current = match shared.store.get_queue_item(&item.id) {
            Ok(Some((current, _, _, _))) => current,
            // Removed from the queue: the user cancelled it.
            Ok(None) => break TransferState::Cancelled,
            // The database was busy for a moment; that's not a cancel.
            Err(e) if store_errors < 20 => {
                store_errors += 1;
                tracing::debug!(error = %e, "can't read the queue item yet");
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            Err(e) => {
                break TransferState::Failed(TransferFailure::Other(format!(
                    "can't read the send queue: {e}"
                )));
            }
        };
        store_errors = 0;
        if let crate::QueueStatus::Failed { error } | crate::QueueStatus::Expired { error } = current.status {
            break TransferState::Failed(TransferFailure::Other(error));
        }

        while *pause_rx.borrow_and_update() {
            if reporter.transfer.state != TransferState::Paused {
                reporter.set(TransferState::Paused);
            }
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = shutdown.cancelled() => break,
                res = pause_rx.changed() => {
                    if res.is_err() {
                        break;
                    }
                }
            }
        }
        if cancel.is_cancelled() {
            break TransferState::Cancelled;
        }
        if shutdown.is_cancelled() {
            break TransferState::Failed(TransferFailure::Interrupted);
        }
        // Resumed: show it now, not once the receiver answers, so a pause
        // from the receiver before then still reads as a change.
        if reporter.transfer.state == TransferState::Paused {
            reporter.set(TransferState::Running);
        }

        let Some(session) = shared.session(&peer) else {
            let _ = shared.store.mark_queue_retry_or_wait(&item.id, 0, 0, None);
            let _ = shared.store.clear_send_queue_retry_delays(&peer);
            shared.emit(NodeEvent::QueueChanged);
            if reporter.transfer.state != TransferState::Waiting {
                reporter.set(TransferState::Waiting);
            }
            shared.mark_transfer_idle(&item.id);
            return;
        };

        if current.status != crate::QueueStatus::Sending {
            let _ = shared.store.mark_queue_sending(&item.id);
            shared.emit(NodeEvent::QueueChanged);
        }

        match attempt(&mut reporter, &session, &mut opened, &cancel, &mut pause_rx).await {
            Attempt::Done => break TransferState::Done { saved: Vec::new() },
            Attempt::Cancelled => break TransferState::Cancelled,
            Attempt::Paused => {
                if shared.transfer_paused_by_attempt(&item.id)
                    && reporter.transfer.state != TransferState::Paused
                {
                    reporter.set(TransferState::Paused);
                }
            }
            Attempt::Fatal(failure) => break TransferState::Failed(failure),
            Attempt::Retry => {
                if session.is_alive() {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                let peer_disconnected = !session.is_alive() || shared.session(&peer).is_none();
                if peer_disconnected {
                    let _ = shared.store.mark_queue_retry_or_wait(&item.id, 0, 0, None);
                    let _ = shared.store.clear_send_queue_retry_delays(&peer);
                    shared.emit(NodeEvent::QueueChanged);
                    if reporter.transfer.state != TransferState::Waiting {
                        reporter.set(TransferState::Waiting);
                    }
                    shared.mark_transfer_idle(&item.id);
                    return;
                } else {
                    // Only attempts that get nowhere count: on a poor link a big file
                    // can take many, each getting further.
                    if reporter.transfer.done > furthest {
                        furthest = reporter.transfer.done;
                        attempts = 0;
                    }
                    attempts += 1;
                    if attempts >= 5 {
                        break TransferState::Failed(TransferFailure::Other(
                            "Transfer failed after 5 attempts".into(),
                        ));
                    }
                    let delay_ms = RETRY_BACKOFF_MS[(attempts as usize - 1).min(RETRY_BACKOFF_MS.len() - 1)];
                    let next_retry = crate::now_unix_ms() + delay_ms;
                    let _ = shared.store.mark_queue_retry_or_wait(
                        &item.id,
                        attempts,
                        next_retry,
                        Some("Connection interrupted; retrying"),
                    );
                    shared.emit(NodeEvent::QueueChanged);
                    reporter.set(TransferState::Waiting);
                    let session_cancel = session.cancel.clone();
                    tokio::select! {
                        _ = cancel.cancelled() => break TransferState::Cancelled,
                        _ = shutdown.cancelled() => break TransferState::Failed(TransferFailure::Interrupted),
                        _ = session_cancel.cancelled() => {}
                        Ok(()) = pause_rx.changed() => {}
                        _ = tokio::time::sleep(Duration::from_millis(delay_ms as u64)) => {}
                    }
                }
            }
        }
    };

    match &state {
        TransferState::Done { .. } => {
            let _ = shared.record_timeline(crate::timeline::NewTimelineEntry {
                kind: tl_kind,
                device_id: peer,
                device_name: shared.peer_name(&peer),
                incoming: false,
                timestamp: crate::now_unix(),
                title: transfer_timeline_title(&reporter.transfer.names),
                detail: tl_detail,
                target: tl_target,
                size_bytes: reporter.transfer.total,
                duration_secs: 0,
                ref_id: Some(item.id.clone()),
            });
            let _ = shared.store.complete_queue_item(&item.id);
            cleanup_staging_id(shared, &item.id);
            shared.emit(NodeEvent::QueueChanged);
            reporter.set(state);
        }
        TransferState::Cancelled => {
            let _ = shared.store.remove_queue_item(&item.id);
            cleanup_staging_id(shared, &item.id);
            if let Some(session) = shared.session(&peer)
                && let Ok(env) = Envelope::new(types::FILES_CANCEL, &FilesControl { id: item.id.clone() })
            {
                let _ = session.send(env).await;
            }
            shared.emit(NodeEvent::QueueChanged);
            reporter.set(state);
        }
        TransferState::Failed(TransferFailure::Interrupted) => {
            // Keep in SQLite so next Node::start recovers it.
            reporter.set(state);
        }
        TransferState::Failed(failure) => {
            let reason = failure_reason_string(failure);
            let _ = shared.store.mark_queue_failed(&item.id, &reason);
            shared.emit(NodeEvent::QueueChanged);
            reporter.set(state);
        }
        _ => {
            reporter.set(state);
        }
    }
    shared.unregister_transfer(&item.id);
}
