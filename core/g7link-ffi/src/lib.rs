// SPDX-License-Identifier: MPL-2.0
//! UniFFI bindings for `g7link-core`, used by the Android app.
//!
//! The boundary uses plain records and enums (see
//! docs/architecture/core-api.md). The node runs on its own Tokio runtime;
//! every async method executes there, so the foreign side can await it from
//! any executor (Kotlin coroutines). Events are delivered to a foreign
//! listener on a core thread; the listener should hand them off quickly.

mod agent_catalog_records;
pub use agent_catalog_records::*;
mod agent_enums;
pub use agent_enums::*;
mod agent_session_records;
pub use agent_session_records::*;
mod agent_thread_records;
pub use agent_thread_records::*;
mod ble_records;
pub use ble_records::*;
mod clipboard_records;
pub use clipboard_records::*;
mod control_records;
pub use control_records::*;
mod conversions;
mod device_records;
pub use device_records::*;
mod event;
pub use event::*;
mod event_conversion;
mod foreign;
pub use foreign::*;
mod link_tools;
pub use link_tools::*;
mod media_records;
pub use media_records::*;
mod mirror_records;
pub use mirror_records::*;
mod node_agents;
mod node_clipboard;
mod node_device;
mod node_files;
mod node_media;
mod node_mirror;
mod node_pairing;
mod node_phone_data;
mod node_remote;
mod node_timeline;
mod notification_records;
pub use notification_records::*;
mod palette_records;
pub use palette_records::*;
mod phone_content_records;
pub use phone_content_records::*;
mod platform_adapter;
mod queue_records;
pub use queue_records::*;
mod relay_records;
pub use relay_records::*;
mod remote_records;
pub use remote_records::*;
mod storage_records;
pub use storage_records::*;
#[cfg(test)]
mod tests;
mod timeline_records;
pub use timeline_records::*;
mod transfer_records;
pub use transfer_records::*;

use std::{path::PathBuf, sync::Arc, time::Duration};

use g7link_core as core;
use g7link_core::{DeviceId, LinkState, Node, NodeConfig};
use tokio::{runtime::Runtime, sync::broadcast::error::RecvError};

use crate::agent_catalog_records::with_built_in_capabilities;
use crate::conversions::features;
use crate::mirror_records::PcMirrorClocks;
use crate::platform_adapter::{KeyProtectorAdapter, PlatformAdapter};

uniffi::setup_scaffolding!();

mod agent_beside;
mod agent_control;
mod agent_folders;
mod agent_git;
mod agent_handoff;
mod agent_history;
mod agent_move;
mod agent_presence;
mod agent_reply;
pub mod agent_rows;
mod agent_scripts;
mod sound_figures;
mod why;

pub use agent_beside::*;
pub use agent_control::*;
pub use agent_folders::*;
pub use agent_git::*;
pub use agent_handoff::*;
pub use agent_history::*;
pub use agent_move::*;
pub use agent_presence::*;
pub use agent_reply::*;
pub use agent_scripts::*;
pub use sound_figures::*;
pub use why::*;

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) fn ms(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

macro_rules! private_debug {
    ($($t:ty),*) => {$(
        /// Never prints numbers, names or text (protocol v1 §11).
        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($t)).finish_non_exhaustive()
            }
        }
    )*};
}
private_debug!(SmsThread, SmsMessage, SmsPartData, SmsAttachment, CallLogEntry, ContactNumber, Contact);

private_debug!(
    PhotoAlbum,
    PhotoItem,
    PhotoThumb,
    StorageEntry,
    StorageListing,
    ClipboardHistoryEntry,
    TimelineEntry,
    FfiQueueItem
);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum G7LinkError {
    #[error("device is not paired")]
    NotPaired,
    #[error("device is offline")]
    Offline,
    #[error("the operation was denied")]
    Denied,
    #[error("declined")]
    Declined,
    #[error("timed out")]
    Timeout,
    /// `this_device`: whether this app (true) or the other device's app
    /// (false) needs an update.
    #[error("an app is too old for this connection")]
    VersionTooOld { this_device: bool },
    #[error("not supported by the other device")]
    Unsupported,
    #[error("it no longer exists")]
    NotFound,
    #[error("too large to send")]
    TooLarge,
    /// The other device has too much in flight: worth trying again shortly.
    #[error("the other device is busy")]
    Busy,
    #[error("send queue is full: {reason}")]
    QueueFull { reason: String },
    #[error("no pairing in progress")]
    NotPairing,
    #[error("invalid pairing link")]
    InvalidPairingLink,
    #[error("invalid device ID")]
    InvalidDeviceId,
    #[error("network error: {reason}")]
    Network { reason: String },
    #[error("storage error: {reason}")]
    Storage { reason: String },
    #[error("internal error: {reason}")]
    Internal { reason: String },
}

