// SPDX-License-Identifier: MPL-2.0
//! Clean-room Rust implementation of the LocalSend Protocol v2.1
//! (https://github.com/localsend/protocol, MIT License, Copyright (c)
//! 2022-2024 Tien Do Nam). No Dart code from LocalSend is used.
//!
//! Coexistence (`docs/PLAN.md` §3.6):
//! - Listens on UDP multicast `224.0.0.167:53317` (with `SO_REUSEADDR`) and TCP
//!   port `53317` (configurable via `NodeConfig::localsend_port`).
//! - If TCP port `53317` is already taken by the standalone LocalSend app on the
//!   same PC, G7 Link logs a notice, leaves receiving to LocalSend, and still
//!   discovers and sends files to LocalSend peers on the network.

mod client;
mod discovery;
mod http;
mod identity;
mod peers;
mod receive;
mod server;

use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use g7link_protocol::{DeviceId, messages::DeviceKind};
use rustls::{ClientConfig, ServerConfig};
use serde::{Deserialize, Serialize};
use tokio::{net::TcpListener, sync::oneshot};
use tokio_util::sync::CancellationToken;

use crate::{
    Result,
    events::NodeEvent,
    identity::{KeyProtector, keep_aside, open_stored},
    node::Shared,
    transfer::{Transfer, TransferState},
};

pub(crate) use client::send_files;
pub(crate) use discovery::probe_peer;
use discovery::{bind_multicast_socket, handle_udp_packet, send_multicast_announcement};
#[cfg(test)]
pub(crate) use identity::self_signed_identity;
use identity::{
    LocalSendIdentity, build_client_tls_config, build_server_tls_config, decode_stored_identity,
    generate_self_signed_identity, save_stored_state,
};
pub(crate) use peers::short_name;
pub use peers::{LocalSendPeer, peer_device_id};
use peers::{Peers, downgrades, keep_known_address};
use receive::end_session;
use server::handle_incoming_connection;

/// Default TCP and UDP port used by the LocalSend protocol.
pub const LOCALSEND_DEFAULT_PORT: u16 = 53317;

/// Default IPv4 multicast group used by the LocalSend protocol.
pub const LOCALSEND_MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);

/// LocalSend protocol version implemented by this module.
pub const LOCALSEND_PROTOCOL_VERSION: &str = "2.1";

const STATE_FILE: &str = "localsend.enc";
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);
const IO_TIMEOUT: Duration = Duration::from_secs(30);
const PROGRESS_EVERY: Duration = Duration::from_millis(150);
const UPLOAD_CHUNK: usize = 64 * 1024;
/// An accepted upload session with no upload for this long is dropped.
const SESSION_IDLE: Duration = Duration::from_secs(30 * 60);
/// Connections served at once; more wait in the OS backlog.
const MAX_CONNECTIONS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct StoredLocalSendState {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    cert_der_hex: String,
    #[serde(default)]
    key_pkcs8_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MulticastDto {
    alias: String,
    #[serde(default = "default_version")]
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_type: Option<String>,
    #[serde(default)]
    fingerprint: String,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default = "default_protocol")]
    protocol: String,
    #[serde(default)]
    download: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    announce: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    announcement: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InfoDto {
    alias: String,
    #[serde(default = "default_version")]
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_type: Option<String>,
    #[serde(default)]
    fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protocol: Option<String>,
    #[serde(default)]
    download: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileDto {
    id: String,
    file_name: String,
    size: u64,
    file_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrepareUploadRequestDto {
    info: InfoDto,
    files: HashMap<String, FileDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrepareUploadResponseDto {
    session_id: String,
    files: HashMap<String, String>,
}

fn default_version() -> String {
    LOCALSEND_PROTOCOL_VERSION.into()
}

fn default_port() -> u16 {
    LOCALSEND_DEFAULT_PORT
}

fn default_protocol() -> String {
    "https".into()
}

fn device_kind_str(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Phone => "mobile",
        DeviceKind::Tablet => "tablet",
        DeviceKind::Desktop | DeviceKind::Laptop | DeviceKind::Unknown => "desktop",
    }
}

#[derive(Debug, Clone)]
struct IncomingFileSpec {
    file_id: String,
    token: String,
    safe_name: String,
    folder: Option<String>,
    size: u64,
    /// The sender's SHA-256 of the file, when it gave a well-formed one.
    sha256: Option<String>,
    part_path: PathBuf,
    uploaded: bool,
    /// An upload of this file is under way (a second one is refused).
    uploading: bool,
}

struct UploadSession {
    transfer: Transfer,
    peer_name: String,
    staging_dir: PathBuf,
    files: Vec<IncomingFileSpec>,
    folder_roots: HashMap<String, PathBuf>,
    saved_items: Vec<PathBuf>,
    cancel: CancellationToken,
    last_progress: Instant,
    /// The last upload request or progress, for expiring idle sessions.
    last_activity: Instant,
    /// The sender's address; only it may cancel the session.
    peer_ip: std::net::IpAddr,
}

struct RunningState {
    cancel: CancellationToken,
    announce_tx: tokio::sync::mpsc::UnboundedSender<()>,
}

/// Manages LocalSend discovery, server, and active upload sessions for a [`Node`](crate::Node).
pub(crate) struct LocalSendState {
    data_dir: PathBuf,
    protector: Arc<dyn KeyProtector>,
    configured_port: u16,
    enabled: AtomicBool,
    receiving: AtomicBool,
    bound_port: Mutex<u16>,
    identity: LocalSendIdentity,
    server_tls: Arc<ServerConfig>,
    client_tls: Arc<ClientConfig>,
    peers: Mutex<Peers>,
    running: Mutex<Option<RunningState>>,
    pending_approvals: Mutex<HashMap<String, PendingApproval>>,
    sessions: Mutex<HashMap<String, Arc<Mutex<UploadSession>>>>,
    /// Known peers whose claimed new address is being checked: a flood of
    /// announces makes one check at a time per peer, not one per announce.
    confirming: Mutex<std::collections::HashSet<DeviceId>>,
    /// Where an announce is being answered now: at most [`MAX_ANSWERS`], one each.
    answering: Mutex<std::collections::HashSet<(String, u16)>>,
}

/// A transfer waiting for the user's answer, and the address that asked.
struct PendingApproval {
    ip: IpAddr,
    answer: oneshot::Sender<bool>,
}

impl std::fmt::Debug for LocalSendState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalSendState")
            .field("enabled", &self.enabled.load(Ordering::Relaxed))
            .field("receiving", &self.receiving.load(Ordering::Relaxed))
            .field("fingerprint", &self.identity.fingerprint)
            .finish_non_exhaustive()
    }
}

