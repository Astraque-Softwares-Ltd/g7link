// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use super::*;

fn facts(kind: DeviceKind, os: &str, os_ver: &str, power: PowerLevel, caps: &[&str]) -> DeviceFacts {
    DeviceFacts {
        kind,
        os: os.into(),
        os_ver: os_ver.into(),
        caps: caps.iter().map(|c| (*c).to_owned()).collect(),
        power,
    }
}

/// What a phone at Basic offers with every Basic permission granted.
const BASIC_PHONE: &[&str] = &[
    "device.ring",
    "device.battery",
    "notify.mirror",
    "notify.reply",
    "sms.read",
    "sms.send",
    "call.state",
    "call.log",
    "call.dial",
    "contacts.read",
    "clip.write",
    "clip.share",
    "files.transfer",
    "photos.read",
    "mirror.capture",
    "mirror.audio.playback",
    "media.control",
    "media.remote",
    "webcam.stream",
    "camera.capture",
    "toggles.read",
    "toggles.ringer",
    "toggles.volume",
    "toggles.flashlight",
    "toggles.dnd",
    "toggles.brightness",
];
const PC: &[&str] = &[
    "pc.power",
    "deck.audio",
    "files.transfer",
    "files.browse",
    "recorder",
    "toggles.show",
    "media.control",
    "media.remote",
    "input.inject",
    "deck.actions",
    "mirror.view",
    "mirror.listen",
    "webcam.view",
    "camera.continuity",
];

fn pc() -> DeviceFacts {
    facts(DeviceKind::Laptop, "linux", "6.12", PowerLevel::NotApplicable, PC)
}

fn matrix_with(phone: &DeviceFacts, pc: &DeviceFacts, toggles: &HashMap<String, bool>) -> CapabilityMatrix {
    let paths = [ConnectionPath::Lan];
    compute(DeviceId([7; 32]), MatrixInputs { local: pc, peer: phone, paths: &paths, toggles })
}

fn matrix(phone: &DeviceFacts) -> CapabilityMatrix {
    matrix_with(phone, &pc(), &HashMap::new())
}

fn locked(action: UpgradeAction, effort: Effort) -> FeatureState {
    FeatureState::Locked { upgrade: Upgrade { action, effort } }
}

#[test]
fn basic_phone_matches_the_documented_examples() {
    let m = matrix(&facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, BASIC_PHONE));
    assert_eq!(m.state("clipboard.pc_to_phone"), Some(FeatureState::Available));
    assert_eq!(m.state("camera.continuity"), Some(FeatureState::Available));
    assert_eq!(
        m.state("clipboard.auto_phone_to_pc"),
        Some(FeatureState::Partial {
            limit: "clipboard.limit.manual",
            upgrade: Some(Upgrade {
                action: UpgradeAction::RaisePower(PowerLevel::Elevated),
                effort: Effort::Minutes(2)
            }),
        })
    );
    assert_eq!(
        m.state("notifications.sensitive"),
        Some(locked(UpgradeAction::RaisePower(PowerLevel::Elevated), Effort::Minutes(2)))
    );
    assert_eq!(
        m.state("mirroring.control"),
        Some(locked(UpgradeAction::RaisePower(PowerLevel::Assist), Effort::Minutes(1)))
    );
    assert_eq!(
        m.state("camera.webcam"),
        Some(locked(UpgradeAction::EnableAddon("vcam"), Effort::Minutes(1)))
    );
    // Away mode is off and remote files are opt-in: both are instant fixes,
    // the first one listed is offered.
    assert_eq!(
        m.state("remote.pc_files"),
        Some(locked(UpgradeAction::EnablePath(ConnectionPath::Relay), Effort::Instant))
    );
}

