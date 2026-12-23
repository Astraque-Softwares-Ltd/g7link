// SPDX-License-Identifier: MPL-2.0
//! Receiving files: a session per transfer, from the user's answer to the saved
//! files.

use std::{
    collections::HashMap,
    fs,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

use g7link_protocol::messages::files;
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, sync::oneshot};
use tokio_util::sync::CancellationToken;

use super::{
    APPROVAL_TIMEOUT, FileDto, IncomingFileSpec, LOCALSEND_DEFAULT_PORT, PROGRESS_EVERY, PendingApproval,
    PrepareUploadRequestDto, PrepareUploadResponseDto, UploadSession,
    discovery::confirm_new_address,
    http::{HttpHead, parse_query, read_http_body, stream_body_to_file, upload_failed, write_http_response},
    peers::{LocalSendPeer, peer_device_id, short_name},
    random_token,
    server::ServerStream,
};
use crate::{
    TimelineKind,
    events::NodeEvent,
    node::Shared,
    timeline::NewTimelineEntry,
    transfer::{
        Direction, Transfer, TransferFailure, TransferState, claim_unique_dir, claim_unique_file,
        move_into_claimed, safe_file_name, storable_name, transfer_timeline_title,
    },
};

/// Transfers from one address waiting for the user's answer at once.
const MAX_PROMPTS_PER_IP: usize = 3;

/// Whether another transfer from `ip` may wait for the user's answer, with
/// those of `pending` already waiting.
pub(super) fn room_to_ask(pending: impl Iterator<Item = IpAddr>, ip: IpAddr) -> bool {
    pending.filter(|p| *p == ip).count() < MAX_PROMPTS_PER_IP
}

/// Ends an upload session that's already out of the session map: stops it,
/// removes its staged parts and reports it as `state`. Files it already saved
/// stay, with a timeline entry saying so.
pub(super) fn end_session(shared: &Shared, session: &Arc<Mutex<UploadSession>>, state: TransferState) {
    let (transfer, staging_dir) = {
        let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
        guard.cancel.cancel();
        guard.transfer.state = state;
        record_partial_delivery(shared, &guard);
        (guard.transfer.clone(), guard.staging_dir.clone())
    };
    shared.unregister_transfer(&transfer.id);
    let _ = fs::remove_dir_all(&staging_dir);
    shared.emit(NodeEvent::Transfer(transfer));
}

/// A timeline entry for the files a session saved before it ended early.
fn record_partial_delivery(shared: &Shared, session: &UploadSession) {
    let saved_files = session.files.iter().filter(|f| f.uploaded).count();
    if saved_files == 0 {
        return;
    }
    let target =
        session.saved_items.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
    let _ = shared.record_timeline(NewTimelineEntry {
        kind: TimelineKind::File,
        device_id: session.transfer.device,
        device_name: session.peer_name.clone(),
        incoming: true,
        timestamp: crate::now_unix(),
        title: transfer_timeline_title(&session.transfer.names),
        detail: format!("Partly received · {saved_files} of {} files (LocalSend)", session.files.len()),
        target,
        size_bytes: session.files.iter().filter(|f| f.uploaded).map(|f| f.size).sum(),
        duration_secs: 0,
        ref_id: Some(session.transfer.id.clone()),
    });
}

