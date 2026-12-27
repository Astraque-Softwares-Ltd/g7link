// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop app's own preferences (look and behavior), stored as JSON next
//! to the core's data. Device settings live in the core.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

mod choices;
mod live;
#[cfg(test)]
mod tests;

pub(crate) use choices::{ColorMode, RecordingFormat, Theme};
pub(crate) use live::{
    AdbPhone, PagesSeen, adb_phone, adb_phones, automation_rules, battery_full_threshold,
    clipboard_auto_copy_received_files, copy_phone_screenshots, device_nicknames, flow_follow_clipboard,
    folder_sync_rules, forward_pc_notifications_to_phone, keep_screen_off_phones, mirror_quality,
    nickname_for, obs_password, obs_settings, open_shared_files, pages_seen, protect_obs_password,
    set_adb_phone, set_automation_rules, set_away_mode, set_battery_full_threshold,
    set_clipboard_auto_copy_received_files, set_copy_phone_screenshots, set_flow_follow_clipboard,
    set_folder_sync_rules, set_forward_pc_notifications_to_phone, set_keep_screen_off_phones,
    set_mirror_quality, set_nickname, set_obs_settings, set_open_shared_files, set_share_pc_storage,
    set_stream_pc_audio_to_phone, set_sync_passwords, set_sync_wifi_only, set_window_geometry,
    share_pc_storage, stream_pc_audio_to_phone, sync_passwords, sync_wifi_only, update_pages_seen,
    window_geometry, with_keep_screen_off,
};
use live::{set_adb_phones, set_device_nicknames, set_pages_seen};

const FILE_NAME: &str = "desktop-settings.json";

pub const DEFAULT_LOCAL_API_PORT: u16 = 53320;
pub const DEFAULT_WINDOW_WIDTH: u32 = 1120;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 740;
/// Broad sanity bounds for persisted window dimensions; the UI minimum size lives in
/// `Theme.layout.minWindow` (`Tokens.qml`) and adapts to the target screen's viewport.
pub const MIN_WINDOW_WIDTH: u32 = 320;
pub const MIN_WINDOW_HEIGHT: u32 = 240;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;
/// The Agents list's stored folder choices are dropped past this: 64 names of
/// at most 64 characters (3 bytes each in UTF-8) with their flags fit inside.
pub const MAX_AGENT_FOLDERS_BYTES: usize = 16 * 1024;

fn default_local_api_port() -> u16 {
    DEFAULT_LOCAL_API_PORT
}

fn default_window_width() -> u32 {
    DEFAULT_WINDOW_WIDTH
}

fn default_window_height() -> u32 {
    DEFAULT_WINDOW_HEIGHT
}

fn default_true() -> bool {
    true
}

fn default_close_to_tray() -> bool {
    true
}

fn default_webcam_camera() -> String {
    "back".to_owned()
}

fn normalize_webcam_camera(cam: &str) -> String {
    if cam.trim().eq_ignore_ascii_case("front") { "front".to_owned() } else { "back".to_owned() }
}

/// The sizes Settings offers, in percent.
pub const UI_SCALES: [u16; 4] = [100, 110, 125, 150];

fn default_ui_scale() -> u16 {
    100
}

