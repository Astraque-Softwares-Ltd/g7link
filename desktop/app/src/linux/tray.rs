// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux system tray, global hotkeys, active external window tracking/focus
//! for Continuity Camera & File Shelf, and D-Bus sleep/resume + XDG Desktop
//! Portal appearance change listeners.

use std::{
    env,
    io::Result,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

mod hotkeys;
mod portal;
mod shortcuts;
mod sleep;
#[cfg(test)]
mod tests;
mod windows;
mod x11;

pub use hotkeys::{Hotkeys, update_hotkeys};
use hotkeys::{spawn_x11_hotkey_thread, wake_hotkey_loop};
use portal::spawn_portal_appearance_listener;
pub use shortcuts::{ask_for_shortcuts_again, offer_shortcuts, shortcuts_note};
pub(crate) use sleep::HOLD_FOR as SLEEP_HOLD;
use windows::record_foreground_window;
pub use windows::{
    apply_no_activate_style_by_title, focus_window, is_window_alive_and_visible,
    send_paste_fallback_if_not_foreground, snapshot_target_window,
};

/// What the user or the system asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    /// The icon itself was clicked.
    Clicked,
    CommandPalette,
    Shelf,
    /// Open the screen recorder, or stop a recording.
    Record,
    /// Pause the screen recording, or go on with it.
    PauseRecording,
    /// Open the screen recorder, pausing a recording.
    OpenRecorder,
    /// End the screen recording and keep it.
    StopRecording,
    /// Switch its microphone off, or on again.
    MuteRecording,
    /// The next way to show the camera in it.
    NextCamera,
    /// Draw on the screen that's recorded, or no longer.
    Draw,
    /// One of [`Recording::camera`]'s ways to show the camera in it.
    ShowCamera(usize),
    TakePhoto,
    ScanDocument,
    FindPhone,
    /// Open the link on the clipboard on the phone.
    OpenLinkOnPhone,
    ToggleNotificationsPause,
    Quit,
    /// The PC is about to sleep, and waits for the handler, [`SLEEP_HOLD`] at most.
    Sleeping,
    /// The PC woke from sleep.
    Resumed,
    /// Dark mode, the contrast, the accent color or the animation setting
    /// changed.
    AppearanceChanged,
}

/// Menu texts (translated by the caller).
#[derive(Debug, Clone)]
pub struct MenuLabels {
    pub open: String,
    pub command_palette: String,
    pub shelf: String,
    pub record_screen: String,
    pub take_photo: String,
    pub scan_document: String,
    pub find_phone: String,
    pub open_link: String,
    pub pause_notifications: String,
    pub resume_notifications: String,
    pub quit: String,
}

/// The menu's part for a screen recording that runs (translated by the caller).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    /// What it's doing, instead of the icon's tooltip.
    pub tip: String,
    pub stop: String,
    pub pause: String,
    /// With a microphone in it.
    pub mute: Option<String>,
    /// Where the screen can be drawn on.
    pub draw: Option<String>,
    pub camera: Option<CameraMenu>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraMenu {
    pub title: String,
    pub ways: [String; 3],
    /// Which of the ways it is now.
    pub now: usize,
}

impl Recording {
    /// The labels in the order the menu takes them.
    fn labels(&self) -> Vec<String> {
        let one = |label: &Option<String>| label.clone().unwrap_or_default();
        let mut labels = vec![self.stop.clone(), self.pause.clone(), one(&self.mute), one(&self.draw)];
        if let Some(camera) = &self.camera {
            labels.push(camera.title.clone());
            labels.extend(camera.ways.iter().cloned());
        }
        labels
    }
}

/// Offers what a recording can do in the menu, and puts a red dot on the
/// icon. `None` when it's over.
pub fn set_recording(recording: Option<&Recording>) {
    if cfg!(test) {
        return;
    }
    let labels = recording.map(Recording::labels).unwrap_or_default();
    let shown = recording.and_then(|r| r.camera.as_ref()).map_or(-1, |camera| camera.now as i32);
    let tip = recording.map_or("", |r| r.tip.as_str());
    crate::bridge::native::ffi::linux_tray_set_recording(&labels, shown, tip);
}

