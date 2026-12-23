// SPDX-License-Identifier: GPL-3.0-or-later
//! The call notifications: ringing, the call in progress, and calls nobody
//! answered, with the caller's photo and the buttons on them.

use std::{collections::HashMap, path::PathBuf, sync::Mutex};

use g7link_core::{CallCommand, CallState, DeviceId, Error};

use super::{
    TOAST_GROUP, active, caller, can_control,
    commands::{Pending, act},
    key, notified, phone_name, ringing,
};
use crate::{
    bridge::app::{describe, show_message},
    core_host,
    i18n::tr,
    sys::toast::{self, CALL_ANSWER, CALL_DECLINE, CALL_END, Toast},
};

const ACTION_SILENCE: &str = "silence";
const ACTION_MUTE: &str = "mute";
const ACTION_UNMUTE: &str = "unmute";
const ACTION_SPEAKER: &str = "speaker";
const ACTION_EARPIECE: &str = "earpiece";
/// The in-call notification's key prefix (`active <device> <call>`).
pub(super) const ACTIVE: &str = "active ";

/// Caller photos written for ringing notifications, by call, with a hash of
/// the photo: the call ringing again (a name came in) doesn't write it again.
static CALLER_PHOTOS: Mutex<Option<HashMap<String, (u64, PathBuf)>>> = Mutex::new(None);
/// Calls whose photo is kept in [`CALLER_PHOTOS`].
const MAX_CALLER_PHOTOS: usize = 16;

fn caller_photos<T>(f: impl FnOnce(&mut HashMap<String, (u64, PathBuf)>) -> T) -> T {
    f(CALLER_PHOTOS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// The ringing notification. A caller photo not written yet is written off
/// the core's event loop, and the notification shows once it's there.
pub(super) fn show_ringing(device: DeviceId, call: &CallState, silenced: bool) {
    let Some(photo) = &call.photo else {
        return toast::show(ringing_toast(device, call, silenced, None));
    };
    let toast_key = key(device, &call.id);
    let hash = crate::photos::fingerprint_bytes(photo);
    let cached = caller_photos(|p| p.get(&toast_key).cloned());
    if let Some((_, path)) = cached.filter(|(h, _)| *h == hash) {
        return toast::show(ringing_toast(device, call, silenced, Some(path)));
    }
    let photo = photo.clone();
    let call_id = call.id.clone();
    core_host::spawn(async move {
        let photo_key = toast_key.clone();
        let saving = tokio::task::spawn_blocking(move || save_photo(&photo_key, &photo));
        let written = saving.await.ok().flatten();
        if let Some(path) = &written {
            caller_photos(|p| {
                if p.len() >= MAX_CALLER_PHOTOS {
                    p.clear();
                }
                p.insert(toast_key, (hash, path.clone()));
            });
        }
        // Answered or over meanwhile, or a newer photo came: nothing to show.
        let Some(call) = ringing(|r| r.get(&device).filter(|c| c.id == call_id).cloned()) else { return };
        if call.photo.as_deref().map(crate::photos::fingerprint_bytes) != Some(hash) {
            return;
        }
        let toast = ringing_toast(device, &call, silenced, written);
        // Under the lock that stops the ringing, so it can't show after that.
        ringing(|r| {
            if r.get(&device).is_some_and(|c| c.id == call_id) {
                toast::show(toast);
            }
        });
    });
}

fn ringing_toast(device: DeviceId, call: &CallState, silenced: bool, icon: Option<PathBuf>) -> Toast {
    let mut actions = Vec::new();
    if can_control(device) {
        actions.push((CALL_ANSWER.to_owned(), "Answer".to_owned()));
        actions.push((CALL_DECLINE.to_owned(), "Decline".to_owned()));
        if !silenced {
            actions.push((ACTION_SILENCE.to_owned(), "Silence".to_owned()));
        }
    }
    // The number under the name, when there's a name.
    let body = match (&call.name, &call.number) {
        (Some(name), Some(number)) if !name.trim().is_empty() => {
            format!("{number} · on {}", phone_name(device))
        }
        _ => tr!("Calls", "Calling %1", phone_name(device)),
    };
    Toast {
        device: TOAST_GROUP.into(),
        key: key(device, &call.id),
        title: caller(call),
        body,
        attribution: "G7 Link".into(),
        icon,
        image: None,
        actions,
        reply: None,
        // With Phone as speaker on, this PC's sound goes to the phone, so a
        // ring here would only play again on a phone that's ringing already.
        silent: silenced || crate::pc_audio_stream::is_enabled(),
        progress: None,
        call: true,
    }
}

/// A quiet notification for the call in progress: mute, speaker, end
/// (for a phone whose calls the PC controls).
pub(super) fn show_in_progress(device: DeviceId, call: &CallState) {
    notified(|n| n.insert(device, call.id.clone()));
    let mut actions = Vec::new();
    if let Some(controls) = &call.controls {
        actions.push(if controls.muted {
            (ACTION_UNMUTE.to_owned(), "Unmute".to_owned())
        } else {
            (ACTION_MUTE.to_owned(), "Mute".to_owned())
        });
        actions.push(if controls.speaker {
            (ACTION_EARPIECE.to_owned(), "Earpiece".to_owned())
        } else {
            (ACTION_SPEAKER.to_owned(), "Speaker".to_owned())
        });
    }
    actions.push((CALL_END.to_owned(), "End".to_owned()));
    toast::show(Toast {
        device: TOAST_GROUP.into(),
        key: format!("{ACTIVE}{}", key(device, &call.id)),
        title: tr!("Calls", "On a call with %1", caller(call)),
        body: format!("On {}", phone_name(device)),
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions,
        reply: None,
        silent: true,
        progress: None,
        call: false,
    });
}

pub(super) fn show_missed(device: DeviceId, call: &CallState) {
    toast::show(Toast {
        device: TOAST_GROUP.into(),
        key: format!("missed {}", key(device, &call.id)),
        title: tr!("Calls", "Missed call from %1", caller(call)),
        body: format!("On {}", phone_name(device)),
        attribution: "G7 Link".into(),
        icon: None,
        image: None,
        actions: Vec::new(),
        reply: None,
        silent: false,
        progress: None,
        call: false,
    });
}

/// The caller's photo as a file, for the notification of the call `key`.
/// Blocking.
fn save_photo(key: &str, photo: &[u8]) -> Option<PathBuf> {
    let dir = crate::notifications::images_dir();
    let path = dir.join(format!("call-{:016x}.jpg", crate::photos::fingerprint(key)));
    match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, photo)) {
        Ok(()) => Some(path),
        Err(e) => {
            tracing::warn!(error = %e, "can't keep a caller's photo");
            None
        }
    }
}