fn default_battery_full_threshold() -> u8 {
    100
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    #[serde(alias = "color_mode")]
    pub color_mode: ColorMode,
    /// Closing the window keeps G7 Link running in the tray.
    #[serde(default = "default_close_to_tray", alias = "close_to_tray")]
    pub close_to_tray: bool,
    /// Send what's copied on this PC to connected phones.
    #[serde(alias = "auto_clipboard", alias = "clipboard_sync")]
    pub auto_clipboard: bool,
    /// Keep the last 50 synced clips in encrypted local clipboard history.
    #[serde(alias = "clipboard_history")]
    pub clipboard_history: bool,
    /// Suggest context chips (Open, Open in Maps, Call, Track, Email) for copied text.
    #[serde(alias = "suggest_clipboard_actions")]
    pub suggest_clipboard_actions: bool,
    /// Copy one-time codes from phone notifications and SMS automatically (on by default).
    /// Saved under a new name: earlier versions kept it off by default and saved that
    /// under `autoCopyOtp`, so an old file's value is left behind and it comes on once.
    #[serde(rename = "copyOneTimeCodes", default = "default_true")]
    pub auto_copy_otp: bool,
    /// Pause PC media playback while a phone call is ringing or active.
    #[serde(alias = "pause_media_on_call", alias = "auto_pause_media")]
    pub pause_media_on_call: bool,
    /// Connect a call's audio to this PC over Bluetooth when it rings.
    #[serde(default, alias = "auto_call_audio")]
    pub auto_call_audio: bool,
    /// While a phone's typing box is open, ask Chrome and Electron apps to
    /// publish their text fields, so the box shows what's in them.
    #[serde(default = "default_true")]
    pub read_browser_text: bool,
    /// The app's language: a locale name from `i18n::LANGUAGES`, or "" for
    /// the system's.
    pub language: String,
    /// Play on phone: mute this PC's speakers while a phone watches its
    /// playback (the phone still gets the sound).
    pub mute_while_watched: bool,
    /// Quiet phone notification pop-ups on the PC while the phone is in Do Not Disturb.
    #[serde(alias = "sync_dnd")]
    pub sync_dnd: bool,
    /// In mirroring and app windows, Enter sends and Ctrl+Enter makes a new line.
    #[serde(default, alias = "enter_sends")]
    pub enter_sends: bool,
    /// No pop-ups for phone notifications while this PC is locked.
    #[serde(default, alias = "quiet_when_locked")]
    pub quiet_when_locked: bool,
    /// Phones send nothing while this PC is locked, instead of keeping quiet.
    #[serde(default, alias = "hold_when_locked")]
    pub hold_when_locked: bool,
    /// Paired phones in Explorer's "Send to" menu.
    #[serde(alias = "send_to_menu")]
    pub send_to_menu: bool,
    /// Check for updates on its own (installed copies).
    #[serde(alias = "auto_update")]
    pub auto_update: bool,
    /// Which builds to update to: "stable", "nightly", or empty to follow
    /// the installed build's own channel.
    #[serde(alias = "update_channel")]
    pub update_channel: String,
    /// Tell when a phone's battery is low, or full.
    #[serde(alias = "battery_alerts")]
    pub battery_alerts: bool,
    /// Battery charge level percent to treat as "full" for alerts (default `100`, or `80` for battery protection mode).
    #[serde(default = "default_battery_full_threshold", alias = "battery_full_threshold")]
    pub battery_full_threshold: u8,
    /// How big the app draws, in percent of normal ([`UI_SCALES`]). Read when
    /// the app starts.
    #[serde(default = "default_ui_scale", alias = "ui_scale")]
    pub ui_scale: u16,
    /// The phones whose screen stays off for mirroring and app windows, by device ID.
    #[serde(default, skip_serializing_if = "Vec::is_empty", alias = "keep_screen_off")]
    pub keep_screen_off: Vec<String>,
    /// What this PC's adb knows about each phone's Wireless debugging, by device ID.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub adb_phones: std::collections::HashMap<String, AdbPhone>,
    /// User-assigned nicknames for paired phones by their device ID (hex string).
    #[serde(
        default,
        skip_serializing_if = "std::collections::HashMap::is_empty",
        alias = "device_nicknames"
    )]
    pub device_nicknames: std::collections::HashMap<String, String>,
    /// When each phone's Messages and Calls were last looked at here, by
    /// device ID: the sidebar counts only what came after.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub pages_seen: std::collections::HashMap<String, PagesSeen>,
    /// Start when the user signs in. Unset until the user chooses: then an
    /// installed copy starts at sign-in and a build run from its folder
    /// doesn't.
    #[serde(skip_serializing_if = "Option::is_none", alias = "start_with_windows")]
    pub start_with_windows: Option<bool>,
    /// Where voice recordings from phones are saved (`None` = `Documents\G7Link Recordings`).
    #[serde(skip_serializing_if = "Option::is_none", alias = "recordings_folder")]
    pub recordings_folder: Option<PathBuf>,
    /// Output format for saved voice recordings (`m4a`, `mp3`, `wav`, or `flac`).
    #[serde(alias = "recordings_format")]
    pub recordings_format: RecordingFormat,
    /// Preferred phone for the webcam feature (`None` = first paired phone).
    #[serde(skip_serializing_if = "Option::is_none", alias = "webcam_phone")]
    pub webcam_phone: Option<String>,
    /// Webcam output resolution height (`720`, `1080`, or `2160`).
    #[serde(alias = "webcam_height")]
    pub webcam_height: u32,
    /// Horizontally mirror the webcam video.
    #[serde(alias = "webcam_mirror")]
    pub webcam_mirror: bool,
    /// Where a phone's microphone plays (an output endpoint ID; `None`: a
    /// virtual audio cable if there is one, else the default output).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_mic_output: Option<String>,
    /// How loud a phone's microphone plays, in percent (50 to 400).
    pub phone_mic_gain: u32,
    /// Which phone camera lens to stream (`"back"` or `"front"`).
    #[serde(default = "default_webcam_camera", alias = "webcam_camera")]
    pub webcam_camera: String,
    /// Days to keep timeline entries before auto-purging (`0` = keep up to max entries).
    #[serde(alias = "timeline_retention_days")]
    pub timeline_retention_days: u32,
    /// Global hotkey to trigger "Take photo with phone" (e.g. `"Ctrl+Alt+C"`, or `""` to disable).
    #[serde(alias = "continuity_photo_hotkey")]
    pub continuity_photo_hotkey: String,
    /// Global hotkey to trigger "Scan document with phone" (e.g. `"Ctrl+Alt+D"`, or `""` to disable).
    #[serde(alias = "continuity_scan_hotkey")]
    pub continuity_scan_hotkey: String,
    /// Global hotkey to open the Command Palette (e.g. `"Ctrl+Alt+Space"`, or `""` to disable).
    #[serde(alias = "command_palette_hotkey")]
    pub command_palette_hotkey: String,
    /// Global hotkey to slide out the Shelf panel at the screen edge (e.g. `"Ctrl+Alt+S"`, or `""` to disable).
    #[serde(alias = "shelf_hotkey")]
    pub shelf_hotkey: String,
    /// Global hotkey that opens and closes the screen recorder, and stops a recording (e.g. `"Ctrl+Alt+R"`,
    /// or `""` to disable). `recorderHotkey` is from a build that had it off.
    #[serde(rename = "recordShortcut")]
    pub recorder_hotkey: String,
    /// Global hotkey that pauses a screen recording, or goes on with it. Off by default.
    pub recorder_pause_hotkey: String,
    /// Global hotkey that switches a recording's microphone off or on. Off by default.
    pub recorder_mute_hotkey: String,
    /// Global hotkey that shows the camera in a recording in the next way. Off by default.
    pub recorder_camera_hotkey: String,
    /// Global hotkey to draw on the screen while it's recorded. Off by default.
    pub recorder_draw_hotkey: String,
    /// Whether the localhost HTTP/JSON automation API (`127.0.0.1:<local_api_port>`) is enabled (off by default).
    #[serde(default, alias = "local_api_enabled")]
    pub local_api_enabled: bool,
    /// TCP port on `127.0.0.1` for the localhost automation API.
    #[serde(default = "default_local_api_port", alias = "local_api_port")]
    pub local_api_port: u16,
    /// Automatically place small incoming received files onto the clipboard (as `text/uri-list`).
    #[serde(default = "default_true", alias = "clipboard_auto_copy_received_files")]
    pub clipboard_auto_copy_received_files: bool,
    /// Open a single photo or document shared from the phone as soon as it
    /// arrives. Off by default: it's saved in Downloads/G7Link either way.
    #[serde(default, alias = "open_shared_files")]
    pub open_shared_files: bool,
    /// Put a screenshot taken on the phone on this PC's clipboard as soon as
    /// the phone has it, as a screenshot taken here is.
    #[serde(default = "default_true", alias = "copy_phone_screenshots")]
    pub copy_phone_screenshots: bool,
    /// Folder sync and photo backup wait while the phone is only reachable
    /// through the relay, which may be using its mobile data.
    #[serde(default, alias = "sync_wifi_only")]
    pub sync_wifi_only: bool,
    /// What password managers mark private also goes to phones.
    #[serde(default, alias = "sync_passwords")]
    pub sync_passwords: bool,
    /// "sharper" or "smoother"; anything else is the balanced default. Text, so a
    /// value from a newer version can't stop this file from loading.
    #[serde(default, alias = "mirror_quality")]
    pub mirror_quality: String,
    /// Send the PC's clipboard to the phone when control moves to it: the mouse
    /// enters the phone's window, or a remote control session starts.
    #[serde(default = "default_true", alias = "flow_follow_clipboard")]
    pub flow_follow_clipboard: bool,
    /// Configured one-way / two-way folder synchronization rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty", alias = "folder_sync_rules")]
    pub folder_sync_rules: Vec<crate::folder_sync::FolderSyncRule>,
    /// Show the optional top-of-screen G7 Island status pill when phone activity is ongoing.
    #[serde(default, alias = "g7_island")]
    pub g7_island: bool,
    /// Trigger G7 Island for incoming and active phone calls.
    #[serde(default = "default_true", alias = "g7_island_calls")]
    pub g7_island_calls: bool,
    /// Trigger G7 Island for active file transfers.
    #[serde(default = "default_true", alias = "g7_island_transfers")]
    pub g7_island_transfers: bool,
    /// Trigger G7 Island for active media playback.
    #[serde(default = "default_true", alias = "g7_island_media")]
    pub g7_island_media: bool,
    /// Trigger G7 Island for phone notifications.
    #[serde(default, alias = "g7_island_notifications")]
    pub g7_island_notifications: bool,
    /// Configured "When X, Do Y" automation rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty", alias = "automation_rules")]
    pub automation_rules: Vec<crate::automations::AutomationRule>,
    /// Stream PC system audio to the connected phone (Phone as Speaker / Headphones).
    #[serde(default, alias = "stream_pc_audio_to_phone")]
    pub stream_pc_audio_to_phone: bool,
    /// Expose PC user folders (`Downloads`, `Documents`, `Desktop`, `Pictures`) to paired phones.
    #[serde(default, alias = "share_pc_storage")]
    pub share_pc_storage: bool,
    /// Forward PC notifications to connected phones (privacy-first: off by default).
    #[serde(default, alias = "forward_pc_notifications_to_phone")]
    pub forward_pc_notifications_to_phone: bool,
    /// Allow staying connected over mobile data (LTE/5G) / relay when away from Wi-Fi.
    #[serde(default, alias = "away_mode")]
    pub away_mode: bool,
    /// Interface selected for connections on Linux. Empty uses system routing.
    #[serde(default)]
    pub network_interface: String,
    /// Whether the first-run setup walkthrough has been completed or skipped.
    #[serde(default, alias = "walkthrough_completed")]
    pub walkthrough_completed: bool,
    /// Current step index (0..=6) in the first-run setup walkthrough for resuming after a restart.
    #[serde(default, alias = "walkthrough_step")]
    pub walkthrough_step: u8,
    /// Whether the one-time ask for a star on GitHub has been answered.
    #[serde(default, alias = "star_prompt_done")]
    pub star_prompt_done: bool,
    /// Updated without having answered it: ask as soon as the window opens.
    #[serde(default, alias = "star_prompt_updated")]
    pub star_prompt_updated: bool,
    /// Minutes the window has been in use, up to when a new install is asked.
    #[serde(default, alias = "star_prompt_minutes")]
    pub star_prompt_minutes: u32,
    /// OBS Studio's WebSocket port, for `obs:` Deck commands.
    pub obs_port: u16,
    /// OBS's WebSocket password, sealed with the desktop keyring when there is one (base64).
    pub obs_password: Option<String>,
    /// Target monitor/screen name or identifier where the main window was last placed.
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "window_screen")]
    pub window_screen: Option<String>,
    /// Last saved main window X offset relative to `window_screen` in logical pixels (`None` = centered default).
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "window_x")]
    pub window_x: Option<i32>,
    /// Last saved main window Y offset relative to `window_screen` in logical pixels (`None` = centered default).
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "window_y")]
    pub window_y: Option<i32>,
    /// Last saved main window normal width in logical pixels.
    #[serde(default = "default_window_width", alias = "window_width")]
    pub window_width: u32,
    /// Last saved main window normal height in logical pixels.
    #[serde(default = "default_window_height", alias = "window_height")]
    pub window_height: u32,
    /// Whether the main window was maximized when last open (it opens
    /// maximized until the user restores it).
    #[serde(default = "default_true", alias = "window_maximized")]
    pub window_maximized: bool,
    /// The Agents list's folders the user opened or closed, the oldest first:
    /// a line each, `1` or `0` and a tab before the folder's name, as
    /// `AgentProjects.encode` writes them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_folders: String,
}

