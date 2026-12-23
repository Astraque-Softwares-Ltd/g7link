// SPDX-License-Identifier: MPL-2.0
//! The capability matrix (docs/architecture/capabilities.md): for every
//! feature and paired device, whether the feature is available, partly
//! available, locked behind something the user can do, or unsupported.
//!
//! Requirements name the **phone** and the **desktop**, never "local" and
//! "peer", so both apps compute the same matrix for a pair and can never
//! disagree about what works. Everything here is pure; [`crate::Node`]
//! gathers the inputs and emits the result.

mod matrix;
mod registry;

use std::collections::{BTreeMap, BTreeSet};

use g7link_protocol::{
    DeviceId,
    messages::{DeviceInfo, DeviceKind, PowerLevel},
};

use crate::events::ConnectionPath;

pub use matrix::{MatrixInputs, compute};
pub use registry::{ANDROID_PAIR_FEATURES, FEATURES};

/// Which device of a pair a requirement is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Phone,
    Desktop,
}

/// An Android runtime permission (or special access) a feature needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    NotificationAccess,
    DoNotDisturb,
    WriteSettings,
    Sms,
    Phone,
    Contacts,
    Photos,
    Storage,
    Camera,
    Microphone,
}

impl Permission {
    pub const fn as_str(self) -> &'static str {
        match self {
            Permission::NotificationAccess => "notification_access",
            Permission::DoNotDisturb => "dnd_access",
            Permission::WriteSettings => "write_settings",
            Permission::Sms => "sms",
            Permission::Phone => "phone",
            Permission::Contacts => "contacts",
            Permission::Photos => "photos",
            Permission::Storage => "storage",
            Permission::Camera => "camera",
            Permission::Microphone => "microphone",
        }
    }
}

/// How a missing capability can be obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlock {
    /// The phone offers it from this power level on.
    Power(PowerLevel),
    /// The phone offers it once this permission is granted.
    Permission(Permission),
    /// The desktop offers it once this add-on is installed.
    Addon(&'static str),
    /// Every current app version offers it, so the device's app is too old.
    UpdateApp,
}

