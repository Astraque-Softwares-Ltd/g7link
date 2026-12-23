// SPDX-License-Identifier: MPL-2.0
//! The files service (docs/protocol/files.md): sending files to a paired
//! device on a stream of their own, receiving them, progress, cancelling,
//! and resuming after a dropped connection.

mod names;
mod queue;
mod receive;
mod saving;
mod send;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub use g7link_protocol::messages::{RecordingMarker, files::RECORDER};
use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{FileEntry, FilesControl, StreamHeader, clip, files, mirror, types},
    read_frame, write_frame,
};
use iroh::endpoint::{RecvStream, SendStream};

use crate::{Error, Result, events::NodeEvent, node::Shared};

pub(crate) use names::{claim_unique_dir, claim_unique_file, move_into_claimed};
pub use names::{safe_file_name, storable_name};
pub(crate) use queue::deliver_queued_files;
use receive::receive;
pub(crate) use receive::{IncomingTurn, Received};
pub(crate) use saving::{SPACE_MARGIN, clean_incoming, forget_incoming, free_space};
pub(crate) use send::{
    hash_whole_file, outgoing_target_path, send, send_handoff, send_photos_files, send_recording,
};

/// The device toggle that allows files for a device.
pub(crate) const TOGGLE: &str = "files";
/// The device toggle that allows voice recordings for a device.
pub(crate) const RECORDINGS_TOGGLE: &str = "recordings";

/// How long a sender keeps trying to reach the device before giving up.
const RETRY_FOR: Duration = Duration::from_secs(10 * 60);
/// Waiting for the other side's answer or confirmation.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
/// Progress events, at most this often per transfer.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// Queue progress updates and `QueueChanged` events, at most this often per transfer.
const QUEUE_PROGRESS_EVERY: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Outgoing,
    Incoming,
}

/// Why a transfer didn't complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferFailure {
    /// The other device has files turned off for this one.
    Denied,
    /// The other device couldn't be reached for a while.
    Unreachable,
    /// The receiving device ran out of space.
    NoSpace,
    /// Stopped by this device shutting down; partly received files are kept,
    /// so it can still resume.
    Interrupted,
    /// Received bytes did not match the sender's BLAKE3 digest.
    Integrity,
    /// Anything else; for logs, never holds file names.
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    /// An incoming transfer waiting for the user to accept or decline
    /// (e.g. from a nearby LocalSend device).
    Requested,
    /// Waiting for the other device: to connect (sending), or to continue
    /// after the connection dropped (receiving; the sender resumes it).
    Waiting,
    Running,
    /// Manually paused by either side; partial files are kept on the receiver
    /// until resumed or cancelled.
    Paused,
    /// Received files are where `saved` says: one path per item, each
    /// file and each sent folder (as [`Transfer::names`] lists them).
    Done {
        saved: Vec<PathBuf>,
    },
    Failed(TransferFailure),
    Cancelled,
}

impl TransferState {
    pub fn is_finished(&self) -> bool {
        matches!(self, TransferState::Done { .. } | TransferState::Failed(_) | TransferState::Cancelled)
    }
}

/// A transfer as the UI shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Transfer {
    pub id: String,
    pub device: DeviceId,
    pub direction: Direction,
    /// What was sent, as the user picked it: file and folder names, in order.
    pub names: Vec<String>,
    /// How many files that is (a folder's files included).
    pub files: usize,
    /// Bytes in total and done so far.
    pub total: u64,
    pub done: u64,
    pub state: TransferState,
    /// True when this transfer is a voice recording (`docs/protocol/recorder.md`).
    pub recording: bool,
    /// Timestamped markers placed during the recording.
    pub markers: Vec<RecordingMarker>,
    /// True when the sender handed off a single document that should open with
    /// the default app once it arrives (`docs/protocol/files.md`).
    pub open_on_arrival: bool,
}

/// Never prints file names (protocol v0 §11).
impl std::fmt::Debug for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transfer")
            .field("id", &self.id)
            .field("direction", &self.direction)
            .field("items", &self.names.len())
            .field("files", &self.files)
            .field("done", &self.done)
            .field("total", &self.total)
            .field("state", &self.state)
            .field("recording", &self.recording)
            .field("markers", &self.markers.len())
            .field("open_on_arrival", &self.open_on_arrival)
            .finish()
    }
}

/// A file to send.
#[derive(Debug)]
pub struct OutgoingFile {
    /// The name the other device sees (no path).
    pub name: String,
    /// The folder it's in, when sending a folder: `/`-separated names,
    /// starting with the sent folder's own.
    pub folder: Option<String>,
    pub source: FileSource,
}

