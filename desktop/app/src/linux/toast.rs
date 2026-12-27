// SPDX-License-Identifier: GPL-3.0-or-later
//! Phone notifications as Freedesktop desktop notifications on Linux, with
//! action buttons, inline replies, progress updates, and D-Bus signal routing.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

mod message;
mod session;
mod signals;
#[cfg(test)]
mod tests;
mod toaster;

use message::{close_dbus_notification, format_body, format_summary, send_notification};
use session::capabilities;
pub use session::enabled;
pub(in crate::sys) use signals::is_activation_token;
use signals::monitor_loop;
use toaster::{EventCallback, ToastSnapshot, Toaster};

pub const CALL_ANSWER: &str = "answer";
pub const CALL_DECLINE: &str = "decline";
pub const CALL_END: &str = "end";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastEvent {
    Opened { device: String, key: String },
    Action { device: String, key: String, action: String },
    Reply { device: String, key: String, action: String, text: String },
    Dismissed { device: String, key: String },
}

#[derive(Clone)]
pub struct Toast {
    pub device: String,
    pub key: String,
    pub title: String,
    pub body: String,
    pub attribution: String,
    pub icon: Option<PathBuf>,
    pub image: Option<PathBuf>,
    pub actions: Vec<(String, String)>,
    pub reply: Option<(String, String)>,
    pub silent: bool,
    pub progress: Option<Progress>,
    pub call: bool,
}

impl fmt::Debug for Toast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Toast")
            .field("device", &self.device)
            .field("key", &self.key)
            .field("title", &"<redacted>")
            .field("title_len", &self.title.len())
            .field("body", &"<redacted>")
            .field("body_len", &self.body.len())
            .field("attribution", &self.attribution)
            .field("icon", &self.icon)
            .field("image", &self.image)
            .field("actions", &self.actions.len())
            .field("reply", &self.reply.is_some())
            .field("silent", &self.silent)
            .field("progress", &self.progress)
            .field("call", &self.call)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub status: String,
    pub value: Option<f64>,
    pub label: String,
}

enum WorkerCommand {
    Show(Box<Toast>),
    UpdateProgress { device: String, key: String, progress: Progress },
    Remove { device: String, key: String },
    RemoveDevice { device: String },
}

static TOASTER: OnceLock<Mutex<Toaster>> = OnceLock::new();
static WORKER_TX: OnceLock<mpsc::Sender<WorkerCommand>> = OnceLock::new();
static MONITOR_STARTED: OnceLock<()> = OnceLock::new();

pub fn start<F>(icon: PathBuf, on_event: F)
where
    F: Fn(ToastEvent) + Send + Sync + 'static,
{
    if cfg!(test) {
        if !icon.exists() {
            if let Some(parent) = icon.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = super::icon::write_png(&icon, 64);
        }
    } else {
        let bg_icon = icon.clone();
        let _ = std::thread::Builder::new().name("toast-icon".into()).spawn(move || {
            if !bg_icon.exists() {
                if let Some(parent) = bg_icon.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = super::icon::write_png(&bg_icon, 128);
            }
        });
    }

    let callback: EventCallback = Arc::new(on_event);
    if let Some(mutex) = TOASTER.get() {
        if let Ok(mut guard) = mutex.lock() {
            guard.icon = icon;
            guard.on_event = Some(callback);
        }
    } else {
        let _ = TOASTER.set(Mutex::new(Toaster::new(icon, Some(callback))));
    }

    if !cfg!(test) {
        WORKER_TX.get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            let _ = std::thread::Builder::new().name("toasts-worker".into()).spawn(move || worker_loop(rx));
            tx
        });
        MONITOR_STARTED.get_or_init(|| {
            let _ = std::thread::Builder::new().name("toasts-monitor".into()).spawn(monitor_loop);
        });
    }
    crate::pc_notifications::start_listener();
}

fn dispatch(cmd: WorkerCommand) {
    if !cfg!(test)
        && let Some(tx) = WORKER_TX.get()
    {
        match tx.send(cmd) {
            Ok(()) => return,
            Err(e) => {
                execute_command(e.0);
                return;
            }
        }
    }
    execute_command(cmd);
}

fn worker_loop(rx: mpsc::Receiver<WorkerCommand>) {
    while let Ok(cmd) = rx.recv() {
        execute_command(cmd);
    }
}

fn execute_command(cmd: WorkerCommand) {
    match cmd {
        WorkerCommand::Show(toast) => execute_show(*toast),
        WorkerCommand::UpdateProgress { device, key, progress } => {
            execute_update_progress(&device, &key, progress);
        }
        WorkerCommand::Remove { device, key } => execute_remove(&device, &key),
        WorkerCommand::RemoveDevice { device } => execute_remove_device(&device),
    }
}

pub fn show(toast: Toast) {
    if toast.device.trim().is_empty() || toast.key.trim().is_empty() {
        return;
    }
    dispatch(WorkerCommand::Show(Box::new(toast)));
}

