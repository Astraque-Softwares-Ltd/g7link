// SPDX-License-Identifier: MPL-2.0
//! Records and enums of a device: what it is, its screen, battery, link and features.

// ---- Records and enums ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeviceKind {
    Phone,
    Tablet,
    Desktop,
    Laptop,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Eq for ScreenRect {}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ScreenCorners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl Eq for ScreenCorners {}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScreenShape {
    #[uniffi(default = 1)]
    pub v: u32,
    pub aspect: f32,
    #[uniffi(default = None)]
    pub corners: Option<ScreenCorners>,
    #[uniffi(default = [])]
    pub cutouts: Vec<ScreenRect>,
    #[uniffi(default = None)]
    pub cutout_path: Option<String>,
}

impl Eq for ScreenShape {}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeviceInfo {
    pub name: String,
    pub kind: DeviceKind,
    /// "android" or "linux".
    pub os: String,
    pub os_version: String,
    pub model: Option<String>,
    /// ARGB seed color for Material You sync.
    pub accent: Option<u32>,
    #[uniffi(default = None)]
    pub screen: Option<ScreenShape>,
    /// Identifies the device across reinstalls; see [`install_id_from`].
    #[uniffi(default = None)]
    pub install_id: Option<String>,
    /// A phone's or tablet's maker, a listed token; see [`maker_token`].
    #[uniffi(default = None)]
    pub maker: Option<String>,
    /// A Linux PC's distribution, a listed token ("ubuntu"); none for another
    /// PC, or a Linux one whose distribution has no mark.
    #[uniffi(default = None)]
    pub distro: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PowerLevel {
    Basic,
    Assist,
    Elevated,
    /// Desktops.
    NotApplicable,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Battery {
    /// 0-100.
    pub level: u8,
    pub charging: bool,
    /// "ac", "usb" or "wireless".
    pub plugged: Option<String>,
    /// Estimated minutes until full when charging, if known.
    #[uniffi(default = None)]
    pub full_in: Option<u16>,
    /// Cellular signal bars (0-4), if known.
    #[uniffi(default = None)]
    pub cell_bars: Option<u8>,
    /// Cellular network type ("5G", "LTE", "4G", "3G", "2G"), if known.
    #[uniffi(default = None)]
    pub cell_type: Option<String>,
    /// Wi-Fi signal bars (0-4), if known.
    #[uniffi(default = None)]
    pub wifi_bars: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Link {
    /// `last_seen` is in Unix seconds.
    Offline {
        last_seen: Option<i64>,
    },
    Connecting,
    Online {
        relayed: bool,
        #[uniffi(default = false)]
        usb: bool,
        rtt_ms: u32,
        /// A direct connection over Tailscale ("Tailscale", a name in every
        /// language). Allowed and reached exactly as Wi-Fi is.
        #[uniffi(default = false)]
        tailnet: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairedDevice {
    /// The device ID (z-base-32).
    pub id: String,
    pub info: DeviceInfo,
    /// Unix seconds.
    pub paired_at: i64,
    pub link: Link,
    /// Whether this phone has stored Wake-on-LAN addresses for this PC.
    pub can_wake: bool,
    /// Whether this device reconnects to it by itself (`set_reconnect`).
    pub reconnect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiscoveredDevice {
    pub id: String,
    pub name: Option<String>,
}

/// A LocalSend device discovered on the local network (`docs/protocol/v1.md` §15).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LocalSendPeer {
    pub id: String,
    pub alias: String,
    pub device_model: Option<String>,
    pub device_type: String,
    pub fingerprint: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PairingFailure {
    Rejected,
    Declined,
    Expired,
    Unreachable,
    Other { message: String },
}

/// What unlocks a feature (see docs/architecture/capabilities.md).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Upgrade {
    /// "raisePower", "grantPermission", "enableAddon", "enablePath",
    /// "enableToggle" or "updateApp".
    pub action: String,
    /// E.g. "elevated", "notification_access", "clipboard", "phone".
    pub target: String,
    /// Roughly how long it takes; 0 for instant.
    pub minutes: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FeatureStatus {
    Available,
    Partial {
        limit: String,
        upgrade: Option<Upgrade>,
    },
    Locked {
        upgrade: Upgrade,
    },
    /// `reason`: "deviceKinds", "android:<release>" or "notOnThisDevice".
    Unsupported {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Feature {
    pub id: String,
    pub status: FeatureStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeviceToggle {
    pub name: String,
    pub enabled: bool,
}
