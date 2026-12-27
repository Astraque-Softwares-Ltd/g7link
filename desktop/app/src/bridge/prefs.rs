// SPDX-License-Identifier: GPL-3.0-or-later
//! `Preferences` and `DeckController`: the app's look, behavior and PC-owned Deck.

#![allow(clippy::too_many_arguments)]

use std::{path::PathBuf, pin::Pin};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;

use crate::{
    core_host,
    i18n::tr,
    settings::{ColorMode, Settings},
};

mod initialize;
mod rules;
mod saving;

pub use super::deck::DeckControllerRust;
use rules::folder_from_url;
#[cfg(test)]
use rules::new_rule_id;
use saving::{WRITTEN, Written, next_save, write_changes};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// The colors: "quiet" (G7's own), "g7linux" (G7 Linux's) or a
        /// palette from Palettes.qml, e.g. "nord".
        #[qproperty(QString, theme)]
        /// "system", "light" or "dark".
        #[qproperty(QString, color_mode)]
        #[qproperty(bool, close_to_tray)]
        /// Send what's copied on this PC to connected phones.
        #[qproperty(bool, auto_clipboard)]
        /// Keep the last 50 synced clips in encrypted local history.
        #[qproperty(bool, clipboard_history)]
        /// Suggest context chips (Open, Open in Maps, Call, Track, Email) for copied text.
        #[qproperty(bool, suggest_clipboard_actions)]
        /// Copy one-time codes from phone notifications and SMS automatically.
        #[qproperty(bool, auto_copy_otp)]
        /// Pause PC media playback while a phone call is ringing or active.
        #[qproperty(bool, pause_media_on_call)]
        /// Connect a call's audio to this PC over Bluetooth when it rings.
        #[qproperty(bool, auto_call_audio)]
        /// Ask Chrome and Electron apps for their text fields while a phone types.
        #[qproperty(bool, read_browser_text, cxx_name = "readBrowserText")]
        /// Mute this PC while a phone watches its playback (Play on phone).
        #[qproperty(bool, mute_while_watched, cxx_name = "muteWhileWatched")]
        /// The app's language: "" for the system's, "en", "zh_CN".
        #[qproperty(QString, language)]
        /// Quiet phone notification pop-ups on the PC while the phone is in Do Not Disturb.
        #[qproperty(bool, sync_dnd)]
        /// In mirroring and app windows, Enter sends and Ctrl+Enter makes a new line.
        #[qproperty(bool, enter_sends)]
        /// No pop-ups for phone notifications while this PC is locked.
        #[qproperty(bool, quiet_when_locked)]
        #[qproperty(bool, hold_when_locked)]
        /// Paired phones in Explorer's "Send to" menu.
        #[qproperty(bool, send_to_menu)]
        /// Start when the user signs in.
        #[qproperty(bool, start_with_windows)]
        /// Check for updates on their own.
        #[qproperty(bool, auto_update)]
        /// The update channel: "stable" or "nightly" (the build's own when unset).
        #[qproperty(QString, update_channel)]
        /// Tell when a phone's battery is low, or full.
        #[qproperty(bool, battery_alerts)]
        /// Charge level threshold for full battery alerts (e.g. 100 or 80 for protect battery mode).
        #[qproperty(i32, battery_full_threshold)]
        /// How big the app draws, in percent. Takes effect after a restart.
        #[qproperty(i32, ui_scale)]
        /// Folder where voice recordings from phones are saved.
        #[qproperty(QString, recordings_folder)]
        /// Whether `recordings_folder` is the default (`Documents\G7Link Recordings`).
        #[qproperty(bool, recordings_folder_is_default)]
        /// "m4a", "mp3", "wav" or "flac".
        #[qproperty(QString, recordings_format)]
        /// Timeline retention in days (`0` means keep up to 5,000 entries regardless of age).
        #[qproperty(i32, timeline_retention_days)]
        /// Global hotkey for "Take photo with phone" (e.g. `"Ctrl+Alt+C"`).
        #[qproperty(QString, continuity_photo_hotkey)]
        /// Global hotkey for "Scan document with phone" (e.g. `"Ctrl+Alt+D"`).
        #[qproperty(QString, continuity_scan_hotkey)]
        /// Global hotkey for the Command Palette (e.g. `"Ctrl+Alt+Space"`).
        #[qproperty(QString, command_palette_hotkey)]
        /// Global hotkey for the Shelf panel (e.g. `"Ctrl+Alt+S"`).
        #[qproperty(QString, shelf_hotkey)]
        #[qproperty(QString, recorder_hotkey)]
        #[qproperty(QString, recorder_pause_hotkey)]
        #[qproperty(QString, recorder_mute_hotkey)]
        #[qproperty(QString, recorder_camera_hotkey)]
        #[qproperty(QString, recorder_draw_hotkey)]
        /// "ask" while the desktop hasn't let the app use some of these, "none" where it has no
        /// shortcuts for apps, or empty.
        #[qproperty(QString, shortcuts_note, READ, NOTIFY)]
        /// Opt-in localhost HTTP/JSON + SSE automation API (`127.0.0.1`).
        #[qproperty(bool, local_api_enabled)]
        /// TCP port for the localhost automation API (default `53320`).
        #[qproperty(i32, local_api_port)]
        /// Path to `<data_dir>/api-token.json` containing the bearer token.
        #[qproperty(QString, local_api_token_path)]
        /// Copy received files (<= 10) to the clipboard as `text/uri-list`.
        #[qproperty(bool, clipboard_auto_copy_received_files)]
        /// Open a single file shared from the phone when it arrives.
        #[qproperty(bool, open_shared_files)]
        /// Put a phone's screenshots on this PC's clipboard as they arrive.
        #[qproperty(bool, copy_phone_screenshots)]
        #[qproperty(bool, sync_wifi_only)]
        #[qproperty(bool, sync_passwords)]
        #[qproperty(QString, mirror_quality)]
        /// Send the clipboard to the phone when control moves to it.
        #[qproperty(bool, flow_follow_clipboard)]
        /// Floating G7 Island pill at the top center of the screen.
        #[qproperty(bool, g7_island)]
        /// Trigger G7 Island for phone calls.
        #[qproperty(bool, g7_island_calls)]
        /// Trigger G7 Island for file transfers.
        #[qproperty(bool, g7_island_transfers)]
        /// Trigger G7 Island for media playback.
        #[qproperty(bool, g7_island_media)]
        /// Trigger G7 Island for phone notifications.
        #[qproperty(bool, g7_island_notifications)]
        /// Stream PC system audio to the connected phone (the default sink's monitor).
        #[qproperty(bool, stream_pc_audio_to_phone)]
        /// Share PC user folders (Downloads, Documents, Desktop, Pictures) with phones.
        #[qproperty(bool, share_pc_storage)]
        /// Forward PC notifications to connected phones (opt-in privacy toggle).
        #[qproperty(bool, forward_pc_notifications_to_phone)]
        /// Stay connected over mobile data (LTE/5G) or relay when away from Wi-Fi.
        #[qproperty(bool, away_mode)]
        #[qproperty(QString, network_interface)]
        /// Alias for `start_with_windows` used by the walkthrough and settings bindings.
        #[qproperty(bool, start_at_login)]
        /// Whether the first-run setup walkthrough has been completed or skipped.
        #[qproperty(bool, walkthrough_completed)]
        /// Current step index (`0..=6`) in the first-run setup walkthrough.
        #[qproperty(i32, walkthrough_step)]
        /// Whether the one-time ask for a star on GitHub has been answered.
        #[qproperty(bool, star_prompt_done)]
        /// Updated without having answered it: ask as soon as the window opens.
        #[qproperty(bool, star_prompt_updated)]
        /// Minutes the window has been in use, up to when a new install is asked.
        #[qproperty(i32, star_prompt_minutes)]
        /// JSON array of configured `FolderSyncRule` items.
        #[qproperty(QString, folder_sync_rules_json)]
        /// Whether a "Sync now" for the synced folders waits or runs.
        #[qproperty(bool, folder_sync_busy)]
        /// JSON array of configured `AutomationRule` items.
        #[qproperty(QString, automation_rules_json)]
        /// Identifier or name of the monitor where the main window was last placed.
        #[qproperty(QString, window_screen)]
        /// Whether a saved main window `(x, y)` position exists.
        #[qproperty(bool, has_window_position)]
        /// Saved main window X offset relative to the target screen in logical pixels.
        #[qproperty(i32, window_x)]
        /// Saved main window Y offset relative to the target screen in logical pixels.
        #[qproperty(i32, window_y)]
        /// Saved main window normal width in logical pixels.
        #[qproperty(i32, window_width)]
        /// Saved main window normal height in logical pixels.
        #[qproperty(i32, window_height)]
        /// Whether the main window was maximized when last open.
        #[qproperty(bool, window_maximized)]
        /// The Agents list's folders the user opened or closed, as
        /// `AgentProjects.encode` writes them; saved as they change.
        #[qproperty(QString, agent_folders)]
        type Preferences = super::PreferencesRust;

        /// Resets the setup walkthrough to step 0 and opens it again.
        #[qinvokable]
        fn restart_walkthrough(self: Pin<&mut Preferences>);
        /// The main window opened: the desktop may ask the user about new shortcuts.
        #[qinvokable]
        fn offer_shortcuts(self: &Preferences);
        /// The desktop asks about the ones the user said no to, too.
        #[qinvokable]
        fn ask_for_shortcuts_again(self: &Preferences);
        /// The languages the app speaks besides the system's, as a JSON array of
        /// `{ code, name }`, each named in its own language.
        #[qinvokable]
        fn languages(self: &Preferences) -> QString;
        /// Saves the main window's monitor name/identifier, screen-relative position, dimensions, and maximized state.
        #[qinvokable]
        fn save_window_geometry(
            self: Pin<&mut Preferences>,
            screen: &QString,
            has_position: bool,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            maximized: bool,
        );
        /// OBS Studio's WebSocket port, for `obs:` Deck commands.
        #[qinvokable]
        fn obs_port(self: &Preferences) -> i32;
        /// Whether an OBS password is saved.
        #[qinvokable]
        fn obs_has_password(self: &Preferences) -> bool;
        /// Saves the OBS port and, when `replace_password` is set, the password (empty clears it).
        #[qinvokable]
        fn save_obs(self: Pin<&mut Preferences>, port: i32, password: &QString, replace_password: bool);
        /// Connects to OBS with the saved settings and shows the result as a message.
        #[qinvokable]
        fn test_obs(self: &Preferences);

        /// Sets the folder where voice recordings are saved (from a `file:` URL or path).
        #[qinvokable]
        fn choose_recordings_folder(self: Pin<&mut Preferences>, url: &QString);
        /// Resets the recordings folder to `Documents\G7Link Recordings`.
        #[qinvokable]
        fn reset_recordings_folder(self: Pin<&mut Preferences>);
        /// Adds a folder sync rule between a phone folder and a PC folder.
        #[qinvokable]
        fn add_folder_sync_rule(
            self: Pin<&mut Preferences>,
            device_id: &QString,
            phone_folder: &QString,
            pc_folder: &QString,
            mode: &QString,
            remove_deleted: bool,
        );
        /// Where a phone folder could go on this PC (the user's Pictures,
        /// Music, Videos or Documents), for the Add folder sheet.
        #[qinvokable]
        #[cxx_name = "suggestedSyncFolder"]
        fn suggested_sync_folder(self: &Preferences, phone_folder: &QString) -> QString;
        /// The local path of a folder the picker chose (a `file:` URL), or empty.
        #[qinvokable]
        #[cxx_name = "localFolder"]
        fn local_folder(self: &Preferences, url: &QString) -> QString;
        /// Removes a folder sync rule by ID.
        #[qinvokable]
        fn remove_folder_sync_rule(self: Pin<&mut Preferences>, rule_id: &QString);
        /// Enables or disables a folder sync rule by ID.
        #[qinvokable]
        fn set_folder_sync_rule_enabled(self: Pin<&mut Preferences>, rule_id: &QString, enabled: bool);
        /// Runs all enabled folder sync rules immediately.
        #[qinvokable]
        fn sync_folders_now(self: Pin<&mut Preferences>);
        /// Adds a trigger-action automation rule.
        #[qinvokable]
        fn add_automation_rule(
            self: Pin<&mut Preferences>,
            trigger: &QString,
            action: &QString,
            param: &QString,
        );
        /// Removes an automation rule by ID.
        #[qinvokable]
        fn remove_automation_rule(self: Pin<&mut Preferences>, rule_id: &QString);
        /// Enables or disables an automation rule by ID.
        #[qinvokable]
        fn set_automation_rule_enabled(self: Pin<&mut Preferences>, rule_id: &QString, enabled: bool);
        /// Gets custom nickname for a device or empty.
        #[qinvokable]
        fn nickname_of(self: &Preferences, device_id: &QString) -> QString;
        /// Sets or clears a custom nickname for a device.
        #[qinvokable]
        fn set_nickname(self: Pin<&mut Preferences>, device_id: &QString, nickname: &QString);

        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, pages_json)]
        #[qproperty(i32, volume)]
        #[qproperty(bool, muted)]
        /// `-1`: no mic, `0`: live, `1`: muted.
        #[qproperty(i32, mic_state)]
        #[qproperty(bool, playing)]
        type DeckController = super::DeckControllerRust;

        #[qinvokable]
        fn default_label_for(self: &DeckController, kind: &QString) -> QString;
        #[qinvokable]
        fn default_icon_for(self: &DeckController, kind: &QString) -> QString;
        #[qinvokable]
        fn default_color_for(self: &DeckController, kind: &QString) -> QString;
        #[qinvokable]
        fn add_page(self: Pin<&mut DeckController>, name: &QString) -> QString;
        #[qinvokable]
        fn rename_page(self: Pin<&mut DeckController>, page_id: &QString, name: &QString);
        #[qinvokable]
        fn remove_page(self: Pin<&mut DeckController>, page_id: &QString);
        #[qinvokable]
        fn reset_default(self: Pin<&mut DeckController>);
        #[qinvokable]
        fn move_tile(self: Pin<&mut DeckController>, page_id: &QString, from_index: i32, to_index: i32);
        #[qinvokable]
        fn remove_tile(self: Pin<&mut DeckController>, page_id: &QString, tile_id: &QString);
        #[qinvokable]
        fn save_tile(
            self: Pin<&mut DeckController>,
            page_id: &QString,
            tile_id: &QString,
            label: &QString,
            icon: &QString,
            color: &QString,
            kind: &QString,
            param: &QString,
            ctrl: bool,
            alt: bool,
            shift: bool,
            win_mod: bool,
        ) -> QString;
        #[qinvokable]
        fn test_tile(self: Pin<&mut DeckController>, tile_id: &QString);
        #[qinvokable]
        fn url_to_local_path(self: &DeckController, url: &QString) -> QString;
        #[qinvokable]
        fn set_page_active(self: &DeckController, active: bool);
    }

    impl cxx_qt::Threading for Preferences {}
    impl cxx_qt::Initialize for Preferences {}
    impl cxx_qt::Threading for DeckController {}
    impl cxx_qt::Initialize for DeckController {}
}