fn has_x11_display() -> bool {
    env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
}

fn has_wayland_display() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn has_desktop_session() -> bool {
    env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
        || has_x11_display()
        || has_wayland_display()
}

type TrayEventHandler = Box<dyn Fn(TrayEvent) + Send + Sync>;

struct SharedHandler {
    inner: Mutex<Option<TrayEventHandler>>,
}

impl SharedHandler {
    fn new(handler: impl Fn(TrayEvent) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(Some(Box::new(handler))) })
    }

    fn emit(&self, event: TrayEvent) {
        if let Ok(guard) = self.inner.lock()
            && let Some(cb) = guard.as_ref()
        {
            cb(event);
        }
    }

    fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

fn tray_icon_cache_path() -> PathBuf {
    if let Some(dir) = dirs::runtime_dir().or_else(dirs::cache_dir).filter(|p| p.is_absolute()) {
        dir.join("g7link").join("tray-icon.png")
    } else {
        let uid = unsafe { libc::geteuid() };
        env::temp_dir().join(format!("g7link-{uid}")).join("tray-icon.png")
    }
}

pub(crate) fn parse_tray_helper_action(line: &str) -> Option<TrayEvent> {
    match line.trim() {
        "OPEN" => Some(TrayEvent::Open),
        "CLICKED" => Some(TrayEvent::Clicked),
        "COMMAND_PALETTE" => Some(TrayEvent::CommandPalette),
        "SHELF" => Some(TrayEvent::Shelf),
        "RECORD_SCREEN" => Some(TrayEvent::OpenRecorder),
        "RECORDING_STOP" => Some(TrayEvent::StopRecording),
        "RECORDING_PAUSE" => Some(TrayEvent::PauseRecording),
        "RECORDING_MUTE" => Some(TrayEvent::MuteRecording),
        "RECORDING_DRAW" => Some(TrayEvent::Draw),
        "CAMERA_BUBBLE" => Some(TrayEvent::ShowCamera(0)),
        "CAMERA_WHOLE" => Some(TrayEvent::ShowCamera(1)),
        "CAMERA_HIDDEN" => Some(TrayEvent::ShowCamera(2)),
        "TAKE_PHOTO" => Some(TrayEvent::TakePhoto),
        "SCAN_DOCUMENT" => Some(TrayEvent::ScanDocument),
        "FIND_PHONE" => Some(TrayEvent::FindPhone),
        "OPEN_LINK" => Some(TrayEvent::OpenLinkOnPhone),
        "PAUSE_NOTIFICATIONS" => Some(TrayEvent::ToggleNotificationsPause),
        "QUIT" => Some(TrayEvent::Quit),
        _ => None,
    }
}

pub struct Tray {
    tooltip: Mutex<String>,
    labels: Mutex<MenuLabels>,
    find_phone_enabled: Mutex<bool>,
    icon_path: PathBuf,
    stop: Arc<AtomicBool>,
    handler: Arc<SharedHandler>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    _sleep_listener: Option<sleep::Listener>,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tray")
            .field("tooltip", &self.tooltip)
            .field("find_phone_enabled", &self.find_phone_enabled)
            .field("icon_path", &self.icon_path)
            .finish()
    }
}

