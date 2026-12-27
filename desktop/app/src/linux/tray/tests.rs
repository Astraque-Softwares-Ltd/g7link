// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    os::fd::AsRawFd,
    sync::atomic::AtomicU64,
    time::{Duration, Instant},
};

use super::{
    hotkeys::{
        HOTKEY_GENERATION, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, X11_CONTROL_MASK,
        X11_MOD1_MASK, X11_MOD4_MASK, X11_SHIFT_MASK, mods_to_x11_mask, new_eventfd, parse_hotkey,
        vk_to_x11_keysym, wait_readable_or_woken, wake_eventfd,
    },
    portal::{hotkey_to_portal_trigger, is_portal_appearance_setting, parse_portal_shortcut_id},
    windows::LAST_EXTERNAL_WINDOW,
    *,
};

#[test]
fn motion_settings_count_as_appearance() {
    assert!(is_portal_appearance_setting("org.freedesktop.appearance", "color-scheme"));
    assert!(is_portal_appearance_setting("org.freedesktop.appearance", "reduced-motion"));
    assert!(is_portal_appearance_setting("org.gnome.desktop.interface", "enable-animations"));
    assert!(is_portal_appearance_setting("org.kde.kdeglobals.KDE", "AnimationDurationFactor"));
    assert!(!is_portal_appearance_setting("org.gnome.desktop.interface", "color-scheme"));
    assert!(!is_portal_appearance_setting("org.freedesktop.appearance", "enable-animations"));
}

#[test]
fn parse_hotkey_recognizes_modifiers_and_keys() {
    let (mods, vk) = parse_hotkey("Ctrl+Alt+C").expect("Ctrl+Alt+C");
    assert_eq!(mods, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT);
    assert_eq!(vk, u32::from(b'C'));

    let (mods, vk) = parse_hotkey("Ctrl+Alt+Space").expect("Ctrl+Alt+Space");
    assert_eq!(mods, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT);
    assert_eq!(vk, 0x20);

    let (mods, vk) = parse_hotkey(" ctrl + shift + f10 ").expect("ctrl+shift+f10");
    assert_eq!(mods, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT);
    assert_eq!(vk, 0x79);

    let (mods, vk) = parse_hotkey("Super+Shift+F12").expect("Super+Shift+F12");
    assert_eq!(mods, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT);
    assert_eq!(vk, 0x70 + 11);

    let (mods, vk) = parse_hotkey("Alt+Tab").expect("Alt+Tab");
    assert_eq!(mods, MOD_ALT | MOD_NOREPEAT);
    assert_eq!(vk, 0x09);

    let (_, vk) = parse_hotkey("Ctrl+Enter").expect("Ctrl+Enter");
    assert_eq!(vk, 0x0D);
    let (_, vk) = parse_hotkey("Ctrl+Esc").expect("Ctrl+Esc");
    assert_eq!(vk, 0x1B);
    let (_, vk) = parse_hotkey("Ctrl+Ins").expect("Ctrl+Ins");
    assert_eq!(vk, 0x2D);
    let (_, vk) = parse_hotkey("Ctrl+Del").expect("Ctrl+Del");
    assert_eq!(vk, 0x2E);
    let (_, vk) = parse_hotkey("Ctrl+Home").expect("Ctrl+Home");
    assert_eq!(vk, 0x24);
    let (_, vk) = parse_hotkey("Ctrl+End").expect("Ctrl+End");
    assert_eq!(vk, 0x23);
    let (_, vk) = parse_hotkey("Ctrl+PgUp").expect("Ctrl+PgUp");
    assert_eq!(vk, 0x21);
    let (_, vk) = parse_hotkey("Ctrl+PgDn").expect("Ctrl+PgDn");
    assert_eq!(vk, 0x22);
    let (_, vk) = parse_hotkey("Ctrl+Left").expect("Ctrl+Left");
    assert_eq!(vk, 0x25);
    let (_, vk) = parse_hotkey("Ctrl+Up").expect("Ctrl+Up");
    assert_eq!(vk, 0x26);
    let (_, vk) = parse_hotkey("Ctrl+Right").expect("Ctrl+Right");
    assert_eq!(vk, 0x27);
    let (_, vk) = parse_hotkey("Ctrl+Down").expect("Ctrl+Down");
    assert_eq!(vk, 0x28);
    let (_, vk) = parse_hotkey("Ctrl+Plus").expect("Ctrl+Plus");
    assert_eq!(vk, 0xBB);
    let (_, vk) = parse_hotkey("Ctrl+Minus").expect("Ctrl+Minus");
    assert_eq!(vk, 0xBD);
    let (_, vk) = parse_hotkey("Ctrl+Comma").expect("Ctrl+Comma");
    assert_eq!(vk, 0xBC);
    let (_, vk) = parse_hotkey("Ctrl+Period").expect("Ctrl+Period");
    assert_eq!(vk, 0xBE);
}

