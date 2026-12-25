// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn update_hints_take_known_channels_and_plain_versions_only() {
    let hint = |channel: &str, version: &str| {
        UpdateHint { channel: channel.into(), version: version.into() }.sanitized()
    };
    assert!(hint("nightly", "0.1.5-nightly.7").is_some());
    assert!(hint("stable", "0.1.5").is_some());
    assert!(hint("beta", "0.1.5").is_none());
    assert!(hint("stable", "").is_none());
    assert!(hint("stable", "0.1.5; rm -rf /").is_none());
    assert!(hint("stable", &"9".repeat(65)).is_none());
}

#[test]
fn device_names_are_cleaned_and_capped() {
    assert_eq!(info().sanitized(), info(), "ordinary info is unchanged");

    let mut dev = info();
    // A right-to-left override would show "Pixel\u{202E}gnp.sh" as "Pixelhs.png".
    dev.name = " Pixel\u{202E}gnp.sh\u{0007}\n ".into();
    dev.os_ver = "1".repeat(100);
    dev.model = Some("\u{2066}\u{2069}".into());
    let clean = dev.sanitized();
    assert_eq!(clean.name, "Pixelgnp.sh");
    assert_eq!(clean.os_ver.chars().count(), MAX_DEVICE_OS_CHARS);
    assert_eq!(clean.model, None);

    let long = DeviceInfo { name: "é".repeat(200), ..info() }.sanitized();
    assert_eq!(long.name.chars().count(), MAX_DEVICE_NAME_CHARS);
}

#[test]
fn only_a_listed_maker_or_distribution_is_kept() {
    let marked = DeviceInfo { maker: Some("google".into()), distro: Some("ubuntu".into()), ..info() };
    assert_eq!(marked.clone().sanitized(), marked);
    let long_maker = "google".repeat(5);
    let long_distro = "ubuntu".repeat(5);
    for (maker, distro) in [
        ("Google", "Ubuntu"),
        (" google", " ubuntu"),
        ("google ", "ubuntu\n"),
        ("../google", "../ubuntu"),
        ("google.svg", "ubuntu.svg"),
        ("transsion", "nosuchos"),
        ("nosuch", "tux"),
        ("", ""),
        (long_maker.as_str(), long_distro.as_str()),
    ] {
        let clean =
            DeviceInfo { maker: Some(maker.into()), distro: Some(distro.into()), ..info() }.sanitized();
        assert_eq!((clean.maker, clean.distro), (None, None), "{maker:?} / {distro:?}");
    }
    // Each field checks its own list.
    let swapped = DeviceInfo { maker: Some("ubuntu".into()), distro: Some("google".into()), ..info() };
    assert_eq!((swapped.clone().sanitized().maker, swapped.sanitized().distro), (None, None));
}

#[test]
fn device_info_carries_its_marks_only_when_it_has_them() {
    // Without them (a device from before marks): no keys, and it decodes.
    let env = Envelope::new(types::DEVICE_INFO, &info()).unwrap();
    let Some(ciborium::Value::Map(fields)) = &env.b else { panic!("a map") };
    let keys: Vec<&str> = fields.iter().filter_map(|(k, _)| k.as_text()).collect();
    assert!(!keys.contains(&"maker") && !keys.contains(&"distro"), "{keys:?}");
    let back: DeviceInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, info());

    let pc = DeviceInfo {
        name: "Studio".into(),
        kind: DeviceKind::Laptop,
        os: "linux".into(),
        os_ver: "Ubuntu 26.04.1 LTS".into(),
        model: None,
        distro: Some("ubuntu".into()),
        ..info()
    };
    let phone = DeviceInfo { maker: Some("google".into()), ..info() };
    for dev in [pc, phone] {
        let env = Envelope::new(types::DEVICE_INFO, &dev).unwrap();
        let back: DeviceInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.clone().sanitized(), dev);
        assert_eq!(back, dev);
    }
}

