// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn elevated_usb_only_runs_the_apps_own_helper_and_grants() {
    let apk = "/data/app/~~kG3x_Q==/app.g7link-Ab1-cD2==/base.apk";
    let start = ElevatedUsbStart {
        apk: apk.into(),
        token: "0123456789abcdef0123456789abcdef0123456789abcdef".into(),
        grants: vec![
            "pm grant app.g7link android.permission.WRITE_SECURE_SETTINGS".into(),
            "appops set app.g7link RECEIVE_SENSITIVE_NOTIFICATIONS allow".into(),
            "cmd notification allow_dnd app.g7link".into(),
            "cmd notification allow_listener app.g7link/app.g7link.android.notifications.NotificationListener"
                .into(),
        ],
        adb_port: None,
    };
    assert!(start.is_valid());
    // Without a cable the phone names its Wireless debugging port; a PC
    // or phone from before that neither sends nor needs it.
    let wireless = ElevatedUsbStart { adb_port: Some(37123), ..start.clone() };
    assert!(wireless.is_valid());
    assert!(!ElevatedUsbStart { adb_port: Some(0), ..start.clone() }.is_valid());
    let field = ciborium::Value::Text("adb_port".into());
    let names_port = |env: &crate::Envelope| match &env.b {
        Some(ciborium::Value::Map(fields)) => fields.iter().any(|(key, _)| *key == field),
        _ => false,
    };
    let sent = crate::Envelope::new(types::ELEVATED_USB_START, &start).unwrap();
    assert!(!names_port(&sent));
    assert_eq!(sent.body::<ElevatedUsbStart>().unwrap(), start);
    let sent = crate::Envelope::new(types::ELEVATED_USB_START, &wireless).unwrap();
    assert!(names_port(&sent));
    assert_eq!(sent.body::<ElevatedUsbStart>().unwrap(), wireless);

    for apk in [
        "/data/app/other.app-1/base.apk",
        "/sdcard/app.g7link/base.apk",
        "/data/app/app.g7link-1/../../evil/base.apk",
        "/data/app/app.g7link-1/base.apk; reboot",
        "/data/app/app.g7link-1/base.apk$(id)",
    ] {
        assert!(!ElevatedUsbStart { apk: apk.into(), ..start.clone() }.is_valid(), "{apk}");
    }
    for grant in [
        "pm grant com.other android.permission.WRITE_SECURE_SETTINGS",
        "pm grant app.g7link android.permission.X; rm -rf /sdcard",
        "pm grant app.g7link android.permission.X && reboot",
        "appops set app.g7link.evil SYSTEM_ALERT_WINDOW allow",
        "cmd notification allow_listener com.other/x.Listener",
        "cmd notification allow_dnd com.other",
        "settings put global adb_enabled 1",
        "reboot",
    ] {
        assert!(!ElevatedUsbStart { grants: vec![grant.into()], ..start.clone() }.is_valid(), "{grant}");
    }
    assert!(
        !ElevatedUsbStart { token: "not-hex-token-not-hex-token-not-hex".into(), ..start.clone() }.is_valid()
    );
    assert!(!ElevatedUsbStart { grants: vec![start.grants[0].clone(); 9], ..start.clone() }.is_valid());
    // The side-by-side test build grants itself, in debug builds only.
    let dev = ElevatedUsbStart {
        apk: "/data/app/~~kG3x_Q==/app.g7link.dev-Ab1-cD2==/base.apk".into(),
        grants: vec![
            "pm grant app.g7link.dev android.permission.WRITE_SECURE_SETTINGS".into(),
            "cmd notification allow_listener app.g7link.dev/app.g7link.android.notifications.NotificationListener".into(),
        ],
        ..start
    };
    assert_eq!(dev.is_valid(), cfg!(debug_assertions));
}

#[test]
fn webcam_messages_validate_and_round_trip() {
    let start = WebcamStart::default();
    assert!(start.is_valid());
    let env = Envelope::new(types::WEBCAM_START, &start).unwrap();
    let back: WebcamStart = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, start);

    let front_1080 = WebcamStart {
        camera: webcam::CAMERA_FRONT.into(),
        width: 1920,
        height: 1080,
        fps: 30,
        bitrate: 8_000_000,
    };
    assert!(front_1080.is_valid());
    assert!(!WebcamStart { camera: "telephoto".into(), ..start.clone() }.is_valid());
    assert!(!WebcamStart { width: 100, ..start.clone() }.is_valid());
    assert!(!WebcamStart { fps: 0, ..start }.is_valid());

    let cfg = WebcamConfig {
        codec: webcam::H264.into(),
        width: 1280,
        height: 720,
        camera: webcam::CAMERA_BACK.into(),
        fps: 30,
        max_height: 1080,
    };
    assert!(cfg.is_valid());
    assert_eq!(WebcamConfig::from_cbor(&cfg.to_cbor()).unwrap(), cfg);
    let hevc = WebcamConfig { codec: webcam::H265.into(), ..cfg.clone() };
    assert!(hevc.is_valid());
    assert_eq!(WebcamConfig::from_cbor(&hevc.to_cbor()).unwrap(), hevc);
    assert!(!WebcamConfig { codec: "vp8".into(), ..cfg.clone() }.is_valid());
    assert!(!WebcamConfig { width: 0, ..cfg }.is_valid());

    // A phone before 0.1.5 doesn't say what its camera can do: 4K stays offered.
    #[derive(Serialize)]
    struct Before {
        codec: &'static str,
        width: u32,
        height: u32,
        camera: &'static str,
        fps: u32,
    }
    let mut old = Vec::new();
    let before =
        Before { codec: webcam::H264, width: 1920, height: 1080, camera: webcam::CAMERA_FRONT, fps: 30 };
    ciborium::into_writer(&before, &mut old).unwrap();
    assert_eq!(WebcamConfig::from_cbor(&old).unwrap().max_height, 2160);
}