/// The files to send for paths the user picked: files as they are, and
/// folders with everything in them (empty folders and links aside).
pub fn outgoing_paths(paths: &[PathBuf]) -> Result<Vec<OutgoingFile>> {
    let mut out = Vec::new();
    for path in paths {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.is_dir() {
            let name =
                path.file_name().map_or_else(|| "Folder".into(), |n| safe_file_name(&n.to_string_lossy()));
            add_folder(path, &name, 1, &mut out)?;
        } else if meta.is_file() {
            let name =
                path.file_name().map_or_else(|| "file".into(), |n| safe_file_name(&n.to_string_lossy()));
            out.push(OutgoingFile { name, folder: None, source: FileSource::Path(path.clone()) });
        }
        if out.len() > files::MAX_FILES {
            return Err(Error::TooLarge);
        }
    }
    Ok(out)
}

fn add_folder(dir: &Path, folder: &str, depth: usize, out: &mut Vec<OutgoingFile>) -> Result<()> {
    if depth > files::MAX_FOLDER_DEPTH || folder.len() > files::MAX_FOLDER_BYTES {
        return Err(Error::TooLarge);
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        // Not followed: links (and junctions) could lead anywhere.
        let kind = entry.file_type()?;
        let name = safe_file_name(&entry.file_name().to_string_lossy());
        if kind.is_dir() {
            add_folder(&entry.path(), &format!("{folder}/{name}"), depth + 1, out)?;
        } else if kind.is_file() {
            out.push(OutgoingFile {
                name,
                folder: Some(folder.to_owned()),
                source: FileSource::Path(entry.path()),
            });
            if out.len() > files::MAX_FILES {
                return Err(Error::TooLarge);
            }
        }
    }
    Ok(())
}

/// What a transfer's files are, as the user picked them: each file outside
/// a folder, and each folder once.
fn items(entries: &[FileEntry]) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut last_folder: Option<&str> = None;
    for entry in entries {
        match entry.folder.as_deref().map(|f| f.split('/').next().unwrap_or(f)) {
            Some(top) if last_folder == Some(top) => {}
            Some(top) => {
                items.push(top.to_owned());
                last_folder = Some(top);
            }
            None => {
                items.push(entry.name.clone());
                last_folder = None;
            }
        }
    }
    items
}

#[derive(Debug)]
pub enum FileSource {
    Path(PathBuf),
    /// An open file (e.g. a descriptor the Android app got for a shared
    /// item). Must be seekable for resuming.
    File(std::fs::File),
}

pub(crate) fn new_id() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..24).map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char).collect()
}