#[derive(Default)]
pub struct PreferencesRust {
    theme: QString,
    color_mode: QString,
    close_to_tray: bool,
    auto_clipboard: bool,
    clipboard_history: bool,
    suggest_clipboard_actions: bool,
    auto_copy_otp: bool,
    pause_media_on_call: bool,
    auto_call_audio: bool,
    read_browser_text: bool,
    mute_while_watched: bool,
    language: QString,
    sync_dnd: bool,
    enter_sends: bool,
    quiet_when_locked: bool,
    hold_when_locked: bool,
    send_to_menu: bool,
    start_with_windows: bool,
    auto_update: bool,
    update_channel: QString,
    battery_alerts: bool,
    battery_full_threshold: i32,
    ui_scale: i32,
    recordings_folder: QString,
    recordings_folder_is_default: bool,
    recordings_format: QString,
    timeline_retention_days: i32,
    continuity_photo_hotkey: QString,
    continuity_scan_hotkey: QString,
    command_palette_hotkey: QString,
    shelf_hotkey: QString,
    recorder_hotkey: QString,
    recorder_pause_hotkey: QString,
    recorder_mute_hotkey: QString,
    recorder_camera_hotkey: QString,
    recorder_draw_hotkey: QString,
    shortcuts_note: QString,
    local_api_enabled: bool,
    local_api_port: i32,
    local_api_token_path: QString,
    clipboard_auto_copy_received_files: bool,
    open_shared_files: bool,
    copy_phone_screenshots: bool,
    sync_wifi_only: bool,
    sync_passwords: bool,
    mirror_quality: QString,
    flow_follow_clipboard: bool,
    g7_island: bool,
    g7_island_calls: bool,
    g7_island_transfers: bool,
    g7_island_media: bool,
    g7_island_notifications: bool,
    stream_pc_audio_to_phone: bool,
    share_pc_storage: bool,
    forward_pc_notifications_to_phone: bool,
    away_mode: bool,
    network_interface: QString,
    start_at_login: bool,
    walkthrough_completed: bool,
    walkthrough_step: i32,
    star_prompt_done: bool,
    star_prompt_updated: bool,
    star_prompt_minutes: i32,
    folder_sync_rules_json: QString,
    folder_sync_busy: bool,
    automation_rules_json: QString,
    window_screen: QString,
    has_window_position: bool,
    window_x: i32,
    window_y: i32,
    window_width: i32,
    window_height: i32,
    window_maximized: bool,
    agent_folders: QString,
    /// What the user chose (`start_with_windows` shows the default until then).
    start_choice: Option<bool>,
    /// Custom recordings folder if chosen (`None` means default).
    custom_recordings_folder: Option<PathBuf>,
}