fn execute_show(toast: Toast) {
    // GNOME draws only the image hints for an app that has windows, so the
    // phone app's icon goes there when the notification has no picture.
    let image_str = toast.image.as_ref().or(toast.icon.as_ref()).map(|p| p.to_string_lossy().to_string());
    let title = format_summary(&toast.title, &toast.attribution);
    let markup = capabilities().body_markup;
    let body = format_body(&toast.body, toast.progress.as_ref(), markup);

    let Some(mutex) = TOASTER.get() else {
        let icon_str = toast
            .icon
            .as_ref()
            .or(toast.image.as_ref())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let _ = send_notification(
            0,
            &icon_str,
            image_str.as_deref(),
            &title,
            &body,
            &toast.actions,
            toast.reply.as_ref(),
            toast.progress.as_ref(),
            toast.silent,
            toast.call,
        );
        return;
    };

    // Hold the TOASTER lock across `send_notification` and `record_shown` on the worker
    // thread so a fast `ActionInvoked` or `NotificationClosed` signal in `monitor_loop()`
    // can never race ahead of `record_shown`.
    let Ok(mut guard) = mutex.lock() else {
        return;
    };
    let replaces_id = guard.active_ids.get(&(toast.device.clone(), toast.key.clone())).copied().unwrap_or(0);
    let chosen_icon =
        toast.icon.clone().or_else(|| toast.image.clone()).unwrap_or_else(|| guard.icon.clone());
    let icon_str = chosen_icon.to_string_lossy().to_string();

    let notified_id = send_notification(
        replaces_id,
        &icon_str,
        image_str.as_deref(),
        &title,
        &body,
        &toast.actions,
        toast.reply.as_ref(),
        toast.progress.as_ref(),
        toast.silent,
        toast.call,
    );

    let id = notified_id.unwrap_or_else(|| {
        if replaces_id != 0 {
            replaces_id
        } else {
            guard.next_fallback_id += 1;
            guard.next_fallback_id
        }
    });
    let snapshot = ToastSnapshot {
        title: toast.title,
        body: toast.body,
        attribution: toast.attribution,
        icon_path: icon_str,
        image_path: image_str,
        actions: toast.actions,
        reply: toast.reply,
        silent: toast.silent,
        call: toast.call,
    };
    guard.record_shown(toast.device, toast.key, id, snapshot);
}

pub fn update_progress(device: &str, key: &str, progress: Progress) {
    dispatch(WorkerCommand::UpdateProgress { device: device.to_string(), key: key.to_string(), progress });
}

fn execute_update_progress(device: &str, key: &str, progress: Progress) {
    let Some(mutex) = TOASTER.get() else {
        return;
    };
    let Ok(mut guard) = mutex.lock() else {
        return;
    };
    let target = (device.to_string(), key.to_string());
    let Some(&replaces_id) = guard.active_ids.get(&target) else {
        return;
    };
    let Some(snapshot) = guard.snapshots.get(&target).cloned() else {
        return;
    };

    let summary = format_summary(&snapshot.title, &snapshot.attribution);
    let markup = capabilities().body_markup;
    let body = format_body(&snapshot.body, Some(&progress), markup);

    let new_id = send_notification(
        replaces_id,
        &snapshot.icon_path,
        snapshot.image_path.as_deref(),
        &summary,
        &body,
        &snapshot.actions,
        snapshot.reply.as_ref(),
        Some(&progress),
        true,
        snapshot.call,
    );

    if let Some(id) = new_id
        && id != replaces_id
    {
        guard.record_shown(device.to_string(), key.to_string(), id, snapshot);
    }
}

pub fn remove(device: &str, key: &str) {
    dispatch(WorkerCommand::Remove { device: device.to_string(), key: key.to_string() });
}

fn execute_remove(device: &str, key: &str) {
    let Some(mutex) = TOASTER.get() else {
        return;
    };
    let id = {
        let Ok(mut guard) = mutex.lock() else {
            return;
        };
        guard.take_by_target(device, key)
    };
    if let Some(id) = id {
        close_dbus_notification(id);
    }
}

pub fn remove_device(device: &str) {
    dispatch(WorkerCommand::RemoveDevice { device: device.to_string() });
}

fn execute_remove_device(device: &str) {
    let Some(mutex) = TOASTER.get() else {
        return;
    };
    let ids = {
        let Ok(mut guard) = mutex.lock() else {
            return;
        };
        guard.take_by_device(device)
    };
    for id in ids {
        close_dbus_notification(id);
    }
}

pub fn unregister() {
    execute_unregister();
}

fn execute_unregister() {
    let Some(mutex) = TOASTER.get() else {
        return;
    };
    let ids = {
        let Ok(mut guard) = mutex.lock() else {
            return;
        };
        guard.clear_all()
    };
    for id in ids {
        close_dbus_notification(id);
    }
}