pub(crate) fn cleanup_staging_id(shared: &Shared, id: &str) {
    let dir = shared.queue_staging_dir().join(id);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Publishes a transfer's progress, at most every [`PROGRESS_EVERY`].
struct Reporter {
    shared: Arc<Shared>,
    transfer: Transfer,
    last: Instant,
    last_queue: Instant,
    cumulative_sizes: Vec<u64>,
    update_queue: bool,
}

impl Reporter {
    fn new(shared: Arc<Shared>, transfer: Transfer) -> Reporter {
        let now = Instant::now();
        Reporter {
            shared,
            transfer,
            last: now,
            last_queue: now,
            cumulative_sizes: Vec::new(),
            update_queue: false,
        }
    }

    fn with_queue(shared: Arc<Shared>, transfer: Transfer, file_sizes: &[u64]) -> Reporter {
        let cumulative_sizes = file_sizes
            .iter()
            .scan(0u64, |acc, &s| {
                *acc = acc.saturating_add(s);
                Some(*acc)
            })
            .collect();
        let now = Instant::now();
        Reporter { shared, transfer, last: now, last_queue: now, cumulative_sizes, update_queue: true }
    }

    fn files_completed(&self, done: u64) -> u32 {
        u32::try_from(self.cumulative_sizes.iter().filter(|&&end| done >= end).count()).unwrap_or(u32::MAX)
    }

    fn set(&mut self, state: TransferState) {
        self.transfer.state = state;
        self.shared.emit(NodeEvent::Transfer(self.transfer.clone()));
        self.last = Instant::now();
    }

    fn progress(&mut self, done: u64) {
        let advanced = done > self.transfer.done;
        self.transfer.done = done;
        if advanced && self.last.elapsed() >= PROGRESS_EVERY {
            if self.update_queue && self.last_queue.elapsed() >= QUEUE_PROGRESS_EVERY {
                let files_done = self.files_completed(done);
                let _ = self.shared.store.update_queue_progress(&self.transfer.id, done, files_done);
                self.shared.emit(NodeEvent::QueueChanged);
                self.last_queue = Instant::now();
            }
            self.shared.emit(NodeEvent::Transfer(self.transfer.clone()));
            self.last = Instant::now();
        }
    }
}

static PHOTO_TRANSFERS: std::sync::Mutex<Option<std::collections::HashMap<String, Instant>>> =
    std::sync::Mutex::new(None);

/// Marks an incoming transfer ID as a requested photo transfer (`photos.get`).
pub(crate) fn mark_photo_transfer(shared: &Shared, transfer_id: &str) {
    if shared.store.update_timeline_kind_by_ref(transfer_id, crate::TimelineKind::Photo).unwrap_or(false) {
        shared.emit(NodeEvent::TimelineChanged);
    } else {
        let now = Instant::now();
        let mut guard = PHOTO_TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        map.retain(|_, t| now.duration_since(*t) < RETRY_FOR);
        map.insert(transfer_id.to_owned(), now);
    }
}

static QUIET_TRANSFERS: std::sync::Mutex<Option<std::collections::HashMap<String, Instant>>> =
    std::sync::Mutex::new(None);

/// Marks an incoming transfer as quiet: it's saved like any other, but leaves
/// nothing in the Timeline (a photo backup's downloads). An entry already
/// recorded for it (the transfer finished before this) is removed.
pub(crate) fn mark_quiet_transfer(shared: &Shared, transfer_id: &str) {
    let now = Instant::now();
    {
        let mut guard = QUIET_TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        map.retain(|_, t| now.duration_since(*t) < RETRY_FOR);
        map.insert(transfer_id.to_owned(), now);
    }
    if shared.store.delete_timeline_by_ref(transfer_id).unwrap_or(false) {
        // It had finished already, so nothing will take the mark.
        take_quiet_transfer(transfer_id);
        shared.emit(NodeEvent::TimelineChanged);
    }
}

/// Whether a transfer that just finished was quiet, forgetting it. A failed
/// one stays marked: it resumes under the same ID.
fn take_quiet_transfer(transfer_id: &str) -> bool {
    let now = Instant::now();
    QUIET_TRANSFERS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_some_and(|map| {
        map.retain(|_, t| now.duration_since(*t) < RETRY_FOR);
        map.remove(transfer_id).is_some()
    })
}

fn take_photo_transfer(transfer_id: &str) -> bool {
    let now = Instant::now();
    PHOTO_TRANSFERS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_some_and(|map| {
        map.retain(|_, t| now.duration_since(*t) < RETRY_FOR);
        map.remove(transfer_id).is_some()
    })
}

pub(crate) fn transfer_timeline_title(names: &[String]) -> String {
    match names.len() {
        0 => "Files".into(),
        1 => names[0].clone(),
        n => format!("{} (+{} more)", names[0], n - 1),
    }
}

fn transfer_timeline_detail(entries: &[FileEntry], recording: bool, markers: &[RecordingMarker]) -> String {
    if recording {
        return match markers.len() {
            0 => "Voice recording".into(),
            1 => "Voice recording · 1 marker".into(),
            n => format!("Voice recording · {n} markers"),
        };
    }
    let has_folder = entries.iter().any(|e| e.folder.is_some());
    if has_folder {
        match entries.len() {
            1 => "Folder · 1 file".into(),
            n => format!("Folder · {n} files"),
        }
    } else {
        match entries.len() {
            1 => "File".into(),
            n => format!("{n} files"),
        }
    }
}

/// Handles `files.resume` and `files.cancel` control messages.
pub(crate) async fn handle_control(shared: &Arc<Shared>, peer: DeviceId, env: &Envelope) -> Result<bool> {
    match env.t.as_str() {
        types::FILES_RESUME => {
            let ctrl: FilesControl = env.body()?;
            if !ctrl.is_valid() {
                return Err(Error::Protocol("invalid files.resume".into()));
            }
            shared.resume_transfer_from_peer(&ctrl.id, peer);
            Ok(true)
        }
        types::FILES_CANCEL => {
            let ctrl: FilesControl = env.body()?;
            if !ctrl.is_valid() {
                return Err(Error::Protocol("invalid files.cancel".into()));
            }
            shared.cancel_transfer_from_peer(&ctrl.id, peer).await;
            Ok(true)
        }
        _ => Ok(false),
    }
}

// ---- Receiving ----

/// Reads the header of a stream the other device opened.
pub(crate) async fn read_header(recv: &mut RecvStream) -> Option<StreamHeader> {
    match tokio::time::timeout(REPLY_TIMEOUT, read_frame(recv)).await {
        Ok(Ok(Some(bytes))) => {
            Envelope::from_cbor(&bytes).ok().and_then(|e| e.expect_body::<StreamHeader>(types::STREAM).ok())
        }
        _ => None,
    }
}

/// Turns away a stream this device doesn't serve.
pub(crate) async fn refuse_unknown(mut send: SendStream) {
    let reply = Envelope::error(ErrorCode::Unsupported, "unknown stream");
    let _ = write_frame(&mut send, &reply.to_cbor()).await;
    let _ = send.finish();
}

/// Serves a media or bulk stream the other device opened, by its header.
pub(crate) async fn serve_stream(
    shared: Arc<Shared>,
    peer: DeviceId,
    header: StreamHeader,
    send: SendStream,
    recv: RecvStream,
) {
    let session_peer = peer;
    match Some(header) {
        Some(h) if h.svc == files::SERVICE && h.op == files::OP_SEND && h.v == files::VERSION => {
            receive(shared, session_peer, send, recv).await;
        }
        Some(h) if h.svc == clip::SERVICE && h.op == clip::OP_IMAGE && h.v == clip::VERSION => {
            crate::clipboard::receive_image(shared, session_peer, send, recv).await;
        }
        Some(h) if h.svc == mirror::SERVICE && h.op == mirror::OP_VIDEO && h.v == mirror::VERSION => {
            crate::mirror::receive(shared, session_peer, send, recv).await;
        }
        Some(h) if h.svc == mirror::SERVICE && h.op == mirror::OP_AUDIO && h.v == mirror::VERSION => {
            crate::mirror::receive_audio(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::media_watch::SERVICE
                && h.op == g7link_protocol::messages::media_watch::OP_FILE
                && h.v == g7link_protocol::messages::media_watch::VERSION =>
        {
            crate::media::serve_file(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::media_art::SERVICE
                && h.op == g7link_protocol::messages::media_art::OP
                && h.v == g7link_protocol::messages::media_art::VERSION =>
        {
            crate::media::serve_art(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::agent_export::SERVICE
                && h.op == g7link_protocol::messages::agent_export::OP
                && h.v == g7link_protocol::messages::agent_export::VERSION =>
        {
            crate::agents::serve_export(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::agent_image::SERVICE
                && h.op == g7link_protocol::messages::agent_image::OP_UPLOAD
                && h.v == g7link_protocol::messages::agent_image::VERSION =>
        {
            crate::agents::serve_image(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::agent_image::SERVICE
                && h.op == g7link_protocol::messages::agent_image::OP_THUMB
                && h.v == g7link_protocol::messages::agent_image::VERSION =>
        {
            crate::agents::serve_thumb(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::mic::SERVICE
                && h.op == g7link_protocol::messages::mic::OP_PCM
                && h.v == g7link_protocol::messages::mic::VERSION =>
        {
            crate::mic::receive(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::webcam::SERVICE
                && h.op == g7link_protocol::messages::webcam::OP_VIDEO
                && h.v == g7link_protocol::messages::webcam::VERSION =>
        {
            crate::webcam::receive(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::continuity_camera::SERVICE
                && h.op == g7link_protocol::messages::continuity_camera::OP_RESULT
                && h.v == g7link_protocol::messages::continuity_camera::VERSION =>
        {
            crate::continuity_camera::receive_result(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::input::SERVICE
                && h.op == g7link_protocol::messages::input::OP_MOTION
                && h.v == 1 =>
        {
            crate::remote::receive_motion(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::storage::SERVICE
                && h.op == g7link_protocol::messages::storage::OP_READ
                && h.v == g7link_protocol::messages::storage::VERSION =>
        {
            crate::storage::serve_read(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::storage::SERVICE
                && h.op == g7link_protocol::messages::storage::OP_WRITE
                && h.v == g7link_protocol::messages::storage::VERSION =>
        {
            crate::storage::serve_write(shared, session_peer, send, recv).await;
        }
        Some(h)
            if h.svc == g7link_protocol::messages::media_sound::SERVICE
                && h.op == g7link_protocol::messages::media_sound::OP
                && h.v == g7link_protocol::messages::media_sound::VERSION =>
        {
            crate::sound::receive(shared, session_peer, send, recv).await;
        }
        _ => refuse_unknown(send).await,
    }
}

#[cfg(test)]
mod tests;