impl Settings {
    pub fn hotkeys(&self) -> crate::sys::tray::Hotkeys {
        let own = |spec: &String| spec.trim().to_owned();
        crate::sys::tray::Hotkeys {
            photo: own(&self.continuity_photo_hotkey),
            scan: own(&self.continuity_scan_hotkey),
            palette: own(&self.command_palette_hotkey),
            shelf: own(&self.shelf_hotkey),
            record: own(&self.recorder_hotkey),
            record_pause: own(&self.recorder_pause_hotkey),
            record_mute: own(&self.recorder_mute_hotkey),
            record_camera: own(&self.recorder_camera_hotkey),
            record_draw: own(&self.recorder_draw_hotkey),
        }
    }

    pub fn set_hotkeys(&mut self, hotkeys: crate::sys::tray::Hotkeys) {
        self.continuity_photo_hotkey = hotkeys.photo;
        self.continuity_scan_hotkey = hotkeys.scan;
        self.command_palette_hotkey = hotkeys.palette;
        self.shelf_hotkey = hotkeys.shelf;
        self.recorder_hotkey = hotkeys.record;
        self.recorder_pause_hotkey = hotkeys.record_pause;
        self.recorder_mute_hotkey = hotkeys.record_mute;
        self.recorder_camera_hotkey = hotkeys.record_camera;
        self.recorder_draw_hotkey = hotkeys.record_draw;
    }

