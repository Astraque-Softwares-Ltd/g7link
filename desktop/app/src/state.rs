// SPDX-License-Identifier: GPL-3.0-or-later
//! What the UI shows, kept in plain Rust: the core's events and the UI's own
//! commands are folded into [`AppState`], and Qt objects are told which parts
//! changed so they can refresh. Nothing here touches Qt, so it is unit-tested.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    time::{Instant, SystemTime},
};

use g7link_core::{
    Battery, CapabilityMatrix, DeviceId, DeviceInfo, DiscoveredDevice, LinkState, LocalSendPeer, MediaPlayer,
    Notification, PairedDevice, PairingFailure, PhoneToggles, PowerLevel, Transfer, Why,
};

mod events;
mod hub;
mod notifications;
#[cfg(test)]
mod tests;
mod transfers;

pub use hub::Hub;

/// Which parts of the state changed, so listeners refresh only what they show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changes(u64);

impl Changes {
    pub const NONE: Changes = Changes(0);
    pub const STATUS: Changes = Changes(1);
    pub const DEVICES: Changes = Changes(1 << 1);
    pub const DISCOVERED: Changes = Changes(1 << 2);
    pub const PAIRING: Changes = Changes(1 << 3);
    pub const CAPABILITIES: Changes = Changes(1 << 4);
    pub const RINGING: Changes = Changes(1 << 5);
    pub const NOTIFICATIONS: Changes = Changes(1 << 6);
    pub const TRANSFERS: Changes = Changes(1 << 7);
    pub const MEDIA: Changes = Changes(1 << 8);
    /// Notification history, or whether it's kept.
    pub const HISTORY: Changes = Changes(1 << 9);
    /// Apps that sent notifications, and the user's rules for them.
    pub const APPS: Changes = Changes(1 << 10);
    /// An update was found (see crate::updater).
    pub const UPDATE: Changes = Changes(1 << 11);
    /// A phone's text messages (kept by crate::messages).
    pub const MESSAGES: Changes = Changes(1 << 12);
    /// Mirroring a phone's screen (kept by crate::mirror).
    pub const MIRROR: Changes = Changes(1 << 13);
    /// A call in progress on a phone (kept by crate::calls).
    pub const CALLS: Changes = Changes(1 << 14);
    /// A phone's photo gallery (kept by crate::photos).
    pub const PHOTOS: Changes = Changes(1 << 15);
    /// Remote input prompt or laser pointer overlay state.
    pub const REMOTE: Changes = Changes(1 << 16);
    /// A phone's quick settings toggles.
    pub const TOGGLES: Changes = Changes(1 << 17);
    /// This PC's Deck layout or live state (kept by crate::deck).
    pub const DECK: Changes = Changes(1 << 18);
    /// Phone as a webcam state or preferences (kept by crate::webcam).
    pub const WEBCAM: Changes = Changes(1 << 19);
    /// Encrypted local clipboard history (kept by g7link_core).
    pub const CLIPBOARD: Changes = Changes(1 << 20);
    /// Local cross-device timeline (kept by g7link_core).
    pub const TIMELINE: Changes = Changes(1 << 21);
    /// Continuity Camera capture request or fallback paste prompt state.
    pub const CONTINUITY: Changes = Changes(1 << 22);
    /// Command Palette open/search/results state (kept by crate::command_palette).
    pub const PALETTE: Changes = Changes(1 << 23);
    /// Data retention & local storage summary (Settings → Data & storage).
    pub const DATA_RETENTION: Changes = Changes(1 << 24);
    /// LocalSend LAN interop settings or discovered peers changed.
    pub const LOCALSEND: Changes = Changes(1 << 25);
    /// Desktop preferences changed from a background/remote event.
    pub const PREFS: Changes = Changes(1 << 26);
    /// High-frequency per-device metrics (RTT, battery, power) changed without structural device changes.
    pub const DEVICE_METRICS: Changes = Changes(1 << 27);
    /// Offline send queue items changed.
    pub const QUEUE: Changes = Changes(1 << 28);
    /// Phone as microphone state or output (kept by crate::phone_mic).
    pub const MIC: Changes = Changes(1 << 29);
    /// Photo backup settings or progress (kept by crate::photo_backup).
    pub const PHOTO_BACKUP: Changes = Changes(1 << 30);
    /// What the Agents page shows (kept by crate::agents).
    pub const AGENTS: Changes = Changes(1 << 31);
    /// The screen recorder (kept by crate::recorder).
    pub const RECORDER: Changes = Changes(1 << 32);

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn intersects(self, other: Changes) -> bool {
        self.0 & other.0 != 0
    }
}