impl Tray {
    pub fn create(
        tooltip: &str,
        labels: MenuLabels,
        handler: impl Fn(TrayEvent) + Send + Sync + 'static,
    ) -> Result<Tray> {
        let icon_path = tray_icon_cache_path();
        if let Err(e) = super::icon::write_png(&icon_path, 32) {
            tracing::debug!(error = %e, path = %icon_path.display(), "could not write tray icon PNG");
        }

        let stop = Arc::new(AtomicBool::new(false));
        let shared_handler = SharedHandler::new(handler);
        let mut threads = Vec::new();
        let mut sleep_listener = None;

        if !cfg!(test) && has_desktop_session() {
            record_foreground_window();

            // 0. Qt QSystemTrayIcon + QMenu on the main GUI thread.
            crate::bridge::native::ffi::linux_tray_setup(
                &icon_path.to_string_lossy(),
                tooltip,
                &labels.open,
                &labels.command_palette,
                &labels.shelf,
                &labels.record_screen,
                &labels.take_photo,
                &labels.scan_document,
                &labels.find_phone,
                &labels.open_link,
                &labels.pause_notifications,
                &labels.quit,
            );
            let stop_clone = Arc::clone(&stop);
            let handler_clone = Arc::clone(&shared_handler);
            if let Ok(handle) = std::thread::Builder::new().name("tray-qt-actions".into()).spawn(move || {
                while !stop_clone.load(Ordering::Acquire) {
                    // The teardown queues an action of its own, which ends the wait.
                    let action = crate::bridge::native::ffi::linux_tray_wait_action(u32::MAX);
                    if stop_clone.load(Ordering::Acquire) {
                        break;
                    }
                    if !action.is_empty()
                        && let Some(ev) = parse_tray_helper_action(&action)
                    {
                        if matches!(
                            ev,
                            TrayEvent::CommandPalette | TrayEvent::TakePhoto | TrayEvent::ScanDocument
                        ) {
                            record_foreground_window();
                        }
                        handler_clone.emit(ev);
                    }
                }
            }) {
                threads.push(handle);
            }

            // 1. System bus org.freedesktop.login1.Manager PrepareForSleep listener via zbus.
            let handler = Arc::clone(&shared_handler);
            sleep_listener = Some(sleep::Listener::start(move |event| handler.emit(event)));

            // 2. Session bus org.freedesktop.portal.Settings SettingChanged listener via zbus.
            spawn_portal_appearance_listener(Arc::clone(&stop), Arc::clone(&shared_handler));
        }

        if !cfg!(test) && has_wayland_display() {
            shortcuts::spawn(Arc::clone(&stop), Arc::clone(&shared_handler));
        } else if let Some(handle) = spawn_x11_hotkey_thread(Arc::clone(&stop), Arc::clone(&shared_handler)) {
            threads.push(handle);
        }

        Ok(Tray {
            tooltip: Mutex::new(tooltip.to_string()),
            labels: Mutex::new(labels),
            find_phone_enabled: Mutex::new(false),
            icon_path,
            stop,
            handler: shared_handler,
            threads: Mutex::new(threads),
            _sleep_listener: sleep_listener,
        })
    }

    pub fn set_tooltip(&self, text: &str) {
        if let Ok(mut guard) = self.tooltip.lock() {
            *guard = text.to_string();
        }
        if !cfg!(test) {
            crate::bridge::native::ffi::linux_tray_set_tooltip(text);
        }
    }

    /// Says Pause or Resume in the menu, whichever comes next.
    pub fn set_notifications_paused(&self, paused: bool) {
        let labels = self.labels.lock().unwrap_or_else(|e| e.into_inner());
        let label = if paused { &labels.resume_notifications } else { &labels.pause_notifications };
        crate::bridge::native::ffi::linux_tray_set_pause_label(label);
    }

    /// Whether "Find my phone" is offered (a phone is paired).
    pub fn set_find_phone_enabled(&self, enabled: bool) {
        if let Ok(mut guard) = self.find_phone_enabled.lock() {
            *guard = enabled;
        }
        if !cfg!(test) {
            crate::bridge::native::ffi::linux_tray_set_find_phone_enabled(enabled);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        wake_hotkey_loop();
        shortcuts::wake();
        self.handler.clear();
        if !cfg!(test) {
            crate::bridge::native::ffi::linux_tray_teardown();
        }
        if let Ok(mut threads) = self.threads.lock() {
            for handle in threads.drain(..) {
                let _ = handle.join();
            }
        }
    }
}