#[test]
fn elevated_phone_unlocks_everything_it_offers() {
    let mut caps = BASIC_PHONE.to_vec();
    caps.extend([
        "notify.sensitive",
        "clip.read.auto",
        "mirror.input",
        "mirror.virtual_display",
        "mirror.audio",
        "toggles.wifi",
        "toggles.bluetooth",
    ]);
    let m = matrix(&facts(DeviceKind::Phone, "android", "16", PowerLevel::Elevated, &caps));
    for id in [
        "notifications.sensitive",
        "clipboard.auto_phone_to_pc",
        "mirroring.control",
        "mirroring.app_windows",
        "mirroring.audio",
        "toggles.wifi",
        "toggles.bluetooth",
    ] {
        assert_eq!(m.state(id), Some(FeatureState::Available), "{id}");
    }
}

#[test]
fn phone_toggles_reflect_permissions_hardware_and_power() {
    // Basic phone without DND access, WriteSettings, or flash hardware (e.g. emulator).
    let minimal = facts(
        DeviceKind::Phone,
        "android",
        "16",
        PowerLevel::Basic,
        &["toggles.read", "toggles.ringer", "toggles.volume"],
    );
    let m = matrix(&minimal);
    assert_eq!(m.state("toggles.volume"), Some(FeatureState::Available));
    assert_eq!(
        m.state("toggles.ringer"),
        Some(FeatureState::Partial {
            limit: "toggles.limit.silent",
            upgrade: Some(Upgrade {
                action: UpgradeAction::GrantPermission(Permission::DoNotDisturb),
                effort: Effort::Instant,
            }),
        })
    );
    assert_eq!(
        m.state("toggles.dnd"),
        Some(locked(UpgradeAction::GrantPermission(Permission::DoNotDisturb), Effort::Instant))
    );
    assert_eq!(
        m.state("toggles.brightness"),
        Some(locked(UpgradeAction::GrantPermission(Permission::WriteSettings), Effort::Instant))
    );
    assert_eq!(
        m.state("toggles.flashlight"),
        Some(FeatureState::Unsupported { reason: UnsupportedReason::NotOnThisDevice })
    );
    for id in ["toggles.wifi", "toggles.bluetooth"] {
        assert_eq!(
            m.state(id),
            Some(locked(UpgradeAction::RaisePower(PowerLevel::Elevated), Effort::Minutes(2))),
            "{id}"
        );
    }

    // Turning off the `toggles` device toggle locks them behind the toggle.
    let toggles = HashMap::from([("toggles".to_owned(), false)]);
    let m_off = matrix_with(
        &facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, BASIC_PHONE),
        &pc(),
        &toggles,
    );
    assert_eq!(
        m_off.state("toggles.volume"),
        Some(locked(UpgradeAction::EnableDeviceToggle("toggles"), Effort::Instant))
    );
}

#[test]
fn missing_capability_at_the_right_power_is_unsupported() {
    // Elevated, but this phone can't do auto clipboard: manual still works.
    let m = matrix(&facts(DeviceKind::Phone, "android", "16", PowerLevel::Elevated, BASIC_PHONE));
    assert_eq!(
        m.state("clipboard.auto_phone_to_pc"),
        Some(FeatureState::Partial { limit: "clipboard.limit.manual", upgrade: None })
    );
    assert_eq!(
        m.state("notifications.sensitive"),
        Some(FeatureState::Unsupported { reason: UnsupportedReason::NotOnThisDevice })
    );
}

#[test]
fn missing_permission_offers_the_permission() {
    let caps: Vec<&str> = BASIC_PHONE.iter().copied().filter(|c| *c != "notify.mirror").collect();
    let m = matrix(&facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, &caps));
    assert_eq!(
        m.state("notifications.mirror"),
        Some(locked(UpgradeAction::GrantPermission(Permission::NotificationAccess), Effort::Instant))
    );
}

#[test]
fn the_easiest_upgrade_is_offered_first() {
    // Webcam needs the camera permission (instant) and the add-on (~1 min).
    let caps: Vec<&str> = BASIC_PHONE.iter().copied().filter(|c| *c != "webcam.stream").collect();
    let m = matrix(&facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, &caps));
    assert_eq!(
        m.state("camera.webcam"),
        Some(locked(UpgradeAction::GrantPermission(Permission::Camera), Effort::Instant))
    );
}

