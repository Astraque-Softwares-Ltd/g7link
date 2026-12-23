// SPDX-License-Identifier: GPL-3.0-or-later
//! What a phone does while it's mirrored: its sound on this PC, staying awake, and
//! its screen off.

use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

use g7link_core::{DeviceId, MIRROR_SCREEN};

use super::{State, Window, set_notice, state, windows};
use crate::{core_host, state::Changes};

/// What app windows play is heard here (#121): it starts with the first one
/// and stops with the last, unless the screen's window has the sound.
pub fn follow_app_windows(device: DeviceId) {
    let (apps, screen) = state(|s| (s.has_window(&device, false), s.has_window(&device, true)));
    crate::phone_sound::for_app_windows(device, apps && !screen);
}

/// The user turned the phones' sound off on this PC (until turned on).
static MUTED: AtomicBool = AtomicBool::new(false);

pub fn muted() -> bool {
    MUTED.load(Ordering::Relaxed)
}

pub fn set_muted(muted: bool) {
    MUTED.store(muted, Ordering::Relaxed);
    core_host::host().hub.changed(Changes::MIRROR);
    // Muted here, it plays on the phone instead (#178).
    let Some(node) = core_host::node() else { return };
    let phones: HashSet<DeviceId> = windows()
        .into_iter()
        .filter(|(window, _)| window.session == MIRROR_SCREEN)
        .map(|(window, _)| window.device)
        .collect();
    core_host::spawn(async move {
        for phone in phones {
            if let Err(e) = node.mirror_sound(phone, !muted).await {
                tracing::debug!(device = %phone.short(), error = %e, "can't move the phone's sound");
            }
        }
    });
}

/// Whether `device`'s sound is coming in.
pub fn has_sound(device: &DeviceId) -> bool {
    state(|s| s.sound.contains(device))
}

pub(super) fn set_sound(device: DeviceId, on: bool) {
    state(|s| if on { s.sound.insert(device) } else { s.sound.remove(&device) });
    core_host::host().hub.changed(Changes::MIRROR);
}

/// Whether `device` is set to stay awake while mirroring.
pub fn stay_awake(device: &DeviceId) -> bool {
    state(|s| s.stay_awake.contains(device))
}

/// Whether `device`'s physical screen is turned off while mirroring.
pub fn screen_off(device: &DeviceId) -> bool {
    state(|s| s.screen_off.contains(device))
}

/// Toggles keeping the phone awake while mirroring (its screen or app windows).
pub fn set_stay_awake(window: Window, on: bool) {
    let screen_off = state(|s| {
        if on {
            s.stay_awake.insert(window.device);
        } else {
            s.stay_awake.remove(&window.device);
        }
        s.screen_off.contains(&window.device)
    });
    set_notice(
        window,
        if on { "Keeping phone awake while mirroring" } else { "Phone sleep timeout restored" },
    );
    core_host::host().hub.changed(Changes::MIRROR);
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        if let Err(e) = node.mirror_power(window.device, on, screen_off).await {
            tracing::debug!(error = %e, "mirror.power didn't reach the phone");
        }
    });
}

/// Toggles turning the phone's physical screen off while mirroring (its
/// screen or app windows).
pub fn set_screen_off(window: Window, on: bool) {
    let stay_awake = state(|s| {
        if on {
            s.screen_off.insert(window.device);
        } else {
            s.screen_off.remove(&window.device);
        }
        s.stay_awake.contains(&window.device)
    });
    remember_screen_off(window.device, on);
    set_notice(window, if on { "Phone screen turned off" } else { "Phone screen turned back on" });
    core_host::host().hub.changed(Changes::MIRROR);
    let Some(node) = core_host::node() else { return };
    core_host::spawn(async move {
        if let Err(e) = node.mirror_power(window.device, stay_awake, on).await {
            tracing::debug!(error = %e, "mirror.power didn't reach the phone");
        }
    });
}

/// Saves whether `device`'s screen stays off from the start of each mirroring
/// or app window. The toolbar button and Settings > Devices both set this.
pub fn remember_screen_off(device: DeviceId, on: bool) {
    let phones = crate::settings::with_keep_screen_off(
        crate::settings::keep_screen_off_phones(),
        &device.to_string(),
        on,
    );
    crate::settings::set_keep_screen_off_phones(phones.clone());
    let dir = core_host::host().data_dir.clone();
    if let Err(e) = crate::settings::Settings::update(&dir, |s| s.keep_screen_off = phones) {
        tracing::warn!(error = %e, "can't save settings");
    }
    core_host::host().hub.changed(Changes::MIRROR);
}

/// What `device` is set to while mirroring: `(stay_awake, screen_off)`.
pub(super) fn power(s: &State, device: &DeviceId) -> (bool, bool) {
    (s.stay_awake.contains(device), s.screen_off.contains(device))
}
