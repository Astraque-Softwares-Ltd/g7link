// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of what is read from, kept in and written to the settings file.

use std::{fs, path::PathBuf};

use super::*;

#[test]
fn a_new_install_is_quiet_and_dark_and_the_name_round_trips() {
    assert_eq!(Settings::default().theme, Theme::Quiet);
    assert_eq!(Settings::default().color_mode, ColorMode::Dark);
    let parsed: Theme = serde_json::from_str("\"quiet\"").unwrap();
    assert_eq!(parsed, Theme::Quiet);
    assert_eq!(serde_json::to_string(&Theme::Quiet).unwrap(), "\"quiet\"");
}

#[test]
fn every_theme_round_trips_and_old_ones_are_g7() {
    for theme in Theme::ALL {
        let json = serde_json::to_string(&theme).unwrap();
        assert_eq!(serde_json::from_str::<Theme>(&json).unwrap(), theme, "{json}");
    }
    assert_eq!(Theme::from_str_lossy(" Rose-Pine "), Theme::RosePine);
    assert_eq!(Theme::from_str_lossy("g7linux"), Theme::MatchLauncher);
    for old in ["hive", "bloom", "glass", "blurry", "graphite", "sepia", ""] {
        assert_eq!(Theme::from_str_lossy(old), Theme::Quiet, "{old}");
    }
    let stored: Theme = serde_json::from_str("42").unwrap();
    assert_eq!(stored, Theme::Quiet, "not even a name");
}

#[test]
fn every_palette_theme_is_in_the_generated_palettes() {
    let palettes = include_str!("../../qml/Palettes.qml");
    let bundled = Theme::ALL.into_iter().filter(|t| !matches!(t, Theme::Quiet | Theme::MatchLauncher));
    for theme in bundled {
        assert!(palettes.contains(&format!("\"id\": \"{}\"", theme.as_str())), "{theme:?}");
    }
    assert_eq!(palettes.matches("\"id\": ").count(), Theme::ALL.len() - 2, "every palette can be picked");
}

#[test]
fn an_update_asks_for_a_star_unless_it_was_answered() {
    let mut new = Settings::default();
    assert!(new.ask_for_star_after_update());
    assert!(new.star_prompt_updated);
    assert!(!new.ask_for_star_after_update(), "nothing more to save the next time");

    let mut answered = Settings { star_prompt_done: true, ..Settings::default() };
    assert!(!answered.ask_for_star_after_update());
    assert!(!answered.star_prompt_updated);
    assert!(answered.star_prompt_done);
}