#[test]
fn toggles_lock_features_and_default_sensibly() {
    let phone = facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, BASIC_PHONE);
    let toggles = HashMap::from([("notifications".to_owned(), false)]);
    let m = matrix_with(&phone, &pc(), &toggles);
    assert_eq!(
        m.state("notifications.mirror"),
        Some(locked(UpgradeAction::EnableDeviceToggle("notifications"), Effort::Instant))
    );
    assert_eq!(m.state("messages.sms"), Some(FeatureState::Available));
}

#[test]
fn old_android_releases_are_unsupported() {
    let phone = facts(DeviceKind::Phone, "android", "10", PowerLevel::Elevated, &["mirror.virtual_display"]);
    let m = matrix_with(&phone, &pc(), &HashMap::new());
    assert_eq!(
        m.state("mirroring.app_windows"),
        Some(FeatureState::Unsupported { reason: UnsupportedReason::AndroidTooOld { needs: 11 } })
    );
}

#[test]
fn same_on_both_devices() {
    let phone = facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, BASIC_PHONE);
    let pc = pc();
    let paths = [ConnectionPath::Lan];
    let toggles = HashMap::new();
    let on_pc = compute(
        DeviceId([1; 32]),
        MatrixInputs { local: &pc, peer: &phone, paths: &paths, toggles: &toggles },
    );
    let on_phone = compute(
        DeviceId([1; 32]),
        MatrixInputs { local: &phone, peer: &pc, paths: &paths, toggles: &toggles },
    );
    assert_eq!(on_pc, on_phone);
}

#[test]
fn pairs_without_a_phone_and_a_desktop_are_unsupported() {
    let m = matrix_with(&pc(), &pc(), &HashMap::new());
    assert!(
        m.features
            .values()
            .all(|s| *s == FeatureState::Unsupported { reason: UnsupportedReason::DeviceKinds })
    );
}

#[test]
fn unknown_kinds_fall_back_to_the_os() {
    let phone = facts(DeviceKind::Unknown, "android", "16", PowerLevel::Basic, BASIC_PHONE);
    assert_eq!(matrix(&phone).state("device.find_phone"), Some(FeatureState::Available));

    let linux_unknown = facts(DeviceKind::Unknown, "linux", "6.12", PowerLevel::NotApplicable, PC);
    assert_eq!(linux_unknown.role(), Some(Role::Desktop));
    assert_eq!(
        matrix_with(&phone, &linux_unknown, &HashMap::new()).state("device.find_phone"),
        Some(FeatureState::Available)
    );
}

#[test]
fn linux_desktop_maps_to_desktop_role_and_matches_laptop_feature_matrix() {
    let mut linux_pc = DeviceFacts::for_os("linux");
    assert_eq!(linux_pc.kind, DeviceKind::Desktop);
    assert_eq!(linux_pc.role(), Some(Role::Desktop));
    linux_pc.os_ver = "6.12".into();
    linux_pc.caps = PC.iter().map(|c| (*c).to_owned()).collect();

    let phone = facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, BASIC_PHONE);
    let toggles = HashMap::new();
    let m_linux = matrix_with(&phone, &linux_pc, &toggles);
    let m_laptop = matrix_with(&phone, &pc(), &toggles);
    assert_eq!(m_linux, m_laptop);
}

#[test]
fn os_versions_parse() {
    let f = facts(DeviceKind::Phone, "android", "12L", PowerLevel::Basic, &[]);
    assert_eq!(f.android_release(), Some(12));
    let f = facts(DeviceKind::Phone, "android", "beta", PowerLevel::Basic, &[]);
    assert_eq!(f.android_release(), None);
}

