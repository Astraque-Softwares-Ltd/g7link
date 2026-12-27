// SPDX-License-Identifier: GPL-3.0-or-later
//! `Preferences` as it starts: every property from the settings, and what is
//! saved when one changes.

use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use super::{WRITTEN, Written, next_save, qobject, write_changes};
use crate::{
    core_host,
    settings::{ColorMode, RecordingFormat, Settings},
};

impl cxx_qt::Initialize for qobject::Preferences {
    fn initialize(mut self: Pin<&mut Self>) {
        let settings = Settings::load(&core_host::host().data_dir);
        settings.apply_runtime();
        self.as_mut().set_theme(QString::from(settings.theme.as_str()));
        self.as_mut().set_color_mode(QString::from(match settings.color_mode {
            ColorMode::System => "system",
            ColorMode::Light => "light",
            ColorMode::Dark => "dark",
        }));
        let close_to_tray = settings.close_to_tray;
        self.as_mut().set_close_to_tray(close_to_tray);
        self.as_mut().set_auto_clipboard(settings.auto_clipboard);
        crate::clipboard::set_auto_send(settings.auto_clipboard);
        self.as_mut().set_clipboard_history(settings.clipboard_history);
        crate::clipboard::set_history_enabled(settings.clipboard_history);
        self.as_mut().set_suggest_clipboard_actions(settings.suggest_clipboard_actions);
        crate::clipboard::set_suggest_actions(settings.suggest_clipboard_actions);
        self.as_mut().set_auto_copy_otp(settings.auto_copy_otp);
        crate::notifications::set_auto_copy_otp(settings.auto_copy_otp);
        self.as_mut().set_pause_media_on_call(settings.pause_media_on_call);
        self.as_mut().set_auto_call_audio(settings.auto_call_audio);
        self.as_mut().set_read_browser_text(settings.read_browser_text);
        self.as_mut().set_mute_while_watched(settings.mute_while_watched);
        self.as_mut().set_language(QString::from(&settings.language));
        crate::pc_mirror::set_mute_while_watched(settings.mute_while_watched);
        crate::calls::set_pause_media_on_call(settings.pause_media_on_call);
        self.as_mut().set_sync_dnd(settings.sync_dnd);
        crate::notifications::set_sync_dnd(settings.sync_dnd);
        self.as_mut().set_enter_sends(settings.enter_sends);
        self.as_mut().set_quiet_when_locked(settings.quiet_when_locked);
        crate::notifications::set_quiet_when_locked(settings.quiet_when_locked);
        self.as_mut().set_hold_when_locked(settings.hold_when_locked);
        crate::notifications::set_hold_when_locked(settings.hold_when_locked);
        self.as_mut().set_send_to_menu(settings.send_to_menu);
        self.as_mut().set_auto_update(settings.auto_update);
        // Shown as the channel in use, whether picked or the build's own.
        let channel =
            crate::version::Channel::parse(&settings.update_channel).unwrap_or_else(crate::updater::channel);
        self.as_mut().set_update_channel(QString::from(channel.as_str()));
        self.as_mut().set_battery_alerts(settings.battery_alerts);
        self.as_mut().set_battery_full_threshold(i32::from(settings.battery_full_threshold));
        self.as_mut().set_ui_scale(i32::from(settings.ui_scale));
        let start_effective = crate::startup::effective(settings.start_with_windows);
        self.as_mut().set_start_with_windows(start_effective);
        self.as_mut().set_start_at_login(start_effective);
        self.as_mut().rust_mut().start_choice = settings.start_with_windows;
        let effective_folder = crate::recordings::effective_folder(settings.recordings_folder.as_deref());
        self.as_mut().set_recordings_folder(QString::from(&effective_folder.to_string_lossy().into_owned()));
        self.as_mut().set_recordings_folder_is_default(settings.recordings_folder.is_none());
        self.as_mut().rust_mut().custom_recordings_folder = settings.recordings_folder.clone();
        self.as_mut().set_recordings_format(QString::from(settings.recordings_format.as_str()));
        self.as_mut()
            .set_timeline_retention_days(i32::try_from(settings.timeline_retention_days).unwrap_or(i32::MAX));
        self.as_mut().set_continuity_photo_hotkey(QString::from(&settings.continuity_photo_hotkey));
        self.as_mut().set_continuity_scan_hotkey(QString::from(&settings.continuity_scan_hotkey));
        self.as_mut().set_command_palette_hotkey(QString::from(&settings.command_palette_hotkey));
        self.as_mut().set_shelf_hotkey(QString::from(&settings.shelf_hotkey));
        self.as_mut().set_recorder_hotkey(QString::from(&settings.recorder_hotkey));
        self.as_mut().set_recorder_pause_hotkey(QString::from(&settings.recorder_pause_hotkey));
        self.as_mut().set_recorder_mute_hotkey(QString::from(&settings.recorder_mute_hotkey));
        self.as_mut().set_recorder_camera_hotkey(QString::from(&settings.recorder_camera_hotkey));
        self.as_mut().set_recorder_draw_hotkey(QString::from(&settings.recorder_draw_hotkey));
        self.as_mut().set_local_api_enabled(settings.local_api_enabled);
        self.as_mut().set_local_api_port(i32::from(settings.local_api_port));
        let token_path = crate::local_api::token_file_path();
        self.as_mut().set_local_api_token_path(QString::from(&token_path.to_string_lossy().into_owned()));
        self.as_mut().set_clipboard_auto_copy_received_files(settings.clipboard_auto_copy_received_files);
        self.as_mut().set_open_shared_files(settings.open_shared_files);
        self.as_mut().set_copy_phone_screenshots(settings.copy_phone_screenshots);
        self.as_mut().set_sync_wifi_only(settings.sync_wifi_only);
        self.as_mut().set_sync_passwords(settings.sync_passwords);
        self.as_mut().set_mirror_quality(QString::from(crate::settings::mirror_quality().name()));
        self.as_mut().set_flow_follow_clipboard(settings.flow_follow_clipboard);
        self.as_mut().set_g7_island(settings.g7_island);
        self.as_mut().set_g7_island_calls(settings.g7_island_calls);
        self.as_mut().set_g7_island_transfers(settings.g7_island_transfers);
        self.as_mut().set_g7_island_media(settings.g7_island_media);
        self.as_mut().set_g7_island_notifications(settings.g7_island_notifications);
        self.as_mut().set_stream_pc_audio_to_phone(settings.stream_pc_audio_to_phone);
        self.as_mut().set_share_pc_storage(settings.share_pc_storage);
        self.as_mut().set_forward_pc_notifications_to_phone(settings.forward_pc_notifications_to_phone);
        self.as_mut().set_away_mode(settings.away_mode);
        self.as_mut().set_network_interface(QString::from(&settings.network_interface));
        self.as_mut().set_walkthrough_completed(settings.walkthrough_completed);
        self.as_mut().set_walkthrough_step(i32::from(settings.walkthrough_step.min(6)));
        self.as_mut().set_star_prompt_done(settings.star_prompt_done);
        self.as_mut().set_star_prompt_updated(settings.star_prompt_updated);
        self.as_mut().set_star_prompt_minutes(settings.star_prompt_minutes.min(i32::MAX as u32) as i32);
        self.as_mut().set_agent_folders(QString::from(&settings.agent_folders));
        let folder_rules_json =
            serde_json::to_string(&settings.folder_sync_rules).unwrap_or_else(|_| "[]".into());
        self.as_mut().set_folder_sync_rules_json(QString::from(&folder_rules_json));
        let automation_rules_json =
            serde_json::to_string(&settings.automation_rules).unwrap_or_else(|_| "[]".into());
        self.as_mut().set_automation_rules_json(QString::from(&automation_rules_json));
        self.as_mut().set_window_screen(QString::from(settings.window_screen.as_deref().unwrap_or("")));
        self.as_mut().set_has_window_position(settings.window_x.is_some() && settings.window_y.is_some());
        self.as_mut().set_window_x(settings.window_x.unwrap_or(0));
        self.as_mut().set_window_y(settings.window_y.unwrap_or(0));
        self.as_mut().set_window_width(settings.window_width as i32);
        self.as_mut().set_window_height(settings.window_height as i32);
        self.as_mut().set_window_maximized(settings.window_maximized);
        crate::sys::tray::update_hotkeys(settings.hotkeys());
        crate::recordings::init(&settings);

        // What the page shows of the file: later, only what changes is written.
        *WRITTEN.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Written { seq: 0, settings: self.current_settings() });

