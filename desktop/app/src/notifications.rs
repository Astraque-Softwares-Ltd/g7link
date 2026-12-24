// SPDX-License-Identifier: GPL-3.0-or-later
//! Phone notifications on this PC: app icons are saved for QML and toasts,
//! notifications become desktop notifications (removed again when the phone clears
//! them), and what the user does with a toast or the feed goes back to the
//! phone.

use g7link_core::{DeviceId, Error, NodeEvent};

use crate::{
    core_host,
    i18n::tr,
    state::{AppRule, Changes},
    sys::toast,
};

mod codes;
mod pictures;
mod quiet;
#[cfg(test)]
mod tests;
mod toasts;

use codes::otp_codes;
pub use codes::{auto_copy_otp_enabled, copy_otp, maybe_auto_copy_otp, notification_otp, set_auto_copy_otp};
pub(crate) use pictures::images_dir;
pub use pictures::{cached_image_bytes, clear_cached_images, prune_images};
use pictures::{icons_of, on_files_thread, pictures_of, wanted_pictures, write_icons, write_pictures};
pub use quiet::{
    paused, set_hold_when_locked, set_paused, set_quiet_when_locked, set_sync_dnd, start_lock_watch,
};
use toasts::{live_toasts, toasted};
pub use toasts::{on_toast, opens_window, update_toasts};

/// Folds an event into the hub. Icons and pictures not saved yet are written
/// on the files thread, and show once they're there.
pub fn apply(event: &NodeEvent) {
    let (icons, new_icons) = icons_of(event);
    let (mut without_pictures, pictures) = pictures_of(event);
    // Under the lock the written pictures are shown with, so an older one
    // can't land after this.
    let write_waiting = wanted_pictures(|wanted| {
        if let NodeEvent::DeviceRemoved(id) = event {
            wanted.wanted.retain(|(device, _), _| device != id);
        }
        for (key, _) in &without_pictures {
            wanted.wanted.remove(key);
        }
        for picture in pictures {
            let key = picture.key.clone();
            if !wanted.want(picture) {
                wanted.wanted.remove(&key);
                without_pictures.push((key, None));
            }
        }
        core_host::host().hub.update(|s| {
            let mut changes = Changes::NONE;
            for (app, path) in icons {
                changes |= s.set_app_icon(&app, path);
            }
            changes |= s.apply_with_images(event, without_pictures);
            changes
        });
        // One job writes all that wait: a later post's picture replaces an
        // earlier one still waiting rather than queueing behind it.
        let write = !wanted.queued && wanted.waiting() > 0;
        wanted.queued |= write;
        write
    });
    if !new_icons.is_empty() || write_waiting {
        on_files_thread(move || {
            write_icons(new_icons);
            if write_waiting {
                write_pictures();
            }
        });
    }
}

/// Sets what an app's notifications do on this PC. Pop-ups it no longer
/// gets are taken away.
pub fn set_app_rule(app: &str, rule: AppRule) {
    let hub = &core_host::host().hub;
    hub.update(|s| s.set_app_rule(app, rule));
    if rule == AppRule::Show {
        return;
    }
    let shown: Vec<(DeviceId, String)> = hub.read(|s| {
        s.notifications
            .iter()
            .filter(|n| n.notification.app == app)
            .map(|n| (n.device, n.notification.key.clone()))
            .collect()
    });
    for (device, key) in shown {
        toasted(|t| t.get_mut(&device).map(|keys| keys.remove(&key)));
        live_toasts(|l| l.remove(&(device, key.clone())));
        toast::remove(&device.to_string(), &key);
    }
}

/// Dismisses a phone notification there (and here right away).
pub fn dismiss(device: &str, key: String) {
    let (Ok(device), Some(node)) = (device.parse::<DeviceId>(), core_host::node()) else { return };
    core_host::host().hub.update(|s| {
        s.mark_cleared(device, &key);
        s.apply(&NodeEvent::NotificationRemoved { device, key: key.clone() })
    });
    toasted(|t| t.get_mut(&device).map(|keys| keys.remove(&key)));
    live_toasts(|l| l.remove(&(device, key.clone())));
    otp_codes(|c| c.remove(&(device, key.clone())));
    toast::remove(&device.to_string(), &key);
    core_host::spawn(async move {
        if let Err(e) = node.dismiss_notification(device, key).await {
            report(&e);
        }
    });
}

/// Runs a notification's action on the phone (`reply` for a reply action).
pub fn run_action(device: &str, key: String, action: String, reply: Option<String>) {
    let (Ok(device), Some(node)) = (device.parse::<DeviceId>(), core_host::node()) else { return };
    let hub = &core_host::host().hub;
    // A reply shows under its notification right away, faded until the
    // phone has taken it.
    if let Some(text) = &reply {
        hub.update(|s| s.reply_sending(device, &key, text));
    }
    core_host::spawn(async move {
        let result = node.run_notification_action(device, key.clone(), action, reply.clone()).await;
        if let Some(text) = &reply {
            core_host::host().hub.update(|s| s.reply_done(device, &key, text, result.is_ok()));
        }
        if let Err(e) = result {
            report(&e);
        }
    });
}

/// Says why something done to a phone's notification (dismissing it, an
/// action, "Remove conversation" on its chat) didn't happen.
pub(crate) fn report(error: &Error) {
    let message = match error {
        Error::NotFound => tr!("Notifications", "That notification is gone from the phone."),
        other => crate::bridge::app::describe(other),
    };
    crate::bridge::app::show_message(message);
}
