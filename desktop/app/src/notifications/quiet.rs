// SPDX-License-Identifier: GPL-3.0-or-later
//! When notifications don't pop up on this PC: paused, Do Not Disturb on the phone, or
//! the PC locked.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use g7link_core::DeviceId;

use super::toasts::{live_toasts, toasted};
use crate::{
    core_host,
    sys::{
        lock_state::{self, LockState},
        toast,
    },
};

/// Whether phone Do Not Disturb quiets phone notification pop-ups on the PC.
pub(super) static SYNC_DND: AtomicBool = AtomicBool::new(false);
/// Pop-ups are paused for now, from the tray, Home or the command palette.
static PAUSED: AtomicBool = AtomicBool::new(false);
/// No pop-ups while this PC is locked.
pub(super) static QUIET_WHEN_LOCKED: AtomicBool = AtomicBool::new(false);
static HOLD_WHEN_LOCKED: AtomicBool = AtomicBool::new(false);
/// Wakes the lock watch when [`HOLD_WHEN_LOCKED`] is set.
static HOLD_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// How often the lock is asked for all the same, in case a signal was lost.
const LOCK_SAFETY_EVERY: Duration = Duration::from_secs(30);

pub fn paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

pub fn set_paused(on: bool) {
    PAUSED.store(on, Ordering::Relaxed);
}

pub fn set_hold_when_locked(on: bool) {
    HOLD_WHEN_LOCKED.store(on, Ordering::Relaxed);
    HOLD_CHANGED.notify_one();
}

/// What a look at the lock changes: `Some` when phones need telling.
pub(super) fn hold_change(holding: bool, wanted: bool, locked: impl FnOnce() -> bool) -> Option<bool> {
    let hold = wanted && locked();
    (hold != holding).then_some(hold)
}

/// Whether the PC counts as locked for holding notifications: what logind last
/// said, or `ask` when nobody knows.
pub(super) fn locked_now(state: LockState, ask: impl FnOnce() -> bool) -> bool {
    match state {
        LockState::Locked => true,
        LockState::Unlocked => false,
        LockState::Unknown => ask(),
    }
}

/// Keeps phones' notifications off this PC while it's locked, if the user asked.
pub fn start_lock_watch() {
    core_host::spawn(async {
        let Some(node) = core_host::wait_for_node().await else { return };
        let mut holding = false;
        let mut lock = None;
        loop {
            let wanted = HOLD_WHEN_LOCKED.load(Ordering::Relaxed);
            if !wanted && !holding {
                // Nothing to look at until the setting is on. A change since the load above has left a
                // permit, so this returns at once.
                HOLD_CHANGED.notified().await;
                continue;
            }
            let lock = lock.get_or_insert_with(lock_state::watch);
            let state = *lock.borrow_and_update();
            // Asking logind blocks.
            let locked = wanted
                && tokio::task::spawn_blocking(move || locked_now(state, crate::sys::session_locked))
                    .await
                    .unwrap_or(false);
            if let Some(hold) = hold_change(holding, wanted, || locked) {
                node.hold_notifications(hold).await;
                holding = hold;
            }
            if !wanted {
                continue;
            }
            tokio::select! {
                Ok(()) = lock.changed() => {}
                () = HOLD_CHANGED.notified() => {}
                () = tokio::time::sleep(LOCK_SAFETY_EVERY) => {
                    let _ = tokio::task::spawn_blocking(lock_state::read_now).await;
                }
            }
        }
    });
}

pub fn set_quiet_when_locked(on: bool) {
    QUIET_WHEN_LOCKED.store(on, Ordering::Relaxed);
}

/// Whether a notification stays in the feed without popping up. `locked` is
/// asked only when it matters: finding out can take a moment.
pub(super) fn stays_quiet(paused: bool, quiet_when_locked: bool, locked: impl FnOnce() -> bool) -> bool {
    paused || (quiet_when_locked && locked())
}

pub fn set_sync_dnd(on: bool) {
    SYNC_DND.store(on, Ordering::Relaxed);
    if on {
        let dnd_devices: Vec<DeviceId> = core_host::host()
            .hub
            .read(|s| s.toggles.iter().filter(|(_, t)| t.dnd).map(|(id, _)| *id).collect());
        for device in dnd_devices {
            quiet_device_toasts(device);
        }
    }
}

pub(super) fn quiet_device_toasts(device: DeviceId) {
    toasted(|t| t.remove(&device));
    live_toasts(|l| l.retain(|(d, _)| *d != device));
    toast::remove_device(&device.to_string());
}
