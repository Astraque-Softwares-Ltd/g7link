// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop app's own preferences (look and behavior), stored as JSON next
//! to the core's data. Device settings live in the core.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "desktop-settings.json";

/// The app's colors. Colors only: every theme keeps the same layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// G7's own colors.
    #[default]
    Quiet,
    /// The G7 Linux launcher's current theme, followed live.
    MatchLauncher,
    // Palettes from G7 Linux's themes (qml/Palettes.qml).
    Catppuccin,
    Gruvbox,
    RosePine,
    Solarized,
    Nord,
    TokyoNight,
    Kanagawa,
    Dracula,
    Ayu,
}

impl Theme {
    const ALL: [Theme; 11] = [
        Theme::Quiet,
        Theme::MatchLauncher,
        Theme::Catppuccin,
        Theme::Gruvbox,
        Theme::RosePine,
        Theme::Solarized,
        Theme::Nord,
        Theme::TokyoNight,
        Theme::Kanagawa,
        Theme::Dracula,
        Theme::Ayu,
    ];

    /// The stored name, also the one QML uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Quiet => "quiet",
            Theme::MatchLauncher => "g7linux",
            Theme::Catppuccin => "catppuccin",
            Theme::Gruvbox => "gruvbox",
            Theme::RosePine => "rose-pine",
            Theme::Solarized => "solarized",
            Theme::Nord => "nord",
            Theme::TokyoNight => "tokyo-night",
            Theme::Kanagawa => "kanagawa",
            Theme::Dracula => "dracula",
            Theme::Ayu => "ayu",
        }
    }

    /// Unknown names, and the themes from before colors only (Hive, Bloom,
    /// Glass and Graphite), are G7's colors.
    pub fn from_str_lossy(s: &str) -> Theme {
        let s = s.trim().to_ascii_lowercase();
        Theme::ALL.into_iter().find(|theme| theme.as_str() == s).unwrap_or_default()
    }
}

impl Serialize for Theme {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Theme {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(Theme::from_str_lossy(&s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ColorMode {
    System,
    Light,
    #[default]
    Dark,
}

impl<'de> Deserialize<'de> for ColorMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "light" => ColorMode::Light,
            "dark" => ColorMode::Dark,
            _ => ColorMode::System,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordingFormat {
    #[default]
    M4a,
    Mp3,
    Wav,
    Flac,
}

impl<'de> Deserialize<'de> for RecordingFormat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(RecordingFormat::from_str_lossy(&s))
    }
}

impl RecordingFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            RecordingFormat::M4a => "m4a",
            RecordingFormat::Mp3 => "mp3",
            RecordingFormat::Wav => "wav",
            RecordingFormat::Flac => "flac",
        }
    }

    pub fn from_str_lossy(s: &str) -> RecordingFormat {
        match s.trim().to_ascii_lowercase().as_str() {
            "mp3" => RecordingFormat::Mp3,
            "wav" => RecordingFormat::Wav,
            "flac" => RecordingFormat::Flac,
            _ => RecordingFormat::M4a,
        }
    }
}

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

static CLIPBOARD_AUTO_COPY_FILES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static COPY_PHONE_SCREENSHOTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static STREAM_PC_AUDIO_TO_PHONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SHARE_PC_STORAGE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FORWARD_PC_NOTIFICATIONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FLOW_FOLLOW_CLIPBOARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static MIRROR_QUALITY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static SYNC_PASSWORDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SYNC_WIFI_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OPEN_SHARED_FILES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static FOLDER_SYNC_RULES: std::sync::OnceLock<std::sync::Mutex<Vec<crate::folder_sync::FolderSyncRule>>> =
    std::sync::OnceLock::new();
static AUTOMATION_RULES: std::sync::OnceLock<std::sync::Mutex<Vec<crate::automations::AutomationRule>>> =
    std::sync::OnceLock::new();
type WindowGeometryState = (Option<String>, Option<i32>, Option<i32>, u32, u32, bool);
static WINDOW_GEOMETRY: std::sync::Mutex<WindowGeometryState> =
    std::sync::Mutex::new((None, None, None, DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT, false));

