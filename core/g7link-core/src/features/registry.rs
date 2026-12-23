// SPDX-License-Identifier: MPL-2.0
//! Every feature there is, and what each needs from the phone and the desktop.

use g7link_protocol::messages::PowerLevel;

use super::{FeatureDef, FeatureGroup, PartialDef, Permission, Requirement, Role, Unlock};
use crate::events::ConnectionPath;

use Requirement::{AndroidAtLeast, DeviceToggle, Path, PowerAtLeast};

const fn phone(id: &'static str, unlock: Unlock) -> Requirement {
    Requirement::Cap { role: Role::Phone, id, unlock }
}

const fn desktop(id: &'static str, unlock: Unlock) -> Requirement {
    Requirement::Cap { role: Role::Desktop, id, unlock }
}

const ELEVATED: Unlock = Unlock::Power(PowerLevel::Elevated);

const fn peer(id: &'static str) -> Requirement {
    Requirement::Peer { id, unlock: Unlock::UpdateApp }
}

const fn here(id: &'static str) -> Requirement {
    Requirement::Here { id, unlock: Unlock::UpdateApp }
}

/// What a phone and a tablet (or two phones) do for each other, from this
/// device's side: the other one's battery, ringing it, its notifications
/// shown here, and sending it the clipboard, files and links.
pub const ANDROID_PAIR_FEATURES: &[FeatureDef] = &[
    FeatureDef {
        id: "pair.battery",
        group: FeatureGroup::Device,
        requires: &[peer("device.battery")],
        partial: None,
    },
    FeatureDef {
        id: "pair.ring",
        group: FeatureGroup::Device,
        requires: &[peer("device.ring")],
        partial: None,
    },
    FeatureDef {
        id: "pair.notifications",
        group: FeatureGroup::Notifications,
        requires: &[
            Requirement::Peer {
                id: "notify.mirror",
                unlock: Unlock::Permission(Permission::NotificationAccess),
            },
            here("notify.show"),
            DeviceToggle("notifications"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "pair.clipboard",
        group: FeatureGroup::Clipboard,
        requires: &[peer("clip.write"), DeviceToggle("clipboard")],
        partial: None,
    },
    FeatureDef {
        id: "pair.files",
        group: FeatureGroup::Files,
        requires: &[peer("files.transfer"), DeviceToggle("files")],
        partial: None,
    },
    FeatureDef {
        id: "pair.links",
        group: FeatureGroup::Device,
        requires: &[peer("link.open")],
        partial: None,
    },
];
const ASSIST: Unlock = Unlock::Power(PowerLevel::Assist);
const UPDATE: Unlock = Unlock::UpdateApp;

/// Every feature, in display order. Capability IDs are listed in
/// docs/protocol/capabilities.md.
pub const FEATURES: &[FeatureDef] = &[
    // Device
    FeatureDef {
        id: "device.find_phone",
        group: FeatureGroup::Device,
        requires: &[phone("device.ring", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "device.battery",
        group: FeatureGroup::Device,
        requires: &[phone("device.battery", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "device.pc_actions",
        group: FeatureGroup::Device,
        requires: &[desktop("pc.power", UPDATE), DeviceToggle("pc_actions")],
        partial: None,
    },
    // Screenshots and recordings of the PC's screen, taken from the phone. The
    // PC's own `pc_mirror` toggle decides; it answers `denied` while that is off.
    FeatureDef {
        id: "device.pc_capture",
        group: FeatureGroup::Device,
        requires: &[desktop("pc.capture", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "device.links_to_pc",
        group: FeatureGroup::Device,
        requires: &[desktop("link.open", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "device.links_to_phone",
        group: FeatureGroup::Device,
        requires: &[phone("link.open", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "toggles.dnd",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.dnd", Unlock::Permission(Permission::DoNotDisturb)),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "toggles.ringer",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.ringer", UPDATE),
            phone("toggles.dnd", Unlock::Permission(Permission::DoNotDisturb)),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: Some(PartialDef {
            requires: &[
                phone("toggles.ringer", UPDATE),
                desktop("toggles.show", UPDATE),
                DeviceToggle("toggles"),
            ],
            limit: "toggles.limit.silent",
        }),
    },
    FeatureDef {
        id: "toggles.flashlight",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.flashlight", Unlock::Power(PowerLevel::Basic)),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "toggles.volume",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.volume", UPDATE),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "toggles.brightness",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.brightness", Unlock::Permission(Permission::WriteSettings)),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "toggles.wifi",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.wifi", ELEVATED),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "toggles.bluetooth",
        group: FeatureGroup::Device,
        requires: &[
            phone("toggles.bluetooth", ELEVATED),
            desktop("toggles.show", UPDATE),
            DeviceToggle("toggles"),
        ],
        partial: None,
    },
    // Notifications
    FeatureDef {
        id: "notifications.mirror",
        group: FeatureGroup::Notifications,
        requires: &[
            phone("notify.mirror", Unlock::Permission(Permission::NotificationAccess)),
            DeviceToggle("notifications"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "notifications.reply",
        group: FeatureGroup::Notifications,
        requires: &[
            phone("notify.reply", Unlock::Permission(Permission::NotificationAccess)),
            DeviceToggle("notifications"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "notifications.sensitive",
        group: FeatureGroup::Notifications,
        requires: &[phone("notify.sensitive", ELEVATED), DeviceToggle("notifications")],
        partial: None,
    },
    // Messages & calls
    FeatureDef {
        id: "messages.sms",
        group: FeatureGroup::Messages,
        requires: &[
            phone("sms.read", Unlock::Permission(Permission::Sms)),
            phone("sms.send", Unlock::Permission(Permission::Sms)),
            DeviceToggle("messages"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "calls.alerts",
        group: FeatureGroup::Calls,
        requires: &[phone("call.state", Unlock::Permission(Permission::Phone)), DeviceToggle("calls")],
        partial: None,
    },
    FeatureDef {
        id: "calls.control",
        group: FeatureGroup::Calls,
        requires: &[
            phone("call.state", Unlock::Permission(Permission::Phone)),
            phone("call.control", Unlock::Permission(Permission::Phone)),
            DeviceToggle("calls"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "calls.log",
        group: FeatureGroup::Calls,
        requires: &[phone("call.log", Unlock::Permission(Permission::Phone)), DeviceToggle("calls")],
        partial: None,
    },
    FeatureDef {
        id: "calls.dial",
        group: FeatureGroup::Calls,
        requires: &[phone("call.dial", Unlock::Permission(Permission::Phone)), DeviceToggle("calls")],
        partial: None,
    },
    FeatureDef {
        id: "contacts.read",
        group: FeatureGroup::Calls,
        requires: &[
            phone("contacts.read", Unlock::Permission(Permission::Contacts)),
            DeviceToggle("contacts"),
        ],
        partial: None,
    },
    // Clipboard
    FeatureDef {
        id: "clipboard.pc_to_phone",
        group: FeatureGroup::Clipboard,
        requires: &[phone("clip.write", UPDATE), DeviceToggle("clipboard")],
        partial: None,
    },
    FeatureDef {
        id: "clipboard.auto_phone_to_pc",
        group: FeatureGroup::Clipboard,
        requires: &[phone("clip.read.auto", ELEVATED), DeviceToggle("clipboard")],
        partial: Some(PartialDef {
            requires: &[phone("clip.share", UPDATE), DeviceToggle("clipboard")],
            limit: "clipboard.limit.manual",
        }),
    },
    // Files & photos
    FeatureDef {
        id: "files.send",
        group: FeatureGroup::Files,
        requires: &[
            phone("files.transfer", UPDATE),
            desktop("files.transfer", UPDATE),
            DeviceToggle("files"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "files.recent_photos",
        group: FeatureGroup::Files,
        requires: &[phone("photos.read", Unlock::Permission(Permission::Photos)), DeviceToggle("photos")],
        partial: None,
    },
    FeatureDef {
        id: "files.recordings",
        group: FeatureGroup::Files,
        requires: &[phone("files.transfer", UPDATE), desktop("recorder", UPDATE), DeviceToggle("recordings")],
        partial: None,
    },
    FeatureDef {
        id: "files.storage",
        group: FeatureGroup::Files,
        requires: &[
            phone("storage.read", Unlock::Permission(Permission::Storage)),
            phone("storage.write", Unlock::Permission(Permission::Storage)),
            desktop("storage.mount", UPDATE),
            DeviceToggle("storage"),
        ],
        partial: None,
    },
    // Mirroring
    FeatureDef {
        id: "mirroring.view",
        group: FeatureGroup::Mirroring,
        requires: &[
            phone("mirror.capture", UPDATE),
            desktop("mirror.view", UPDATE),
            DeviceToggle("mirroring"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "mirroring.control",
        group: FeatureGroup::Mirroring,
        requires: &[
            phone("mirror.capture", UPDATE),
            phone("mirror.input", ASSIST),
            desktop("mirror.view", UPDATE),
            DeviceToggle("mirroring"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "mirroring.app_windows",
        group: FeatureGroup::Mirroring,
        requires: &[
            phone("mirror.virtual_display", ELEVATED),
            PowerAtLeast(PowerLevel::Elevated),
            AndroidAtLeast(11),
            desktop("mirror.view", UPDATE),
            DeviceToggle("mirroring"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "mirroring.audio",
        group: FeatureGroup::Mirroring,
        requires: &[
            phone("mirror.audio", ELEVATED),
            desktop("mirror.listen", UPDATE),
            DeviceToggle("mirroring"),
        ],
        partial: Some(PartialDef {
            requires: &[
                phone("mirror.audio.playback", UPDATE),
                desktop("mirror.listen", UPDATE),
                DeviceToggle("mirroring"),
            ],
            limit: "mirroring.limit.audio_some_apps",
        }),
    },
    // The phone's sound on its own, played by the PC without a window.
    FeatureDef {
        id: "mirroring.sound",
        group: FeatureGroup::Mirroring,
        requires: &[
            phone("mirror.sound", UPDATE),
            desktop("mirror.listen", UPDATE),
            DeviceToggle("mirroring"),
        ],
        partial: None,
    },
    // Media
    FeatureDef {
        id: "media.phone_control",
        group: FeatureGroup::Media,
        requires: &[
            phone("media.control", Unlock::Permission(Permission::NotificationAccess)),
            desktop("media.remote", UPDATE),
            DeviceToggle("media"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "media.pc_control",
        group: FeatureGroup::Media,
        requires: &[desktop("media.control", UPDATE), phone("media.remote", UPDATE), DeviceToggle("media")],
        partial: None,
    },
    FeatureDef {
        id: "media.play_on_phone",
        group: FeatureGroup::Media,
        requires: &[desktop("media.stream", UPDATE), phone("media.watch", UPDATE), DeviceToggle("media")],
        partial: None,
    },
    FeatureDef {
        id: "media.pc_audio",
        group: FeatureGroup::Media,
        requires: &[desktop("deck.audio", UPDATE), DeviceToggle("pc_actions")],
        partial: None,
    },
    // Camera
    FeatureDef {
        id: "camera.webcam",
        group: FeatureGroup::Camera,
        requires: &[
            phone("webcam.stream", Unlock::Permission(Permission::Camera)),
            desktop("webcam.view", UPDATE),
            desktop("webcam.addon", Unlock::Addon("vcam")),
            DeviceToggle("webcam"),
        ],
        partial: None,
    },
    FeatureDef {
        id: "media.phone_mic",
        group: FeatureGroup::Media,
        requires: &[phone("mic.stream", UPDATE), desktop("mic.listen", UPDATE), DeviceToggle("mic")],
        partial: None,
    },
    FeatureDef {
        id: "camera.continuity",
        group: FeatureGroup::Camera,
        requires: &[
            phone("camera.capture", Unlock::Permission(Permission::Camera)),
            desktop("camera.continuity", UPDATE),
            DeviceToggle("photos"),
        ],
        partial: None,
    },
    // Input
    FeatureDef {
        id: "input.remote",
        group: FeatureGroup::Input,
        requires: &[desktop("input.inject", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "input.deck",
        group: FeatureGroup::Input,
        requires: &[desktop("deck.actions", UPDATE)],
        partial: None,
    },
    FeatureDef {
        id: "input.agents",
        group: FeatureGroup::Input,
        // Like `input.deck`: the PC's own `agents` toggle (its prompt and
        // Settings row) gates it there; the phone reads its own toggles here.
        requires: &[phone("agent.remote", UPDATE), desktop("agent.host", UPDATE)],
        partial: None,
    },
    // Away
    FeatureDef {
        id: "remote.pc_files",
        group: FeatureGroup::Remote,
        requires: &[
            desktop("files.browse", UPDATE),
            Path(ConnectionPath::Relay),
            DeviceToggle("remote_files"),
        ],
        partial: None,
    },
];
