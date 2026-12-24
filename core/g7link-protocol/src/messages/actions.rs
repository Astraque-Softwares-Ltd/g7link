// SPDX-License-Identifier: MPL-2.0
//! Actions (docs/protocol/actions.md).

use serde::{Deserialize, Serialize};

use super::notifications::truncate_chars;

// ---- Actions (docs/protocol/actions.md) ----

/// Body of `pc.power`: `lock` or `sleep`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcPower {
    pub action: String,
}

/// The longest link sent, in bytes.
pub const LINK_MAX_BYTES: usize = 4096;

/// Constants and limits for Wake-on-LAN (`docs/protocol/actions.md` §2.3).
pub mod wake {
    /// Offered by PCs that share their adapter addresses (`pc.wake.info`).
    pub const CAP: &str = "pc.wake";
    /// Maximum hardware addresses in a `pc.wake.info` message.
    pub const MAX_ADAPTERS: usize = 8;
    /// Maximum directed subnet broadcast addresses in a `pc.wake.info` message.
    pub const MAX_BROADCASTS: usize = 16;
    /// Size of a standard Wake-on-LAN magic packet (`6 + 16 * 6`).
    pub const MAGIC_PACKET_BYTES: usize = 102;
    /// Standard UDP ports for Wake-on-LAN magic packets.
    pub const DEFAULT_PORTS: &[u16] = &[9, 7];
}

/// Parses a 6-byte hardware (MAC) address written as `"aa:bb:cc:dd:ee:ff"` or
/// `"AA-BB-CC-DD-EE-FF"`. Rejects all-zero (`00:00:00:00:00:00`) and broadcast
/// (`ff:ff:ff:ff:ff:ff`) addresses.
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let s = s.trim();
    let sep = if s.contains(':') { ':' } else { '-' };
    let mut bytes = [0u8; 6];
    let mut parts = s.split(sep);
    for slot in &mut bytes {
        let part = parts.next()?;
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *slot = u8::from_str_radix(part, 16).ok()?;
    }
    // A multicast address (first octet's low bit set) is no adapter's own.
    if parts.next().is_some() || bytes == [0; 6] || bytes[0] & 1 == 1 {
        return None;
    }
    Some(bytes)
}

/// Formats a 6-byte hardware (MAC) address as lowercase `"aa:bb:cc:dd:ee:ff"`.
pub fn format_mac(mac: &[u8; 6]) -> String {
    format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5])
}

/// Builds the standard 102-byte Wake-on-LAN magic packet: 6 bytes of `0xFF`
/// followed by `mac` repeated 16 times.
pub fn magic_packet(mac: &[u8; 6]) -> [u8; wake::MAGIC_PACKET_BYTES] {
    let mut pkt = [0xffu8; wake::MAGIC_PACKET_BYTES];
    for i in 0..16 {
        let start = 6 + i * 6;
        pkt[start..start + 6].copy_from_slice(mac);
    }
    pkt
}

/// Computes the directed IPv4 subnet broadcast address (`ip | !mask`) from an
/// adapter's IPv4 address and on-link prefix length (`1..=30`). Rejects
/// unspecified, loopback, link-local (`169.254.0.0/16`), multicast and
/// broadcast addresses.
pub fn ipv4_broadcast(ip: std::net::Ipv4Addr, prefix_len: u8) -> Option<std::net::Ipv4Addr> {
    if !(1..=30).contains(&prefix_len)
        || ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
    {
        return None;
    }
    let mask = u32::MAX << (32 - u32::from(prefix_len));
    let bcast = std::net::Ipv4Addr::from(u32::from(ip) | !mask);
    (!bcast.is_unspecified() && !bcast.is_loopback() && !bcast.is_multicast()).then_some(bcast)
}

fn parse_wake_broadcast(s: &str) -> Option<std::net::Ipv4Addr> {
    let ip: std::net::Ipv4Addr = s.trim().parse().ok()?;
    if ip.is_unspecified() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() {
        return None;
    }
    Some(ip)
}