pub fn clipboard_auto_copy_received_files() -> bool {
    CLIPBOARD_AUTO_COPY_FILES.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_clipboard_auto_copy_received_files(on: bool) {
    CLIPBOARD_AUTO_COPY_FILES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn copy_phone_screenshots() -> bool {
    COPY_PHONE_SCREENSHOTS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_copy_phone_screenshots(on: bool) {
    COPY_PHONE_SCREENSHOTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a single file shared from the phone opens in its default app on arrival.
pub fn mirror_quality() -> crate::mirror::Quality {
    crate::mirror::Quality::parse(&MIRROR_QUALITY.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn set_mirror_quality(quality: &str) {
    quality.clone_into(&mut MIRROR_QUALITY.lock().unwrap_or_else(|e| e.into_inner()));
}

pub fn sync_passwords() -> bool {
    SYNC_PASSWORDS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_sync_passwords(on: bool) {
    SYNC_PASSWORDS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn sync_wifi_only() -> bool {
    SYNC_WIFI_ONLY.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_sync_wifi_only(on: bool) {
    SYNC_WIFI_ONLY.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn open_shared_files() -> bool {
    OPEN_SHARED_FILES.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_open_shared_files(on: bool) {
    OPEN_SHARED_FILES.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether this PC's sound always plays on a phone, as chosen on this PC: what's
/// saved. A phone, or sharing the screen with sound, starts it for now only.
pub fn stream_pc_audio_to_phone() -> bool {
    STREAM_PC_AUDIO_TO_PHONE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_stream_pc_audio_to_phone(on: bool) {
    STREAM_PC_AUDIO_TO_PHONE.store(on, std::sync::atomic::Ordering::Relaxed);
    crate::pc_audio_stream::set_enabled(on);
    crate::deck::broadcast_live_state();
}

pub fn share_pc_storage() -> bool {
    SHARE_PC_STORAGE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_share_pc_storage(on: bool) {
    SHARE_PC_STORAGE.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn forward_pc_notifications_to_phone() -> bool {
    FORWARD_PC_NOTIFICATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_forward_pc_notifications_to_phone(on: bool) {
    FORWARD_PC_NOTIFICATIONS.store(on, std::sync::atomic::Ordering::Relaxed);
    if on {
        crate::pc_notifications::start_listener();
    }
}

/// Whether the PC's clipboard goes to the phone when control moves to it (`input_share`).
pub fn flow_follow_clipboard() -> bool {
    FLOW_FOLLOW_CLIPBOARD.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_flow_follow_clipboard(on: bool) {
    FLOW_FOLLOW_CLIPBOARD.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_away_mode(on: bool) {
    if let Some(node) = crate::core_host::node() {
        node.set_away_mode(on);
    }
}

static BATTERY_FULL_THRESHOLD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(100);

pub fn battery_full_threshold() -> u8 {
    BATTERY_FULL_THRESHOLD.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_battery_full_threshold(threshold: u8) {
    let clamped = threshold.clamp(50, 100);
    BATTERY_FULL_THRESHOLD.store(clamped, std::sync::atomic::Ordering::Relaxed);
}

/// The sizes Settings offers, in percent.
pub const UI_SCALES: [u16; 4] = [100, 110, 125, 150];

fn default_ui_scale() -> u16 {
    100
}

fn default_battery_full_threshold() -> u8 {
    100
}

static NICKNAMES: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> =
    std::sync::Mutex::new(None);

static KEEP_SCREEN_OFF: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// When a phone's Messages and Calls were last looked at on this PC, in Unix
/// milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PagesSeen {
    pub messages: i64,
    pub calls: i64,
}

static PAGES_SEEN: std::sync::Mutex<Option<std::collections::HashMap<String, PagesSeen>>> =
    std::sync::Mutex::new(None);

/// [`Settings::pages_seen`] as it is now (kept when other settings save).
pub fn pages_seen() -> std::collections::HashMap<String, PagesSeen> {
    PAGES_SEEN.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

pub fn set_pages_seen(seen: std::collections::HashMap<String, PagesSeen>) {
    *PAGES_SEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(seen);
}

/// Changes [`pages_seen`] in place.
pub fn update_pages_seen<T>(f: impl FnOnce(&mut std::collections::HashMap<String, PagesSeen>) -> T) -> T {
    f(PAGES_SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// What this PC's adb knows about a phone's Wireless debugging.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AdbPhone {
    /// It has let this PC in before.
    pub known: bool,
    /// Its user was asked to pair it again since it last did.
    pub asked: bool,
}

static ADB_PHONES: std::sync::Mutex<Option<std::collections::HashMap<String, AdbPhone>>> =
    std::sync::Mutex::new(None);

/// [`Settings::adb_phones`] as it is now (kept when other settings save).
pub fn adb_phones() -> std::collections::HashMap<String, AdbPhone> {
    ADB_PHONES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

pub fn set_adb_phones(phones: std::collections::HashMap<String, AdbPhone>) {
    *ADB_PHONES.lock().unwrap_or_else(|e| e.into_inner()) = Some(phones);
}

pub fn adb_phone(device: &str) -> AdbPhone {
    let phones = ADB_PHONES.lock().unwrap_or_else(|e| e.into_inner());
    phones.as_ref().and_then(|phones| phones.get(device)).copied().unwrap_or_default()
}

/// Changes what's known about `device`; true when that's something new.
pub fn set_adb_phone(device: &str, phone: AdbPhone) -> bool {
    let mut phones = ADB_PHONES.lock().unwrap_or_else(|e| e.into_inner());
    let phones = phones.get_or_insert_default();
    let before = if phone == AdbPhone::default() {
        phones.remove(device)
    } else {
        phones.insert(device.to_owned(), phone)
    };
    before.unwrap_or_default() != phone
}

/// The phones whose screen stays off for mirroring and app windows, by device ID.
pub fn keep_screen_off_phones() -> Vec<String> {
    KEEP_SCREEN_OFF.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `phones` with `device` in it when `on`, and out of it otherwise.
pub fn with_keep_screen_off(mut phones: Vec<String>, device: &str, on: bool) -> Vec<String> {
    phones.retain(|phone| phone != device);
    if on {
        phones.push(device.to_owned());
    }
    phones
}

pub fn set_keep_screen_off_phones(phones: Vec<String>) {
    *KEEP_SCREEN_OFF.lock().unwrap_or_else(|e| e.into_inner()) = phones;
}

pub fn device_nicknames() -> std::collections::HashMap<String, String> {
    NICKNAMES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

pub fn set_device_nicknames(nicknames: std::collections::HashMap<String, String>) {
    *NICKNAMES.lock().unwrap_or_else(|e| e.into_inner()) = Some(nicknames);
}

pub fn nickname_for(device_id: &str) -> Option<String> {
    let lock = NICKNAMES.lock().unwrap_or_else(|e| e.into_inner());
    lock.as_ref()?.get(device_id).cloned().filter(|s| !s.trim().is_empty())
}

pub fn set_nickname(device_id: &str, nickname: Option<String>) {
    let mut lock = NICKNAMES.lock().unwrap_or_else(|e| e.into_inner());
    let map = lock.get_or_insert_default();
    if let Some(nick) = nickname.filter(|s| !s.trim().is_empty()) {
        map.insert(device_id.to_string(), nick.trim().to_string());
    } else {
        map.remove(device_id);
    }
}

static OBS: std::sync::Mutex<(u16, Option<String>)> = std::sync::Mutex::new((crate::obs::DEFAULT_PORT, None));

/// OBS port and encrypted password, as stored.
pub fn obs_settings() -> (u16, Option<String>) {
    OBS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_obs_settings(port: u16, protected_password: Option<String>) {
    *OBS.lock().unwrap_or_else(|e| e.into_inner()) = (port, protected_password);
}

/// Encrypts an OBS password for storage (the desktop keyring, base64 for the file).
pub fn protect_obs_password(password: &str) -> Option<String> {
    let sealed = g7link_core::default_protector().protect(password.as_bytes()).ok()?;
    Some(data_encoding::BASE64.encode(&sealed))
}

/// The OBS password in clear, for one connection; `None` when unset or unreadable.
pub fn obs_password() -> Option<String> {
    let stored = obs_settings().1?;
    let sealed = data_encoding::BASE64.decode(stored.as_bytes()).ok()?;
    let (plain, _) = g7link_core::open_stored(g7link_core::default_protector().as_ref(), &sealed).ok()?;
    String::from_utf8(plain).ok()
}

pub fn folder_sync_rules() -> Vec<crate::folder_sync::FolderSyncRule> {
    FOLDER_SYNC_RULES
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn set_folder_sync_rules(rules: Vec<crate::folder_sync::FolderSyncRule>) {
    *FOLDER_SYNC_RULES
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = rules;
}

pub fn automation_rules() -> Vec<crate::automations::AutomationRule> {
    AUTOMATION_RULES
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn set_automation_rules(rules: Vec<crate::automations::AutomationRule>) {
    *AUTOMATION_RULES
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = rules;
}

pub fn window_geometry() -> (Option<String>, Option<i32>, Option<i32>, u32, u32, bool) {
    WINDOW_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_window_geometry(
    screen: Option<String>,
    x: Option<i32>,
    y: Option<i32>,
    width: u32,
    height: u32,
    maximized: bool,
) {
    let screen = screen.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let (x, y) = if x.is_some() && y.is_some() { (x, y) } else { (None, None) };
    *WINDOW_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) = (
        screen,
        x,
        y,
        width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
        height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
        maximized,
    );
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

#[cfg(test)]
mod tests {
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
        let palettes = include_str!("../qml/Palettes.qml");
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
}
