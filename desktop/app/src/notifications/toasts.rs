// SPDX-License-Identifier: GPL-3.0-or-later
//! The pop-ups: which notification shows one, what's on it, and what clicking it does.

use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, atomic::Ordering},
};

use g7link_core::{DeviceId, NodeEvent, Notification};

use super::{
    codes::{
        ACTION_COPY_OTP, code_over_bluetooth, copy_otp, maybe_auto_copy_otp, notification_otp, otp_codes,
    },
    dismiss,
    pictures::{on_files_thread, thumb_path},
    quiet::{QUIET_WHEN_LOCKED, SYNC_DND, paused, quiet_device_toasts, stays_quiet},
    run_action,
};
use crate::{
    core_host,
    i18n::tr,
    state::AppRule,
    sys::toast::{self, Toast, ToastEvent},
};

/// Keys that have a toast, per device, so a snapshot can remove the toasts
/// of notifications that went away meanwhile.
static TOASTED: Mutex<Option<HashMap<DeviceId, HashSet<String>>>> = Mutex::new(None);

/// Keys of live notifications that already have a toast with a `<progress>` bar,
/// so subsequent updates call [`toast::update_progress`] in place instead of
/// popping up a new toast.
static LIVE_TOASTS: Mutex<Option<HashSet<(DeviceId, String)>>> = Mutex::new(None);