pub(super) async fn handle_prepare_upload(
    shared: &Arc<Shared>,
    stream: &mut ServerStream,
    head: &HttpHead,
    remote_addr: SocketAddr,
    conn_cancel: &CancellationToken,
) {
    let Ok(body) = read_http_body(stream, head).await else { return };
    let Ok(req) = serde_json::from_slice::<PrepareUploadRequestDto>(&body) else {
        let _ = write_http_response(stream, 400, "Bad Request", None, &[]).await;
        return;
    };
    if req.files.is_empty() || req.files.len() > files::MAX_FILES {
        let _ = write_http_response(stream, 400, "Bad Request", None, &[]).await;
        return;
    }
    // Each file is uploaded by its id, so two with one id could never both arrive.
    let mut ids = std::collections::HashSet::with_capacity(req.files.len());
    if !req.files.values().all(|f| ids.insert(f.id.as_str())) {
        let _ = write_http_response(stream, 400, "Bad Request", None, &[]).await;
        return;
    }
    shared.localsend.sweep_idle_sessions(shared);

    let ip = remote_addr.ip().to_string();
    let port = req.info.port.unwrap_or(LOCALSEND_DEFAULT_PORT);
    let protocol = req
        .info
        .protocol
        .as_deref()
        .map(|p| if p.eq_ignore_ascii_case("http") { "http" } else { "https" })
        .unwrap_or("https")
        .to_owned();
    let alias = Some(short_name(&req.info.alias)).filter(|a| !a.is_empty()).unwrap_or_else(|| ip.clone());
    let peer_id = peer_device_id(&req.info.fingerprint, &ip, port);
    let peer = LocalSendPeer {
        id: peer_id,
        alias: alias.clone(),
        device_model: req.info.device_model,
        device_type: req.info.device_type.unwrap_or_else(|| "desktop".into()),
        fingerprint: req.info.fingerprint,
        ip,
        port,
        protocol,
    };
    if shared.localsend.upsert_unverified_peer(shared, peer.clone()) {
        confirm_new_address(shared, peer);
    }

    let session_id = format!("lss_{}", random_token());
    let transfer_id = format!("ls_{}", random_token());
    let staging_dir = shared.incoming_dir().join("localsend").join(&session_id);

    let mut sorted_files: Vec<FileDto> = req.files.into_values().collect();
    sorted_files.sort_by(|a, b| a.file_name.cmp(&b.file_name).then_with(|| a.id.cmp(&b.id)));

    let mut specs = Vec::with_capacity(sorted_files.len());
    let mut tokens = HashMap::with_capacity(sorted_files.len());
    let mut names: Vec<String> = Vec::new();
    let mut total_bytes: u64 = 0;

    for (idx, dto) in sorted_files.into_iter().enumerate() {
        let (folder, safe_name) = split_localsend_file_name(&dto.file_name);
        if let Some(ref f) = folder {
            let top = f.split('/').next().unwrap_or(f);
            if !names.iter().any(|n| n == top) {
                names.push(top.to_owned());
            }
        } else {
            names.push(safe_name.clone());
        }
        total_bytes = total_bytes.saturating_add(dto.size);
        let token = format!("tok_{}", random_token());
        tokens.insert(dto.id.clone(), token.clone());
        specs.push(IncomingFileSpec {
            file_id: dto.id,
            token,
            safe_name,
            folder,
            size: dto.size,
            sha256: dto
                .sha256
                .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(|h| h.to_ascii_lowercase()),
            part_path: staging_dir.join(format!("{idx}.part")),
            uploaded: false,
            uploading: false,
        });
    }

    let fits = |at: &Path| {
        crate::transfer::free_space(at)
            .is_none_or(|free| free >= total_bytes.saturating_add(crate::transfer::SPACE_MARGIN))
    };
    if !fits(&shared.incoming_dir()) || !fits(&shared.downloads_dir) {
        let _ = write_http_response(stream, 507, "Insufficient Storage", None, &[]).await;
        return;
    }

    let transfer = Transfer {
        id: transfer_id.clone(),
        device: peer_id,
        direction: Direction::Incoming,
        names,
        files: specs.len(),
        total: total_bytes,
        done: 0,
        state: TransferState::Requested,
        recording: false,
        markers: Vec::new(),
        open_on_arrival: false,
    };

    // One address can't fill the screen with prompts.
    let (approval_tx, approval_rx) = oneshot::channel::<bool>();
    let asked = {
        let ip = remote_addr.ip();
        let mut pending = shared.localsend.pending_approvals.lock().unwrap_or_else(|e| e.into_inner());
        let room = room_to_ask(pending.values().map(|p| p.ip), ip);
        if room {
            pending.insert(transfer_id.clone(), PendingApproval { ip, answer: approval_tx });
        }
        room
    };
    if !asked {
        let _ = write_http_response(stream, 429, "Too Many Requests", None, &[]).await;
        return;
    }
    let cancel = CancellationToken::new();
    shared.register_transfer(&transfer_id, cancel.clone());

    shared.emit(NodeEvent::Transfer(transfer.clone()));

    let accepted = tokio::select! {
        _ = conn_cancel.cancelled() => false,
        _ = cancel.cancelled() => false,
        _ = tokio::time::sleep(APPROVAL_TIMEOUT) => false,
        res = approval_rx => res.unwrap_or(false),
    };

    shared.localsend.pending_approvals.lock().unwrap_or_else(|e| e.into_inner()).remove(&transfer_id);

    if !accepted {
        shared.unregister_transfer(&transfer_id);
        let mut cancelled = transfer;
        cancelled.state = TransferState::Cancelled;
        shared.emit(NodeEvent::Transfer(cancelled));
        let _ = write_http_response(stream, 403, "Forbidden", None, &[]).await;
        return;
    }

    if tokio::fs::create_dir_all(&staging_dir).await.is_err() {
        shared.unregister_transfer(&transfer_id);
        let mut failed = transfer;
        failed.state = upload_failed("cannot create staging directory");
        shared.emit(NodeEvent::Transfer(failed));
        let _ = write_http_response(stream, 500, "Internal Server Error", None, &[]).await;
        return;
    }

    let mut running_transfer = transfer;
    running_transfer.state = TransferState::Running;
    shared.emit(NodeEvent::Transfer(running_transfer.clone()));

    let session = Arc::new(Mutex::new(UploadSession {
        transfer: running_transfer,
        peer_name: alias,
        staging_dir,
        files: specs,
        folder_roots: HashMap::new(),
        saved_items: Vec::new(),
        cancel: cancel.clone(),
        last_progress: Instant::now() - PROGRESS_EVERY,
        last_activity: Instant::now(),
        peer_ip: remote_addr.ip(),
    }));
    shared.localsend.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(session_id.clone(), session);

    let resp = PrepareUploadResponseDto { session_id, files: tokens };
    let resp_body = serde_json::to_vec(&resp).unwrap_or_default();
    let _ = write_http_response(stream, 200, "OK", Some("application/json"), &resp_body).await;
}

