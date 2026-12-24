// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether this PC is locked, and the keys a phone may still press then.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use g7link_core::KeyMod;

/// How long a reading of the lock state is trusted. Keys and text arrive one
/// event at a time, and asking logind is a D-Bus round trip.
const LOCK_FRESH: Duration = Duration::from_millis(500);
static LOCK_STATE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// Keys a phone may still press while this PC is locked: media and volume.
/// Anything else could type into the unlock prompt.
const KEYS_WHILE_LOCKED: [&str; 6] = [
    "XF86AudioRaiseVolume",
    "XF86AudioLowerVolume",
    "XF86AudioMute",
    "XF86AudioPlay",
    "XF86AudioNext",
    "XF86AudioPrev",
];

pub(super) fn allowed_while_locked(sym: &str, mods: &[KeyMod]) -> bool {
    mods.is_empty() && KEYS_WHILE_LOCKED.contains(&sym)
}

/// Whether this session is locked, asking logind at most every `LOCK_FRESH`.
pub(super) fn session_locked_cached() -> bool {
    if let Ok(state) = LOCK_STATE.lock()
        && let Some((at, locked)) = *state
        && at.elapsed() < LOCK_FRESH
    {
        return locked;
    }
    let locked = super::super::still_locked();
    if let Ok(mut state) = LOCK_STATE.lock() {
        *state = Some((Instant::now(), locked));
    }
    locked
}

/// Why typing from a phone didn't happen.
pub const LOCKED: &str = "this PC is locked";

/// Whether this session is locked, asked of logind now; `None` when it
/// didn't say. A phone's reply into a session takes that as locked.
pub(crate) fn lock_state() -> Option<bool> {
    super::super::with_system_bus(|conn| super::super::session_property(conn, "LockedHint"))
}