/// Body of `pc.wake.info` (`docs/protocol/actions.md` §2.3): the PC's
/// wake-capable adapter MAC addresses and directed subnet broadcast addresses.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcWakeInfo {
    /// Hardware addresses (`"aa:bb:cc:dd:ee:ff"`), preferred adapter first.
    /// Empty when the user turned `pc_actions` off for this phone.
    #[serde(default)]
    pub macs: Vec<String>,
    /// Directed IPv4 subnet broadcast addresses (e.g. `"192.168.1.255"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broadcasts: Vec<String>,
}

/// Never prints hardware or IP addresses in logs (protocol v1 §11).
impl std::fmt::Debug for PcWakeInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcWakeInfo")
            .field("macs", &self.macs.len())
            .field("broadcasts", &self.broadcasts.len())
            .finish()
    }
}

impl PcWakeInfo {
    pub fn is_valid(&self) -> bool {
        self.macs.len() <= wake::MAX_ADAPTERS
            && self.broadcasts.len() <= wake::MAX_BROADCASTS
            && self.macs.iter().all(|m| parse_mac(m).is_some())
            && self.broadcasts.iter().all(|b| parse_wake_broadcast(b).is_some())
    }

    /// Normalizes MAC addresses to lowercase `"aa:bb:cc:dd:ee:ff"`, filters out
    /// invalid entries, deduplicates preserving order, and enforces protocol
    /// bounds.
    pub fn sanitized(self) -> Self {
        let mut macs = Vec::new();
        for m in self.macs {
            if let Some(bytes) = parse_mac(&m) {
                let norm = format_mac(&bytes);
                if !macs.contains(&norm) {
                    macs.push(norm);
                    if macs.len() >= wake::MAX_ADAPTERS {
                        break;
                    }
                }
            }
        }
        if macs.is_empty() {
            return Self::default();
        }
        let mut broadcasts = Vec::new();
        for b in self.broadcasts {
            if let Some(ip) = parse_wake_broadcast(&b) {
                let norm = ip.to_string();
                if !broadcasts.contains(&norm) {
                    broadcasts.push(norm);
                    if broadcasts.len() >= wake::MAX_BROADCASTS {
                        break;
                    }
                }
            }
        }
        Self { macs, broadcasts }
    }

    /// Encodes as `"mac1,mac2|bcast1,bcast2"` for the `peers.wake_info` column.
    pub fn to_storage_string(&self) -> String {
        let clean = self.clone().sanitized();
        if clean.macs.is_empty() {
            String::new()
        } else {
            format!("{}|{}", clean.macs.join(","), clean.broadcasts.join(","))
        }
    }

    /// Decodes from the `peers.wake_info` column (`None` when empty or invalid).
    pub fn from_storage_str(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let (macs_part, bcasts_part) = s.split_once('|').unwrap_or((s, ""));
        let info = Self {
            macs: macs_part.split(',').filter(|p| !p.is_empty()).map(str::to_owned).collect(),
            broadcasts: bcasts_part.split(',').filter(|p| !p.is_empty()).map(str::to_owned).collect(),
        }
        .sanitized();
        (!info.macs.is_empty()).then_some(info)
    }
}

/// Relayed Wake-on-LAN request (`pc.wake.relay`): sent to an online paired peer on
/// the target LAN asking it to broadcast a UDP magic packet for `mac`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeRelay {
    pub mac: [u8; 6],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<String>,
}

/// Whether a phone may play its media on a PC over Bluetooth
/// (`media.bt`, docs/protocol/media.md §5): the sender's `bt_media`
/// toggle for the receiver, which keeps the same unless its own changed at
/// the same time or later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioBtMedia {
    pub on_pc: bool,
    /// When the toggle was changed, in Unix ms by the sender's clock. Absent
    /// (older versions): it counts as changed when it arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_ms: Option<u64>,
}

