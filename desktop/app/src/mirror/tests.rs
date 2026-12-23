// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    apps::{App, merge_recent_apps, save_apps, saved_apps, saved_apps_path},
    gamepad::{
        GamepadState, LEFT_THUMB_DEADZONE, RIGHT_THUMB_DEADZONE, TRIGGER_THRESHOLD, normalize_gamepad_state,
    },
    input::parse_dropped_file_urls,
};

mod quality;

#[test]
fn only_controllers_count_as_gamepads() {
    use super::gamepad::{BTN_GAMEPAD, has_key};
    // An Xbox controller, as a 64-bit kernel lists its keys.
    assert!(has_key("7cdb000000000000 0 0 0 0", BTN_GAMEPAD, 64));
    // The same on a 32-bit kernel.
    assert!(has_key("7cdb0000 0 0 0 0 0 0 0 0 0", BTN_GAMEPAD, 32));
    // A laptop's accelerometer has no keys at all (#332).
    assert!(!has_key("0", BTN_GAMEPAD, 64));
    assert!(!has_key("", BTN_GAMEPAD, 64));
    // A flight stick has BTN_TRIGGER and friends (0x120..), not BTN_SOUTH.
    assert!(!has_key("ffff00000000 0 0 0 0", BTN_GAMEPAD, 64));
    assert!(!has_key("not hex 0 0 0 0", BTN_GAMEPAD, 64));
}

#[test]
fn decoder_resumes_at_a_fresh_keyframe_after_a_gap() {
    let mut gate = super::video::DecodeGate::new();
    assert_eq!(gate.packet(0, false), (false, false));
    assert_eq!(gate.packet(1, true), (true, false));
    assert_eq!(gate.packet(2, false), (true, false));
    // Packet 3 was dropped while the queue was full. A previously
    // decoded keyframe must not make packet 4 look safe to decode.
    assert_eq!(gate.packet(4, false), (false, true));
    assert_eq!(gate.packet(5, false), (false, false));
    assert_eq!(gate.packet(6, true), (true, false));
    assert_eq!(gate.packet(7, false), (true, false));
}

#[test]
fn decoder_keeps_contiguous_packets_without_converting_every_picture() {
    let mut gate = super::video::DecodeGate::new();
    let fresh = std::time::Duration::ZERO;
    for (sequence, keyframe) in [(0, true), (1, false), (2, true), (3, false)] {
        assert_eq!(gate.packet(sequence, keyframe), (true, false));
        assert!(!super::video::should_show_frame(1, fresh));
    }
    // Once caught up, a dependent frame is still usable without a new IDR.
    assert_eq!(gate.packet(4, false), (true, false));
    assert!(super::video::should_show_frame(0, fresh));
    gate.reset();
    assert_eq!(gate.packet(5, false), (false, false));
    assert_eq!(gate.packet(6, true), (true, false));
}

#[test]
fn frame_presentation_skips_backlog_but_keeps_updating_under_load() {
    use std::time::Duration;
    let fresh = Duration::ZERO;
    // The queue may end with an old frame and then no more updates.
    assert!(super::video::should_show_frame(0, fresh));
    assert!(!super::video::should_show_frame(1, fresh));
    assert!(!super::video::should_show_frame(8, super::video::SHOW_AT_LEAST_EVERY - Duration::from_nanos(1)));
    assert!(super::video::should_show_frame(8, super::video::SHOW_AT_LEAST_EVERY));
}

#[test]
fn decoder_accepts_a_keyframe_at_the_gap_and_wrapping_sequences() {
    let mut gate = super::video::DecodeGate::new();
    assert_eq!(gate.packet(2, true), (true, false));
    assert_eq!(gate.packet(4, true), (true, true));
    assert_eq!(gate.packet(5, false), (true, false));
    gate.reset();
    assert_eq!(gate.packet(usize::MAX, true), (true, false));
    assert_eq!(gate.packet(0, false), (true, false));
}