impl qobject::Preferences {
    fn refresh_runtime_flags(mut self: Pin<&mut Self>) {
        let on = crate::pc_audio_stream::is_enabled();
        if *self.stream_pc_audio_to_phone() != on {
            self.as_mut().set_stream_pc_audio_to_phone(on);
        }
        let busy = crate::folder_sync::is_syncing_now();
        if *self.folder_sync_busy() != busy {
            self.as_mut().set_folder_sync_busy(busy);
        }
        let note = QString::from(crate::sys::tray::shortcuts_note());
        if self.shortcuts_note != note {
            self.as_mut().rust_mut().shortcuts_note = note;
            self.as_mut().shortcuts_note_changed();
        }
        // Not being able to read them isn't the user having picked the defaults.
        let Ok(disk) = Settings::read(&core_host::host().data_dir) else { return };
        let disk_theme = QString::from(disk.theme.as_str());
        let disk_mode = QString::from(match disk.color_mode {
            ColorMode::System => "system",
            ColorMode::Light => "light",
            ColorMode::Dark => "dark",
        });
        let disk_step = i32::from(disk.walkthrough_step.min(6));
        // Only what something else saved: a change made here may still be on its
        // way to the file, and the file's older value mustn't undo it.
        let last = WRITTEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|w| w.settings.clone());
        let same = |field: fn(&Settings, &Settings) -> bool| last.as_ref().is_some_and(|l| field(l, &disk));
        let theme_same = same(|l, d| l.theme == d.theme);
        let mode_same = same(|l, d| l.color_mode == d.color_mode);
        let step_same = same(|l, d| l.walkthrough_step.min(6) == d.walkthrough_step.min(6));
        let completed_same = same(|l, d| l.walkthrough_completed == d.walkthrough_completed);
        if !theme_same && *self.theme() != disk_theme {
            self.as_mut().set_theme(disk_theme);
        }
        if !mode_same && *self.color_mode() != disk_mode {
            self.as_mut().set_color_mode(disk_mode);
        }
        if !step_same && *self.walkthrough_step() != disk_step {
            self.as_mut().set_walkthrough_step(disk_step);
        }
        if !completed_same && *self.walkthrough_completed() != disk.walkthrough_completed {
            self.as_mut().set_walkthrough_completed(disk.walkthrough_completed);
        }
        if !same(|l, d| l.hotkeys() == d.hotkeys()) {
            self.as_mut().take_hotkeys(&disk.hotkeys());
        }
        // Only read: writing this snapshot back could undo a save that came
        // in between.
    }

    /// Shows the keys the user chose in the desktop's own settings.
    fn take_hotkeys(mut self: Pin<&mut Self>, saved: &crate::sys::tray::Hotkeys) {
        // All of them before any says it changed, which has them all used again.
        macro_rules! take {
            ($($field:ident: $keys:ident => $changed:ident),+ $(,)?) => {
                let mut page = self.as_mut().rust_mut();
                $(let $keys = std::mem::replace(&mut page.$field, QString::from(&saved.$keys));)+
                $(if $keys != self.$field {
                    self.as_mut().$changed();
                })+
            };
        }
        take!(
            continuity_photo_hotkey: photo => continuity_photo_hotkey_changed,
            continuity_scan_hotkey: scan => continuity_scan_hotkey_changed,
            command_palette_hotkey: palette => command_palette_hotkey_changed,
            shelf_hotkey: shelf => shelf_hotkey_changed,
            recorder_hotkey: record => recorder_hotkey_changed,
            recorder_pause_hotkey: record_pause => recorder_pause_hotkey_changed,
            recorder_mute_hotkey: record_mute => recorder_mute_hotkey_changed,
            recorder_camera_hotkey: record_camera => recorder_camera_hotkey_changed,
            recorder_draw_hotkey: record_draw => recorder_draw_hotkey_changed,
        );
    }

    pub fn offer_shortcuts(&self) {
        crate::sys::tray::offer_shortcuts();
    }

    pub fn ask_for_shortcuts_again(&self) {
        crate::sys::tray::ask_for_shortcuts_again();
    }

    pub fn restart_walkthrough(mut self: Pin<&mut Self>) {
        self.as_mut().set_walkthrough_step(0);
        self.as_mut().set_walkthrough_completed(false);
        self.save();
    }

    pub fn languages(&self) -> QString {
        QString::from(&crate::i18n::languages_json())
    }

    pub fn save_window_geometry(
        mut self: Pin<&mut Self>,
        screen: &QString,
        has_position: bool,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        maximized: bool,
    ) {
        let clamped_w = (width.max(crate::settings::MIN_WINDOW_WIDTH as i32) as u32)
            .min(crate::settings::MAX_WINDOW_WIDTH);
        let clamped_h = (height.max(crate::settings::MIN_WINDOW_HEIGHT as i32) as u32)
            .min(crate::settings::MAX_WINDOW_HEIGHT);
        let screen_str = String::from(screen).trim().to_owned();
        let opt_screen = if screen_str.is_empty() { None } else { Some(screen_str.clone()) };
        let (opt_x, opt_y) = if has_position { (Some(x), Some(y)) } else { (None, None) };
        crate::settings::set_window_geometry(opt_screen, opt_x, opt_y, clamped_w, clamped_h, maximized);
        let qscreen = QString::from(&screen_str);
        if *self.window_screen() != qscreen {
            self.as_mut().set_window_screen(qscreen);
        }
        if *self.has_window_position() != has_position {
            self.as_mut().set_has_window_position(has_position);
        }
        if has_position {
            if *self.window_x() != x {
                self.as_mut().set_window_x(x);
            }
            if *self.window_y() != y {
                self.as_mut().set_window_y(y);
            }
        }
        if *self.window_width() != clamped_w as i32 {
            self.as_mut().set_window_width(clamped_w as i32);
        }
        if *self.window_height() != clamped_h as i32 {
            self.as_mut().set_window_height(clamped_h as i32);
        }
        if *self.window_maximized() != maximized {
            self.as_mut().set_window_maximized(maximized);
        }
        write_changes(next_save(), &self.current_settings());
    }

    pub fn obs_port(&self) -> i32 {
        i32::from(crate::settings::obs_settings().0)
    }

    pub fn obs_has_password(&self) -> bool {
        crate::settings::obs_settings().1.is_some()
    }

    pub fn save_obs(self: Pin<&mut Self>, port: i32, password: &QString, replace_password: bool) {
        let (current_port, current_password) = crate::settings::obs_settings();
        let port = u16::try_from(port).ok().filter(|&p| p >= 1024).unwrap_or(current_port);
        let protected = if replace_password {
            let password = String::from(password);
            if password.is_empty() { None } else { crate::settings::protect_obs_password(&password) }
        } else {
            current_password
        };
        crate::settings::set_obs_settings(port, protected);
        self.save();
    }

    pub fn test_obs(&self) {
        let spawned = std::thread::Builder::new().name("obs-test".into()).spawn(|| {
            let message = match crate::deck::send_obs_command("GetVersion") {
                Ok(()) => tr!("Prefs", "Connected to OBS."),
                Err(e) => e,
            };
            crate::bridge::app::show_message(message);
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "can't test the OBS connection");
        }
    }

    pub fn nickname_of(&self, device_id: &QString) -> QString {
        QString::from(&crate::settings::nickname_for(&String::from(device_id)).unwrap_or_default())
    }

    pub fn set_nickname(self: Pin<&mut Self>, device_id: &QString, nickname: &QString) {
        let dev = String::from(device_id);
        let nick = String::from(nickname);
        crate::settings::set_nickname(&dev, if nick.trim().is_empty() { None } else { Some(nick) });
        self.save();
        core_host::host().hub.changed(crate::state::Changes::DEVICES);
    }

    pub fn choose_recordings_folder(mut self: Pin<&mut Self>, url: &QString) {
        let Some(path) = folder_from_url(url) else {
            return;
        };
        self.as_mut().rust_mut().custom_recordings_folder = Some(path.clone());
        self.as_mut().set_recordings_folder(QString::from(&path.to_string_lossy().into_owned()));
        self.as_mut().set_recordings_folder_is_default(false);
        crate::recordings::set_folder(Some(path));
        self.save();
    }

    pub fn reset_recordings_folder(mut self: Pin<&mut Self>) {
        let default = crate::recordings::default_folder();
        self.as_mut().rust_mut().custom_recordings_folder = None;
        self.as_mut().set_recordings_folder(QString::from(&default.to_string_lossy().into_owned()));
        self.as_mut().set_recordings_folder_is_default(true);
        crate::recordings::set_folder(None);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::new_rule_id;

    #[test]
    fn a_new_rule_never_gets_an_id_in_use() {
        // The old scheme: rules 1 and 2, rule 1 deleted, the next one became 2 again.
        let first = new_rule_id("sync", ["sync-2"].into_iter());
        assert!(first.starts_with("sync-") && first != "sync-2");
        let second = new_rule_id("sync", ["sync-2", first.as_str()].into_iter());
        assert_ne!(second, first);
        assert!(new_rule_id("auto", std::iter::empty()).starts_with("auto-"));
    }
}