impl std::ops::BitOr for Changes {
    type Output = Changes;
    fn bitor(self, rhs: Changes) -> Changes {
        Changes(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Changes {
    fn bitor_assign(&mut self, rhs: Changes) {
        self.0 |= rhs.0;
    }
}

/// Whether the core is running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreStatus {
    Starting,
    Ready { device_id: DeviceId, name: String },
    Failed(String),
}

/// A paired device as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceView {
    pub id: DeviceId,
    pub info: DeviceInfo,
    pub paired_at: i64,
    pub link: LinkState,
    pub battery: Option<Battery>,
    pub power: PowerLevel,
    /// Whether this PC reconnects to it by itself (`Node::set_reconnect`).
    pub reconnect: bool,
    /// Why it is offline, when the core can name a reason.
    pub why: Option<Why>,
}

impl From<PairedDevice> for DeviceView {
    fn from(d: PairedDevice) -> Self {
        DeviceView {
            id: d.id,
            info: d.info,
            paired_at: d.paired_at,
            link: d.link,
            battery: None,
            power: PowerLevel::Basic,
            reconnect: d.reconnect,
            why: None,
        }
    }
}

/// A player on a paired device (docs/protocol/media.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerView {
    pub device: DeviceId,
    /// Without its artwork, which is in `art`.
    pub player: MediaPlayer,
    pub art: Option<PathBuf>,
    /// When `player.position` was current.
    pub at: SystemTime,
}

/// The pairing screen's state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PairingView {
    #[default]
    Idle,
    /// Asking the core for a pairing link.
    Starting,
    /// Showing a QR code for this link until `expires_at`.
    Hosting {
        uri: String,
        expires_at: SystemTime,
    },
    /// Dialing a nearby device that is in pairing mode.
    Connecting {
        peer: DeviceId,
    },
    /// Both screens show this code; the user confirms it matches.
    Comparing {
        peer: DeviceId,
        code: String,
    },
    /// This user confirmed; waiting for the other device.
    Confirmed {
        peer: DeviceId,
        code: String,
    },
    Paired {
        device: DeviceId,
        name: String,
    },
    Failed(PairingFailure),
}

/// A phone notification as the UI shows it. The icon bytes are kept on disk
/// (see [`AppState::app_icons`]), not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationView {
    pub device: DeviceId,
    pub notification: Notification,
}

/// What the user wants from an app's notifications on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppRule {
    /// In the feed, and as desktop notifications.
    #[default]
    Show,
    /// In the feed only: no pop-ups or sounds.
    Quiet,
    /// Not shown at all.
    Hidden,
}

/// A notification that went away on the phone (or was dismissed here).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub device: DeviceId,
    pub notification: Notification,
    /// Unix milliseconds.
    pub removed_at: i64,
}

/// How long history is kept, and how much of it.
pub const HISTORY_MS: i64 = 24 * 3600 * 1000;
pub const MAX_HISTORY: usize = 300;

/// A reply sent from this PC to a notification, shown under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentReply {
    pub text: String,
    /// Still on its way to the phone.
    pub pending: bool,
}

/// A file transfer as the UI shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct TransferView {
    pub transfer: Transfer,
    /// Recent speed, bytes per second (0 when not running).
    pub rate: f64,
    /// When progress was last reported.
    pub(crate) sampled: Instant,
}