#[test]
fn recent_apps_combines_saved_and_notification_packages_without_duplicates() {
    let saved = vec!["com.android.settings".to_owned(), "org.telegram.messenger".to_owned()];
    let active = vec![
        "org.telegram.messenger".to_owned(),
        "com.google.android.apps.messaging".to_owned(),
        String::new(),
    ];
    let history = vec!["com.google.android.apps.messaging".to_owned(), "com.spotify.music".to_owned()];
    assert_eq!(
        merge_recent_apps(&saved, active, history),
        vec![
            "com.android.settings".to_owned(),
            "org.telegram.messenger".to_owned(),
            "com.google.android.apps.messaging".to_owned(),
            "com.spotify.music".to_owned(),
        ]
    );
}

#[test]
fn gamepad_deadzone_filters_idle_noise_and_converts_to_mirror_input() {
    let idle = normalize_gamepad_state(GamepadState {
        buttons: 0,
        lx: LEFT_THUMB_DEADZONE - 10,
        ly: -LEFT_THUMB_DEADZONE,
        rx: RIGHT_THUMB_DEADZONE,
        ry: -(RIGHT_THUMB_DEADZONE - 1),
        lt: TRIGGER_THRESHOLD,
        rt: 5,
    });
    assert_eq!(idle, GamepadState::default());

    let active = normalize_gamepad_state(GamepadState {
        buttons: 0x1001, // A + DPadUp
        lx: 16_000,
        ly: -24_000,
        rx: -12_000,
        ry: 30_000,
        lt: 128,
        rt: 255,
    });
    assert_eq!(
        active.to_mirror_input(),
        g7link_core::MirrorInput::Gamepad {
            buttons: 0x1001,
            lx: 16_000,
            ly: -24_000,
            rx: -12_000,
            ry: 30_000,
            lt: 128,
            rt: 255,
        }
    );
}

#[test]
fn parse_dropped_file_urls_extracts_existing_paths_and_optional_window_key() {
    let dir = tempfile::tempdir().unwrap();
    let file_a = dir.path().join("alpha.txt");
    std::fs::write(&file_a, b"hello").unwrap();
    let file_url = format!("file:///{}", file_a.to_string_lossy().replace('\\', "/"));
    let dev = g7link_core::DeviceId([0x11; 32]);
    let key = format!("{dev}/0");

    let (win, paths) = parse_dropped_file_urls(&[key, file_url]);
    assert_eq!(win.map(|w| w.device), Some(dev));
    assert_eq!(paths, vec![file_a]);
}

#[test]
fn a_phones_apps_are_kept_for_the_next_run_with_their_icons() {
    let dir = tempfile::tempdir().unwrap();
    let phone = g7link_core::DeviceId([0x22; 32]);
    assert!(saved_apps(dir.path(), &phone).is_none(), "nothing saved yet");

    let png = b"\x89PNG\r\n\x1a\nicon";
    let icon = crate::icons::save(dir.path(), "org.example.maps", png).unwrap();
    let apps = vec![
        App { pkg: "org.example.maps".into(), label: "Maps".into(), icon: Some(icon.clone()) },
        App { pkg: "org.example.notes".into(), label: "Notes".into(), icon: None },
    ];
    save_apps(dir.path(), &phone, &apps);
    assert_eq!(saved_apps(dir.path(), &phone), Some(apps));

    // Another phone has its own list; a damaged file is no list.
    assert!(saved_apps(dir.path(), &g7link_core::DeviceId([0x33; 32])).is_none());
    std::fs::write(saved_apps_path(dir.path(), &phone), b"{not json").unwrap();
    assert!(saved_apps(dir.path(), &phone).is_none());
}

