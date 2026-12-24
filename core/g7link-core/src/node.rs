// SPDX-License-Identifier: MPL-2.0
//! [`Node`]: the core's entry point. Owns the network endpoint, the trust
//! store, live sessions and one reconnect supervisor per paired device.

mod agent_ops;
mod allowed_paths;
mod capability_ops;
mod capture_ops;
mod clipboard_ops;
mod diagnostics_ops;
mod dialing;
mod emit;
mod endpoint;
mod file_ops;
mod lan_discovery;
mod links;
mod local_state_ops;
mod mirror_ops;
mod pairing_ops;
mod peer_changes;
mod phone_content_ops;
mod protocols;
mod queue_delivery;
mod relay_ops;
mod remote_ops;
mod sessions;
mod storage_ops;
#[cfg(test)]
mod tests;
mod timeline_ops;
mod transfer_control;
mod usb_tunnel;

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

use g7link_protocol::{
    ALPN_PAIR, ALPN_SESSION, ALPN_SESSION_V0, DeviceId,
    messages::{Battery, DeviceInfo, DeviceKind, Notification, PowerLevel},
};
use iroh::{Endpoint, RelayMap, address_lookup::MemoryLookup, protocol::Router};
use tokio::sync::{Notify, broadcast};
use tokio_util::sync::CancellationToken;

use crate::{
    Error, NodeConfig, Platform, Result,
    events::{DiscoveredDevice, LinkState, NodeEvent},
    features::CapabilityMatrix,
    identity,
    notifications::Feed,
    pairing::PairingState,
    relays::RelaySettings,
    session::{CLOSE_NORMAL, Session},
    store::Store,
    transfer,
};
use allowed_paths::default_gateways;
use endpoint::{PORT_RETRIES, Ports, bind_endpoint, bind_retrying, port_order};
use lan_discovery::start_lan_discovery;
use protocols::{PairProtocol, SessionProtocol, TombstoneProtocol};
use queue_delivery::run_queue_coordinator;

pub use diagnostics_ops::PeerDiagnostics;
pub(crate) use lan_discovery::sync_name_on_lan;
pub use timeline_ops::DataRetentionCounts;

const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
/// The longest wait between redials of an offline device. Waking for a
/// handshake every 30 s all night kept phones from sleeping; a network change,
/// a LAN sighting, the PC dialing in or the phone being unlocked
/// (`network_changed`) all redial at once anyway.
const BACKOFF_MAX: Duration = Duration::from_secs(120);
/// The per-device setting behind [`Node::set_reconnect`], on unless the user
/// turned it off. Not one of the toggles the apps list.
const RECONNECT_TOGGLE: &str = "reconnect";
/// How long the device with the higher ID waits before dialing (see `maintain`).
const DEFER_DIAL: Duration = Duration::from_millis(750);
/// How long a phone plugged into a PC waits for the PC to dial through the cable before
/// dialing itself (see [`Shared::usb_tunnel_inbound`]).
const USB_DIAL_GRACE: Duration = Duration::from_secs(6);
/// Broadcast channel capacity for [`NodeEvent`]s: large enough to absorb initial
/// notification snapshots and multi-peer capability/state bursts without lagging
/// UI or FFI subscribers.
const EVENT_CAPACITY: usize = 2048;
/// Most payload bytes (sound, captured images) the event ring may hold for a
/// subscriber that hasn't caught up before sound is let go (see [`Shared::emit`]).
const EVENT_PAYLOAD_BUDGET: usize = 16 * 1024 * 1024;
/// Most devices remembered as seen on the LAN. Anyone there can announce
/// identities, so when it's full the oldest one not paired makes room.
const MAX_LAN_SIGHTINGS: usize = 256;
/// Most addresses kept from one LAN sighting.
const MAX_SIGHTING_ADDRS: usize = 16;
/// A connection with no traffic for this long is dead, and a quiet one gets a
/// keep-alive this often. Both match iroh's own per-path limits (it pings an
/// idle path every 5 s and drops one silent for 15 s), so a device that
/// drops off shows as offline within ~15 s. Shorter kept the phone's Wi-Fi
/// and CPU from ever sleeping on a connected phone.
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(5);
const IDLE_TIMEOUT: Duration = Duration::from_secs(15);
/// How often this device asks the LAN who's there (mDNS). Answers to others'
/// queries go out at once either way, so only a device showing a nearby list
/// (pairing) needs to ask often; asking every 700 ms all the time kept phones
/// awake (`Node::set_discovery_fast`).
const MDNS_FAST: Duration = Duration::from_millis(700);
const MDNS_SLOW: Duration = Duration::from_secs(30);

