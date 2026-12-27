// SPDX-License-Identifier: GPL-3.0-or-later
//! The launcher menu's actions and the tray's.

use std::sync::Mutex;

use cxx_qt::CxxQtThread;
use cxx_qt_lib::QString;
use g7link_core::{DeviceId, LinkState};

use super::{
    any_thread::{controller, describe, show_message, toggle_notifications_pause},
    qobject,
};
use crate::{core_host, i18n::tr, state::Changes, sys::tray};

/// Taskbar tasks that came before the window was up, in order.
pub(super) static PENDING_JUMP_TASKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Runs one of the launcher menu's actions (`--task <action>`).
pub fn handle_jump_task(action: &str) {
    let action = action.trim().to_owned();
    if action.is_empty() {
        return;
    }
    // A window of its own, with nothing of the main one's.
    if crate::recorder::run_task(&action) {
        return;
    }
    let Some(qt) = controller() else {
        PENDING_JUMP_TASKS.lock().unwrap_or_else(|e| e.into_inner()).push(action);
        return;
    };
    dispatch_jump_task(&qt, action);
}

pub(super) fn dispatch_jump_task(qt: &CxxQtThread<qobject::AppController>, action: String) {
    let _ = qt.queue(move |mut object| match action.as_str() {
        "send-files" => {
            object.as_mut().set_current_page(QString::from("home"));
            object.as_mut().activate_requested();
            object.file_picker_requested();
        }
        "send-clipboard" => {
            if let Some(device) = selected_device(object.current_device) {
                crate::clipboard::send_now(device);
            } else {
                object.toast(QString::from("No paired phone is connected."));
            }
        }
        "find-phone" => {
            if let Some(device) = selected_device(object.current_device) {
                ring_device(device, true);
            } else {
                object.toast(QString::from("No paired phone is connected."));
            }
        }
        "take-photo" => {
            crate::continuity_camera::start("photo");
        }
        "open-timeline" => {
            object.as_mut().set_current_page(QString::from("timeline"));
            object.activate_requested();
        }
        "open-guide" => {
            object.as_mut().set_current_page(QString::from("guide"));
            object.activate_requested();
        }
        "open-settings" => {
            object.as_mut().set_current_page(QString::from("settings"));
            object.activate_requested();
        }
        // Test hooks for screenshot automation; debug builds only.
        "open-home" if cfg!(debug_assertions) => {
            let dir = &core_host::host().data_dir;
            let _ = crate::settings::Settings::update(dir, |st| st.walkthrough_completed = true);
            core_host::host().hub.changed(Changes::PREFS);
            object.as_mut().set_current_page(QString::from("home"));
            object.activate_requested();
        }
        s if cfg!(debug_assertions) && s.starts_with("page:") => {
            object.as_mut().set_current_page(QString::from(&s["page:".len()..]));
            object.activate_requested();
        }
        s if cfg!(debug_assertions) && s.starts_with("device:") => {
            let name = &s["device:".len()..];
            let row = core_host::host().hub.read(|st| st.devices.iter().position(|d| d.info.name == name));
            if let Some(row) = row {
                object.as_mut().set_current_device(row as i32);
            }
        }
        s if cfg!(debug_assertions) && s.starts_with("walkthrough-step:") => {
            if let Ok(step) = s["walkthrough-step:".len()..].parse::<u8>() {
                let dir = &core_host::host().data_dir;
                let _ = crate::settings::Settings::update(dir, |st| {
                    st.walkthrough_completed = false;
                    st.walkthrough_step = step.min(6);
                });
                core_host::host().hub.changed(Changes::PREFS);
                object.activate_requested();
            }
        }
        s if s.starts_with("learn-more:") => {
            let key = &s["learn-more:".len()..];
            object.as_mut().set_current_page(QString::from("guide"));
            object.as_mut().open_guide_doc(&QString::from(key));
            object.activate_requested();
        }
        s if s.starts_with("show-me:") => {
            let target = &s["show-me:".len()..];
            object.as_mut().set_guide_doc_open(false);
            object.as_mut().trigger_highlight(&QString::from(target));
            object.activate_requested();
        }
        // Test hook for screenshots and theme checks; debug builds only.
        s if cfg!(debug_assertions) && s.starts_with("theme:") => {
            let mode = &s["theme:".len()..];
            let dir = &core_host::host().data_dir;
            // `<theme>` or `<theme>-dark` / `<theme>-light`; plain names are light.
            use crate::settings::{ColorMode, Theme};
            let (name, color) = match mode.rsplit_once('-') {
                Some((name, "dark")) => (name, Some(ColorMode::Dark)),
                Some((name, "light")) => (name, Some(ColorMode::Light)),
                _ => (mode, None),
            };
            let _ = crate::settings::Settings::update(dir, |st| {
                st.theme = Theme::from_str_lossy(name);
                st.color_mode = color.unwrap_or(ColorMode::Light);
            });
            core_host::host().hub.changed(Changes::PREFS);
            object.activate_requested();
        }
        // Test hook for screenshots and theme checks; debug builds only.
        s if cfg!(debug_assertions) && s.starts_with("size:") => {
            let dims = &s["size:".len()..];
            object.as_mut().trigger_highlight(&QString::from(&format!("__size__:{dims}")));
        }
        // Test hook for screenshots and theme checks; debug builds only.
        s if cfg!(debug_assertions) && s.starts_with("grab:") => {
            let path = &s["grab:".len()..];
            object.as_mut().trigger_highlight(&QString::from(&format!("__grab__:{path}")));
        }
        other => {
            tracing::debug!(task = other, "unknown jump list task");
        }
    });
}

