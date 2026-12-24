// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: the phone's messages, calls, contacts, photos, storage and camera.

use g7link_core as core;

use crate::control_records::PhoneToggles;
use crate::phone_content_records::{Call, CallPhase, Photo};
use crate::storage_records::{RemoteStorageEntry, WatchFileChunk};
use crate::{G7LinkError, G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    /// This phone's messages changed (in `thread`, or anywhere when null):
    /// PCs that show them catch up.
    pub async fn sms_changed(&self, thread: Option<String>) {
        let node = self.node.clone();
        self.run(async move { node.sms_changed(thread).await }).await;
    }

    /// This phone's call history changed: PCs that show it catch up.
    pub async fn call_log_changed(&self) {
        let node = self.node.clone();
        self.run(async move { node.call_log_changed().await }).await;
    }

    /// This phone's contacts changed: PCs that show them catch up.
    pub async fn contacts_changed(&self) {
        let node = self.node.clone();
        self.run(async move { node.contacts_changed().await }).await;
    }

    /// This phone's photo library changed: PCs that show it catch up.
    pub async fn photos_changed(&self) {
        let node = self.node.clone();
        self.run(async move { node.photos_changed().await }).await;
    }

    /// A folder on this phone changed (`""` for root): PCs that have it open
    /// in their file manager refresh it (`storage.changed`, debounced).
    pub async fn storage_changed(&self, path: String) {
        let node = self.node.clone();
        self.run(async move { node.storage_changed(path).await }).await;
    }

    /// Directory paths currently watched by any connected PC (most recently
    /// listed folders).
    pub fn storage_open_folders(&self) -> Vec<String> {
        self.node.storage_open_folders()
    }

    /// A call on this phone rang, was answered or ended: tells the PCs that
    /// show calls (and are allowed them), now and when they connect during it.
    pub async fn call_changed(&self, call: Call) -> Result<()> {
        let node = self.node.clone();
        let call = core::CallState {
            id: call.id,
            state: match call.state {
                CallPhase::Ringing => "ringing",
                CallPhase::Active => "active",
                CallPhase::Ended => "ended",
            }
            .into(),
            incoming: call.incoming,
            number: call.number,
            name: call.name,
            photo: call.photo,
            missed: call.missed,
            since: call.since,
            controls: call.controls.map(|c| core::CallControls {
                muted: c.muted,
                speaker: c.speaker,
                held: c.held,
                can_hold: c.can_hold,
            }),
        };
        self.run(async move { Ok(node.call_changed(call).await?) }).await
    }

    /// A photo or screenshot just appeared on this phone: tells the PCs
    /// that show photos (and are allowed them).
    pub async fn photo_taken(&self, photo: Photo) -> Result<()> {
        let node = self.node.clone();
        let photo = core::Photo {
            id: photo.id,
            name: photo.name,
            size: photo.size,
            taken: photo.taken,
            screenshot: photo.screenshot,
            thumb: photo.thumb,
        };
        self.run(async move { Ok(node.photo_taken(photo).await?) }).await
    }

    /// This phone's quick settings state (on startup and whenever any toggle
    /// changes): tells the PCs that show toggles (and are allowed them).
    pub async fn toggles_changed(&self, toggles: PhoneToggles) -> Result<()> {
        let node = self.node.clone();
        let toggles: core::PhoneToggles = toggles.into();
        self.run(async move { Ok(node.toggles_changed(toggles).await?) }).await
    }

    // ---- Continuity Camera ----

    /// Sends a captured photo or scanned document from this phone to a requesting PC.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_camera_capture_result(
        &self,
        pc_id: String,
        request_id: String,
        mode: String,
        file_name: String,
        mime: String,
        width: u32,
        height: u32,
        data: Vec<u8>,
    ) -> Result<()> {
        let peer = parse_id(&pc_id)?;
        let mode = match mode.as_str() {
            "photo" => core::CameraCaptureMode::Photo,
            "scan" => core::CameraCaptureMode::Scan,
            other => {
                return Err(G7LinkError::Internal { reason: format!("unknown capture mode {other:?}") });
            }
        };
        let meta = core::CameraCaptureResultMeta {
            request_id,
            mode,
            file_name,
            mime,
            size: data.len() as u64,
            width,
            height,
        };
        let node = self.node.clone();
        self.run(async move { Ok(node.send_camera_capture_result(peer, meta, data).await?) }).await
    }

    /// Cancels an in-flight Continuity Camera capture request on either side.
    pub async fn cancel_camera_capture(
        &self,
        peer_id: String,
        request_id: String,
        reason: Option<String>,
    ) -> Result<()> {
        let peer = parse_id(&peer_id)?;
        let node = self.node.clone();
        self.run(async move { Ok(node.cancel_camera_capture(peer, request_id, reason).await?) }).await
    }

    /// Requests a Continuity Camera capture (`mode` is `"photo"` or `"scan"`) from a paired phone.
    pub async fn request_camera_capture(
        &self,
        peer_id: String,
        request_id: String,
        mode: String,
    ) -> Result<()> {
        let peer = parse_id(&peer_id)?;
        let mode = match mode.as_str() {
            "photo" => core::CameraCaptureMode::Photo,
            "scan" => core::CameraCaptureMode::Scan,
            other => {
                return Err(G7LinkError::Internal { reason: format!("unknown capture mode {other:?}") });
            }
        };
        let node = self.node.clone();
        self.run(async move { Ok(node.request_camera_capture(peer, request_id, mode).await?) }).await
    }

    /// Play on phone: reads up to `length` bytes (at most 4 MiB) from
    /// `offset` of the video file the PC `peer` offered. Blocks; call off the
    /// main thread (a player's data source does).
    pub fn watch_file_read(
        &self,
        peer: String,
        offset: u64,
        length: u64,
    ) -> Result<WatchFileChunk, G7LinkError> {
        let peer_id = parse_id(&peer)?;
        let node = self.node.clone();
        let (size, data) =
            self.block_on_rt(async move { node.watch_file_read(peer_id, offset, length).await })?;
        Ok(WatchFileChunk { size, data })
    }

    /// Lists entries in a directory on a connected paired device (`storage.list`).
    /// `Denied` from a PC: it doesn't share its folders.
    pub fn list_remote_storage(
        &self,
        peer: String,
        path: String,
    ) -> Result<Vec<RemoteStorageEntry>, G7LinkError> {
        let peer_id = parse_id(&peer)?;
        let node = self.node.clone();
        let req_path = path.clone();
        let entries = self.block_on_rt(async move { node.list_storage(&peer_id, &req_path).await })?;
        let prefix = path.trim_matches('/');
        Ok(entries
            .into_iter()
            .map(|e| RemoteStorageEntry {
                path: if prefix.is_empty() { e.name.clone() } else { format!("{prefix}/{}", e.name) },
                name: e.name,
                kind: if e.is_dir { "dir".into() } else { "file".into() },
                size: e.size,
                modified: e.modified,
            })
            .collect())
    }

    /// Downloads a remote file from a connected paired device (`storage.read`) in
    /// 128 KiB chunks into `local_dest`.
    pub fn download_remote_storage(&self, peer: String, remote_path: String, local_dest: String) -> bool {
        let Ok(peer_id) = parse_id(&peer) else {
            return false;
        };
        let node = self.node.clone();
        self.block_on_rt(async move {
            use tokio::io::AsyncWriteExt;
            // tokio's file I/O keeps the runtime's two worker threads free.
            if let Some(parent) = std::path::Path::new(&local_dest).parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let Ok(mut f) = tokio::fs::File::create(&local_dest).await else {
                return false;
            };
            let mut offset = 0u64;
            let chunk_len = 128 * 1024u64;
            // Complete only once every byte the peer says the file has is
            // here: a read that comes back short or empty before then (the
            // file shrank, the peer stopped) is a failed download, not a
            // smaller file.
            let complete = loop {
                let Ok((meta, chunk)) =
                    node.storage_read(peer_id, remote_path.clone(), offset, Some(chunk_len)).await
                else {
                    break false;
                };
                if meta.size == 0 {
                    break true;
                }
                if chunk.is_empty() || f.write_all(&chunk).await.is_err() {
                    break false;
                }
                offset += chunk.len() as u64;
                if offset >= meta.size {
                    break true;
                }
            };
            if complete && f.flush().await.is_ok() {
                return true;
            }
            drop(f);
            let _ = tokio::fs::remove_file(&local_dest).await;
            false
        })
    }
}
