// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rest of the app asks of the window, from any thread: to show itself, a page
//! or a message, and to quit.

use std::sync::{Mutex, OnceLock, atomic::Ordering};

use cxx_qt::CxxQtThread;
use cxx_qt_lib::QString;
use g7link_core::{DeviceId, Error, LinkState, Side};

use super::qobject;
use crate::{core_host, i18n::tr};

/// The controller's thread handle, so other threads (second launch) can
/// reach it.
pub(super) static CONTROLLER: OnceLock<Mutex<Option<CxxQtThread<qobject::AppController>>>> = OnceLock::new();
pub(super) static QUIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) static UI_CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Debug, Clone)]
pub(super) enum ToastAction {
    ClipSuggestion,
    UndoQueuedSend {
        device: DeviceId,
        item_id: Option<String>,
    },
    /// Puts the notifications just dismissed back in the PC's feed.
    UndoDismiss,
}

pub(super) static LAST_TOAST_ACTION: OnceLock<Mutex<Option<ToastAction>>> = OnceLock::new();

fn set_last_toast_action(action: Option<ToastAction>) {
    *LAST_TOAST_ACTION.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner()) = action;
}

pub(super) fn controller() -> Option<CxxQtThread<qobject::AppController>> {
    CONTROLLER.get()?.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Asks the app to quit (from any thread), as Quit in the tray does.
pub fn request_quit() {
    QUIT_REQUESTED.store(true, Ordering::Release);
    if let Some(qt) = controller() {
        let _ = qt.queue(|object| object.quit_requested());
    }
}

/// Marks this run as `--ui-check`, so the main window tours every screen.
pub fn set_ui_check() {
    UI_CHECK.store(true, Ordering::Release);
}

/// Whether [`request_quit`] has already been called (for example by a signal
/// arriving while the QML engine is still loading).
pub fn is_quit_requested() -> bool {
    QUIT_REQUESTED.load(Ordering::Acquire)
}

/// Shows the main window on `page` (from any thread).
pub(crate) fn show_page(page: &'static str) {
    if let Some(qt) = controller() {
        let _ = qt.queue(move |mut object| {
            object.as_mut().set_current_page(QString::from(page));
            object.activate_requested();
        });
    }
}

/// Asks the UI to show the main window (from any thread).
pub fn request_activation() {
    if let Some(qt) = controller() {
        let _ = qt.queue(|object| object.activate_requested());
    }
}

/// Shows the main window with the update's dialog (from any thread).
pub(crate) fn show_update() {
    if let Some(qt) = controller() {
        let _ = qt.queue(|mut object| {
            object.as_mut().activate_requested();
            object.update_requested();
        });
    }
}

/// Pauses or resumes pop-ups for phone notifications (from any thread).
pub(crate) fn toggle_notifications_pause() {
    if let Some(qt) = controller() {
        let _ = qt.queue(|object| object.toggle_notifications_paused());
    }
}

/// Shows a short message in the app (from any thread).
pub(crate) fn show_message(message: impl Into<String>) {
    let message = message.into();
    set_last_toast_action(None);
    if let Some(qt) = controller() {
        let _ = qt.queue(move |object| object.toast(QString::from(&message)));
    }
}

/// Says notifications were dismissed, with Undo (from any thread).
pub(crate) fn show_dismissed(message: impl Into<String>) {
    let message = message.into();
    set_last_toast_action(Some(ToastAction::UndoDismiss));
    if let Some(qt) = controller() {
        let undo = tr!("App", "Undo");
        let _ =
            qt.queue(move |object| object.toast_with_action(QString::from(&message), QString::from(&undo)));
    }
}

/// Shows a short message with a context action chip in the app (from any thread).
pub(crate) fn show_message_with_action(message: impl Into<String>, action_label: impl Into<String>) {
    let message = message.into();
    let action_label = action_label.into();
    set_last_toast_action(Some(ToastAction::ClipSuggestion));
    if let Some(qt) = controller() {
        let _ = qt.queue(move |object| {
            object.toast_with_action(QString::from(&message), QString::from(&action_label));
        });
    }
}

/// When `device` is currently offline, shows `"{device_name} is offline. Will send when it's back."`
/// with an `"Undo"` button that cancels the queued item, and returns `true`.
/// Returns `false` if `device` is currently online.
pub(crate) fn show_offline_queued_toast(device: DeviceId, item_id: Option<String>) -> bool {
    let (online, device_name) = core_host::host().hub.read(|s| {
        let online = s.devices.iter().any(|d| d.id == device && matches!(d.link, LinkState::Online { .. }));
        let name = s.name_of(&device).unwrap_or_else(|| tr!("App", "Your phone"));
        (online, name)
    });
    if online {
        return false;
    }
    let resolved_item_id = item_id.or_else(|| {
        core_host::node().and_then(|n| n.latest_queued_id_for_peer(device)).or_else(|| {
            core_host::host().hub.read(|s| {
                s.send_queue
                    .iter()
                    .rev()
                    .find(|i| {
                        i.peer == device
                            && matches!(
                                i.status,
                                g7link_core::QueueStatus::Waiting | g7link_core::QueueStatus::Sending
                            )
                    })
                    .map(|i| i.id.clone())
            })
        })
    });
    set_last_toast_action(Some(ToastAction::UndoQueuedSend { device, item_id: resolved_item_id }));
    let message = tr!("App", "%1 is offline. Will send when it's back.", device_name);
    let undo = tr!("App", "Undo");
    if let Some(qt) = controller() {
        let _ = qt.queue(move |object| {
            object.toast_with_action(QString::from(&message), QString::from(&undo));
        });
    }
    true
}

/// Opens the Calls page dialer with `number` filled in (without placing the call).
pub(crate) fn open_dialer(device: DeviceId, number: &str) {
    let number = number.trim().to_owned();
    if number.is_empty() {
        return;
    }
    let idx = core_host::host().hub.read(|s| {
        s.devices
            .iter()
            .position(|d| d.id == device && matches!(d.link, LinkState::Online { .. }))
            .or_else(|| s.devices.iter().position(|d| matches!(d.link, LinkState::Online { .. })))
            .or_else(|| s.devices.iter().position(|d| d.id == device))
    });
    if let Some(qt) = controller() {
        let _ = qt.queue(move |mut object| {
            if let Some(idx) = idx {
                object.as_mut().set_current_device(idx as i32);
            }
            object.as_mut().set_pending_dial(QString::from(&number));
            object.as_mut().set_current_page(QString::from("calls"));
            object.activate_requested();
        });
    }
}

/// Explains a failed command in a sentence the user understands.
pub(crate) fn describe(error: &Error) -> String {
    match error {
        Error::Offline => tr!("Errors", "The device isn't connected right now."),
        Error::NotPaired => tr!("Errors", "That device isn't paired anymore."),
        Error::Timeout => tr!("Errors", "The device didn't answer in time."),
        Error::Denied | Error::Declined => tr!("Errors", "The device declined."),
        Error::Unsupported => tr!("Errors", "The device's app doesn't support that yet."),
        // The other device has too much in flight right now.
        Error::Busy => tr!("Errors", "The device is busy. Try again in a moment."),
        Error::VersionTooOld { side: Side::Remote } => tr!("Errors", "Update G7 Link on the device."),
        Error::VersionTooOld { side: Side::Local } => tr!("Errors", "Update G7 Link on this PC."),
        Error::QueueFull(msg) => msg.clone(),
        other => tr!("Errors", "Something went wrong: %1", other),
    }
}