#[test]
fn screen_shape_and_battery_full_in_round_trip_and_sanitize() {
    let screen = ScreenShape {
        v: 1,
        aspect: 0.45,
        corners: Some(ScreenCorners { tl: 0.088, tr: 0.088, br: 0.088, bl: 0.088 }),
        cutouts: vec![ScreenRect { x: 0.46, y: 0.018, w: 0.08, h: 0.036 }],
        cutout_path: Some("M 0.5 0.018 L 0.54 0.036 L 0.5 0.054 L 0.46 0.036 Z".into()),
    };
    let mut dev = info();
    dev.screen = Some(screen.clone());
    let env = Envelope::new(types::DEVICE_INFO, &dev).unwrap();
    let back: DeviceInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.clone().sanitized(), dev);

    // Unknown schema version or out-of-range aspect drops screen cleanly.
    assert!(ScreenShape { v: 2, ..screen.clone() }.sanitized().is_none());
    assert!(ScreenShape { aspect: 0.05, ..screen.clone() }.sanitized().is_none());
    assert!(ScreenShape { aspect: f32::NAN, ..screen.clone() }.sanitized().is_none());

    // Malformed SVG path characters or oversized rect coordinates are sanitized.
    let dirty = ScreenShape {
        v: 1,
        aspect: 0.4495,
        corners: Some(ScreenCorners { tl: 0.9, tr: -0.1, br: 0.08, bl: 0.08 }),
        cutouts: vec![
            ScreenRect { x: -0.1, y: 0.02, w: 0.2, h: 0.04 },
            ScreenRect { x: 0.5, y: 0.5, w: 0.0, h: 0.1 },
        ],
        cutout_path: Some("<script>alert(1)</script>".into()),
    }
    .sanitized()
    .unwrap();
    assert_eq!(dirty.corners, Some(ScreenCorners { tl: 0.5, tr: 0.0, br: 0.08, bl: 0.08 }));
    assert_eq!(dirty.cutouts, vec![ScreenRect { x: 0.0, y: 0.02, w: 0.2, h: 0.04 }]);
    assert!(dirty.cutout_path.is_none());

    // Battery with full_in round-trips and sanitizes when not charging or out of range.
    let b = Battery {
        level: 68,
        charging: true,
        plugged: Some("usb".into()),
        full_in: Some(34),
        cell_bars: None,
        cell_type: None,
        wifi_bars: None,
    };
    let env = Envelope::new(types::DEVICE_BATTERY, &b).unwrap();
    let back: Battery = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.sanitized(), b);
    assert_eq!(
        Battery {
            level: 105,
            charging: false,
            plugged: None,
            full_in: Some(25),
            cell_bars: None,
            cell_type: None,
            wifi_bars: None,
        }
        .sanitized(),
        Battery {
            level: 100,
            charging: false,
            plugged: None,
            full_in: None,
            cell_bars: None,
            cell_type: None,
            wifi_bars: None,
        }
    );
}

#[test]
fn battery_signal_strength_round_trips_sanitizes_and_is_backwards_compatible() {
    let valid = Battery {
        level: 85,
        charging: false,
        plugged: None,
        full_in: None,
        cell_bars: Some(4),
        cell_type: Some("5G".into()),
        wifi_bars: Some(3),
    };
    let env = Envelope::new(types::DEVICE_BATTERY, &valid).unwrap();
    let back: Battery = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.sanitized(), valid);

    // Clamping bars > 4 to 4, stripping control characters, trimming, truncating cell_type to 8 chars.
    let dirty = Battery {
        level: 50,
        charging: false,
        plugged: None,
        full_in: None,
        cell_bars: Some(9),
        cell_type: Some("  5G\n\tUltraWideband  ".into()),
        wifi_bars: Some(255),
    }
    .sanitized();
    assert_eq!(dirty.cell_bars, Some(4));
    assert_eq!(dirty.cell_type.as_deref(), Some("5GUltraW"));
    assert_eq!(dirty.wifi_bars, Some(4));

    // Blank or control-only cell_type becomes None.
    let empty_type = Battery {
        level: 50,
        charging: false,
        plugged: None,
        full_in: None,
        cell_bars: Some(0),
        cell_type: Some(" \n\0\t ".into()),
        wifi_bars: Some(0),
    }
    .sanitized();
    assert_eq!(empty_type.cell_bars, Some(0));
    assert_eq!(empty_type.cell_type, None);
    assert_eq!(empty_type.wifi_bars, Some(0));

    // Backwards-compatible decoding when signal fields are omitted on the wire.
    #[derive(Serialize)]
    struct LegacyBattery {
        level: u8,
        charging: bool,
    }
    let legacy_env =
        Envelope::new(types::DEVICE_BATTERY, &LegacyBattery { level: 77, charging: false }).unwrap();
    let decoded: Battery = Envelope::from_cbor(&legacy_env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(
        decoded,
        Battery {
            level: 77,
            charging: false,
            plugged: None,
            full_in: None,
            cell_bars: None,
            cell_type: None,
            wifi_bars: None,
        }
    );
    // None signal fields are omitted on the wire.
    let none_env = Envelope::new(types::DEVICE_BATTERY, &decoded).unwrap();
    let debug_b = format!("{:?}", none_env.b);
    assert!(
        !debug_b.contains("cell_bars") && !debug_b.contains("cell_type") && !debug_b.contains("wifi_bars")
    );
}