    /// Someone who updated is asked for a star right away, unless they already
    /// answered: an answer stays through every update. Whether anything changed.
    pub fn ask_for_star_after_update(&mut self) -> bool {
        if self.star_prompt_done || self.star_prompt_updated {
            return false;
        }
        self.star_prompt_updated = true;
        true
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::default(),
            color_mode: ColorMode::default(),
            close_to_tray: default_close_to_tray(),
            auto_clipboard: true,
            clipboard_history: true,
            suggest_clipboard_actions: true,
            auto_copy_otp: true,
            pause_media_on_call: true,
            auto_call_audio: false,
            read_browser_text: true,
            mute_while_watched: true,
            language: String::new(),
            sync_dnd: false,
            enter_sends: false,
            quiet_when_locked: false,
            hold_when_locked: false,
            send_to_menu: true,
            auto_update: true,
            update_channel: String::new(),
            battery_alerts: true,
            battery_full_threshold: default_battery_full_threshold(),
            ui_scale: default_ui_scale(),
            keep_screen_off: Vec::new(),
            adb_phones: std::collections::HashMap::new(),
            device_nicknames: std::collections::HashMap::new(),
            pages_seen: std::collections::HashMap::new(),
            start_with_windows: None,
            recordings_folder: None,
            recordings_format: RecordingFormat::default(),
            webcam_phone: None,
            webcam_height: 720,
            webcam_mirror: false,
            webcam_camera: default_webcam_camera(),
            phone_mic_output: None,
            phone_mic_gain: crate::phone_mic::DEFAULT_GAIN,
            timeline_retention_days: 90,
            continuity_photo_hotkey: "Ctrl+Alt+C".into(),
            continuity_scan_hotkey: "Ctrl+Alt+D".into(),
            command_palette_hotkey: "Ctrl+Alt+Space".into(),
            shelf_hotkey: "Ctrl+Alt+S".into(),
            recorder_hotkey: "Ctrl+Alt+R".into(),
            recorder_pause_hotkey: String::new(),
            recorder_mute_hotkey: String::new(),
            recorder_camera_hotkey: String::new(),
            recorder_draw_hotkey: String::new(),
            local_api_enabled: false,
            local_api_port: default_local_api_port(),
            clipboard_auto_copy_received_files: true,
            open_shared_files: false,
            copy_phone_screenshots: true,
            sync_wifi_only: false,
            sync_passwords: false,
            mirror_quality: String::new(),
            flow_follow_clipboard: true,
            folder_sync_rules: Vec::new(),
            g7_island: false,
            g7_island_calls: true,
            g7_island_transfers: true,
            g7_island_media: true,
            g7_island_notifications: false,
            automation_rules: Vec::new(),
            stream_pc_audio_to_phone: false,
            share_pc_storage: false,
            forward_pc_notifications_to_phone: false,
            away_mode: false,
            network_interface: String::new(),
            walkthrough_completed: false,
            walkthrough_step: 0,
            star_prompt_done: false,
            star_prompt_updated: false,
            star_prompt_minutes: 0,
            obs_port: crate::obs::DEFAULT_PORT,
            obs_password: None,
            window_screen: None,
            window_x: None,
            window_y: None,
            window_width: DEFAULT_WINDOW_WIDTH,
            window_height: DEFAULT_WINDOW_HEIGHT,
            window_maximized: true,
            agent_folders: String::new(),
        }
    }
}