/// How often the LAN is asked when a device should be found now
/// ([`Node::look_for_devices`]), and how far apart: multicast gets lost on
/// Wi-Fi, and a phone may only listen for the seconds its screen is on.
const LAN_ASKS: usize = 4;
const LAN_ASK_GAP: Duration = Duration::from_secs(1);
/// How long opening a stream the PC asked for (its screen, an app window)
/// waits for the connection to come back if it just dropped or was replaced.
const STREAM_RECONNECT_WAIT: Duration = Duration::from_secs(10);

/// Capabilities every build offers.
const BASE_CAPABILITIES: &[&str] = &[
    "core.ping",
    "device.battery",
    "device.ring",
    "files.transfer",
    "clip.image",
    "media.remote",
    "link.open",
    "task.notify",
    g7link_protocol::messages::UPDATE_HINT,
    g7link_protocol::messages::mirror::PACE,
    g7link_protocol::messages::link_why::CAPABILITY,
];

/// This device's mutable description, sent to peers.
#[derive(Debug, Clone)]
pub(crate) struct LocalState {
    pub app_version: String,
    pub device: DeviceInfo,
    pub power: PowerLevel,
    pub extra_capabilities: Vec<String>,
    pub battery: Option<Battery>,
    /// Watching adb for USB phones: can start a phone's Elevated helper over USB.
    pub adb: bool,
    /// Test hook ([`Node::debug_without_link_why`]): `link.why` isn't offered.
    pub without_link_why: bool,
}

impl LocalState {
    /// Whether the base capability `cap` is left out (a test hook).
    fn withheld(&self, cap: &str) -> bool {
        self.without_link_why && cap == g7link_protocol::messages::link_why::CAPABILITY
    }

    pub fn capabilities(&self) -> Vec<String> {
        let mut caps: Vec<String> =
            BASE_CAPABILITIES.iter().filter(|c| !self.withheld(c)).map(|c| (*c).to_owned()).collect();
        if !matches!(self.device.kind, DeviceKind::Phone | DeviceKind::Tablet) {
            caps.push(g7link_protocol::messages::continuity_camera::RECEIVE.to_owned());
            caps.push(g7link_protocol::messages::mirror::SOUND_STATS.to_owned());
        }
        if matches!(self.device.kind, DeviceKind::Phone | DeviceKind::Tablet) {
            caps.push(g7link_protocol::messages::agent::REMOTE.to_owned());
        }
        for cap in &self.extra_capabilities {
            if !caps.contains(cap) {
                caps.push(cap.clone());
            }
        }
        if self.adb {
            caps.push(g7link_protocol::messages::elevated::USB.to_owned());
        }
        caps
    }

    /// Whether this device offers `cap`: `capabilities()` without building the list.
    pub fn offers(&self, cap: &str) -> bool {
        (BASE_CAPABILITIES.contains(&cap) && !self.withheld(cap))
            || ((cap == g7link_protocol::messages::continuity_camera::RECEIVE
                || cap == g7link_protocol::messages::mirror::SOUND_STATS)
                && !matches!(self.device.kind, DeviceKind::Phone | DeviceKind::Tablet))
            || (cap == g7link_protocol::messages::agent::REMOTE
                && matches!(self.device.kind, DeviceKind::Phone | DeviceKind::Tablet))
            || self.extra_capabilities.iter().any(|c| c == cap)
            || (self.adb && cap == g7link_protocol::messages::elevated::USB)
    }
}

struct Supervisor {
    wake: Arc<Notify>,
    cancel: CancellationToken,
}