#[test]
fn settings_and_token_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    // A leftover file from before keeps its mode unless it's reset.
    let leftover = dir.path().join("settings.json.tmp");
    fs::write(&leftover, "{}").unwrap();
    fs::set_permissions(&leftover, fs::Permissions::from_mode(0o644)).unwrap();
    Settings::default().save(dir.path()).unwrap();
    let mode = fs::metadata(Settings::path(dir.path())).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let token = crate::local_api::write_token_file(dir.path(), 1234, &"a".repeat(64)).unwrap();
    assert_eq!(fs::metadata(token).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn round_trips_and_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let def = Settings::load(dir.path());
    assert_eq!(def, Settings::default());
    assert_eq!(def.command_palette_hotkey, "Ctrl+Alt+Space");
    assert_eq!(def.shelf_hotkey, "Ctrl+Alt+S");
    assert_eq!(def.recorder_hotkey, "Ctrl+Alt+R");
    assert!(def.recorder_pause_hotkey.is_empty());
    assert!(def.recorder_mute_hotkey.is_empty() && def.recorder_camera_hotkey.is_empty());
    assert!(def.recorder_draw_hotkey.is_empty());
    assert!(!def.local_api_enabled);
    assert_eq!(def.local_api_port, 53320);
    def.apply_runtime();
    assert!(flow_follow_clipboard());

    let settings = Settings {
        theme: Theme::Nord,
        color_mode: ColorMode::Dark,
        close_to_tray: false,
        auto_clipboard: false,
        clipboard_history: false,
        suggest_clipboard_actions: false,
        auto_copy_otp: true,
        pause_media_on_call: false,
        auto_call_audio: true,
        read_browser_text: false,
        mute_while_watched: false,
        language: "zh_CN".into(),
        sync_dnd: true,
        enter_sends: true,
        quiet_when_locked: true,
        hold_when_locked: true,
        send_to_menu: false,
        auto_update: false,
        update_channel: "nightly".into(),
        battery_alerts: false,
        battery_full_threshold: 80,
        ui_scale: 125,
        keep_screen_off: vec!["abc".to_owned()],
        adb_phones: [("abc".to_owned(), AdbPhone { known: true, asked: true })].into(),
        device_nicknames: std::collections::HashMap::from([("abc".to_owned(), "Work phone".to_owned())]),
        pages_seen: [("abc".to_owned(), PagesSeen { messages: 1, calls: 2 })].into(),
        start_with_windows: Some(true),
        recordings_folder: Some(PathBuf::from(r"C:\Recordings")),
        recordings_format: RecordingFormat::Flac,
        webcam_phone: Some("0101".repeat(16)),
        webcam_height: 2160,
        webcam_mirror: true,
        webcam_camera: "front".into(),
        phone_mic_output: Some("{0.0.0.00000000}.{cable}".into()),
        phone_mic_gain: 250,
        timeline_retention_days: 30,
        continuity_photo_hotkey: "Ctrl+Alt+P".into(),
        continuity_scan_hotkey: "Ctrl+Alt+S".into(),
        command_palette_hotkey: "Ctrl+Shift+Space".into(),
        shelf_hotkey: "Ctrl+Alt+E".into(),
        recorder_hotkey: "Ctrl+Alt+V".into(),
        recorder_pause_hotkey: "Ctrl+Alt+Y".into(),
        recorder_mute_hotkey: "Ctrl+Alt+U".into(),
        recorder_camera_hotkey: "Ctrl+Alt+I".into(),
        recorder_draw_hotkey: "Ctrl+Alt+D".into(),
        local_api_enabled: true,
        local_api_port: 54321,
        clipboard_auto_copy_received_files: false,
        open_shared_files: true,
        copy_phone_screenshots: false,
        sync_wifi_only: true,
        sync_passwords: true,
        mirror_quality: "sharper".into(),
        flow_follow_clipboard: false,
        folder_sync_rules: Vec::new(),
        g7_island: true,
        g7_island_calls: true,
        g7_island_transfers: true,
        g7_island_media: true,
        g7_island_notifications: false,
        automation_rules: Vec::new(),
        stream_pc_audio_to_phone: true,
        share_pc_storage: true,
        forward_pc_notifications_to_phone: true,
        away_mode: true,
        network_interface: "wlan0".into(),
        walkthrough_completed: true,
        walkthrough_step: 4,
        star_prompt_done: true,
        star_prompt_updated: true,
        star_prompt_minutes: 3,
        obs_port: crate::obs::DEFAULT_PORT,
        obs_password: None,
        window_screen: Some("DP-1".into()),
        window_x: Some(180),
        window_y: Some(120),
        window_width: 1280,
        window_height: 820,
        window_maximized: true,
        agent_folders: "1\tg7linux\n0\tsite".into(),
    };
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()), settings);
}

#[test]
fn copying_codes_turned_off_after_the_update_stays_off() {
    let dir = tempfile::tempdir().unwrap();
    let off = Settings { auto_copy_otp: false, ..Settings::default() };
    off.save(dir.path()).unwrap();
    assert!(!Settings::load(dir.path()).auto_copy_otp);
}

#[test]
fn missing_fields_take_defaults_and_corrupt_files_are_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(FILE_NAME), r#"{ "theme": "dracula" }"#).unwrap();
    let loaded = Settings::load(dir.path());
    assert_eq!(loaded.theme, Theme::Dracula);
    assert_eq!(loaded.color_mode, ColorMode::Dark);
    assert!(loaded.copy_phone_screenshots);

    fs::write(dir.path().join(FILE_NAME), "{ not json").unwrap();
    assert_eq!(Settings::load(dir.path()), Settings::default());
    assert!(dir.path().join("desktop-settings.json.corrupt").exists());
}