#[test]
fn parse_hotkey_rejects_missing_modifier_or_key() {
    assert!(parse_hotkey("").is_none());
    assert!(parse_hotkey("none").is_none());
    assert!(parse_hotkey("NONE").is_none());
    assert!(parse_hotkey("C").is_none());
    assert!(parse_hotkey("F5").is_none());
    assert!(parse_hotkey("Ctrl+Alt").is_none());
    assert!(parse_hotkey("Ctrl+Alt+C+D").is_none());
    assert!(parse_hotkey("Ctrl+F13").is_none());
    assert!(parse_hotkey("Ctrl+UnknownKey").is_none());
}

#[test]
fn tray_lifecycle_and_window_tracking_work() {
    assert!(!is_window_alive_and_visible(0));
    assert!(!focus_window(0));
    // Non-existent window handle must honestly report false rather than faking focus.
    {
        let mut guard = LAST_EXTERNAL_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((0x7FFF_4242, "Nonexistent Window".into()));
    }
    assert!(!is_window_alive_and_visible(0x7FFF_4242));
    assert!(!focus_window(0x7FFF_4242));

    let labels = MenuLabels {
        open: "Open".into(),
        command_palette: "Command Palette".into(),
        shelf: "Shelf".into(),
        record_screen: "Record screen".into(),
        take_photo: "Take photo".into(),
        scan_document: "Scan document".into(),
        find_phone: "Find phone".into(),
        open_link: "Open link".into(),
        pause_notifications: "Pause".into(),
        resume_notifications: "Resume".into(),
        quit: "Quit".into(),
    };
    let tray = Tray::create("G7 Link", labels, |_| {}).expect("create tray");
    tray.set_tooltip("G7 Link · Pixel 9");
    tray.set_find_phone_enabled(true);
    assert!(tray.icon_path.exists());
    drop(tray);
}

#[test]
fn parse_tray_helper_action_maps_all_menu_items() {
    assert_eq!(parse_tray_helper_action("OPEN\n"), Some(TrayEvent::Open));
    assert_eq!(parse_tray_helper_action("COMMAND_PALETTE"), Some(TrayEvent::CommandPalette));
    assert_eq!(parse_tray_helper_action("SHELF"), Some(TrayEvent::Shelf));
    assert_eq!(parse_tray_helper_action("CLICKED"), Some(TrayEvent::Clicked));
    assert_eq!(parse_tray_helper_action("RECORD_SCREEN"), Some(TrayEvent::OpenRecorder));
    assert_eq!(parse_tray_helper_action("RECORDING_STOP"), Some(TrayEvent::StopRecording));
    assert_eq!(parse_tray_helper_action("RECORDING_PAUSE"), Some(TrayEvent::PauseRecording));
    assert_eq!(parse_tray_helper_action("RECORDING_MUTE"), Some(TrayEvent::MuteRecording));
    assert_eq!(parse_tray_helper_action("RECORDING_DRAW"), Some(TrayEvent::Draw));
    assert_eq!(parse_tray_helper_action("CAMERA_WHOLE"), Some(TrayEvent::ShowCamera(1)));
    assert_eq!(parse_tray_helper_action("TAKE_PHOTO"), Some(TrayEvent::TakePhoto));
    assert_eq!(parse_tray_helper_action("SCAN_DOCUMENT"), Some(TrayEvent::ScanDocument));
    assert_eq!(parse_tray_helper_action("FIND_PHONE"), Some(TrayEvent::FindPhone));
    assert_eq!(parse_tray_helper_action("OPEN_LINK"), Some(TrayEvent::OpenLinkOnPhone));
    assert_eq!(parse_tray_helper_action("QUIT"), Some(TrayEvent::Quit));
    assert_eq!(parse_tray_helper_action("UNKNOWN"), None);
    // What `linux_tray_teardown` queues to end the wait.
    assert_eq!(parse_tray_helper_action("__stop"), None);
}