/// Formats the tray tooltip summary for a single connected phone: battery level,
/// charging status, and optional Wi-Fi / cellular signal bars.
pub(crate) fn format_tray_device_summary(name: &str, b: &g7link_core::Battery) -> String {
    let charging = if b.charging { ", charging" } else { "" };
    let mut parts = vec![format!("{name} · {}%{charging}", b.level)];
    if let Some(w) = b.wifi_bars {
        parts.push(tr!("App", "Wi-Fi %1/4", w));
    }
    if let Some(c) = b.cell_bars {
        let label = b.cell_type.as_deref().filter(|s| !s.is_empty()).unwrap_or("Cell");
        parts.push(format!("{label} {c}/4"));
    }
    parts.join(" · ")
}

pub(super) fn on_tray_event(qt: &CxxQtThread<qobject::AppController>, event: tray::TrayEvent) {
    match event {
        tray::TrayEvent::Clicked if crate::recorder::is_running() => crate::recorder::open(),
        tray::TrayEvent::Open | tray::TrayEvent::Clicked => {
            let _ = qt.queue(|object| object.activate_requested());
        }
        tray::TrayEvent::CommandPalette => {
            let results = crate::command_palette::open();
            let _ = qt.queue(move |mut object| {
                object.as_mut().set_command_palette_results(QString::from(&results));
                object.as_mut().set_command_palette_open(true);
                object.activate_requested();
            });
        }
        tray::TrayEvent::Shelf => {
            let _ = qt.queue(|object| object.toggle_shelf());
        }
        tray::TrayEvent::Record => crate::recorder::toggle(),
        tray::TrayEvent::PauseRecording => crate::recorder::toggle_pause(),
        tray::TrayEvent::OpenRecorder => crate::recorder::open(),
        tray::TrayEvent::StopRecording => crate::recorder::stop(),
        tray::TrayEvent::MuteRecording => crate::recorder::toggle_mute(),
        tray::TrayEvent::NextCamera => crate::recorder::next_camera(),
        tray::TrayEvent::Draw => crate::recorder::toggle_drawing(),
        tray::TrayEvent::ShowCamera(way) => crate::recorder::show_camera_as(way),
        tray::TrayEvent::TakePhoto => crate::continuity_camera::start("photo"),
        tray::TrayEvent::ScanDocument => crate::continuity_camera::start("scan"),
        tray::TrayEvent::OpenLinkOnPhone => crate::links::open_copied_link_on_phone(),
        tray::TrayEvent::ToggleNotificationsPause => toggle_notifications_pause(),
        tray::TrayEvent::Quit => {
            let _ = qt.queue(|object| object.quit_requested());
        }
        tray::TrayEvent::FindPhone => {
            let phone = core_host::host().hub.read(|s| {
                s.devices
                    .iter()
                    .find(|d| matches!(d.link, LinkState::Online { .. }))
                    .or(s.devices.first())
                    .map(|d| d.id)
            });
            if let Some(phone) = phone {
                ring_device(phone, true);
            }
        }
        tray::TrayEvent::Sleeping => {
            let Some(node) = core_host::node() else { return };
            let (done, told) = std::sync::mpsc::channel::<()>();
            core_host::spawn(async move {
                node.going_to_sleep().await;
                drop(done);
            });
            // The sleep waits for this, so not for long.
            let _ = told.recv_timeout(tray::SLEEP_HOLD);
        }
        tray::TrayEvent::Resumed => {
            tracing::info!("resumed from sleep; reconnecting");
            if let Some(node) = core_host::node() {
                node.woke_up();
                core_host::spawn(async move { node.network_changed().await });
            }
        }
        tray::TrayEvent::AppearanceChanged => {
            let _ = qt.queue(|object| object.refresh_appearance());
        }
    }
}

pub(super) fn ring_device(device: DeviceId, on: bool) {
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        if let Err(e) = node.ring(device, on).await {
            show_message(describe(&e));
        }
    });
}

/// The phone selected in the app. A taskbar task shows no name, so it acts
/// on this one and never on another that happens to be online.
fn selected_device(current_device_idx: i32) -> Option<DeviceId> {
    let idx = current_device_idx.max(0) as usize;
    core_host::host().hub.read(|s| s.devices.get(idx).map(|d| d.id))
}