/// One condition a feature depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    /// The device in `role` announces capability `id` (protocol §6).
    Cap { role: Role, id: &'static str, unlock: Unlock },
    /// The other device of the pair announces capability `id` (for pairs of
    /// Android devices, where both are phones).
    Peer { id: &'static str, unlock: Unlock },
    /// This device announces capability `id`.
    Here { id: &'static str, unlock: Unlock },
    /// The phone runs at this power level or higher.
    PowerAtLeast(PowerLevel),
    /// The phone runs this Android release or newer.
    AndroidAtLeast(u32),
    /// This connection path is enabled (e.g. Away mode for relays).
    Path(ConnectionPath),
    /// The user allows this for the device (see [`DEVICE_TOGGLES`]).
    DeviceToggle(&'static str),
}

/// A weaker set of requirements that still gives a useful, limited feature.
#[derive(Debug, Clone, Copy)]
pub struct PartialDef {
    pub requires: &'static [Requirement],
    /// Translation key describing the limitation, e.g. `clipboard.limit.manual`.
    pub limit: &'static str,
}

/// UI grouping of features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeatureGroup {
    Device,
    Notifications,
    Messages,
    Calls,
    Clipboard,
    Files,
    Mirroring,
    Media,
    Camera,
    Input,
    Remote,
}

/// A feature, declared once and shared by both apps.
#[derive(Debug, Clone, Copy)]
pub struct FeatureDef {
    /// Stable ID, e.g. `clipboard.auto_phone_to_pc`.
    pub id: &'static str,
    pub group: FeatureGroup,
    /// Every requirement must hold for the feature to be available.
    pub requires: &'static [Requirement],
    pub partial: Option<PartialDef>,
}

/// What the user can do to unlock a feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeAction {
    /// Open "Choose your power" at this level.
    RaisePower(PowerLevel),
    /// Ask for a permission on the phone.
    GrantPermission(Permission),
    /// Install a desktop add-on (e.g. the virtual camera).
    EnableAddon(&'static str),
    /// Turn on a connection path (e.g. Away mode).
    EnablePath(ConnectionPath),
    /// Allow something for this device.
    EnableDeviceToggle(&'static str),
    /// Update the app on that device.
    UpdateApp(Role),
}

impl UpgradeAction {
    /// A stable `(action, target)` pair for UIs and bindings, e.g.
    /// `("raisePower", "elevated")` or `("enableToggle", "clipboard")`.
    pub fn describe(self) -> (&'static str, String) {
        match self {
            UpgradeAction::RaisePower(level) => (
                "raisePower",
                match level {
                    PowerLevel::Assist => "assist",
                    PowerLevel::Elevated => "elevated",
                    _ => "basic",
                }
                .into(),
            ),
            UpgradeAction::GrantPermission(p) => ("grantPermission", p.as_str().into()),
            UpgradeAction::EnableAddon(addon) => ("enableAddon", addon.into()),
            UpgradeAction::EnablePath(ConnectionPath::Relay) => ("enablePath", "relay".into()),
            UpgradeAction::EnablePath(ConnectionPath::Lan) => ("enablePath", "lan".into()),
            UpgradeAction::EnablePath(ConnectionPath::Usb) => ("enablePath", "usb".into()),
            UpgradeAction::EnablePath(ConnectionPath::Tailscale) => ("enablePath", "tailscale".into()),
            UpgradeAction::EnableDeviceToggle(toggle) => ("enableToggle", toggle.into()),
            UpgradeAction::UpdateApp(Role::Phone) => ("updateApp", "phone".into()),
            UpgradeAction::UpdateApp(Role::Desktop) => ("updateApp", "desktop".into()),
        }
    }
}

/// Roughly how long an upgrade takes, so the UI can say "~2 min".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effort {
    Instant,
    Minutes(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upgrade {
    pub action: UpgradeAction,
    pub effort: Effort,
}

impl Upgrade {
    fn new(action: UpgradeAction) -> Self {
        let effort = match action {
            UpgradeAction::RaisePower(PowerLevel::Elevated) => Effort::Minutes(2),
            UpgradeAction::RaisePower(_) => Effort::Minutes(1),
            UpgradeAction::EnableAddon(_) => Effort::Minutes(1),
            UpgradeAction::UpdateApp(_) => Effort::Minutes(2),
            UpgradeAction::GrantPermission(_)
            | UpgradeAction::EnablePath(_)
            | UpgradeAction::EnableDeviceToggle(_) => Effort::Instant,
        };
        Upgrade { action, effort }
    }
}

/// Why a feature can't work on this pair. Explained, not actionable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedReason {
    /// Features need one phone and one desktop.
    DeviceKinds,
    AndroidTooOld {
        needs: u32,
    },
    /// The phone has the needed power level but still doesn't offer the
    /// capability (hardware or OEM limitation).
    NotOnThisDevice,
}

impl UnsupportedReason {
    /// A stable key for UIs and bindings: `deviceKinds`, `android:<release>`
    /// or `notOnThisDevice`.
    pub fn describe(self) -> String {
        match self {
            UnsupportedReason::DeviceKinds => "deviceKinds".into(),
            UnsupportedReason::AndroidTooOld { needs } => format!("android:{needs}"),
            UnsupportedReason::NotOnThisDevice => "notOnThisDevice".into(),
        }
    }
}

impl Effort {
    /// Whole minutes (0 for instant).
    pub fn minutes(self) -> u8 {
        match self {
            Effort::Instant => 0,
            Effort::Minutes(m) => m,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureState {
    Available,
    /// Works, with a limitation shown inline, and how to remove it if possible.
    Partial {
        limit: &'static str,
        upgrade: Option<Upgrade>,
    },
    /// Doesn't work yet, but the user can unlock it.
    Locked {
        upgrade: Upgrade,
    },
    Unsupported {
        reason: UnsupportedReason,
    },
}

/// Every feature's state for one paired device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityMatrix {
    pub device: DeviceId,
    pub features: BTreeMap<&'static str, FeatureState>,
}

impl CapabilityMatrix {
    pub fn state(&self, feature: &str) -> Option<FeatureState> {
        self.features.get(feature).copied()
    }
}

/// What the matrix knows about one device of the pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFacts {
    pub kind: DeviceKind,
    pub os: String,
    pub os_ver: String,
    pub caps: BTreeSet<String>,
    pub power: PowerLevel,
}

impl DeviceFacts {
    pub fn new(info: &DeviceInfo, caps: BTreeSet<String>, power: PowerLevel) -> Self {
        DeviceFacts { kind: info.kind, os: info.os.clone(), os_ver: info.os_ver.clone(), caps, power }
    }

    /// Creates baseline [`DeviceFacts`] for a desktop or phone OS.
    pub fn for_os(os: &str) -> Self {
        let (kind, power) = match os {
            "android" => (DeviceKind::Phone, PowerLevel::Basic),
            _ => (DeviceKind::Desktop, PowerLevel::NotApplicable),
        };
        DeviceFacts { kind, os: os.to_owned(), os_ver: String::new(), caps: BTreeSet::new(), power }
    }

    fn role(&self) -> Option<Role> {
        role_from(self.kind, &self.os)
    }

    /// The Android release (`"16"` → 16), if this is an Android device.
    fn android_release(&self) -> Option<u32> {
        (self.os == "android").then(|| leading_number(&self.os_ver)).flatten()
    }
}

/// Which role a device plays in a pair, from its kind (or OS when the kind
/// is unknown to this version).
pub(crate) fn role_of(info: &DeviceInfo) -> Option<Role> {
    role_from(info.kind, &info.os)
}

fn role_from(kind: DeviceKind, os: &str) -> Option<Role> {
    match kind {
        DeviceKind::Phone | DeviceKind::Tablet => Some(Role::Phone),
        DeviceKind::Desktop | DeviceKind::Laptop => Some(Role::Desktop),
        DeviceKind::Unknown => match os {
            "android" => Some(Role::Phone),
            "linux" => Some(Role::Desktop),
            _ => None,
        },
    }
}

fn leading_number(s: &str) -> Option<u32> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    s[..end].parse().ok()
}

/// Most capabilities a device may announce; extra ones are ignored.
const MAX_CAPABILITIES: usize = 256;
const MAX_CAPABILITY_LEN: usize = 64;

/// Keeps the well-formed capability IDs a peer announced (`[a-z0-9._-]`,
/// bounded in length and count), so stored and displayed data stays sane.
pub(crate) fn sanitize_capabilities(caps: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    caps.into_iter()
        .filter(|c| {
            (1..=MAX_CAPABILITY_LEN).contains(&c.len())
                && c.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        })
        .take(MAX_CAPABILITIES)
        .collect()
}

/// Per-device permissions the user can switch, with their defaults.
pub const DEVICE_TOGGLES: &[(&str, bool)] = &[
    ("notifications", true),
    ("messages", true),
    ("calls", true),
    ("contacts", true),
    ("clipboard", true),
    ("files", true),
    ("media", true),
    // A phone's media stays on the phone (its headphones) unless the user
    // lets it play on the PC over Bluetooth. Kept the same on both devices.
    ("bt_media", false),
    // Ring, the hotspot and small clipboard text over Bluetooth when the two
    // share no network (docs/protocol/bluetooth.md). Off until turned on.
    ("ble_link", false),
    ("photos", true),
    ("recordings", true),
    ("toggles", true),
    ("pc_actions", true),
    ("mirroring", true),
    ("webcam", true),
    // The phone asks its user each time a PC wants its microphone.
    ("mic", true),
    // Browsing the phone's storage on a PC is opt-in.
    ("storage", false),
    // Viewing this PC's screen on a phone is opt-in.
    ("pc_mirror", false),
    // Controlling this PC's mouse and keyboard is opt-in.
    ("remote_input", false),
    // Running custom Deck commands on this PC is opt-in.
    ("commands", false),
    // Browsing the PC's files from anywhere is opt-in.
    ("remote_files", false),
    // Running coding agents on this PC from a phone is opt-in.
    ("agents", false),
    // Reading sessions started on this PC from a phone is opt-in.
    ("agent_sessions", false),
    // Pushing and opening pull requests from a phone is opt-in, set on the
    // PC only (docs/protocol/agents.md §8).
    ("agent_push", false),
    // Typing replies into sessions started on this PC is opt-in, set on the
    // PC only (docs/protocol/agents.md §9).
    ("agent_reply", false),
    // Agents on the PC use the apps this phone's user is building, each once
    // the user allowed it in its thread. Checked on both devices.
    ("agent_apps", true),
    // Adding agent folders from a phone without the PC asking first is
    // opt-in, set on the PC only (docs/protocol/agents.md §15).
    ("agent_folders", false),
];

/// The default for a toggle, or `None` if no such toggle exists.
pub fn toggle_default(toggle: &str) -> Option<bool> {
    DEVICE_TOGGLES.iter().find(|(name, _)| *name == toggle).map(|(_, on)| *on)
}

#[cfg(test)]
mod tests;