impl Settings {
    fn path(dir: &Path) -> PathBuf {
        dir.join(FILE_NAME)
    }

    pub fn sanitized(mut self) -> Self {
        if !UI_SCALES.contains(&self.ui_scale) {
            self.ui_scale = default_ui_scale();
        }
        self.webcam_camera = normalize_webcam_camera(&self.webcam_camera);
        self.walkthrough_step = self.walkthrough_step.min(6);
        self.window_screen = self.window_screen.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        self.window_width = self.window_width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH);
        self.window_height = self.window_height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
        if self.window_x.is_none() || self.window_y.is_none() {
            self.window_x = None;
            self.window_y = None;
        }
        if self.agent_folders.len() > MAX_AGENT_FOLDERS_BYTES {
            self.agent_folders.clear();
        }
        self
    }

    /// Auto-completes the first-run walkthrough when upgrading from an earlier build
    /// that already has at least one paired phone (`paired_count > 0`) and has not
    /// begun stepping through the walkthrough (`walkthrough_step == 0`).
    pub fn reconcile_walkthrough_for_paired_devices(&mut self, paired_count: usize) -> bool {
        if !self.walkthrough_completed && self.walkthrough_step == 0 && paired_count > 0 {
            self.walkthrough_completed = true;
            true
        } else {
            false
        }
    }

    pub fn apply_runtime(&self) {
        set_clipboard_auto_copy_received_files(self.clipboard_auto_copy_received_files);
        set_open_shared_files(self.open_shared_files);
        set_copy_phone_screenshots(self.copy_phone_screenshots);
        set_sync_wifi_only(self.sync_wifi_only);
        set_sync_passwords(self.sync_passwords);
        set_mirror_quality(&self.mirror_quality);
        set_flow_follow_clipboard(self.flow_follow_clipboard);
        set_folder_sync_rules(self.folder_sync_rules.clone());
        set_obs_settings(
            if self.obs_port == 0 { crate::obs::DEFAULT_PORT } else { self.obs_port },
            self.obs_password.clone(),
        );
        set_automation_rules(self.automation_rules.clone());
        set_stream_pc_audio_to_phone(self.stream_pc_audio_to_phone);
        set_share_pc_storage(self.share_pc_storage);
        set_forward_pc_notifications_to_phone(self.forward_pc_notifications_to_phone);
        set_away_mode(self.away_mode);
        set_battery_full_threshold(self.battery_full_threshold);
        set_keep_screen_off_phones(self.keep_screen_off.clone());
        set_adb_phones(self.adb_phones.clone());
        set_device_nicknames(self.device_nicknames.clone());
        set_pages_seen(self.pages_seen.clone());
        set_window_geometry(
            self.window_screen.clone(),
            self.window_x,
            self.window_y,
            self.window_width,
            self.window_height,
            self.window_maximized,
        );
        crate::calls::set_auto_call_audio(self.auto_call_audio);
        crate::sys::text_focus::set_wake_chromium(self.read_browser_text);
    }

    /// The saved settings, to look at: defaults when they can't be read now.
    /// Never saved back, which could put the defaults over the user's own
    /// ([`Settings::update`]).
    pub fn load(dir: &Path) -> Settings {
        Self::read(dir).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "can't read settings; using defaults for now");
            Settings::default()
        })
    }

    /// The saved settings; defaults when there are none yet. A file that isn't
    /// settings is set aside (not deleted) so it can be inspected; one that
    /// can't be read is an error.
    pub fn read(dir: &Path) -> std::io::Result<Settings> {
        match Self::parse(&Self::path(dir))? {
            Ok(settings) => Ok(settings),
            // Looked at again once nobody is writing it, before it's moved.
            Err(_) => {
                let _file = lock_file();
                Self::read_locked(dir)
            }
        }
    }

    /// Changes the saved settings, and gives what they are then. The file is
    /// read and written in one go, so a change made elsewhere at the same time
    /// isn't lost; when it can't be read, nothing is written.
    pub fn update(dir: &Path, change: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
        let _file = lock_file();
        let saved = Self::read_locked(dir)?;
        let mut settings = saved.clone();
        change(&mut settings);
        if settings != saved {
            settings.write(dir)?;
        }
        Ok(settings)
    }

    /// Takes over what differs between `before` and `after`, and keeps the rest:
    /// something else may have changed it meanwhile.
    pub fn take_changes(&mut self, before: &Settings, after: &Settings) {
        let fields = |settings: &Settings| match serde_json::to_value(settings) {
            Ok(serde_json::Value::Object(fields)) => Some(fields),
            _ => None,
        };
        let merged = (|| {
            let (before, after, mut merged) = (fields(before)?, fields(after)?, fields(self)?);
            for (name, value) in &after {
                if before.get(name) != Some(value) {
                    merged.insert(name.clone(), value.clone());
                }
            }
            // One that's absent has no value now.
            merged.retain(|name, _| after.contains_key(name) || !before.contains_key(name));
            serde_json::from_value(serde_json::Value::Object(merged)).ok()
        })();
        *self = merged.unwrap_or_else(|| after.clone());
    }

    fn read_locked(dir: &Path) -> std::io::Result<Settings> {
        let path = Self::path(dir);
        match Self::parse(&path)? {
            Ok(settings) => Ok(settings),
            Err(e) => {
                tracing::warn!(error = %e, "settings file is corrupt; using defaults");
                fs::rename(&path, path.with_extension("json.corrupt"))?;
                Ok(Settings::default())
            }
        }
    }

    /// What's in the file: `Err` inside when it isn't settings.
    fn parse(path: &Path) -> std::io::Result<serde_json::Result<Settings>> {
        // Another program can hold the file for a moment, so it's tried again
        // before giving up.
        let mut read = fs::read(path);
        for _ in 0..10 {
            match &read {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    read = fs::read(path);
                }
                _ => break,
            }
        }
        match read {
            Ok(bytes) => Ok(serde_json::from_slice::<Settings>(&bytes).map(Settings::sanitized)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ok(Settings::default())),
            Err(e) => Err(e),
        }
    }

    /// Writes atomically: a crash mid-write never leaves a half-written file.
    /// Only this user can read it: it holds the OBS password.
    fn write(&self, dir: &Path) -> std::io::Result<()> {
        crate::atomic_file::write(&Self::path(dir), serde_json::to_string_pretty(self)?.as_bytes())
    }

    /// Puts these in place of whatever is saved.
    #[cfg(test)]
    fn save(&self, dir: &Path) -> std::io::Result<()> {
        let _file = lock_file();
        self.write(dir)
    }
}

/// Held from reading the settings file to having written it.
fn lock_file() -> std::sync::MutexGuard<'static, ()> {
    static FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    FILE.lock().unwrap_or_else(|e| e.into_inner())
}