        // Save after any change (connected after loading, so loading doesn't
        // rewrite the file).
        self.as_mut().on_theme_changed(|p| p.save()).release();
        self.as_mut().on_color_mode_changed(|p| p.save()).release();
        self.as_mut()
            .on_close_to_tray_changed(|p| {
                p.save();
            })
            .release();
        self.as_mut()
            .on_auto_clipboard_changed(|p| {
                crate::clipboard::set_auto_send(p.auto_clipboard);
                p.save();
            })
            .release();
        self.as_mut()
            .on_clipboard_history_changed(|p| {
                crate::clipboard::set_history_enabled(p.clipboard_history);
                p.save();
            })
            .release();
        self.as_mut()
            .on_suggest_clipboard_actions_changed(|p| {
                crate::clipboard::set_suggest_actions(p.suggest_clipboard_actions);
                p.save();
            })
            .release();
        self.as_mut()
            .on_auto_copy_otp_changed(|p| {
                crate::notifications::set_auto_copy_otp(p.auto_copy_otp);
                p.save();
            })
            .release();
        self.as_mut()
            .on_language_changed(|p| {
                crate::i18n::install(&String::from(&p.language));
                p.save();
            })
            .release();
        self.as_mut()
            .on_mute_while_watched_changed(|p| {
                crate::pc_mirror::set_mute_while_watched(p.mute_while_watched);
                p.save();
            })
            .release();
        self.as_mut()
            .on_pause_media_on_call_changed(|p| {
                crate::calls::set_pause_media_on_call(p.pause_media_on_call);
                p.save();
            })
            .release();
        self.as_mut()
            .on_auto_call_audio_changed(|p| {
                crate::calls::set_auto_call_audio(p.auto_call_audio);
                p.save();
            })
            .release();
        self.as_mut()
            .on_read_browser_text_changed(|p| {
                crate::sys::text_focus::set_wake_chromium(p.read_browser_text);
                p.save();
            })
            .release();
        self.as_mut()
            .on_hold_when_locked_changed(|p| {
                crate::notifications::set_hold_when_locked(p.hold_when_locked);
                p.save();
            })
            .release();
        self.as_mut()
            .on_quiet_when_locked_changed(|p| {
                crate::notifications::set_quiet_when_locked(p.quiet_when_locked);
                p.save();
            })
            .release();
        self.as_mut().on_enter_sends_changed(|p| p.save()).release();
        self.as_mut()
            .on_sync_dnd_changed(|p| {
                crate::notifications::set_sync_dnd(p.sync_dnd);
                p.save();
            })
            .release();
        self.as_mut()
            .on_send_to_menu_changed(|p| {
                crate::send_to::set_enabled(p.send_to_menu);
                p.save();
            })
            .release();
        self.as_mut()
            .on_auto_update_changed(|p| {
                crate::updater::set_auto(p.auto_update);
                p.save();
            })
            .release();
        self.as_mut()
            .on_update_channel_changed(|p| {
                if let Some(channel) = crate::version::Channel::parse(&String::from(&p.update_channel)) {
                    crate::updater::set_channel(channel);
                    p.save();
                }
            })
            .release();
        self.as_mut()
            .on_battery_alerts_changed(|p| {
                crate::battery::set_enabled(p.battery_alerts);
                p.save();
            })
            .release();
        self.as_mut()
            .on_battery_full_threshold_changed(|p| {
                let val = p.battery_full_threshold.clamp(50, 100) as u8;
                crate::settings::set_battery_full_threshold(val);
                p.save();
            })
            .release();
        self.as_mut().on_ui_scale_changed(|p| p.save()).release();
        self.as_mut()
            .on_start_with_windows_changed(|mut p| {
                let on = p.start_with_windows;
                if *p.start_at_login() != on {
                    p.as_mut().set_start_at_login(on);
                }
                p.as_mut().rust_mut().start_choice = Some(on);
                crate::startup::apply(on);
                p.save();
            })
            .release();
        self.as_mut()
            .on_start_at_login_changed(|mut p| {
                let on = p.start_at_login;
                if *p.start_with_windows() != on {
                    p.as_mut().set_start_with_windows(on);
                }
            })
            .release();
        self.as_mut()
            .on_recordings_format_changed(|p| {
                let fmt = RecordingFormat::from_str_lossy(&String::from(&p.recordings_format));
                crate::recordings::set_format(fmt);
                p.save();
            })
            .release();
        self.as_mut()
            .on_timeline_retention_days_changed(|p| {
                let days = p.timeline_retention_days.max(0) as u32;
                if let Some(node) = core_host::node() {
                    let _ = node.set_timeline_retention(g7link_core::TimelineRetention {
                        max_days: days,
                        max_entries: g7link_core::DEFAULT_TIMELINE_MAX_ENTRIES,
                    });
                }
                p.save();
            })
            .release();
        self.as_mut()
            .on_continuity_photo_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_continuity_scan_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_command_palette_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_shelf_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_recorder_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_recorder_pause_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_recorder_mute_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_recorder_draw_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_recorder_camera_hotkey_changed(|p| {
                crate::sys::tray::update_hotkeys(p.current_settings().hotkeys());
                p.save();
            })
            .release();
        self.as_mut()
            .on_local_api_enabled_changed(|mut p| {
                let token_path = crate::local_api::token_file_path();
                p.as_mut()
                    .set_local_api_token_path(QString::from(&token_path.to_string_lossy().into_owned()));
                if write_changes(next_save(), &p.current_settings()) {
                    crate::local_api::sync_from_settings();
                }
            })
            .release();
        self.as_mut()
            .on_local_api_port_changed(|mut p| {
                let token_path = crate::local_api::token_file_path();
                p.as_mut()
                    .set_local_api_token_path(QString::from(&token_path.to_string_lossy().into_owned()));
                if write_changes(next_save(), &p.current_settings()) {
                    crate::local_api::sync_from_settings();
                }
            })
            .release();
        self.as_mut()
            .on_clipboard_auto_copy_received_files_changed(|p| {
                crate::settings::set_clipboard_auto_copy_received_files(p.clipboard_auto_copy_received_files);
                p.save();
            })
            .release();
        self.as_mut()
            .on_open_shared_files_changed(|p| {
                crate::settings::set_open_shared_files(p.open_shared_files);
                p.save();
            })
            .release();
        self.as_mut()
            .on_copy_phone_screenshots_changed(|p| {
                crate::settings::set_copy_phone_screenshots(p.copy_phone_screenshots);
                p.save();
            })
            .release();
        self.as_mut()
            .on_mirror_quality_changed(|p| {
                crate::settings::set_mirror_quality(&String::from(p.mirror_quality()));
                p.save();
            })
            .release();
        self.as_mut()
            .on_sync_passwords_changed(|p| {
                crate::settings::set_sync_passwords(p.sync_passwords);
                p.save();
            })
            .release();
        self.as_mut()
            .on_sync_wifi_only_changed(|p| {
                crate::settings::set_sync_wifi_only(p.sync_wifi_only);
                p.save();
                crate::photo_backup::look_again();
            })
            .release();
        self.as_mut()
            .on_flow_follow_clipboard_changed(|p| {
                crate::settings::set_flow_follow_clipboard(p.flow_follow_clipboard);
                p.save();
            })
            .release();
        self.as_mut().on_g7_island_changed(|p| p.save()).release();
        self.as_mut().on_g7_island_calls_changed(|p| p.save()).release();
        self.as_mut().on_g7_island_transfers_changed(|p| p.save()).release();
        self.as_mut().on_g7_island_media_changed(|p| p.save()).release();
        self.as_mut().on_g7_island_notifications_changed(|p| p.save()).release();
        self.as_mut()
            .on_stream_pc_audio_to_phone_changed(|p| {
                // Already so: this only follows what was started or stopped for now.
                if p.stream_pc_audio_to_phone != crate::pc_audio_stream::is_enabled() {
                    crate::settings::set_stream_pc_audio_to_phone(p.stream_pc_audio_to_phone);
                    p.save();
                }
            })
            .release();
        self.as_mut()
            .on_share_pc_storage_changed(|p| {
                crate::settings::set_share_pc_storage(p.share_pc_storage);
                p.save();
            })
            .release();
        self.as_mut()
            .on_forward_pc_notifications_to_phone_changed(|p| {
                crate::settings::set_forward_pc_notifications_to_phone(p.forward_pc_notifications_to_phone);
                p.save();
            })
            .release();
        self.as_mut()
            .on_away_mode_changed(|p| {
                crate::settings::set_away_mode(p.away_mode);
                p.save();
            })
            .release();
        self.as_mut().on_network_interface_changed(|p| p.save()).release();
        self.as_mut().on_walkthrough_completed_changed(|p| p.save()).release();
        self.as_mut()
            .on_walkthrough_step_changed(|mut p| {
                let clamped = p.walkthrough_step.clamp(0, 6);
                if p.walkthrough_step != clamped {
                    p.as_mut().set_walkthrough_step(clamped);
                    return;
                }
                p.save();
            })
            .release();
        self.as_mut().on_star_prompt_done_changed(|p| p.save()).release();
        self.as_mut().on_star_prompt_minutes_changed(|p| p.save()).release();
        self.as_mut().on_agent_folders_changed(|p| p.save()).release();

        super::super::subscribe(self.qt_thread(), crate::state::Changes::PREFS, Self::refresh_runtime_flags);
        self.as_mut().rust_mut().shortcuts_note = QString::from(crate::sys::tray::shortcuts_note());
    }
}