#[test]
fn a_wake_ends_the_hotkey_wait_even_when_it_came_first() {
    let (ours, theirs) = std::os::unix::net::UnixDatagram::pair().unwrap();
    let wake = new_eventfd().expect("eventfd");
    let stop = AtomicBool::new(false);
    let rounds = AtomicU64::new(0);
    let rounds_once_at = |n: u64| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while rounds.load(Ordering::Acquire) < n && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        // Long enough for a wait that doesn't hold to come round again.
        std::thread::sleep(Duration::from_millis(100));
        rounds.load(Ordering::Acquire)
    };
    // Written before anybody waits, twice: one round, not none and not a spin.
    wake_eventfd(&wake);
    wake_eventfd(&wake);
    let counted = std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                wait_readable_or_woken(ours.as_raw_fd(), Some(&wake));
                let _ = ours.set_nonblocking(true).and_then(|()| ours.recv(&mut [0; 8]));
                rounds.fetch_add(1, Ordering::Release);
            }
        });
        let woken = rounds_once_at(1);
        let sent = theirs.send(b"key");
        let read = rounds_once_at(2);
        stop.store(true, Ordering::Release);
        wake_eventfd(&wake);
        (woken, sent.is_ok(), read)
    });
    assert_eq!(counted, (1, true, 2));
    assert_eq!(rounds.load(Ordering::Acquire), 3, "the stop ended the wait");

    // Without an eventfd the flags are still looked at.
    let started = Instant::now();
    wait_readable_or_woken(ours.as_raw_fd(), None);
    assert!(started.elapsed() >= Duration::from_millis(100));
}

#[test]
fn portal_shortcut_mapping_and_triggers_work() {
    assert_eq!(parse_portal_shortcut_id("take-photo"), Some(TrayEvent::TakePhoto));
    assert_eq!(parse_portal_shortcut_id("scan-document"), Some(TrayEvent::ScanDocument));
    assert_eq!(parse_portal_shortcut_id("command-palette"), Some(TrayEvent::CommandPalette));
    assert_eq!(parse_portal_shortcut_id("shelf"), Some(TrayEvent::Shelf));
    assert_eq!(parse_portal_shortcut_id("record-screen"), Some(TrayEvent::Record));
    assert_eq!(parse_portal_shortcut_id("pause-recording"), Some(TrayEvent::PauseRecording));
    assert_eq!(parse_portal_shortcut_id("mute-recording"), Some(TrayEvent::MuteRecording));
    assert_eq!(parse_portal_shortcut_id("recording-camera"), Some(TrayEvent::NextCamera));
    assert_eq!(parse_portal_shortcut_id("draw-recording"), Some(TrayEvent::Draw));
    assert_eq!(parse_portal_shortcut_id("unknown"), None);

    assert_eq!(hotkey_to_portal_trigger("Ctrl+Alt+C").as_deref(), Some("CTRL+ALT+c"));
    assert_eq!(hotkey_to_portal_trigger("Ctrl+Alt+Space").as_deref(), Some("CTRL+ALT+space"));
    assert_eq!(hotkey_to_portal_trigger("Super+Shift+F9").as_deref(), Some("SHIFT+LOGO+F9"));
    assert!(hotkey_to_portal_trigger("none").is_none());
}

#[test]
fn x11_hotkey_mapping_covers_modifiers_and_virtual_keys() {
    let (mods, vk) = parse_hotkey("Ctrl+Alt+Space").expect("Ctrl+Alt+Space");
    assert_eq!(mods_to_x11_mask(mods), X11_CONTROL_MASK | X11_MOD1_MASK);
    assert_eq!(vk_to_x11_keysym(vk), Some(0x0020));

    let (mods, vk) = parse_hotkey("Super+Shift+C").expect("Super+Shift+C");
    assert_eq!(mods_to_x11_mask(mods), X11_MOD4_MASK | X11_SHIFT_MASK);
    assert_eq!(vk_to_x11_keysym(vk), Some(u64::from(b'c')));

    let (_, vk_f1) = parse_hotkey("Ctrl+F1").expect("Ctrl+F1");
    assert_eq!(vk_to_x11_keysym(vk_f1), Some(0xFFBE));
    let (_, vk_f12) = parse_hotkey("Ctrl+F12").expect("Ctrl+F12");
    assert_eq!(vk_to_x11_keysym(vk_f12), Some(0xFFBE + 11));
    assert_eq!(vk_to_x11_keysym(0x0D), Some(0xFF0D));
    assert_eq!(vk_to_x11_keysym(0x1B), Some(0xFF1B));
    assert_eq!(vk_to_x11_keysym(0xFFFF), None);

    let before = HOTKEY_GENERATION.load(Ordering::Acquire);
    update_hotkeys(Hotkeys { shelf: "Ctrl+Alt+S".into(), ..Hotkeys::default() });
    assert!(HOTKEY_GENERATION.load(Ordering::Acquire) > before);
}