#[test]
fn a_change_keeps_what_something_else_saved_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let page = Settings::default();
    page.save(dir.path()).unwrap();
    // Another part of the app saves one thing…
    Settings::update(dir.path(), |s| s.phone_mic_gain = 250).unwrap();
    // …and the page, which never heard of it, another.
    let changed = Settings { theme: Theme::Dracula, window_screen: Some("DP-1".into()), ..page.clone() };
    Settings::update(dir.path(), |s| s.take_changes(&page, &changed)).unwrap();
    let saved = Settings::read(dir.path()).unwrap();
    assert_eq!((saved.theme, saved.phone_mic_gain), (Theme::Dracula, 250));
    assert_eq!(saved.window_screen.as_deref(), Some("DP-1"));
    // One with no value any more goes from the file too.
    let back = Settings { window_screen: None, ..changed.clone() };
    Settings::update(dir.path(), |s| s.take_changes(&changed, &back)).unwrap();
    let saved = Settings::read(dir.path()).unwrap();
    assert_eq!((saved.window_screen, saved.phone_mic_gain), (None, 250));
}

#[test]
fn two_changes_at_once_both_stay() {
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                for _ in 0..5 {
                    Settings::update(dir.path(), |s| s.star_prompt_minutes += 1).unwrap();
                }
            });
        }
    });
    assert_eq!(Settings::read(dir.path()).unwrap().star_prompt_minutes, 20);
}

#[test]
fn settings_that_cant_be_read_are_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    // A folder by that name: there, and not readable as a file.
    fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
    assert!(Settings::read(dir.path()).is_err());
    assert!(Settings::update(dir.path(), |s| s.auto_copy_otp = false).is_err());
    assert!(dir.path().join(FILE_NAME).is_dir());
    assert_eq!(Settings::load(dir.path()), Settings::default(), "to look at, for now");
}