pub(super) async fn handle_upload(
    shared: &Arc<Shared>,
    stream: &mut ServerStream,
    head: &HttpHead,
    query: &str,
) {
    let params = parse_query(query);
    let (Some(session_id), Some(file_id), Some(token)) =
        (params.get("sessionId").cloned(), params.get("fileId").cloned(), params.get("token").cloned())
    else {
        let _ = write_http_response(stream, 400, "Bad Request", None, &[]).await;
        return;
    };

    shared.localsend.sweep_idle_sessions(shared);
    let Some(session_arc) =
        shared.localsend.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&session_id).cloned()
    else {
        let _ = write_http_response(stream, 404, "Not Found", None, &[]).await;
        return;
    };

    enum UploadLookup {
        NotFound,
        Forbidden,
        Found(usize, PathBuf, u64, Option<String>, CancellationToken, String),
    }

    let lookup = {
        let mut guard = session_arc.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_activity = Instant::now();
        let cancel = guard.cancel.clone();
        let transfer_id = guard.transfer.id.clone();
        match guard.files.iter_mut().enumerate().find(|(_, f)| f.file_id == file_id) {
            None => UploadLookup::NotFound,
            // Two uploads of one file at once would write the same part file.
            Some((_, spec)) if spec.token != token || spec.uploaded || spec.uploading => {
                UploadLookup::Forbidden
            }
            Some((idx, spec)) => {
                spec.uploading = true;
                UploadLookup::Found(
                    idx,
                    spec.part_path.clone(),
                    spec.size,
                    spec.sha256.clone(),
                    cancel,
                    transfer_id,
                )
            }
        }
    };

    let (spec_idx, part_path, expected_size, expected_sha256, cancel, transfer_id) = match lookup {
        UploadLookup::NotFound => {
            let _ = write_http_response(stream, 404, "Not Found", None, &[]).await;
            return;
        }
        UploadLookup::Forbidden => {
            let _ = write_http_response(stream, 403, "Forbidden", None, &[]).await;
            return;
        }
        UploadLookup::Found(idx, p, sz, sha, c, tid) => (idx, p, sz, sha, c, tid),
    };

    let Ok(mut out) = tokio::fs::File::create(&part_path).await else {
        session_arc.lock().unwrap_or_else(|e| e.into_inner()).files[spec_idx].uploading = false;
        let _ = write_http_response(stream, 500, "Internal Server Error", None, &[]).await;
        return;
    };

    let stream_res = stream_body_to_file(stream, head, &mut out, expected_size, &cancel, |delta| {
        let mut guard = session_arc.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_activity = Instant::now();
        guard.transfer.done = guard.transfer.done.saturating_add(delta);
        if guard.last_progress.elapsed() >= PROGRESS_EVERY {
            guard.last_progress = Instant::now();
            shared.emit(NodeEvent::Transfer(guard.transfer.clone()));
        }
    })
    .await;

    let _ = out.flush().await;
    drop(out);

    let stream_res = match (stream_res, expected_sha256) {
        (Ok(()), Some(expected)) => {
            let path = part_path.clone();
            let actual = tokio::task::spawn_blocking(move || sha256_file_hex(&path)).await;
            if matches!(actual, Ok(Ok(ref h)) if *h == expected) {
                Ok(())
            } else {
                Err(TransferState::Failed(TransferFailure::Integrity))
            }
        }
        (res, _) => res,
    };

    if let Err(err_state) = stream_res {
        shared.localsend.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&session_id);
        let (shared_ref, session) = (shared.clone(), session_arc.clone());
        let _ = tokio::task::spawn_blocking(move || end_session(&shared_ref, &session, err_state)).await;
        let _ = write_http_response(stream, 500, "Upload Interrupted", None, &[]).await;
        return;
    }

    // Move completed part file into downloads_dir.
    let finalize_res = finalize_uploaded_file(shared, &session_arc, spec_idx).await;
    if finalize_res.is_err() {
        // The part file is still there: the sender may try this file again.
        {
            let mut guard = session_arc.lock().unwrap_or_else(|e| e.into_inner());
            guard.files[spec_idx].uploading = false;
            guard.transfer.done = guard.transfer.done.saturating_sub(expected_size);
        }
        let _ = write_http_response(stream, 500, "Internal Server Error", None, &[]).await;
        return;
    }

    // Check if all files in this session are complete.
    let finished = {
        let mut guard = session_arc.lock().unwrap_or_else(|e| e.into_inner());
        if guard.files.iter().all(|f| f.uploaded) {
            let saved = guard.saved_items.clone();
            guard.transfer.done = guard.transfer.total;
            guard.transfer.state = TransferState::Done { saved: saved.clone() };
            Some((
                guard.transfer.clone(),
                guard.peer_name.clone(),
                guard.staging_dir.clone(),
                saved,
                guard.files.len(),
                guard.files.iter().any(|f| f.folder.is_some()),
            ))
        } else {
            None
        }
    };

    if let Some((done_transfer, peer_name, staging_dir, saved, file_count, has_folder)) = finished {
        shared.localsend.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&session_id);
        shared.unregister_transfer(&transfer_id);
        let _ = tokio::fs::remove_dir_all(&staging_dir).await;
        let detail = if has_folder {
            match file_count {
                1 => "Folder · 1 file (LocalSend)".into(),
                n => format!("Folder · {n} files (LocalSend)"),
            }
        } else {
            match file_count {
                1 => "File (LocalSend)".into(),
                n => format!("{n} files (LocalSend)"),
            }
        };
        let target = saved.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
        let _ = shared.record_timeline(NewTimelineEntry {
            kind: TimelineKind::File,
            device_id: done_transfer.device,
            device_name: peer_name,
            incoming: true,
            timestamp: crate::now_unix(),
            title: transfer_timeline_title(&done_transfer.names),
            detail,
            target,
            size_bytes: done_transfer.total,
            duration_secs: 0,
            ref_id: Some(done_transfer.id.clone()),
        });
        shared.emit(NodeEvent::Transfer(done_transfer));
    }

    let _ = write_http_response(stream, 200, "OK", None, &[]).await;
}