impl From<core::Error> for G7LinkError {
    fn from(e: core::Error) -> Self {
        match e {
            core::Error::NotPaired => G7LinkError::NotPaired,
            core::Error::Offline => G7LinkError::Offline,
            core::Error::Denied => G7LinkError::Denied,
            core::Error::Declined => G7LinkError::Declined,
            core::Error::Timeout => G7LinkError::Timeout,
            core::Error::VersionTooOld { side } => {
                G7LinkError::VersionTooOld { this_device: side == core::Side::Local }
            }
            core::Error::Unsupported => G7LinkError::Unsupported,
            core::Error::NotFound => G7LinkError::NotFound,
            // Only for a write or delete that says what it expects: a PC's.
            core::Error::Conflict => G7LinkError::Internal { reason: core::Error::Conflict.to_string() },
            core::Error::TooLarge => G7LinkError::TooLarge,
            core::Error::Busy => G7LinkError::Busy,
            core::Error::QueueFull(reason) => G7LinkError::QueueFull { reason },
            core::Error::NotPairing => G7LinkError::NotPairing,
            core::Error::InvalidPairingLink(_) => G7LinkError::InvalidPairingLink,
            core::Error::Network(reason) => G7LinkError::Network { reason },
            core::Error::Storage(reason) => G7LinkError::Storage { reason },
            core::Error::Io(e) => G7LinkError::Storage { reason: e.to_string() },
            core::Error::Protocol(reason) | core::Error::Internal(reason) => G7LinkError::Internal { reason },
        }
    }
}

type Result<T, E = G7LinkError> = std::result::Result<T, E>;

fn parse_id(id: &str) -> Result<DeviceId> {
    id.parse().map_err(|_| G7LinkError::InvalidDeviceId)
}

// ---- The node ----

#[derive(Debug, Clone, uniffi::Record)]
pub struct NodeOptions {
    /// App-private directory for the identity and database.
    pub data_dir: String,
    pub device: DeviceInfo,
    pub app_version: String,
    pub power: PowerLevel,
    /// Allow connections through relays when away from home.
    pub away_mode: bool,
    /// Where received files are put once complete (the app then moves them
    /// where the user finds them).
    pub downloads_dir: String,
    /// Loopback TCP port (`127.0.0.1:<port>`) for the USB tunnel on Android.
    #[uniffi(default = Some(53319))]
    pub usb_port: Option<u16>,
}

/// The G7 Link engine. One per app process.
#[derive(uniffi::Object)]
pub struct G7LinkNode {
    runtime: Runtime,
    node: Node,
    /// The clocks of PCs whose screens show here (`pc_mirror_clock`).
    pc_mirror_clocks: Arc<PcMirrorClocks>,
}

impl std::fmt::Debug for G7LinkNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("G7LinkNode").field("node", &self.node).finish_non_exhaustive()
    }
}

impl G7LinkNode {
    /// Runs `fut` on the node's runtime and waits for it from the caller's
    /// executor.
    async fn run<T: Send + 'static>(&self, fut: impl Future<Output = T> + Send + 'static) -> T {
        match self.runtime.spawn(fut).await {
            Ok(value) => value,
            Err(e) => std::panic::resume_unwind(e.into_panic()),
        }
    }

    /// Runs `fut` on the node's runtime and blocks the calling thread until it finishes.
    fn block_on_rt<T: Send + 'static>(&self, fut: impl Future<Output = T> + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.runtime.spawn(async move {
            let _ = tx.send(fut.await);
        });
        rx.recv().expect("g7link-core runtime task panicked")
    }
}

#[uniffi::export]
impl G7LinkNode {
    /// Loads or creates this device's identity and trust store, starts
    /// networking and starts delivering events to `listener`. Blocks for
    /// the (short) startup; call it off the main thread.
    #[uniffi::constructor]
    pub fn start(
        options: NodeOptions,
        platform: Arc<dyn Platform>,
        key_protector: Arc<dyn KeyProtector>,
        listener: Arc<dyn EventListener>,
    ) -> Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("g7link-core")
            .enable_all()
            .build()
            .map_err(|e| G7LinkError::Internal { reason: e.to_string() })?;
        let mut config =
            NodeConfig::new(PathBuf::from(options.data_dir), options.device.into(), options.app_version);
        config.power = options.power.into();
        config.away_mode = options.away_mode;
        config.downloads_dir = Some(PathBuf::from(options.downloads_dir));
        config.usb_port = options.usb_port;
        config.key_protector = Some(Arc::new(KeyProtectorAdapter(key_protector)));
        with_built_in_capabilities(&mut config.capabilities);
        let pc_mirror_clocks = Arc::new(PcMirrorClocks::default());
        let adapter = PlatformAdapter(platform, listener.clone(), pc_mirror_clocks.clone());
        let node = runtime.block_on(Node::start(config, Arc::new(adapter)))?;