#[test]
fn loads_every_historical_settings_json_from_git_history() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Commit d16a106 (initial desktop app: theme, seed, colorMode, backdrop, closeToTray).
    // `backdrop` (a window material) and `seed` (Bloom's colors) are gone, and Bloom
    // and Graphite are G7's colors now: an old file still loads.
    let snap_d16a106 = r#"{
            "theme": "bloom",
            "seed": "honey",
            "colorMode": "dark",
            "backdrop": false,
            "closeToTray": false
        }"#;
    fs::write(dir.path().join(FILE_NAME), snap_d16a106).unwrap();
    let s = Settings::load(dir.path());
    assert_eq!(s.theme, Theme::Quiet);
    assert_eq!(s.color_mode, ColorMode::Dark);
    assert!(!s.close_to_tray);
    assert!(s.auto_clipboard);
    assert!(!s.local_api_enabled);
    assert_eq!(s.local_api_port, 53320);

    // 2. Commit 351fa06 (+ autoClipboard) & c1a04dd (+ sendToMenu) & 4659bd9 (+ startWithWindows)
    let snap_4659bd9 = r#"{
            "theme": "graphite",
            "seed": "wallpaper",
            "colorMode": "light",
            "backdrop": true,
            "closeToTray": true,
            "autoClipboard": false,
            "sendToMenu": false,
            "startWithWindows": true
        }"#;
    fs::write(dir.path().join(FILE_NAME), snap_4659bd9).unwrap();
    let s = Settings::load(dir.path());
    assert_eq!(s.theme, Theme::Quiet);
    assert_eq!(s.color_mode, ColorMode::Light);
    assert!(!s.auto_clipboard);
    assert!(!s.send_to_menu);
    assert_eq!(s.start_with_windows, Some(true));

    // 3. Commit 636da6f (+ autoUpdate) & 7a26adf (+ batteryAlerts) & f287fb8 (+ recordingsFolder, recordingsFormat)
    let snap_f287fb8 = r#"{
            "theme": "bloom",
            "seed": "sage",
            "colorMode": "system",
            "backdrop": true,
            "closeToTray": true,
            "autoClipboard": true,
            "sendToMenu": true,
            "autoUpdate": false,
            "batteryAlerts": false,
            "recordingsFolder": "C:\\Users\\Test\\Recordings",
            "recordingsFormat": "flac"
        }"#;
    fs::write(dir.path().join(FILE_NAME), snap_f287fb8).unwrap();
    let s = Settings::load(dir.path());
    assert!(!s.auto_update);
    assert!(!s.battery_alerts);
    assert_eq!(s.recordings_folder, Some(PathBuf::from(r"C:\Users\Test\Recordings")));
    assert_eq!(s.recordings_format, RecordingFormat::Flac);

    // 4. Commit 45b5681 (+ webcamPhone, webcamHeight, webcamMirror)
    let snap_45b5681 = r#"{
            "theme": "bloom",
            "seed": "wallpaper",
            "colorMode": "system",
            "backdrop": true,
            "closeToTray": true,
            "autoClipboard": true,
            "sendToMenu": true,
            "autoUpdate": true,
            "batteryAlerts": true,
            "recordingsFormat": "mp3",
            "webcamPhone": "abababababababababababababababababababababababababababababababab",
            "webcamHeight": 1080,
            "webcamMirror": true
        }"#;
    fs::write(dir.path().join(FILE_NAME), snap_45b5681).unwrap();
    let s = Settings::load(dir.path());
    assert_eq!(s.webcam_height, 1080);
    assert!(s.webcam_mirror);
    assert_eq!(s.recordings_format, RecordingFormat::Mp3);

    // 5. Commit e9176d5 (+ clipboardHistory, autoCopyOtp, pauseMediaOnCall, syncDnd) & 9520c59 (+ suggestClipboardActions)
    let snap_9520c59 = r#"{
            "theme": "bloom",
            "seed": "lavender",
            "colorMode": "dark",
            "backdrop": true,
            "closeToTray": true,
            "autoClipboard": true,
            "clipboardHistory": false,
            "suggestClipboardActions": false,
            "autoCopyOtp": true,
            "pauseMediaOnCall": false,
            "syncDnd": true,
            "sendToMenu": true,
            "autoUpdate": true,
            "batteryAlerts": true,
            "recordingsFormat": "wav",
            "webcamHeight": 720,
            "webcamMirror": false
        }"#;
    fs::write(dir.path().join(FILE_NAME), snap_9520c59).unwrap();
    let s = Settings::load(dir.path());
    assert!(!s.clipboard_history);
    assert!(!s.suggest_clipboard_actions);
    assert!(s.auto_copy_otp);
    assert!(!s.pause_media_on_call);
    assert!(s.sync_dnd);

    // 6. Commit 9e2154b (+ timelineRetentionDays) & 70da2e8 (+ continuity/palette hotkeys) & ebe0012 (+ shelfHotkey)
    let snap_ebe0012 = r#"{
            "theme": "graphite",
            "seed": "phone",
            "colorMode": "dark",
            "backdrop": false,
            "closeToTray": true,
            "autoClipboard": true,
            "clipboardHistory": true,
            "suggestClipboardActions": true,
            "autoCopyOtp": false,
            "pauseMediaOnCall": true,
            "syncDnd": false,
            "sendToMenu": true,
            "autoUpdate": true,
            "batteryAlerts": true,
            "recordingsFormat": "m4a",
            "webcamHeight": 1080,
            "webcamMirror": false,
            "timelineRetentionDays": 365,
            "continuityPhotoHotkey": "Ctrl+Shift+C",
            "continuityScanHotkey": "Ctrl+Shift+D",
            "commandPaletteHotkey": "Ctrl+Alt+Space",
            "shelfHotkey": "Ctrl+Alt+S"
        }"#;
    fs::write(dir.path().join(FILE_NAME), snap_ebe0012).unwrap();
    let s = Settings::load(dir.path());
    assert_eq!(s.theme, Theme::Quiet);
    assert!(s.auto_copy_otp, "codes are copied after an update, whatever the old default saved");
    assert_eq!(s.timeline_retention_days, 365);
    assert_eq!(s.continuity_photo_hotkey, "Ctrl+Shift+C");
    assert_eq!(s.continuity_scan_hotkey, "Ctrl+Shift+D");
    assert_eq!(s.command_palette_hotkey, "Ctrl+Alt+Space");
    assert_eq!(s.shelf_hotkey, "Ctrl+Alt+S");
    assert!(!s.local_api_enabled);
    assert_eq!(s.local_api_port, 53320);

    // 7. Legacy snake_case & unknown extra fields from early prototypes (f3bf03d, 7f276f2, 8d46bb6, f26b368, 0f5b58a, ef738f1, fa9ddca)
    let legacy_snake = r#"{
            "theme": "graphite",
            "accent": "ocean",
            "download_dir": "C:\\Downloads",
            "start_with_windows": true,
            "start_minimized": false,
            "close_to_tray": false,
            "clipboard_sync": false,
            "clipboard_images": true,
            "notifications": true,
            "quiet_hours_enabled": false,
            "blocked_apps": ["com.example.spam"],
            "smart_otp": true,
            "smart_otp_auto_copy": true,
            "auto_pause_media": false,
            "auto_mute_on_call": false,
            "webcam_resolution": "1080p",
            "webcam_fps": 30,
            "away_mode": true,
            "relay_url": null,
            "localsend": false,
            "shelf_enabled": true,
            "handoff_links": true,
            "universal_input_edge": "right",
            "onboarding_completed": true,
            "dismissed_banners": [],
            "collapsed_notif_apps": []
        }"#;
    fs::write(dir.path().join(FILE_NAME), legacy_snake).unwrap();
    let s = Settings::load(dir.path());
    assert_eq!(s.theme, Theme::Quiet);
    assert_eq!(s.start_with_windows, Some(true));
    assert!(!s.close_to_tray);
    assert!(!s.auto_clipboard);
    assert!(s.auto_copy_otp);
    assert!(!s.pause_media_on_call);

    // 8. Empty `{}` object and unknown legacy enum values (`"theme": "sepia"`, `"accent": "ultraviolet"`)
    fs::write(dir.path().join(FILE_NAME), "{}").unwrap();
    assert_eq!(Settings::load(dir.path()), Settings::default());

    // Settings this app no longer has (the Home "What's new" card) are ignored.
    let unknown_enums = r#"{
            "whatsNewDismissed": false,
            "theme": "sepia",
            "accent": "ultraviolet",
            "colorMode": "solarized",
            "recordingsFormat": "ogg"
        }"#;
    fs::write(dir.path().join(FILE_NAME), unknown_enums).unwrap();
    let s = Settings::load(dir.path());
    assert_eq!(s.theme, Theme::Quiet);
    assert_eq!(s.color_mode, ColorMode::System);
    assert_eq!(s.recordings_format, RecordingFormat::M4a);
}