pub fn unix_ms(time: SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Finished transfers kept in the list.
pub const MAX_FINISHED_TRANSFERS: usize = 20;

/// The most notifications kept; the oldest go first.
pub const MAX_NOTIFICATIONS: usize = 200;

#[derive(Debug, Default)]
pub struct AppState {
    pub status: Option<CoreStatus>,
    /// Paired devices, in pairing order.
    pub devices: Vec<DeviceView>,
    pub discovered: Vec<DiscoveredDevice>,
    pub pairing: PairingView,
    pub matrices: HashMap<DeviceId, CapabilityMatrix>,
    /// Bumped whenever `matrices` or a device toggle the other device keeps
    /// the same changes (the UI reads toggles with the capabilities).
    pub matrices_version: u32,
    /// Latest quick settings toggles per paired phone.
    pub toggles: HashMap<DeviceId, PhoneToggles>,
    /// Bumped whenever `toggles` changes.
    pub toggles_version: u32,
    /// The device that asked this PC to ring, while it rings.
    pub ringing_from: Option<DeviceId>,
    pub ringing_devices: BTreeSet<DeviceId>,
    /// Phone notifications, newest first.
    pub notifications: Vec<NotificationView>,
    /// App icon files by package name.
    pub app_icons: HashMap<String, PathBuf>,
    /// Picture files of notifications that have one, by device and key.
    pub notification_images: HashMap<(DeviceId, String), PathBuf>,
    /// Replies sent from this PC, per notification, oldest first.
    pub replies: HashMap<(DeviceId, String), Vec<SentReply>>,
    /// File transfers, newest first.
    pub transfers: Vec<TransferView>,
    /// Media players on paired devices, each device's in its order.
    pub media: Vec<PlayerView>,
    /// Apps that sent notifications (package → name), and the user's rules
    /// for those that aren't shown normally.
    pub app_names: BTreeMap<String, String>,
    pub app_rules: BTreeMap<String, AppRule>,
    /// Apps whose notification groups are currently expanded in the feed.
    pub expanded_apps: BTreeSet<String>,
    /// Most recently dismissed notification(s) for in-feed undo.
    pub last_dismissed: Vec<NotificationView>,
    pub last_dismissed_label: String,
    /// Notifications cleared here, by device and key, with the post time they
    /// had. The phone can't always remove them (missed calls, alarms) or
    /// isn't reachable yet, and its next list (after a reconnect, or Refresh)
    /// mustn't bring them back. A newer post under the same key shows again.
    pub cleared: HashMap<(DeviceId, String), i64>,
    /// Notifications that went away, newest first, while history is kept.
    pub history: Vec<HistoryEntry>,
    pub history_enabled: bool,
    /// Phone asking to control this PC for the first time while `remote_input` is off.
    pub remote_prompt: Option<DeviceId>,
    /// Phone asking to use Agents on this PC for the first time while `agents` is off.
    pub agents_prompt: Option<DeviceId>,
    /// Phone asking to see sessions started on this PC for the first time
    /// while `agent_sessions` is off (`agents` on).
    pub agent_sessions_prompt: Option<DeviceId>,
    /// Phone asking to reply into sessions started on this PC for the first
    /// time while `agent_reply` is off (`agents` and `agent_sessions` on).
    pub agent_reply_prompt: Option<DeviceId>,
    /// Phone asking to use Bluetooth with this PC while `ble_link` is off.
    pub ble_prompt: Option<DeviceId>,
    /// Phone asking to view this PC's screen while `pc_mirror` is off.
    pub pc_mirror_prompt: Option<(DeviceId, g7link_core::MirrorStart)>,
    /// Active laser pointer overlay (`(device, x, y)` in `0.0..=1.0`).
    pub laser: Option<(DeviceId, f32, f32)>,
    /// This PC's physical adapters and Wake-on-LAN readiness.
    pub wake: crate::sys::wol::WakeStatus,
    /// Whether LocalSend LAN interop is enabled and whether port 53317 is bound for receiving.
    pub localsend_enabled: bool,
    pub localsend_receiving: bool,
    /// Discovered LocalSend peers on the LAN.
    pub localsend_peers: Vec<LocalSendPeer>,
    /// Persistent outbound queue items waiting for an offline device or in flight.
    pub send_queue: Vec<g7link_core::QueueItem>,
}

impl AppState {
    pub fn core_status(&self) -> CoreStatus {
        self.status.clone().unwrap_or(CoreStatus::Starting)
    }

    pub fn device(&self, id: &DeviceId) -> Option<&DeviceView> {
        self.devices.iter().find(|d| d.id == *id)
    }

    fn device_mut(&mut self, id: &DeviceId) -> Option<&mut DeviceView> {
        self.devices.iter_mut().find(|d| d.id == *id)
    }

    /// A name for any device we know of (paired, nearby, or LocalSend peer).
    /// If the user set a custom nickname for a paired device on this PC, it takes precedence.
    pub fn name_of(&self, id: &DeviceId) -> Option<String> {
        crate::settings::nickname_for(&id.to_string())
            .or_else(|| self.device(id).map(|d| d.info.name.clone()))
            .or_else(|| self.discovered.iter().find(|d| d.id == *id).and_then(|d| d.name.clone()))
            .or_else(|| self.localsend_peers.iter().find(|p| p.id == *id).map(|p| p.alias.clone()))
    }

    /// Sorts paired devices so connected (`Online`) phones appear first, then
    /// `Connecting`, then `Offline` (most recently seen first, falling back to
    /// `paired_at` order).
    fn sort_devices(&mut self) {
        let tier = |link: &LinkState| match link {
            LinkState::Online { .. } => 0u8,
            LinkState::Connecting => 1u8,
            LinkState::Offline { .. } => 2u8,
        };
        let last_seen = |link: &LinkState| match link {
            LinkState::Offline { last_seen } => last_seen.unwrap_or(0),
            _ => 0,
        };
        self.devices.sort_by(|a, b| {
            tier(&a.link)
                .cmp(&tier(&b.link))
                .then_with(|| last_seen(&b.link).cmp(&last_seen(&a.link)))
                .then_with(|| a.paired_at.cmp(&b.paired_at))
        });
    }

    /// Replaces the device list (at startup, from the core's store).
    pub fn set_devices(&mut self, devices: Vec<PairedDevice>) -> Changes {
        self.devices = devices.into_iter().map(DeviceView::from).collect();
        self.sort_devices();
        Changes::DEVICES
    }

    /// Replaces a device's players.
    pub fn set_media(&mut self, device: DeviceId, players: Vec<PlayerView>) -> Changes {
        let at = self.media.iter().position(|p| p.device == device).unwrap_or(self.media.len());
        let before: Vec<PlayerView> = self.media.iter().filter(|p| p.device == device).cloned().collect();
        if before.is_empty() && players.is_empty() {
            return Changes::NONE;
        }
        self.media.retain(|p| p.device != device);
        let at = at.min(self.media.len());
        self.media.splice(at..at, players);
        Changes::MEDIA
    }

    /// Why a device is offline, as the core last judged it; a connected one has no reason.
    pub fn set_why(&mut self, id: &DeviceId, why: Option<Why>) -> Changes {
        self.update_device(id, |d| d.why = why.filter(|_| !matches!(d.link, LinkState::Online { .. })))
    }

    pub fn set_matrix(&mut self, matrix: CapabilityMatrix) -> Changes {
        self.matrices.insert(matrix.device, matrix);
        self.matrices_version = self.matrices_version.wrapping_add(1);
        Changes::CAPABILITIES
    }

    pub fn set_toggles(&mut self, device: DeviceId, toggles: Option<PhoneToggles>) -> Changes {
        let changed = match toggles {
            Some(t) if self.toggles.get(&device) == Some(&t) => false,
            Some(t) => {
                self.toggles.insert(device, t);
                true
            }
            None => self.toggles.remove(&device).is_some(),
        };
        if changed {
            self.toggles_version = self.toggles_version.wrapping_add(1);
            Changes::TOGGLES
        } else {
            Changes::NONE
        }
    }

    pub fn set_pairing(&mut self, next: PairingView) -> Changes {
        if self.pairing == next {
            return Changes::NONE;
        }
        self.pairing = next;
        Changes::PAIRING
    }

    pub fn set_wake(&mut self, next: crate::sys::wol::WakeStatus) -> Changes {
        if self.wake == next {
            return Changes::NONE;
        }
        self.wake = next;
        Changes::STATUS
    }
}