pub(super) fn toasted<T>(f: impl FnOnce(&mut HashMap<DeviceId, HashSet<String>>) -> T) -> T {
    f(TOASTED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

pub(super) fn live_toasts<T>(f: impl FnOnce(&mut HashSet<(DeviceId, String)>) -> T) -> T {
    f(LIVE_TOASTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new))
}

/// Shows, updates or removes toasts after an event, on the files thread:
/// after the icon and picture they show are written.
pub fn update_toasts(event: &NodeEvent) {
    let for_toasts = matches!(
        event,
        NodeEvent::NotificationPosted { .. }
            | NodeEvent::NotificationRemoved { .. }
            | NodeEvent::NotificationsReset { .. }
            | NodeEvent::PhoneToggles { .. }
            | NodeEvent::DeviceRemoved(_)
    );
    if for_toasts {
        let event = for_toast(event);
        on_files_thread(move || toasts_after(&event));
    }
    if let NodeEvent::OneTimeCode { device, code, source } = event {
        let (device, code, source) = (*device, code.clone(), source.clone());
        on_files_thread(move || code_over_bluetooth(device, &code, source.as_deref()));
    }
}

/// `event` as its toasts need it: they show icons and pictures from the files
/// those were written to, so the job doesn't keep the notifications' own.
pub(super) fn for_toast(event: &NodeEvent) -> NodeEvent {
    fn strip(n: &mut Notification) {
        n.icon = None;
        n.image = None;
    }
    let mut event = event.clone();
    match &mut event {
        NodeEvent::NotificationPosted { notification, .. } => strip(notification),
        NodeEvent::NotificationsReset { items, .. } => items.iter_mut().for_each(strip),
        _ => {}
    }
    event
}

fn toasts_after(event: &NodeEvent) {
    match event {
        NodeEvent::NotificationPosted { device, notification } => show(*device, notification),
        NodeEvent::NotificationRemoved { device, key } => {
            toasted(|t| t.get_mut(device).map(|keys| keys.remove(key)));
            live_toasts(|l| l.remove(&(*device, key.clone())));
            otp_codes(|c| c.remove(&(*device, key.clone())));
            toast::remove(&device.to_string(), key);
        }
        NodeEvent::NotificationsReset { device, items } => {
            for n in items {
                if let Some(code) = notification_otp(n) {
                    otp_codes(|c| c.insert((*device, n.key.clone()), code));
                }
            }
            let keep: HashSet<&str> = items.iter().map(|n| n.key.as_str()).collect();
            let gone: Vec<String> = toasted(|t| {
                let keys = t.entry(*device).or_default();
                let gone = keys.iter().filter(|k| !keep.contains(k.as_str())).cloned().collect();
                keys.retain(|k| keep.contains(k.as_str()));
                gone
            });
            live_toasts(|l| l.retain(|(d, k)| d != device || keep.contains(k.as_str())));
            otp_codes(|c| c.retain(|(d, k), _| d != device || keep.contains(k.as_str())));
            for key in gone {
                toast::remove(&device.to_string(), &key);
            }
        }
        NodeEvent::PhoneToggles { device, toggles } => {
            if SYNC_DND.load(Ordering::Relaxed) && toggles.dnd {
                quiet_device_toasts(*device);
            }
        }
        NodeEvent::DeviceRemoved(device) => {
            toasted(|t| t.remove(device));
            live_toasts(|l| l.retain(|(d, _)| d != device));
            otp_codes(|c| c.retain(|(d, _), _| d != device));
            toast::remove_device(&device.to_string());
        }
        _ => {}
    }
}

pub(super) fn live_toast_progress(n: &Notification) -> Option<toast::Progress> {
    let live = n.live.as_ref()?;
    let status = live
        .chip
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(n.text.as_deref().filter(|s| !s.is_empty()))
        .unwrap_or("Live")
        .to_owned();
    let (value, label) = if live.indeterminate {
        (None, String::new())
    } else if let (Some(progress), Some(max)) = (live.progress, live.max)
        && max > 0
    {
        let ratio = (f64::from(progress) / f64::from(max)).clamp(0.0, 1.0);
        let pct = ((ratio * 100.0).round() as u32).min(100);
        (Some(ratio), format!("{pct}%"))
    } else {
        (None, live.chip.clone().unwrap_or_default())
    };
    Some(toast::Progress { status, value, label })
}

/// Whether a post pops up on the PC. A quiet update of one already shown
/// changes only the feed: WhatsApp re-posts its other chats each time a
/// message arrives, Android keeps those quiet, and GNOME would show every
/// replaced notification again. A live one (a timer, a download) updates its
/// pop-up in place.
pub(super) fn pops_up(silent: bool, live: bool, already_shown: bool) -> bool {
    live || !(silent && already_shown)
}

fn show(device: DeviceId, n: &Notification) {
    // Cleared here already: the same post sent again doesn't pop up again.
    if core_host::host().hub.read(|s| s.is_cleared(device, n)) {
        return;
    }
    let already_shown = toasted(|t| t.get(&device).is_some_and(|keys| keys.contains(&n.key)));
    if !pops_up(n.silent, n.live.is_some(), already_shown) {
        return;
    }
    let otp = notification_otp(n);
    let copied = otp.as_deref().is_some_and(|code| {
        otp_codes(|c| c.insert((device, n.key.clone()), code.to_owned()));
        maybe_auto_copy_otp(code)
    });
    let (several_phones, device_name, icon, rule, image, phone_dnd) = core_host::host().hub.read(|s| {
        let dnd = s.toggles.get(&device).is_some_and(|t| t.dnd);
        (
            s.devices.len() > 1,
            s.name_of(&device),
            s.app_icons.get(&n.app).cloned(),
            s.app_rule(&n.app),
            s.notification_images.get(&(device, n.key.clone())).cloned(),
            dnd,
        )
    });
    // The user chose no pop-ups (or nothing at all) for this app, or the phone
    // is in Do Not Disturb while DND quieting is turned on.
    if rule != AppRule::Show || (SYNC_DND.load(Ordering::Relaxed) && phone_dnd) {
        return;
    }
    if stays_quiet(paused(), QUIET_WHEN_LOCKED.load(Ordering::Relaxed), crate::sys::session_locked) {
        return;
    }
    let progress = live_toast_progress(n);
    let id = (device, n.key.clone());
    if let Some(prog) = &progress {
        let already_shown = live_toasts(|l| l.contains(&id));
        if already_shown {
            toast::update_progress(&device.to_string(), &n.key, prog.clone());
            return;
        }
    } else {
        live_toasts(|l| l.remove(&id));
    }
    let mut actions: Vec<(String, String)> = Vec::new();
    if copied {
        actions.push((ACTION_COPY_OTP.to_owned(), tr!("Notifications", "Copy again")));
    } else if otp.is_some() {
        actions.push((ACTION_COPY_OTP.to_owned(), tr!("Notifications", "Copy code")));
    }
    actions.extend(n.actions.iter().filter(|a| !a.reply).map(|a| (a.id.clone(), a.title.clone())));
    let reply = n.actions.iter().find(|a| a.reply);
    let phone = device_name.filter(|_| several_phones);
    let from = toast_title(n.title.as_deref(), &n.app_name, phone.as_deref());
    // A copied code is what matters: the toast says it's ready to paste, and from whom.
    let (title, body) = match otp.as_deref().filter(|_| copied) {
        Some(code) => (
            tr!("Notifications", "Code %1 copied", code),
            tr!("Notifications", "Press Ctrl+V to paste · %1", from),
        ),
        None => (from, n.text.clone().unwrap_or_default()),
    };
    let toast = Toast {
        device: device.to_string(),
        key: n.key.clone(),
        title,
        body,
        attribution: n.app_name.clone(),
        icon,
        // A square slot: the square version when it's made, so it isn't squeezed.
        image: image.map(|p| Some(thumb_path(&p)).filter(|t| t.exists()).unwrap_or(p)),
        actions,
        reply: reply.map(|a| (a.id.clone(), a.title.clone())),
        silent: n.silent,
        progress: progress.clone(),
        call: false,
    };
    toasted(|t| t.entry(device).or_default().insert(n.key.clone()));
    if progress.is_some() {
        live_toasts(|l| l.insert(id));
    }
    toast::show(toast);
}

/// A phone notification's title on the PC: who or what it's about, or the
/// app when it has no title, then the phone when more than one is paired.
pub(super) fn toast_title(title: Option<&str>, app_name: &str, phone: Option<&str>) -> String {
    let main = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(app_name.trim());
    match phone.map(str::trim).filter(|p| !p.is_empty()) {
        Some(phone) => format!("{main} · {phone}"),
        None => main.to_owned(),
    }
}

/// What the user did with a toast.
pub fn on_toast(event: ToastEvent) {
    // Received-file toasts: open the file, or show it in its folder.
    match &event {
        ToastEvent::Opened { device, key } if device == crate::transfers::TOAST_GROUP => {
            return crate::transfers::open(std::path::Path::new(key));
        }
        ToastEvent::Action { device, key, action } if device == crate::transfers::TOAST_GROUP => {
            if action == crate::transfers::ACTION_ACCEPT {
                return crate::transfers::accept(key.strip_prefix("req:").unwrap_or(key));
            }
            if action == crate::transfers::ACTION_DECLINE {
                return crate::transfers::cancel(key.strip_prefix("req:").unwrap_or(key));
            }
            if action == crate::transfers::ACTION_OPEN {
                return crate::transfers::open(std::path::Path::new(key));
            }
            return crate::transfers::show_in_folder(std::path::Path::new(key));
        }
        ToastEvent::Dismissed { device, .. } if device == crate::transfers::TOAST_GROUP => return,
        // Sends from Explorer: open the app, or cancel.
        ToastEvent::Action { device, key, action } if device == crate::send_to::TOAST_GROUP => {
            if action == crate::send_to::ACTION_CANCEL {
                crate::transfers::cancel(key);
            }
            return;
        }
        ToastEvent::Dismissed { device, .. } if device == crate::send_to::TOAST_GROUP => return,
        // An update, or that it's installed: its dialog, where the user decides.
        ToastEvent::Opened { device, key } | ToastEvent::Action { device, key, .. }
            if device == crate::updater::TOAST_GROUP =>
        {
            if key == crate::updater::KEY_FAILED {
                return crate::bridge::app::request_activation();
            }
            return crate::bridge::app::show_update();
        }
        ToastEvent::Dismissed { device, .. } if device == crate::updater::TOAST_GROUP => return,
        // New photos: open, save or copy one.
        ToastEvent::Opened { device, key } if device == crate::photos::TOAST_GROUP => {
            return crate::photos::on_toast(key, None);
        }
        ToastEvent::Action { device, key, action } if device == crate::photos::TOAST_GROUP => {
            return crate::photos::on_toast(key, Some(action));
        }
        ToastEvent::Dismissed { device, .. } if device == crate::photos::TOAST_GROUP => return,
        // The hotspot offer: use it, or not for a while.
        ToastEvent::Opened { device, .. } | ToastEvent::Action { device, .. }
            if device == crate::hotspot::TOAST_GROUP =>
        {
            return crate::hotspot::on_toast(false);
        }
        ToastEvent::Dismissed { device, .. } if device == crate::hotspot::TOAST_GROUP => {
            return crate::hotspot::on_toast(true);
        }
        // Calls: answer, decline or silence; dismissing only hides it.
        ToastEvent::Action { device, key, action } if device == crate::calls::TOAST_GROUP => {
            return crate::calls::on_toast(key, action);
        }
        ToastEvent::Dismissed { device, .. } if device == crate::calls::TOAST_GROUP => return,
        ToastEvent::Dismissed { device, .. } | ToastEvent::Action { device, .. }
            if device == crate::battery::TOAST_GROUP || device == crate::update_relay::TOAST_GROUP =>
        {
            return;
        }
        // A phone's screenshot or recording of this screen: Stop ends a recording.
        ToastEvent::Action { device, action, .. } if device == crate::pc_capture::TOAST_GROUP => {
            if action == crate::pc_capture::ACTION_STOP {
                crate::pc_capture::stop_from_pc();
            }
            return;
        }
        ToastEvent::Dismissed { device, .. } if device == crate::pc_capture::TOAST_GROUP => return,
        // The user's own recording: Pause, Resume and Stop.
        ToastEvent::Opened { device, .. } if device == crate::recorder::TOAST_GROUP => {
            return crate::recorder::on_toast(None);
        }
        ToastEvent::Action { device, action, .. } if device == crate::recorder::TOAST_GROUP => {
            return crate::recorder::on_toast(Some(action.as_str()));
        }
        ToastEvent::Dismissed { device, .. } if device == crate::recorder::TOAST_GROUP => return,
        // A link a phone sent: only Open opens it.
        ToastEvent::Action { device, key, action } if device == crate::links::PROMPT_GROUP => {
            return crate::links::on_prompt(key, Some(action.as_str()));
        }
        ToastEvent::Opened { device, key } | ToastEvent::Dismissed { device, key }
            if device == crate::links::PROMPT_GROUP =>
        {
            return crate::links::on_prompt(key, None);
        }
        ToastEvent::Action { device, action, .. } if device == crate::clipboard::TOAST_GROUP => {
            if action == crate::clipboard::ACTION_CLIP_SUGGESTION {
                crate::clipboard::run_last_suggestion();
            }
            return;
        }
        ToastEvent::Dismissed { device, .. } if device == crate::clipboard::TOAST_GROUP => return,
        _ => {}
    }
    match event {
        ToastEvent::Opened { device, key } => {
            if let Ok(dev) = device.parse::<DeviceId>() {
                let app_target = core_host::host().hub.read(|s| {
                    let can_open = s.matrices.get(&dev).and_then(|m| m.state("mirroring.app_windows"))
                        == Some(g7link_core::FeatureState::Available);
                    if !can_open {
                        return None;
                    }
                    s.notifications
                        .iter()
                        .find(|n| n.device == dev && n.notification.key == key)
                        .map(|n| (n.notification.app.clone(), n.notification.app_name.clone()))
                        .or_else(|| {
                            s.history
                                .iter()
                                .find(|h| h.device == dev && h.notification.key == key)
                                .map(|h| (h.notification.app.clone(), h.notification.app_name.clone()))
                        })
                        .filter(|(pkg, _)| !pkg.is_empty())
                });
                if let Some((pkg, app_name)) = app_target {
                    let label = if app_name.is_empty() { pkg.clone() } else { app_name };
                    crate::mirror::start_app(dev, pkg, label);
                    return;
                }
            }
            crate::bridge::app::request_activation();
        }
        ToastEvent::Action { device, key, action } if action == ACTION_COPY_OTP => {
            if let Ok(dev) = device.parse::<DeviceId>() {
                let code = otp_codes(|c| c.get(&(dev, key.clone())).cloned()).or_else(|| {
                    core_host::host().hub.read(|s| {
                        s.notifications
                            .iter()
                            .find(|n| n.device == dev && n.notification.key == key)
                            .and_then(|n| notification_otp(&n.notification))
                    })
                });
                if let Some(code) = code {
                    copy_otp(&code);
                }
            }
        }
        ToastEvent::Action { device, key, action } => run_action(&device, key, action, None),
        ToastEvent::Reply { device, key, action, text } => run_action(&device, key, action, Some(text)),
        ToastEvent::Dismissed { device, key } => dismiss(&device, key),
    }
}

/// Whether what [`on_toast`] does with `event` shows a window of this app,
/// which takes the click's activation token. Buttons act without one, except
/// the update's Open, and so do the hotspot offer and a link's prompt when
/// they're clicked.
pub fn opens_window(event: &ToastEvent) -> bool {
    match event {
        ToastEvent::Opened { device, .. } => {
            device != crate::hotspot::TOAST_GROUP && device != crate::links::PROMPT_GROUP
        }
        ToastEvent::Action { device, .. } => device == crate::updater::TOAST_GROUP,
        ToastEvent::Reply { .. } | ToastEvent::Dismissed { .. } => false,
    }
}