impl LocalSendState {
    pub fn open(data_dir: &Path, protector: Arc<dyn KeyProtector>, configured_port: u16) -> Result<Self> {
        let state_path = data_dir.join(STATE_FILE);
        let found: Option<(StoredLocalSendState, bool)> = match fs::read(&state_path) {
            Ok(saved) => open_stored(protector.as_ref(), &saved)
                .ok()
                .and_then(|(plain, was_plain)| Some((serde_json::from_slice(&plain).ok()?, was_plain))),
            Err(e) if e.kind() == ErrorKind::NotFound => Some((StoredLocalSendState::default(), false)),
            Err(_) => None,
        };
        let (mut stored, was_plain) = found.unwrap_or_else(|| {
            keep_aside(&state_path);
            (StoredLocalSendState::default(), false)
        });

        let identity = match decode_stored_identity(&stored) {
            Some(id) => {
                if was_plain && let Err(e) = save_stored_state(data_dir, &*protector, &stored) {
                    tracing::warn!(error = %e, "can't seal the LocalSend identity");
                }
                id
            }
            None => {
                let id = generate_self_signed_identity()?;
                stored.cert_der_hex = data_encoding::HEXLOWER.encode(&id.cert_der);
                stored.key_pkcs8_hex = data_encoding::HEXLOWER.encode(&id.key_pkcs8);
                if let Err(e) = save_stored_state(data_dir, &*protector, &stored) {
                    // Runs anyway; the next start makes a new identity, which
                    // LocalSend peers see as a new device.
                    tracing::warn!(error = %e, "can't save the LocalSend identity");
                }
                id
            }
        };

        let server_tls = Arc::new(build_server_tls_config(&identity)?);
        let client_tls = Arc::new(build_client_tls_config()?);

        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            protector,
            configured_port: if configured_port == 0 { LOCALSEND_DEFAULT_PORT } else { configured_port },
            enabled: AtomicBool::new(stored.enabled),
            receiving: AtomicBool::new(false),
            bound_port: Mutex::new(if configured_port == 0 {
                LOCALSEND_DEFAULT_PORT
            } else {
                configured_port
            }),
            identity,
            server_tls,
            client_tls,
            peers: Mutex::default(),
            answering: Mutex::default(),
            running: Mutex::new(None),
            pending_approvals: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            confirming: Mutex::new(std::collections::HashSet::new()),
        })
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// This device's LocalSend certificate fingerprint.
    pub(crate) fn fingerprint(&self) -> &str {
        &self.identity.fingerprint
    }

    pub fn receiving(&self) -> bool {
        self.receiving.load(Ordering::Relaxed)
    }

    pub fn bound_port(&self) -> u16 {
        *self.bound_port.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_enabled(&self, shared: &Arc<Shared>, enabled: bool) -> Result<()> {
        let stored = StoredLocalSendState {
            enabled,
            cert_der_hex: data_encoding::HEXLOWER.encode(&self.identity.cert_der),
            key_pkcs8_hex: data_encoding::HEXLOWER.encode(&self.identity.key_pkcs8),
        };
        // Saved first, so memory never disagrees with disk.
        save_stored_state(&self.data_dir, &*self.protector, &stored)?;
        let prev = self.enabled.swap(enabled, Ordering::SeqCst);

        if enabled && !prev {
            self.start(shared);
        } else if !enabled && prev {
            self.stop(shared);
        }
        shared.emit(NodeEvent::LocalSendChanged);
        Ok(())
    }

    pub fn peers(&self) -> Vec<LocalSendPeer> {
        let mut list: Vec<LocalSendPeer> =
            self.peers.lock().unwrap_or_else(|e| e.into_inner()).0.values().map(|(p, _)| p.clone()).collect();
        list.sort_by(|a, b| {
            a.alias.cmp(&b.alias).then_with(|| a.ip.cmp(&b.ip)).then_with(|| a.port.cmp(&b.port))
        });
        list
    }

    pub fn peer(&self, id: &DeviceId) -> Option<LocalSendPeer> {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn has_peer(&self, id: &DeviceId) -> bool {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some()
    }

    pub fn peer_name(&self, id: &DeviceId) -> Option<String> {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|p| p.alias.clone())
    }

    pub fn upsert_peer(&self, shared: &Shared, peer: LocalSendPeer) -> bool {
        if peer.fingerprint == self.identity.fingerprint {
            return false;
        }
        let Some(peer) = peer.tidied() else { return false };
        let changed = {
            let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            if downgrades(peers.get(&peer.id), &peer) {
                return false;
            }
            peers.insert(peer)
        };
        if changed {
            shared.emit(NodeEvent::LocalSendChanged);
        }
        changed
    }

    /// Records a peer from what it said of itself, unverified: an announce, a
    /// register or an upload request. A peer already known keeps its address;
    /// true when the update claimed another one.
    pub fn upsert_unverified_peer(&self, shared: &Shared, peer: LocalSendPeer) -> bool {
        if peer.fingerprint == self.identity.fingerprint {
            return false;
        }
        let Some(mut peer) = peer.tidied() else { return false };
        let (changed, moved) = {
            let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            let known = peers.get(&peer.id);
            if downgrades(known, &peer) {
                return false;
            }
            let moved = keep_known_address(known, &mut peer);
            (peers.insert(peer), moved)
        };
        if changed {
            shared.emit(NodeEvent::LocalSendChanged);
        }
        moved
    }

    pub fn resolve_transfer_approval(&self, id: &str, accepted: bool) -> bool {
        if let Some(pending) = self.pending_approvals.lock().unwrap_or_else(|e| e.into_inner()).remove(id) {
            let _ = pending.answer.send(accepted);
            true
        } else {
            false
        }
    }

    pub fn refresh(&self, shared: &Arc<Shared>) {
        if !self.enabled() {
            return;
        }
        // Called from apps' UI threads too, outside the runtime.
        let _runtime = shared.runtime.enter();
        if let Some(running) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = running.announce_tx.send(());
        }
        let weak = Arc::downgrade(shared);
        let port = self.configured_port;
        tokio::spawn(async move {
            if let Some(s) = weak.upgrade() {
                let _ = probe_peer(&s, "127.0.0.1", port).await;
                if port != LOCALSEND_DEFAULT_PORT {
                    let _ = probe_peer(&s, "127.0.0.1", LOCALSEND_DEFAULT_PORT).await;
                }
            }
        });
    }

    pub fn start(&self, shared: &Arc<Shared>) {
        // Called from apps' UI threads too (turning LocalSend on), outside the
        // runtime: its servers and announcer run on the node's.
        let _runtime = shared.runtime.enter();
        let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return;
        }
        let cancel = shared.cancel.child_token();
        let (announce_tx, mut announce_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let configured_port = self.configured_port;

        // Bind TCP listener synchronously via std::net::TcpListener or inside tokio task.
        let std_listener = match std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, configured_port)) {
            Ok(l) => {
                let _ = l.set_nonblocking(true);
                Some(l)
            }
            Err(e) => {
                tracing::info!(
                    port = configured_port,
                    error = %e,
                    "LocalSend TCP port is in use by another app; G7 Link will still discover and send to LocalSend peers"
                );
                None
            }
        };

        let (bound_port, receiving) = match &std_listener {
            Some(l) => (l.local_addr().map(|a| a.port()).unwrap_or(configured_port), true),
            None => (configured_port, false),
        };
        *self.bound_port.lock().unwrap_or_else(|e| e.into_inner()) = bound_port;
        self.receiving.store(receiving, Ordering::SeqCst);

        *guard = Some(RunningState { cancel: cancel.clone(), announce_tx: announce_tx.clone() });
        drop(guard);

        // Spawn TCP server if we acquired the port.
        if let Some(std_listener) = std_listener {
            let weak = Arc::downgrade(shared);
            let tcp_cancel = cancel.child_token();
            tokio::spawn(async move {
                let Ok(listener) = TcpListener::from_std(std_listener) else { return };
                let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
                loop {
                    let slot = tokio::select! {
                        _ = tcp_cancel.cancelled() => return,
                        slot = slots.clone().acquire_owned() => match slot {
                            Ok(slot) => slot,
                            Err(_) => return,
                        },
                    };
                    let accepted = tokio::select! {
                        _ = tcp_cancel.cancelled() => return,
                        res = listener.accept() => res,
                    };
                    let Ok((stream, remote_addr)) = accepted else { continue };
                    let Some(shared) = weak.upgrade() else { return };
                    let conn_cancel = tcp_cancel.child_token();
                    tokio::spawn(async move {
                        handle_incoming_connection(shared, stream, remote_addr, conn_cancel).await;
                        drop(slot);
                    });
                }
            });
        }

        // Spawn UDP multicast discovery + periodic announcer.
        let weak = Arc::downgrade(shared);
        let udp_cancel = cancel.child_token();
        tokio::spawn(async move {
            let udp =
                match bind_multicast_socket(LOCALSEND_DEFAULT_PORT).or_else(|_| bind_multicast_socket(0)) {
                    Ok(sock) => Arc::new(sock),
                    Err(e) => {
                        tracing::warn!(error = %e, "can't bind LocalSend UDP discovery socket");
                        return;
                    }
                };

            let custom_udp = if bound_port != LOCALSEND_DEFAULT_PORT && bound_port != 0 {
                bind_multicast_socket(bound_port).ok().map(Arc::new)
            } else {
                None
            };

            if let Some(s) = weak.upgrade() {
                send_multicast_announcement(&s, &udp, bound_port, receiving).await;
                let _ = probe_peer(&s, "127.0.0.1", configured_port).await;
                if configured_port != LOCALSEND_DEFAULT_PORT {
                    let _ = probe_peer(&s, "127.0.0.1", LOCALSEND_DEFAULT_PORT).await;
                }
            }

            if let Some(custom) = custom_udp {
                let weak_custom = weak.clone();
                let custom_cancel = udp_cancel.child_token();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    loop {
                        let recv = tokio::select! {
                            _ = custom_cancel.cancelled() => return,
                            r = custom.recv_from(&mut buf) => r,
                        };
                        let Ok((n, src)) = recv else { continue };
                        let Some(shared) = weak_custom.upgrade() else { return };
                        handle_udp_packet(&shared, &buf[..n], src).await;
                    }
                });
            }

            let mut buf = vec![0u8; 8192];
            let mut ticker = tokio::time::interval(Duration::from_secs(10));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = udp_cancel.cancelled() => return,
                    _ = ticker.tick() => {
                        let Some(shared) = weak.upgrade() else { return };
                        send_multicast_announcement(&shared, &udp, bound_port, receiving).await;
                    }
                    Some(()) = announce_rx.recv() => {
                        let Some(shared) = weak.upgrade() else { return };
                        send_multicast_announcement(&shared, &udp, bound_port, receiving).await;
                    }
                    res = udp.recv_from(&mut buf) => {
                        let Ok((n, src)) = res else { continue };
                        let Some(shared) = weak.upgrade() else { return };
                        handle_udp_packet(&shared, &buf[..n], src).await;
                    }
                }
            }
        });
    }

    pub fn stop(&self, shared: &Shared) {
        if let Some(running) = self.running.lock().unwrap_or_else(|e| e.into_inner()).take() {
            running.cancel.cancel();
        }
        self.receiving.store(false, Ordering::SeqCst);
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).0.clear();
        for (_, pending) in self.pending_approvals.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            let _ = pending.answer.send(false);
        }
        let sessions: Vec<_> = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
        for (_, session) in sessions {
            end_session(shared, &session, TransferState::Cancelled);
        }
        shared.emit(NodeEvent::LocalSendChanged);
    }

    /// Ends sessions that have had no upload for [`SESSION_IDLE`].
    fn sweep_idle_sessions(&self, shared: &Shared) {
        let idle: Vec<_> = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = sessions
                .iter()
                .filter(|(_, s)| {
                    s.lock().unwrap_or_else(|e| e.into_inner()).last_activity.elapsed() >= SESSION_IDLE
                })
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter().filter_map(|id| sessions.remove(&id)).collect()
        };
        for session in idle {
            end_session(shared, &session, TransferState::Cancelled);
        }
    }
}

fn random_token() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..16).map(|_| ALPHABET[rand::random_range(0..ALPHABET.len())] as char).collect()
}

#[cfg(test)]
mod tests;