/// A PC's reader of a phone's mirroring: the phone, the session, video or sound.
pub(crate) type MirrorStop = (DeviceId, u32, &'static str);

/// State shared by the node, its sessions and background tasks.
/// Notifications kept for listing and search as they arrive, at most: the
/// oldest goes first. (A full snapshot is what the phone shows, which Android
/// itself limits.)
const NOTIFICATION_HISTORY_MAX: usize = 1000;

pub(crate) struct Shared {
    pub id: DeviceId,
    secret: iroh::SecretKey,
    pub endpoint: Endpoint,
    pub store: Store,
    pub platform: Arc<dyn Platform>,
    pub local: RwLock<LocalState>,
    pub pairing: PairingState,
    pub cancel: CancellationToken,
    events: broadcast::Sender<NodeEvent>,
    /// The payload bytes of the events last sent, newest last, as many as the ring holds.
    event_payloads: Mutex<std::collections::VecDeque<usize>>,
    sessions: Mutex<HashMap<DeviceId, Arc<Session>>>,
    links: Mutex<HashMap<DeviceId, LinkState>>,
    supervisors: Mutex<HashMap<DeviceId, Supervisor>>,
    discovered: Mutex<HashMap<DeviceId, DiscoveredDevice>>,
    /// Last LAN mDNS sighting per peer (timestamp and announced socket addresses).
    lan_seen: Mutex<HashMap<DeviceId, (std::time::Instant, Vec<SocketAddr>)>>,
    /// Each paired device's LocalSend fingerprint, from its hello: the
    /// LocalSend nearby list leaves those devices out.
    paired_localsend: Mutex<HashMap<DeviceId, String>>,
    /// The newest build this device heard of, per channel (`announce_update`),
    /// for peers that connect later.
    update_hints: Mutex<HashMap<String, String>>,
    /// The running mDNS's task and whether it asks often (`install_mdns`);
    /// `None` without LAN discovery.
    lan_discovery: Mutex<Option<(CancellationToken, bool)>>,
    /// The interface each LAN address was last seen on ([`search_again_on_new_cards`]).
    lan_cards: Mutex<HashMap<std::net::Ipv4Addr, u32>>,
    /// Tells mDNS to ask the LAN who's there now ([`ask_when_told`]).
    lan_ask: Arc<Notify>,
    /// Whether this device's mDNS record carries its name (`announced_name`).
    name_on_lan: std::sync::atomic::AtomicBool,
    /// Per incoming transfer: whose turn it is on its part files, and how to
    /// tell the one running to stop.
    #[allow(clippy::type_complexity)]
    pub(crate) incoming_turns: Mutex<HashMap<String, (Arc<tokio::sync::Mutex<()>>, CancellationToken)>>,
    /// Transfers that arrived whole, for senders that never heard so.
    pub(crate) received: Mutex<transfer::Received>,
    /// Consecutive direct/QUIC dial failures per peer since last connected.
    dial_failures: Mutex<HashMap<DeviceId, u32>>,
    /// The last capability matrix emitted per device, to emit only changes.
    matrices: Mutex<HashMap<DeviceId, CapabilityMatrix>>,
    pub(crate) away_mode: std::sync::atomic::AtomicBool,
    relay_settings: Mutex<RelaySettings>,
    relay_map: RelayMap,
    #[cfg(target_os = "linux")]
    relay_connector: Option<crate::direct_network::RelayConnector>,
    /// Whether the user has the app open: heartbeats ping more often then.
    pub(crate) interactive: Arc<crate::session::Interactive>,
    /// The addresses this device dials paired devices at (`remember_addrs`).
    pub(crate) memory: MemoryLookup,
    /// Typed names for paired devices and their lookups (`reach.rs`).
    pub(crate) manual: Mutex<HashMap<DeviceId, crate::reach::ManualAddrs>>,
    /// Told each time a lookup of a typed name ends.
    pub(crate) resolve_done: Notify,
    /// The `device.reach` last sent to every connected peer.
    pub(crate) sent_reach: tokio::sync::Mutex<Option<g7link_protocol::messages::DeviceReach>>,
    /// This device's notifications, when it mirrors them (phones).
    pub notifications: Feed,
    /// Local notification history for fast listing and substring search.
    pub(crate) notification_history: Mutex<Vec<Notification>>,
    /// This device's media players (docs/protocol/media.md).
    pub players: crate::media::Players,
    pub(crate) rings: crate::ring::Rings,
    /// Bluetooth links with paired devices, and requests waiting on them.
    pub(crate) ble: crate::ble_link::BleLinks,
    /// This phone's call in progress (docs/protocol/calls.md).
    pub(crate) calls: crate::calls::Current,
    /// This phone's quick settings state (docs/protocol/toggles.md).
    pub(crate) toggles: crate::toggles::Current,
    /// This PC's Wake-on-LAN adapter addresses (docs/protocol/actions.md).
    pub(crate) wake_info: crate::actions::CurrentWakeInfo,
    /// Active watched tasks on this PC (`task.notify`, `docs/protocol/actions.md`).
    pub(crate) tasks: crate::actions::ActiveTasks,
    /// This PC's Deck layout and live state, and connected PCs' Decks (docs/protocol/deck.md).
    pub(crate) deck: crate::deck::Current,
    /// Agent threads: this PC's catalog and phones' watches, or PCs' catalogs (docs/protocol/agents.md).
    pub(crate) agents: crate::agents::Agents,
    /// Stop signals for phone screens shown here, by phone.
    pub(crate) mirror_stops: Mutex<HashMap<MirrorStop, Arc<tokio::sync::Notify>>>,
    /// Active outgoing mirror session IDs requested by peers (`(peer, session)`).
    pub(crate) outgoing_mirror_sessions: Mutex<std::collections::HashSet<(DeviceId, u32)>>,
    /// Peers granted one-time reverse-mirror consent for the current session.
    pub(crate) pc_mirror_sessions: Mutex<std::collections::HashSet<DeviceId>>,
    /// What phones say about the sound they send here.
    pub(crate) sound_sources: crate::mirror::SoundSources,
    /// Play on phone offers this PC made, by phone: the player and when.
    pub(crate) watch_offers: Mutex<HashMap<DeviceId, crate::media::WatchOffer>>,
    /// Stop signals for phone webcam streams arriving here, by phone.
    pub(crate) webcam_stops: Mutex<HashMap<DeviceId, Arc<tokio::sync::Notify>>>,
    /// Stop signals for phone microphone streams arriving here, by phone.
    pub(crate) mic_stops: Mutex<HashMap<DeviceId, Arc<tokio::sync::Notify>>>,
    /// Per-peer rate limiters and prompt state for remote input.
    pub(crate) remote: Mutex<crate::remote::RemoteState>,
    /// Per-peer prompt state and open folders for the storage service.
    pub(crate) storage: Mutex<crate::storage::StorageState>,
    /// Encrypted-at-rest history of the last 50 clips exchanged with peers.
    pub(crate) clipboard_history: crate::clipboard_history::ClipboardHistoryStore,
    /// Smart suggestion for the most recently received text clip, if any.
    pub(crate) last_clip_suggestion: Mutex<Option<(DeviceId, crate::ClipSuggestion)>>,
    pub(crate) private_clip_lifetime: std::time::Duration,
    /// The pending clear of the latest private clipboard value: a newer one replaces it.
    pub(crate) private_clip_clear: Mutex<Option<tokio::task::AbortHandle>>,
    /// LocalSend v2.1 discovery, server, and outgoing transfers.
    pub(crate) localsend: crate::localsend::LocalSendState,
    /// Bound loopback TCP port for the phone-side USB tunnel listener (0 if disabled).
    pub(crate) usb_listener_port: std::sync::atomic::AtomicU16,
    /// Active loopback UDP bridge ports mapped to the `DeviceId` their `UsbHello` claimed.
    pub(crate) usb_bridge_ports: Arc<Mutex<HashMap<u16, DeviceId>>>,
    /// USB tunnels whose plaintext `UsbHello` arrived but whose QUIC identity is not yet verified.
    pub(crate) usb_pending: Mutex<HashMap<u16, PendingUsbTunnel>>,
    /// Active USB tunnel peers mapped to their local UDP bridge address and cancellation token.
    pub(crate) usb_peers: Arc<Mutex<HashMap<DeviceId, (SocketAddr, CancellationToken)>>>,
    /// The adb server this PC watches for phones, if it uses adb.
    pub(crate) adb_server: Option<SocketAddr>,
    /// The adb serial, adb server, and local UDP bridge port each USB-tunnelled phone is on.
    pub(crate) usb_serials: Mutex<HashMap<DeviceId, (String, SocketAddr, u16)>>,
    /// Elevated helpers started over USB, by phone: they run until dropped.
    pub(crate) usb_helpers: Mutex<HashMap<DeviceId, tokio::task::JoinHandle<()>>>,
    /// How this PC last failed to reach each phone's Wireless debugging, at a
    /// port the phone named (`false`) and searching for it (`true`).
    pub(crate) adb_attempts: Mutex<HashMap<(DeviceId, bool), crate::elevated_usb::Attempt>>,
    /// Peers whose USB tunnel this device accepted (a phone plugged into that PC).
    pub(crate) usb_inbound: Mutex<std::collections::HashSet<DeviceId>>,
    /// USB peers that are only paired by hand (Android emulators).
    pub(crate) usb_manual_pair: Mutex<std::collections::HashSet<DeviceId>>,
    /// Wakes the PC-side ADB watcher immediately on `refresh()`.
    pub(crate) usb_poke: Notify,
    /// Wakes the persistent send-queue coordinator when items are enqueued, retried, or sessions change.
    pub(crate) queue_notify: Arc<Notify>,
    /// Peers currently being drained by a per-peer queue runner task.
    pub(crate) queue_active_peers: Mutex<std::collections::HashSet<DeviceId>>,
    /// Number of wake-up ticks executed by `run_queue_coordinator`.
    pub(crate) queue_coordinator_ticks: std::sync::atomic::AtomicUsize,
    pub data_dir: std::path::PathBuf,
    /// Where received files go.
    pub downloads_dir: std::path::PathBuf,
    /// Running or paused transfers, to pause, resume, or cancel them.
    transfers: Mutex<HashMap<String, TransferControl>>,
    /// The node's runtime, for work started from non-async callers.
    pub(crate) runtime: tokio::runtime::Handle,
    /// One Away mode change at a time.
    away_switch: tokio::sync::Mutex<()>,
    /// Each paired device's capabilities as stored, for checks made per
    /// message (a pointer datagram, a pacing report) without the store.
    peer_caps: RwLock<HashMap<DeviceId, Arc<std::collections::BTreeSet<String>>>>,
    /// RPCs a new session lets this side have in flight to its peer.
    pub(crate) outgoing_rpc_limit: std::sync::atomic::AtomicUsize,
    /// Session tasks running now, across all sessions.
    pub(crate) session_tasks: Arc<std::sync::atomic::AtomicUsize>,
    /// This device's default gateways, read at start and after network changes.
    gateways: RwLock<Vec<std::net::IpAddr>>,
    /// Test hook: the heartbeat sees no allowed path while set.
    debug_refuse_paths: std::sync::atomic::AtomicBool,
    /// When each paired device on an old protocol was last said to need an update.
    pub(crate) needs_update_said: Mutex<HashMap<DeviceId, std::time::Instant>>,
    /// Phone: capture requests waiting on each PC, so a prompt that comes
    /// after its answer is dropped.
    pub(crate) capture_waiting: Mutex<HashMap<DeviceId, usize>>,
    /// Why offline devices are offline, and the drops kept (`crate::why`).
    pub(crate) why: crate::why::Tracker,
}

/// How long a receiver's resume that overtook its pause still counts: the
/// two travel on different streams of one connection, so well under this.
const EARLY_RESUME_WINDOW: Duration = Duration::from_secs(10);

pub(crate) struct TransferControl {
    pub cancel: CancellationToken,
    pub paused: tokio::sync::watch::Sender<bool>,
    pub peer: DeviceId,
    pub direction: transfer::Direction,
    pub paused_transfer: Option<transfer::Transfer>,
    pub running: bool,
    /// When the receiver's `files.resume` came in while this sender didn't
    /// know it was paused yet: the resume travels on the control stream and
    /// can overtake the paused transfer stream's reset.
    pub early_resume: Option<std::time::Instant>,
}

pub(crate) struct PendingUsbTunnel {
    pub peer: DeviceId,
    pub name: String,
    pub bridge_addr: SocketAddr,
    pub cancel: CancellationToken,
    pub inbound: bool,
    pub auto_pair: bool,
    pub serial: Option<(String, SocketAddr)>,
    pub on_verified: Option<Box<dyn FnOnce() + Send>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").field("id", &self.id).finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The G7 Link engine. One per app.
///
/// Commands are async methods; everything that changes is reported through
/// [`Node::events`]. Cheap to clone.
#[derive(Clone)]
pub struct Node {
    shared: Arc<Shared>,
    router: Arc<Router>,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node").field("id", &self.shared.id).finish_non_exhaustive()
    }
}

impl Node {
    /// Loads or creates the device identity and trust store, starts
    /// networking, and begins reconnecting to paired devices.
    pub async fn start(config: NodeConfig, platform: Arc<dyn Platform>) -> Result<Node> {
        std::fs::create_dir_all(&config.data_dir)?;
        let protector = match config.key_protector.clone() {
            Some(protector) => protector,
            // May wait for the user to unlock their keyring.
            None => tokio::task::spawn_blocking(identity::default_protector)
                .await
                .map_err(|e| Error::Internal(e.to_string()))?,
        };
        let secret = identity::load_or_create(&config.data_dir, protector.as_ref())?;
        let protector = identity::protector_for_data(&config.data_dir, protector);
        let store = Store::open(&config.data_dir)?;
        let relay_settings = store.relay_settings().unwrap_or_else(|err| {
            tracing::warn!(%err, "can't load relay settings; using defaults");
            RelaySettings::default()
        });
        let relay_map = relay_settings.enabled_map(config.away_mode);
        #[cfg(not(target_os = "linux"))]
        let proxy = None;
        #[cfg(target_os = "linux")]
        let relay_connector = match config.network_interface.as_ref().filter(|name| !name.is_empty()) {
            Some(name) => Some(crate::direct_network::RelayConnector::start(name.clone()).await?),
            None => None,
        };
        #[cfg(target_os = "linux")]
        let proxy = relay_connector.as_ref().map(|route| route.url());
        if let Err(e) = store.seal_queue_with(protector.clone()) {
            tracing::warn!(error = %e, "can't seal the send queue");
        }
        let _ = store.reset_interrupted_sending();
        if let Err(e) = store.prune_chats() {
            tracing::warn!(error = %e, "can't prune the stored chats");
        }
        if let Err(e) = store.prune_drops(crate::now_unix()) {
            tracing::warn!(error = %e, "can't prune the stored drops");
        }
        let _ = store.expire_stale_queue_items(crate::now_unix_ms());
        let clipboard_history =
            crate::clipboard_history::ClipboardHistoryStore::open(&config.data_dir, protector.clone());
        let localsend =
            crate::localsend::LocalSendState::open(&config.data_dir, protector, config.localsend_port)?;

        // A stable port lets paired devices reconnect to the addresses they
        // remember even where local discovery is blocked (guest Wi-Fi, some
        // routers and VPNs), and lets firewall rules name it. Take the
        // preferred port if it's free, else reuse the last one, else any free
        // port, and remember what was taken.
        let saved = if config.port == 0 { Ports::load(&config.data_dir) } else { None };
        let endpoint = if config.port != 0 {
            let required = Ports { v4: config.port, v6: Some(config.port) };
            bind_retrying(&config, &secret, required, PORT_RETRIES, &relay_map, proxy).await?
        } else {
            let mut found = None;
            for (ports, retries) in port_order(config.preferred_port, saved, config.away_mode) {
                match bind_retrying(&config, &secret, ports, retries, &relay_map, proxy).await {
                    Ok(endpoint) => {
                        found = Some(endpoint);
                        break;
                    }
                    Err(e) => {
                        tracing::info!(error = %e, port = ports.v4, "port unavailable; trying the next")
                    }
                }
            }
            match found {
                Some(endpoint) => endpoint,
                None => bind_endpoint(&config, secret.clone(), None, relay_map.clone(), proxy).await?,
            }
        };
        if config.port == 0
            && let Some(bound) = Ports::of(&endpoint.bound_sockets())
            && Some(bound) != saved
        {
            bound.save(&config.data_dir);
        }
        let id = crate::device_id(&endpoint.id());

        let lookups = endpoint.address_lookup().map_err(crate::error::net)?;
        let memory = MemoryLookup::new();
        lookups.add(memory.clone());

        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let shared = Arc::new(Shared {
            id,
            secret,
            endpoint: endpoint.clone(),
            store,
            platform,
            local: RwLock::new(LocalState {
                app_version: config.app_version.clone(),
                device: config.device.clone(),
                power: config.power,
                extra_capabilities: config.capabilities.clone(),
                battery: None,
                adb: config.adb_server.is_some(),
                without_link_why: false,
            }),
            pairing: PairingState::default(),
            cancel: CancellationToken::new(),
            events,
            event_payloads: Mutex::new(std::collections::VecDeque::with_capacity(EVENT_CAPACITY)),
            sessions: Mutex::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
            supervisors: Mutex::new(HashMap::new()),
            discovered: Mutex::new(HashMap::new()),
            lan_seen: Mutex::new(HashMap::new()),
            paired_localsend: Mutex::new(HashMap::new()),
            update_hints: Mutex::new(HashMap::new()),
            lan_discovery: Mutex::new(None),
            lan_cards: Mutex::default(),
            lan_ask: Arc::default(),
            name_on_lan: std::sync::atomic::AtomicBool::new(false),
            incoming_turns: Mutex::new(HashMap::new()),
            received: Mutex::default(),
            dial_failures: Mutex::new(HashMap::new()),
            matrices: Mutex::new(HashMap::new()),
            away_mode: std::sync::atomic::AtomicBool::new(config.away_mode),
            relay_settings: Mutex::new(relay_settings),
            relay_map,
            #[cfg(target_os = "linux")]
            relay_connector,
            interactive: Default::default(),
            memory,
            manual: Mutex::new(HashMap::new()),
            resolve_done: Notify::new(),
            sent_reach: tokio::sync::Mutex::new(None),
            notifications: Feed::default(),
            notification_history: Mutex::new(Vec::new()),
            players: Default::default(),
            rings: Default::default(),
            ble: Default::default(),
            calls: Default::default(),
            toggles: Default::default(),
            wake_info: Default::default(),
            tasks: Default::default(),
            deck: Default::default(),
            agents: Default::default(),
            mirror_stops: Mutex::new(HashMap::new()),
            outgoing_mirror_sessions: Mutex::new(std::collections::HashSet::new()),
            pc_mirror_sessions: Mutex::new(std::collections::HashSet::new()),
            sound_sources: Default::default(),
            watch_offers: Mutex::new(HashMap::new()),
            webcam_stops: Mutex::new(HashMap::new()),
            mic_stops: Mutex::new(HashMap::new()),
            remote: Mutex::new(Default::default()),
            storage: Mutex::new(Default::default()),
            clipboard_history,
            last_clip_suggestion: Mutex::new(None),
            private_clip_lifetime: config.private_clip_lifetime,
            private_clip_clear: Mutex::new(None),
            localsend,
            usb_listener_port: std::sync::atomic::AtomicU16::new(0),
            usb_bridge_ports: Arc::new(Mutex::new(HashMap::new())),
            usb_pending: Mutex::new(HashMap::new()),
            usb_peers: Arc::new(Mutex::new(HashMap::new())),
            adb_server: config.adb_server,
            usb_serials: Mutex::new(HashMap::new()),
            usb_helpers: Mutex::new(HashMap::new()),
            adb_attempts: Mutex::new(HashMap::new()),
            usb_inbound: Mutex::new(std::collections::HashSet::new()),
            usb_manual_pair: Mutex::new(std::collections::HashSet::new()),
            usb_poke: Notify::new(),
            queue_notify: Arc::new(Notify::new()),
            queue_active_peers: Mutex::new(std::collections::HashSet::new()),
            queue_coordinator_ticks: std::sync::atomic::AtomicUsize::new(0),
            data_dir: config.data_dir.clone(),
            downloads_dir: config.downloads_dir.clone().unwrap_or_else(|| config.data_dir.join("received")),
            transfers: Mutex::new(HashMap::new()),
            runtime: tokio::runtime::Handle::current(),
            away_switch: tokio::sync::Mutex::new(()),
            peer_caps: RwLock::new(HashMap::new()),
            outgoing_rpc_limit: std::sync::atomic::AtomicUsize::new(crate::rpc::MAX_OUTGOING_RPCS),
            session_tasks: Default::default(),
            needs_update_said: Mutex::new(HashMap::new()),
            debug_refuse_paths: Default::default(),
            gateways: RwLock::new(default_gateways()),
            capture_waiting: Mutex::new(HashMap::new()),
            why: crate::why::Tracker::new(crate::now_unix()),
        });

        if config.lan_discovery {
            start_lan_discovery(&shared)?;
        }
        if shared.localsend.enabled() {
            shared.localsend.start(&shared);
        }

        tokio::spawn(crate::wire_stats::watch_starvation(shared.cancel.clone()));

        let router = Router::builder(endpoint)
            .accept(ALPN_SESSION, SessionProtocol(Arc::downgrade(&shared)))
            .accept(ALPN_SESSION_V0, TombstoneProtocol(Arc::downgrade(&shared)))
            .accept(ALPN_PAIR, PairProtocol(Arc::downgrade(&shared)))
            .spawn();

        if let Some(preferred_port) = config.usb_port {
            crate::usb::start_phone_listener(&shared, preferred_port);
        }
        if let Some(adb_addr) = config.adb_server {
            crate::usb::start_adb_watcher(&shared, adb_addr);
        }

        let incoming = shared.incoming_dir();
        tokio::task::spawn_blocking(move || transfer::clean_incoming(&incoming));

        for peer in shared.store.list_peers()? {
            if let Some(crate::reach::AddressHost::Name(name)) = peer.manual_addr.as_ref().map(|a| &a.host) {
                shared.set_manual_name(&peer.id, Some(name));
                shared.refresh_manual(&peer.id);
            }
            // remember_addrs keeps only LAN addresses while away mode is off.
            // The stored list keeps the rest, for when it's turned on again.
            shared.remember_addrs(&peer.id, &shared.known_addrs(&peer));
            shared.start_supervisor(peer.id);
        }
        run_queue_coordinator(Arc::downgrade(&shared), shared.cancel.child_token());
        tracing::info!(device = %id.short(), lan = config.lan_discovery, away = config.away_mode, "node started");
        Ok(Node { shared, router: Arc::new(router) })
    }

    /// Stops all sessions and networking.
    pub async fn shutdown(&self) {
        // Closed before anything is cancelled: a cancelled session closes its
        // connection too, with another reason, and the first close is the one
        // the peer reads ("shutdown" is how it knows the app was closed).
        let open: Vec<_> = lock(&self.shared.sessions).values().cloned().collect();
        for session in open {
            session.close(CLOSE_NORMAL, b"shutdown");
        }
        self.shared.cancel.cancel();
        self.stop_ringing().await;
        crate::elevated_usb::stop_all(&self.shared);
        self.shared.localsend.stop(&self.shared);
        let sessions: Vec<_> = lock(&self.shared.sessions).drain().map(|(_, s)| s).collect();
        for session in sessions {
            session.close(CLOSE_NORMAL, b"shutdown");
        }
        if let Err(e) = self.router.shutdown().await {
            tracing::warn!(error = %e, "router shutdown failed");
        }
        self.shared.endpoint.close().await;
        #[cfg(target_os = "linux")]
        if let Some(connector) = &self.shared.relay_connector {
            connector.close();
        }
    }

    pub fn device_id(&self) -> DeviceId {
        self.shared.id
    }

    /// The node's state, for the `impl Node` blocks of other modules
    /// (`agent_history`).
    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Subscribes to node events. Each subscriber gets its own stream.
    pub fn events(&self) -> broadcast::Receiver<NodeEvent> {
        self.shared.events.subscribe()
    }

    /// This device's direct addresses (for diagnostics and tests).
    pub async fn direct_addrs(&self) -> Vec<SocketAddr> {
        self.shared.direct_addrs().await
    }

    /// The UDP port the node listens on (IPv4).
    pub fn listen_port(&self) -> Option<u16> {
        self.shared.bound_v4_port()
    }

    /// Returns the loopback TCP port the phone-side USB tunnel listener is
    /// bound to, if enabled via [`NodeConfig::usb_port`].
    pub fn usb_port(&self) -> Option<u16> {
        let port = self.shared.usb_listener_port.load(std::sync::atomic::Ordering::Relaxed);
        (port != 0).then_some(port)
    }

    /// Connects a PC-side USB tunnel to a forwarded phone loopback TCP address
    /// (`127.0.0.1:<port>`) and returns the phone's [`DeviceId`].
    pub async fn connect_usb_tunnel(&self, forwarded_tcp: SocketAddr) -> Result<DeviceId> {
        crate::usb::connect_usb_tunnel(&self.shared, forwarded_tcp).await
    }
}
