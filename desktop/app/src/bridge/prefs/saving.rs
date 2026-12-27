// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving: the settings as the page shows them, written in the background,
//! the newest last.

use std::{
    pin::Pin,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use cxx_qt::CxxQtType;

use super::qobject;
use crate::{
    core_host,
    settings::{ColorMode, RecordingFormat, Settings, Theme},
};

impl qobject::Preferences {
    pub(super) fn current_settings(&self) -> Settings {
        let p = self.rust();
        let (win_screen, win_x, win_y, win_w, win_h, win_max) = crate::settings::window_geometry();
        Settings {
            theme: Theme::from_str_lossy(&String::from(&p.theme)),
            color_mode: match String::from(&p.color_mode).as_str() {
                "light" => ColorMode::Light,
                "dark" => ColorMode::Dark,
                _ => ColorMode::System,
            },
            close_to_tray: p.close_to_tray,
            auto_clipboard: p.auto_clipboard,
            clipboard_history: p.clipboard_history,
            suggest_clipboard_actions: p.suggest_clipboard_actions,
            auto_copy_otp: p.auto_copy_otp,
            pause_media_on_call: p.pause_media_on_call,
            auto_call_audio: p.auto_call_audio,
            read_browser_text: p.read_browser_text,
            mute_while_watched: p.mute_while_watched,
            language: String::from(&p.language),
            sync_dnd: p.sync_dnd,
            enter_sends: p.enter_sends,
            quiet_when_locked: p.quiet_when_locked,
            hold_when_locked: p.hold_when_locked,
            send_to_menu: p.send_to_menu,
            auto_update: p.auto_update,
            update_channel: String::from(&p.update_channel),
            battery_alerts: p.battery_alerts,
            battery_full_threshold: p.battery_full_threshold.clamp(50, 100) as u8,
            ui_scale: u16::try_from(p.ui_scale).unwrap_or(100),
            keep_screen_off: crate::settings::keep_screen_off_phones(),
            adb_phones: crate::settings::adb_phones(),
            device_nicknames: crate::settings::device_nicknames(),
            pages_seen: crate::settings::pages_seen(),
            start_with_windows: p.start_choice,
            recordings_folder: p.custom_recordings_folder.clone(),
            recordings_format: RecordingFormat::from_str_lossy(&String::from(&p.recordings_format)),
            webcam_phone: crate::webcam::selected_phone().map(|d| d.to_string()),
            webcam_height: crate::webcam::height(),
            webcam_mirror: crate::webcam::mirror(),
            webcam_camera: crate::webcam::camera().to_owned(),
            phone_mic_output: crate::phone_mic::chosen_output(),
            phone_mic_gain: crate::phone_mic::gain(),
            timeline_retention_days: p.timeline_retention_days.max(0) as u32,
            continuity_photo_hotkey: String::from(&p.continuity_photo_hotkey),
            continuity_scan_hotkey: String::from(&p.continuity_scan_hotkey),
            command_palette_hotkey: String::from(&p.command_palette_hotkey),
            shelf_hotkey: String::from(&p.shelf_hotkey),
            recorder_hotkey: String::from(&p.recorder_hotkey),
            recorder_pause_hotkey: String::from(&p.recorder_pause_hotkey),
            recorder_mute_hotkey: String::from(&p.recorder_mute_hotkey),
            recorder_camera_hotkey: String::from(&p.recorder_camera_hotkey),
            recorder_draw_hotkey: String::from(&p.recorder_draw_hotkey),
            local_api_enabled: p.local_api_enabled,
            local_api_port: u16::try_from(p.local_api_port)
                .ok()
                .filter(|&port| port > 0)
                .unwrap_or(crate::settings::DEFAULT_LOCAL_API_PORT),
            clipboard_auto_copy_received_files: p.clipboard_auto_copy_received_files,
            open_shared_files: p.open_shared_files,
            copy_phone_screenshots: p.copy_phone_screenshots,
            sync_wifi_only: p.sync_wifi_only,
            sync_passwords: p.sync_passwords,
            mirror_quality: String::from(&p.mirror_quality),
            flow_follow_clipboard: p.flow_follow_clipboard,
            folder_sync_rules: crate::settings::folder_sync_rules(),
            g7_island: p.g7_island,
            g7_island_calls: p.g7_island_calls,
            g7_island_transfers: p.g7_island_transfers,
            g7_island_media: p.g7_island_media,
            g7_island_notifications: p.g7_island_notifications,
            automation_rules: crate::settings::automation_rules(),
            stream_pc_audio_to_phone: crate::settings::stream_pc_audio_to_phone(),
            share_pc_storage: p.share_pc_storage,
            forward_pc_notifications_to_phone: p.forward_pc_notifications_to_phone,
            away_mode: p.away_mode,
            network_interface: p.network_interface.to_string(),
            walkthrough_completed: p.walkthrough_completed,
            walkthrough_step: p.walkthrough_step.clamp(0, 6) as u8,
            star_prompt_done: p.star_prompt_done,
            star_prompt_updated: p.star_prompt_updated,
            star_prompt_minutes: p.star_prompt_minutes.max(0) as u32,
            obs_port: crate::settings::obs_settings().0,
            obs_password: crate::settings::obs_settings().1,
            window_screen: win_screen,
            window_x: win_x,
            window_y: win_y,
            window_width: win_w,
            window_height: win_h,
            window_maximized: win_max,
            agent_folders: String::from(&p.agent_folders),
        }
    }

    pub(super) fn save(self: Pin<&mut Self>) {
        save_in_background(self.current_settings());
    }
}

/// The page's settings as they last went to the file, and which save that was.
pub(super) struct Written {
    pub(super) seq: u64,
    pub(super) settings: Settings,
}

pub(super) static WRITTEN: Mutex<Option<Written>> = Mutex::new(None);

pub(super) fn next_save() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::SeqCst) + 1
}

/// Writes what changed on the page since it last did, and leaves what other
/// parts of the app saved meanwhile. Whether it's in the file now: a failed
/// write goes in with the next one.
pub(super) fn write_changes(seq: u64, settings: &Settings) -> bool {
    let dir = &core_host::host().data_dir;
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let last = written.get_or_insert_with(|| Written { seq: 0, settings: Settings::load(dir) });
    if last.seq > seq {
        return false; // A newer save already ran, with this one's changes.
    }
    match Settings::update(dir, |saved| saved.take_changes(&last.settings, settings)) {
        Ok(_) => {
            *last = Written { seq, settings: settings.clone() };
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "can't save preferences");
            false
        }
    }
}

/// Saves off the UI thread (the write is flushed to disk, which can take a
/// moment), newest settings last even when changes come in quick succession.
fn save_in_background(settings: Settings) {
    let seq = next_save();
    let save = move |settings: Settings| {
        if write_changes(seq, &settings) {
            crate::local_api::sync_from_settings();
        }
    };
    let fallback = settings.clone();
    if let Err(e) = std::thread::Builder::new().name("save-preferences".into()).spawn(move || save(settings))
    {
        // Better a moment on the UI thread than a change that's lost.
        tracing::warn!(error = %e, "can't save preferences in the background");
        save(fallback);
    }
}