#[test]
fn linux_js_event_updates_buttons_and_axes() {
    use super::gamepad::{JsEvent, apply_js_event};

    let mut state = GamepadState::default();
    // Press A (0 = 0x1000) and RB (5 = 0x0200), plus init flag (0x80) on Menu (7 = 0x0010).
    apply_js_event(&mut state, JsEvent { time: 1, value: 1, type_: 0x01, number: 0 });
    apply_js_event(&mut state, JsEvent { time: 2, value: 1, type_: 0x01, number: 5 });
    apply_js_event(&mut state, JsEvent { time: 3, value: 1, type_: 0x81, number: 7 });
    assert_eq!(state.buttons, 0x1000 | 0x0200 | 0x0010);

    // Release RB.
    apply_js_event(&mut state, JsEvent { time: 4, value: 0, type_: 0x01, number: 5 });
    assert_eq!(state.buttons, 0x1000 | 0x0010);

    // Move LX (0), LY inverted (1), LT (2), RX (3), RY inverted (4), RT (5), DPad X/Y (6/7).
    apply_js_event(&mut state, JsEvent { time: 5, value: 20_000, type_: 0x02, number: 0 });
    apply_js_event(&mut state, JsEvent { time: 6, value: -18_000, type_: 0x02, number: 1 });
    apply_js_event(&mut state, JsEvent { time: 7, value: 32_767, type_: 0x02, number: 2 });
    apply_js_event(&mut state, JsEvent { time: 8, value: -15_000, type_: 0x02, number: 3 });
    apply_js_event(&mut state, JsEvent { time: 9, value: 22_000, type_: 0x02, number: 4 });
    apply_js_event(&mut state, JsEvent { time: 10, value: 0, type_: 0x02, number: 5 });
    apply_js_event(&mut state, JsEvent { time: 11, value: -32_767, type_: 0x02, number: 6 }); // DPad Left
    apply_js_event(&mut state, JsEvent { time: 12, value: -32_767, type_: 0x02, number: 7 }); // DPad Up

    let normalized = normalize_gamepad_state(state);
    assert_eq!(normalized.buttons, 0x1000 | 0x0010 | 0x0004 | 0x0001);
    assert_eq!(normalized.lx, 20_000);
    assert_eq!(normalized.ly, 18_000);
    assert_eq!(normalized.rx, -15_000);
    assert_eq!(normalized.ry, -22_000);
    assert_eq!(normalized.lt, 255);
    assert_eq!(normalized.rt, 127);
}

#[test]
fn an_idle_decoder_ends_when_the_app_quits() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::sync_channel,
    };
    use std::time::{Duration, Instant};
    let (queue, items) = sync_channel::<super::video::Item>(4);
    let stopping = Arc::new(AtomicBool::new(false));
    let flag = stopping.clone();
    // Waits for packets that never come, as a phone with a still screen sends none.
    let thread = std::thread::spawn(move || {
        let mut seen = 0;
        while super::video::next_item(&items, &flag).is_some() {
            seen += 1;
        }
        seen
    });
    queue.send(super::video::Item::Ended).unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert!(!thread.is_finished(), "it ended before the app quit");
    stopping.store(true, Ordering::Release);
    let started = Instant::now();
    while !thread.is_finished() && started.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(thread.join().unwrap(), 1);
    assert!(started.elapsed() < Duration::from_secs(1));
    drop(queue);
}

#[test]
fn a_closed_stream_ends_the_decoder_without_quitting() {
    let (queue, items) = std::sync::mpsc::sync_channel::<super::video::Item>(1);
    drop(queue);
    assert!(super::video::next_item(&items, &std::sync::atomic::AtomicBool::new(false)).is_none());
}

#[test]
fn quitting_waits_for_finished_decoders_but_not_forever() {
    use std::time::{Duration, Instant};
    let quick = std::thread::spawn(|| std::thread::sleep(Duration::from_millis(50)));
    let (release, stuck_rx) = std::sync::mpsc::channel::<()>();
    let stuck = std::thread::spawn(move || {
        let _ = stuck_rx.recv();
    });
    let started = Instant::now();
    assert_eq!(super::video::join_by(vec![quick, stuck], Instant::now() + Duration::from_millis(300)), 1);
    assert!(started.elapsed() < Duration::from_secs(2));
    release.send(()).unwrap();
}
