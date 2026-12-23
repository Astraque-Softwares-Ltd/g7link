// SPDX-License-Identifier: GPL-3.0-or-later
//! What the running app reads of the settings without the file, and how it is
//! told of a change.

use serde::{Deserialize, Serialize};

use super::{
    DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH,
};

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