/// The secret a PC shares with a paired phone for Bluetooth (`ble.key`,
/// docs/protocol/bluetooth.md): the phone recognises the PC's beacon by it.
/// Sent by the PC on every session, so a phone that lost it gets it again.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleKey {
    #[serde(with = "serde_bytes")]
    pub secret: Vec<u8>,
    /// The PC's Bluetooth address, `AA:BB:CC:DD:EE:FF`, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bt_addr: Option<String>,
}

impl std::fmt::Debug for BleKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BleKey").field("bt_addr", &self.bt_addr).finish_non_exhaustive()
    }
}

impl BleKey {
    /// The secret, when it's the right size.
    pub fn secret(&self) -> Option<[u8; crate::ble::LINK_SECRET_LEN]> {
        self.secret.as_slice().try_into().ok()
    }

    /// The address, when it's well formed.
    pub fn bt_addr(&self) -> Option<&str> {
        self.bt_addr.as_deref().filter(|a| is_bt_addr(a))
    }
}

/// A one-time code a phone saw in a notification, sent to a PC over the
/// Bluetooth link (`ble.otp`) when they share no network; the notification
/// itself isn't sent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleOtp {
    pub code: String,
    /// The app or sender it came from, for the PC's toast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl std::fmt::Debug for BleOtp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BleOtp").field("source", &self.source).finish_non_exhaustive()
    }
}

impl BleOtp {
    /// 4 to 12 letters, digits or dashes, from a source of at most 64 bytes.
    pub fn is_valid(&self) -> bool {
        (4..=12).contains(&self.code.len())
            && self.code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && self.source.as_ref().is_none_or(|s| s.len() <= 64)
    }
}

/// Whether `addr` is a Bluetooth address: six hex pairs joined by colons.
pub fn is_bt_addr(addr: &str) -> bool {
    addr.len() == 17
        && addr.bytes().enumerate().all(|(i, b)| if i % 3 == 2 { b == b':' } else { b.is_ascii_hexdigit() })
}

/// Body of `ble.use` (phone → PC, over the session or the Bluetooth link,
/// docs/protocol/bluetooth.md §4.5): keep a Bluetooth link with this phone
/// while it renews this (`on`), or stop. `ask` lets the PC ask its user when
/// its `ble_link` toggle is off for the phone. `wait`: the phone isn't looking
/// for the PC now (its network does, or it looked lately), so the PC opens no
/// connect window. A PC before 0.1.36 doesn't know it and may open one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleUse {
    pub on: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wait: bool,
}

/// Where a phone's `ble.use` stands on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BleUseState {
    /// The link with this phone is up and held.
    Linked,
    /// Held: the PC can be connected to now.
    Open,
    /// The PC's user is being asked.
    Asking,
    /// The PC can't serve a link (no adapter that serves GATT, Bluetooth
    /// off), or the phone can't use one.
    Unavailable,
    /// Another phone holds the PC's one link.
    Busy,
    /// Not held: the PC's user said no, the toggle is off, or the phone
    /// asked to stop. Unknown values (from a newer PC) read as this.
    #[serde(other)]
    Off,
}

/// Reply to `ble.use`: where it stands and, while held, for how many
/// seconds the hold lasts unless renewed. With `open`, a PC from 0.1.14 also
/// says for how many seconds its connect window for the phone stays open
/// (`window`; 0: there's none now) and, with none, in how many seconds a
/// renewal can open one again (`retry`, left out when the phone said `wait`).
/// An older PC sends neither, and a phone then looks for the window as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleUseReply {
    pub state: BleUseState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<u32>,
}

impl BleUseReply {
    /// A reply that says only `state`.
    pub fn new(state: BleUseState) -> Self {
        Self { state, lease: None, window: None, retry: None }
    }

    /// Whether the PC has a connect window open for the phone now: `None`
    /// when it doesn't say (an older PC, or a state other than `open`).
    pub fn window_open(&self) -> Option<bool> {
        self.window.map(|secs| secs > 0)
    }
}