/// The user pressed a button on a call notification.
pub fn on_toast(key: &str, action: &str) {
    if key.starts_with("missed ") {
        return;
    }
    let (key, in_call) = match key.strip_prefix(ACTIVE) {
        Some(key) => (key, true),
        None => (key, false),
    };
    let Some((device, call)) = key.split_once(' ') else { return };
    let Ok(device) = device.parse::<DeviceId>() else { return };
    match action {
        CALL_ANSWER => {
            act(device, call.to_owned(), Pending::Answer);
            return;
        }
        CALL_DECLINE | CALL_END => {
            act(device, call.to_owned(), Pending::End);
            return;
        }
        _ => {}
    }
    let command = match action {
        ACTION_SILENCE => CallCommand::Silence,
        ACTION_MUTE => CallCommand::Mute(true),
        ACTION_UNMUTE => CallCommand::Mute(false),
        ACTION_SPEAKER => CallCommand::Speaker(true),
        ACTION_EARPIECE => CallCommand::Speaker(false),
        _ => return,
    };
    if in_call {
        // A button took the notification away: it comes back (quietly) once
        // the phone has done it, with the new state, unless the call ended.
        let Some(node) = core_host::node() else { return };
        let call = call.to_owned();
        core_host::spawn(async move {
            match node.call_command(device, call.clone(), command).await {
                Ok(()) => {
                    // The phone's new state comes as its own event, right after.
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    if let Some(active) = active(device).filter(|c| c.id == call) {
                        show_in_progress(device, &active);
                    }
                }
                Err(Error::NotFound) => show_message(tr!("Calls", "That call is over.")),
                Err(e) => show_message(describe(&e)),
            }
        });
        return;
    }
    let Some(node) = core_host::node() else { return };
    let call = call.to_owned();
    core_host::spawn(async move {
        match node.call_command(device, call.clone(), command).await {
            // Quiet now, but still ringing for the caller: the buttons stay.
            Ok(()) if command == CallCommand::Silence => {
                if let Some(ringing) = ringing(|r| r.get(&device).filter(|c| c.id == call).cloned()) {
                    show_ringing(device, &ringing, true);
                }
            }
            Ok(()) => {}
            Err(Error::NotFound) => show_message(tr!("Calls", "That call is over.")),
            Err(e) => show_message(describe(&e)),
        }
    });
}