        let mut events = node.events();
        let node_for_events = node.clone();
        runtime.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        if let Some(ev) = Event::from_node(event) {
                            listener.on_event(ev);
                        }
                    }
                    Err(RecvError::Lagged(missed)) => {
                        tracing::warn!(missed, "event listener fell behind; resynchronizing state");
                        let devices = node_for_events.paired_devices().unwrap_or_else(|e| {
                            tracing::warn!(error = %e, "can't read paired devices to resynchronize");
                            Vec::new()
                        });
                        for d in devices {
                            // Read before the link is said, so a reason isn't said of a device
                            // that connected in between.
                            let why = (!matches!(d.link, LinkState::Online { .. }))
                                .then(|| node_for_events.why_offline(&d.id))
                                .flatten();
                            listener
                                .on_event(Event::LinkChanged { id: d.id.to_string(), link: d.link.into() });
                            listener.on_event(Event::WhyOffline {
                                id: d.id.to_string(),
                                why: why.map(Into::into),
                            });
                            listener.on_event(Event::WakeInfoChanged {
                                id: d.id.to_string(),
                                can_wake: d.can_wake,
                            });
                            listener
                                .on_event(Event::ReconnectChanged { id: d.id.to_string(), on: d.reconnect });
                            listener.on_event(Event::PeerInfoChanged {
                                id: d.id.to_string(),
                                info: d.info.into(),
                            });
                            if let Ok(matrix) = node_for_events.capabilities(d.id) {
                                listener.on_event(Event::Capabilities {
                                    id: d.id.to_string(),
                                    features: features(&matrix),
                                });
                            }
                        }
                        listener.on_event(Event::QueueChanged);
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
        Ok(Arc::new(G7LinkNode { runtime, node, pc_mirror_clocks }))
    }

    /// This device's ID (z-base-32).
    pub fn device_id(&self) -> String {
        self.node.device_id().to_string()
    }

    /// Stops networking and tells connected devices.
    pub async fn shutdown(&self) {
        let node = self.node.clone();
        self.run(async move {
            if tokio::time::timeout(SHUTDOWN_TIMEOUT, node.shutdown()).await.is_err() {
                tracing::warn!("shutdown timed out");
            }
        })
        .await;
    }
}

/// Whether `address` is an IP literal in Tailscale's ranges (`100.64.0.0/10`,
/// `fd7a:115c:a1e0::/48`), with or without a `%zone`; false for anything else.
#[uniffi::export]
pub fn is_tailnet_address(address: String) -> bool {
    let ip = address.trim().split('%').next().unwrap_or_default();
    ip.parse::<std::net::IpAddr>().is_ok_and(core::is_tailnet_ip)
}

/// The install ID for a platform ID that survives reinstalls (Android's `ANDROID_ID`):
/// a salted hash, so the raw ID never leaves the device. `None` for an empty input.
#[uniffi::export]
pub fn install_id_from(platform_id: String) -> Option<String> {
    core::install_id_from(&platform_id)
}

/// The phone maker's token for `DeviceInfo.maker`, from Android's
/// `Build.BRAND` and `Build.MANUFACTURER` as they are: the brand decides
/// (a Redmi is "redmi"), the manufacturer only when the brand is unknown.
/// `None` for a maker without a mark.
#[uniffi::export]
pub fn maker_token(brand: String, manufacturer: String) -> Option<String> {
    core::marks::maker_token(&brand, &manufacturer).map(str::to_owned)
}

/// Sends core logs to the platform log (logcat on Android). Call once,
/// before starting the node. `filter` uses tracing's syntax, e.g. "info".
#[uniffi::export]
pub fn init_logging(filter: String) {
    use tracing_subscriber::{EnvFilter, prelude::*};
    let filter = EnvFilter::try_new(&filter).unwrap_or_else(|_| EnvFilter::new("info"));
    #[cfg(target_os = "android")]
    let layer = paranoid_android::layer("G7Link").with_ansi(false);
    #[cfg(not(target_os = "android"))]
    let layer = tracing_subscriber::fmt::layer();
    let _ = tracing_subscriber::registry().with(filter).with(layer).try_init();
}

/// `app.g7link.android.core.AndroidContext.nativeInstall(context)`: gives the
/// core the application's `Context`, so it reads the phone's DNS servers
/// (see `g7link_core::install_android_context`). The library is loaded
/// with `System.loadLibrary` for this; JNA's calls use the same copy.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_g7link_android_core_AndroidContext_nativeInstall(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    context: jni_sys::jobject,
) {
    // Set only once it worked, so a failed call can be tried again.
    static INSTALLED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let mut installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    if *installed || env.is_null() || context.is_null() {
        return;
    }
    // SAFETY: `env` is the calling thread's JNI environment (checked
    // non-null), valid for this call; the global reference keeps `context`
    // alive for good, and the JavaVM lives as long as the process.
    unsafe {
        let functions = &**env;
        let mut vm: *mut jni_sys::JavaVM = std::ptr::null_mut();
        if (functions.v1_1.GetJavaVM)(env, &mut vm) != jni_sys::JNI_OK || vm.is_null() {
            return;
        }
        let global = (functions.v1_1.NewGlobalRef)(env, context);
        if global.is_null() {
            return;
        }
        g7link_core::install_android_context(vm.cast(), global.cast());
    }
    *installed = true;
}