#[test]
fn hello_round_trips() {
    let hello = Hello {
        proto: crate::PROTOCOL_VERSION,
        app: "0.0.1".into(),
        device: info(),
        caps: vec!["core.ping".into(), "device.battery".into()],
        power: PowerLevel::Elevated,
        localsend: Some("ab".repeat(32)),
    };
    let env = Envelope::new(types::HELLO, &hello).unwrap();
    let back: Hello = Envelope::from_cbor(&env.to_cbor()).unwrap().expect_body(types::HELLO).unwrap();
    assert_eq!(back, hello);
    assert_eq!(back.localsend_fingerprint(), Some("ab".repeat(32).as_str()));
}

#[test]
fn hello_localsend_fingerprint_is_hex_or_nothing() {
    let with = |f: Option<&str>| Hello {
        proto: crate::PROTOCOL_VERSION,
        app: "0.0.1".into(),
        device: info(),
        caps: Vec::new(),
        power: PowerLevel::Basic,
        localsend: f.map(str::to_owned),
    };
    assert_eq!(with(Some("0123456789ABCDEFabcdef")).localsend_fingerprint(), Some("0123456789ABCDEFabcdef"));
    assert_eq!(with(Some("random")).localsend_fingerprint(), None);
    assert_eq!(with(Some(&"a".repeat(129))).localsend_fingerprint(), None);
    assert_eq!(with(None).localsend_fingerprint(), None);
    // An older device's hello, without the field, still reads.
    let old = Envelope::new(types::HELLO, &with(None)).unwrap();
    let back: Hello = Envelope::from_cbor(&old.to_cbor()).unwrap().expect_body(types::HELLO).unwrap();
    assert_eq!(back.localsend, None);
}

#[test]
fn unknown_enum_values_are_tolerated() {
    #[derive(Serialize)]
    struct Raw<'a> {
        kind: &'a str,
        power: &'a str,
    }
    #[derive(Deserialize)]
    struct Parsed {
        kind: DeviceKind,
        power: PowerLevel,
    }
    let env = Envelope::new("x", &Raw { kind: "watch", power: "root" }).unwrap();
    let parsed: Parsed = env.body().unwrap();
    assert_eq!(parsed.kind, DeviceKind::Unknown);
    assert_eq!(parsed.power.effective(), PowerLevel::Basic);
}

#[test]
fn power_level_wire_names() {
    let env = Envelope::new("x", &PowerLevel::NotApplicable).unwrap();
    assert_eq!(env.b, Some(ciborium::Value::Text("n/a".into())));
}

#[test]
fn device_reach_validates_bounds_hides_addresses_and_round_trips() {
    let reach = DeviceReach {
        tailnet: vec!["100.101.102.103:7718".into(), "[fd7a:115c:a1e0::1]:7718".into()],
        away: true,
    };
    assert!(reach.is_valid());
    let debug = format!("{reach:?}");
    assert!(!debug.contains("100.78") && !debug.contains("fd7a") && !debug.contains("7718"), "{debug}");

    let env = Envelope::new(types::DEVICE_REACH, &reach).unwrap();
    let back: DeviceReach = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, reach);
    assert_eq!(
        back.addrs(),
        vec!["100.101.102.103:7718".parse().unwrap(), "[fd7a:115c:a1e0::1]:7718".parse().unwrap()]
    );

    // An empty body is the defaults: no addresses, Away mode off.
    let empty: DeviceReach =
        Envelope::from_cbor(&Envelope::new(types::DEVICE_REACH, &Empty {}).unwrap().to_cbor())
            .unwrap()
            .body()
            .unwrap();
    assert_eq!(empty, DeviceReach::default());
    assert!(empty.is_valid() && empty.addrs().is_empty());

    for bad in ["100.101.102.103", "100.101.102.103:0", "fd7a:115c:a1e0::1", "guchu:7718", "", "[::1]:x"] {
        assert!(!DeviceReach { tailnet: vec![bad.into()], away: false }.is_valid(), "{bad}");
    }
    let too_many = DeviceReach {
        tailnet: (1..=reach::MAX_ADDRS + 1).map(|i| format!("100.64.0.{i}:7718")).collect(),
        away: false,
    };
    assert!(!too_many.is_valid());
    // Parsed, deduplicated and capped whatever came.
    assert_eq!(too_many.addrs().len(), reach::MAX_ADDRS);
    let messy = DeviceReach {
        tailnet: vec!["100.64.0.1:7718".into(), "nope".into(), "100.64.0.1:7718".into()],
        away: false,
    };
    assert_eq!(messy.addrs(), vec!["100.64.0.1:7718".parse().unwrap()]);
}