async fn finalize_uploaded_file(
    shared: &Shared,
    session_arc: &Arc<Mutex<UploadSession>>,
    spec_idx: usize,
) -> std::io::Result<()> {
    let downloads_dir = shared.downloads_dir.clone();
    let session_arc = session_arc.clone();
    tokio::task::spawn_blocking(move || {
        // Sessions finishing at once could pick the same free name.
        static FINALIZE: Mutex<()> = Mutex::new(());
        let _one_at_a_time = FINALIZE.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&downloads_dir)?;
        let mut guard = session_arc.lock().unwrap_or_else(|e| e.into_inner());
        let folder = guard.files[spec_idx].folder.clone();
        let safe_name = guard.files[spec_idx].safe_name.clone();
        let part_path = guard.files[spec_idx].part_path.clone();

        let target_dir = match folder.as_deref() {
            None => downloads_dir.clone(),
            Some(f) => {
                let mut segments = f.split('/').map(storable_name);
                let top = segments.next().unwrap_or_else(|| "Folder".into());
                let mut at = match guard.folder_roots.get(&top) {
                    Some(existing) => existing.clone(),
                    None => {
                        let root = claim_unique_dir(&downloads_dir, &top)?;
                        guard.folder_roots.insert(top, root.clone());
                        guard.saved_items.push(root.clone());
                        root
                    }
                };
                at.extend(segments);
                fs::create_dir_all(&at)?;
                at
            }
        };

        let (dest, claimed) = claim_unique_file(&target_dir, &storable_name(&safe_name))?;
        move_into_claimed(&part_path, &dest, claimed)?;
        if folder.is_none() {
            guard.saved_items.push(dest);
        }
        guard.files[spec_idx].uploaded = true;
        guard.files[spec_idx].uploading = false;
        Ok(())
    })
    .await
    .map_err(std::io::Error::other)?
}

/// The lowercase hex SHA-256 of a file.
pub(super) fn sha256_file_hex(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(data_encoding::HEXLOWER.encode(&hasher.finalize()))
}

pub(super) fn split_localsend_file_name(raw: &str) -> (Option<String>, String) {
    let normalized = raw.replace('\\', "/");
    let parts: Vec<&str> =
        normalized.split('/').map(str::trim).filter(|s| !s.is_empty() && *s != "." && *s != "..").collect();
    match parts.as_slice() {
        [] => (None, "file".into()),
        [single] => (None, localsend_name(single)),
        [folders @ .., last] => {
            // As deep and as long as the protocol allows (files::MAX_FOLDER_DEPTH).
            let folder = folders
                .iter()
                .take(files::MAX_FOLDER_DEPTH)
                .map(|s| storable_name(&localsend_name(s)))
                .collect::<Vec<_>>()
                .join("/");
            (Some(folder), localsend_name(last))
        }
    }
}

/// A LocalSend sender's name for a file or folder, made safe and never
/// hidden: anyone on the network can send, so no name starts with a dot.
fn localsend_name(raw: &str) -> String {
    let safe = safe_file_name(raw);
    let shown = safe.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    if shown.is_empty() { "file".into() } else { shown.to_owned() }
}