/// Body of `link.open`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOpen {
    pub url: String,
    /// Optional human-readable title (e.g. the active video's title from the sender's media player).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The user shared this link from the sender's share sheet themselves,
    /// so the receiver may open it without asking. Absent means ask.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_shared: bool,
}

/// Never prints the link or title (protocol v1 §11).
impl std::fmt::Debug for LinkOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkOpen")
            .field("bytes", &self.url.len())
            .field("has_title", &self.title.is_some())
            .field("user_shared", &self.user_shared)
            .finish()
    }
}

/// Limits for `task.notify` (`docs/protocol/actions.md`).
pub mod task_notify {
    /// Maximum UTF-8 bytes in a task identifier.
    pub const MAX_ID_BYTES: usize = 64;
    /// Maximum Unicode scalar values in a task title.
    pub const MAX_TITLE_CHARS: usize = 120;
    /// Maximum concurrent active tasks tracked per Node.
    pub const MAX_ACTIVE: usize = 32;
}

/// Body of `task.notify`: live or completed PC task status sent to the phone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskNotify {
    /// Stable identifier for this watched task on the sender.
    pub id: String,
    /// Human-readable task name (e.g. `"cargo build --release"`).
    pub title: String,
    /// `true` while the task is running; `false` when it has finished or been dismissed.
    pub active: bool,
    /// Elapsed wall-clock time in milliseconds since the task started.
    #[serde(default)]
    pub elapsed_ms: u64,
    /// Process exit code when the task has finished (`active == false`).
    /// When `active == false` and `exit_code == None`, the ongoing notification is dismissed silently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

/// Never prints the task title in logs (protocol v1 §11).
impl std::fmt::Debug for TaskNotify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskNotify")
            .field("id", &self.id)
            .field("active", &self.active)
            .field("elapsed_ms", &self.elapsed_ms)
            .field("exit_code", &self.exit_code)
            .finish_non_exhaustive()
    }
}

impl TaskNotify {
    /// Whether `id` and `title` satisfy protocol bounds.
    pub fn is_valid(&self) -> bool {
        let id_ok = (1..=task_notify::MAX_ID_BYTES).contains(&self.id.len())
            && self.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'));
        let title_trimmed = self.title.trim();
        let title_ok = !title_trimmed.is_empty()
            && self.title.chars().count() <= task_notify::MAX_TITLE_CHARS
            && !self.title.chars().any(char::is_control);
        id_ok && title_ok && (!self.active || self.exit_code.is_none())
    }

    /// Clamps and sanitizes a [`TaskNotify`] within protocol bounds, or returns `None` if invalid.
    pub fn sanitized(mut self) -> Option<Self> {
        let id: String = self
            .id
            .bytes()
            .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
            .take(task_notify::MAX_ID_BYTES)
            .map(char::from)
            .collect();
        if id.is_empty() {
            return None;
        }
        let filtered_title: String = self.title.chars().filter(|c| !c.is_control()).collect();
        let mut title = filtered_title.trim().to_owned();
        truncate_chars(&mut title, task_notify::MAX_TITLE_CHARS);
        if title.is_empty() {
            return None;
        }
        self.id = id;
        self.title = title;
        if self.active {
            self.exit_code = None;
        }
        Some(self)
    }

    /// Formats `elapsed_ms` as `"Took 38s"`, `"Took 4m 12s"`, or `"Took 1h 04m"`.
    pub fn format_took(elapsed_ms: u64) -> String {
        let total_secs = elapsed_ms / 1000;
        let hours = total_secs / 3600;
        let mins = (total_secs % 3600) / 60;
        let secs = total_secs % 60;
        if hours > 0 {
            format!("Took {hours}h {mins:02}m")
        } else if mins > 0 {
            format!("Took {mins}m {secs:02}s")
        } else {
            format!("Took {secs}s")
        }
    }
}