#[test]
fn sanitizes_announced_capabilities() {
    let caps = sanitize_capabilities(
        ["clip.write", "", "Bad.Upper", "has space", "a,b", "mirror.audio-v2_x", &"x".repeat(65)]
            .map(str::to_owned),
    );
    assert_eq!(caps.into_iter().collect::<Vec<_>>(), ["clip.write", "mirror.audio-v2_x"]);
    assert_eq!(sanitize_capabilities((0..1000).map(|i| format!("c{i}"))).len(), MAX_CAPABILITIES);
}

#[test]
fn registry_is_consistent() {
    let mut ids = BTreeSet::new();
    for def in FEATURES {
        assert!(ids.insert(def.id), "duplicate feature {}", def.id);
        let partial = def.partial.map(|p| p.requires).unwrap_or(&[]);
        for req in def.requires.iter().chain(partial) {
            if let Requirement::DeviceToggle(t) = req {
                assert!(toggle_default(t).is_some(), "{}: unknown toggle {t}", def.id);
            }
            if let Requirement::Cap { role: Role::Desktop, unlock: Unlock::Power(_), .. } = req {
                panic!("{}: power levels only apply to phones", def.id);
            }
        }
    }
}

#[test]
fn a_phone_and_a_tablet_get_the_android_pair_features() {
    let phone = facts(
        DeviceKind::Phone,
        "android",
        "16",
        PowerLevel::Basic,
        &[
            "device.ring",
            "device.battery",
            "notify.mirror",
            "notify.show",
            "clip.write",
            "files.transfer",
            "link.open",
        ],
    );
    let tablet = facts(
        DeviceKind::Tablet,
        "android",
        "15",
        PowerLevel::Basic,
        &["device.ring", "device.battery", "notify.show", "clip.write", "files.transfer", "link.open"],
    );
    let toggles = HashMap::new();
    let paths = [ConnectionPath::Lan];
    // On the tablet: the phone's notifications show here.
    let on_tablet = compute(
        DeviceId([1; 32]),
        MatrixInputs { local: &tablet, peer: &phone, paths: &paths, toggles: &toggles },
    );
    for id in
        ["pair.battery", "pair.ring", "pair.notifications", "pair.clipboard", "pair.files", "pair.links"]
    {
        assert_eq!(on_tablet.state(id), Some(FeatureState::Available), "{id}");
    }
    // PC features don't apply to two Android devices.
    assert_eq!(
        on_tablet.state("device.find_phone"),
        Some(FeatureState::Unsupported { reason: UnsupportedReason::DeviceKinds })
    );
    // On the phone: the tablet doesn't share its notifications (no notification
    // access there), so they can't show here until it's granted on the tablet.
    let on_phone = compute(
        DeviceId([2; 32]),
        MatrixInputs { local: &phone, peer: &tablet, paths: &paths, toggles: &toggles },
    );
    assert!(matches!(
        on_phone.state("pair.notifications"),
        Some(FeatureState::Locked { upgrade }) if upgrade.action == UpgradeAction::GrantPermission(Permission::NotificationAccess)
    ));
    // Off for the device: locked behind its toggle.
    let off = HashMap::from([("clipboard".to_owned(), false)]);
    let no_clip = compute(
        DeviceId([1; 32]),
        MatrixInputs { local: &tablet, peer: &phone, paths: &paths, toggles: &off },
    );
    assert!(matches!(no_clip.state("pair.clipboard"), Some(FeatureState::Locked { .. })));
}

#[test]
fn a_phone_and_a_pc_have_no_android_pair_features() {
    let matrix = matrix_with(
        &facts(DeviceKind::Phone, "android", "16", PowerLevel::Basic, BASIC_PHONE),
        &pc(),
        &HashMap::new(),
    );
    assert_eq!(
        matrix.state("pair.ring"),
        Some(FeatureState::Unsupported { reason: UnsupportedReason::DeviceKinds })
    );
    assert_eq!(matrix.state("device.find_phone"), Some(FeatureState::Available));
}