#[test]
fn walkthrough_first_run_resume_skip_and_upgrade_with_paired_device() {
    let dir = tempfile::tempdir().unwrap();

    // 1. First run: no paired devices, walkthrough_completed == false, step == 0.
    let mut first_run = Settings::load(dir.path());
    assert!(!first_run.walkthrough_completed);
    assert_eq!(first_run.walkthrough_step, 0);
    assert!(!first_run.reconcile_walkthrough_for_paired_devices(0));
    assert!(!first_run.walkthrough_completed);
    assert_eq!(first_run.walkthrough_step, 0);

    // 2. Resume: user reaches step 3 (pair step) and pairs a phone mid-walkthrough, then restarts.
    first_run.walkthrough_step = 3;
    first_run.save(dir.path()).unwrap();
    let mut resumed = Settings::load(dir.path());
    assert!(!resumed.walkthrough_completed);
    assert_eq!(resumed.walkthrough_step, 3);
    assert!(
        !resumed.reconcile_walkthrough_for_paired_devices(1),
        "mid-walkthrough user with step > 0 must resume at step 3 even after pairing"
    );
    assert!(!resumed.walkthrough_completed);
    assert_eq!(resumed.walkthrough_step, 3);

    // Out-of-bounds step in JSON is clamped to 6.
    fs::write(dir.path().join(FILE_NAME), r#"{ "walkthroughStep": 42 }"#).unwrap();
    let clamped = Settings::load(dir.path());
    assert_eq!(clamped.walkthrough_step, 6);

    // 3. Skip: user skips the walkthrough, stays completed across restarts.
    let skipped = Settings { walkthrough_completed: true, walkthrough_step: 2, ..Default::default() };
    skipped.save(dir.path()).unwrap();
    let mut reloaded_skipped = Settings::load(dir.path());
    assert!(reloaded_skipped.walkthrough_completed);
    assert!(!reloaded_skipped.reconcile_walkthrough_for_paired_devices(0));
    assert!(reloaded_skipped.walkthrough_completed);

    // 4. Upgrade with existing paired device: legacy settings JSON has no walkthrough fields,
    // so walkthrough_completed == false and walkthrough_step == 0, while paired_count > 0.
    fs::write(dir.path().join(FILE_NAME), r#"{ "theme": "bloom" }"#).unwrap();
    let mut upgraded = Settings::load(dir.path());
    assert!(!upgraded.walkthrough_completed);
    assert_eq!(upgraded.walkthrough_step, 0);
    assert!(upgraded.reconcile_walkthrough_for_paired_devices(2));
    assert!(upgraded.walkthrough_completed);
}

#[test]
fn an_adb_phone_is_kept_while_there_is_something_to_know() {
    let asked = AdbPhone { known: false, asked: true };
    assert!(set_adb_phone("synthetic-adb-phone", asked));
    assert!(!set_adb_phone("synthetic-adb-phone", asked), "nothing new, nothing to save");
    assert_eq!(adb_phone("synthetic-adb-phone"), asked);
    assert!(set_adb_phone("synthetic-adb-phone", AdbPhone::default()));
    assert!(!adb_phones().contains_key("synthetic-adb-phone"));
}

#[test]
fn keep_screen_off_adds_and_removes_a_phone_once() {
    let on = with_keep_screen_off(vec!["a".into()], "b", true);
    assert_eq!(on, ["a", "b"]);
    assert_eq!(with_keep_screen_off(on.clone(), "b", true), ["a", "b"]);
    assert_eq!(with_keep_screen_off(on, "a", false), ["b"]);
}

#[test]
fn only_offered_app_sizes_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    for (saved, loaded) in [(125, 125), (150, 150), (333, 100), (0, 100)] {
        fs::write(dir.path().join(FILE_NAME), format!(r#"{{ "uiScale": {saved} }}"#)).unwrap();
        assert_eq!(Settings::load(dir.path()).ui_scale, loaded);
    }
    fs::write(dir.path().join(FILE_NAME), "{}").unwrap();
    assert_eq!(Settings::load(dir.path()).ui_scale, 100);
}

#[test]
fn window_geometry_sanitization_and_persistence() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Out-of-bounds dimensions are clamped to [MIN_WINDOW_*, MAX_WINDOW_*],
    //    and screen identifiers are trimmed.
    fs::write(
        dir.path().join(FILE_NAME),
        r#"{ "windowScreen": "  HDMI-A-1  ", "windowWidth": 100, "windowHeight": 80, "windowX": 40, "windowY": 50, "windowMaximized": true }"#,
    )
    .unwrap();
    let clamped_small = Settings::load(dir.path());
    assert_eq!(clamped_small.window_screen.as_deref(), Some("HDMI-A-1"));
    assert_eq!(clamped_small.window_width, MIN_WINDOW_WIDTH);
    assert_eq!(clamped_small.window_height, MIN_WINDOW_HEIGHT);
    assert_eq!(clamped_small.window_x, Some(40));
    assert_eq!(clamped_small.window_y, Some(50));
    assert!(clamped_small.window_maximized);

    // 2. Tokens.qml minimum size (880x600) and viewport-shrunk sizes (e.g. 720x500) are preserved intact.
    fs::write(
        dir.path().join(FILE_NAME),
        r#"{ "windowScreen": "eDP-1", "windowWidth": 880, "windowHeight": 600, "windowX": 0, "windowY": 0 }"#,
    )
    .unwrap();
    let tokens_min = Settings::load(dir.path());
    assert_eq!(tokens_min.window_screen.as_deref(), Some("eDP-1"));
    assert_eq!(tokens_min.window_width, 880);
    assert_eq!(tokens_min.window_height, 600);

    fs::write(
        dir.path().join(FILE_NAME),
        r#"{ "window_screen": "   ", "window_width": 99999, "window_height": 99999 }"#,
    )
    .unwrap();
    let clamped_large = Settings::load(dir.path());
    assert_eq!(clamped_large.window_screen, None);
    assert_eq!(clamped_large.window_width, MAX_WINDOW_WIDTH);
    assert_eq!(clamped_large.window_height, MAX_WINDOW_HEIGHT);

    // 3. Partial coordinates (only X or only Y) are cleared so both are None.
    let partial = Settings {
        window_screen: Some("DP-2".into()),
        window_x: Some(120),
        window_y: None,
        ..Default::default()
    }
    .sanitized();
    assert_eq!(partial.window_screen.as_deref(), Some("DP-2"));
    assert_eq!(partial.window_x, None);
    assert_eq!(partial.window_y, None);
}

#[test]
fn the_agents_folder_choices_keep_and_an_oversized_store_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Settings::load(dir.path()).agent_folders, "", "none chosen yet");
    let largest = format!("1\t{}\n", "\u{4e2d}".repeat(64)).repeat(64);
    assert!(largest.len() <= MAX_AGENT_FOLDERS_BYTES, "64 folders of 64 characters fit");
    Settings { agent_folders: largest.clone(), ..Default::default() }.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).agent_folders, largest);
    let oversized = "0\tx\n".repeat(MAX_AGENT_FOLDERS_BYTES);
    Settings { agent_folders: oversized, ..Default::default() }.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).agent_folders, "", "a hand-edited file can't grow the list");
}
