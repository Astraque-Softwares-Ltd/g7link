// SPDX-License-Identifier: GPL-3.0-or-later
//! This PC's sound going along to a phone that watches one of its players.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use g7link_core::DeviceId;

use crate::sys;

/// Mute this PC's speakers while a phone watches (the setting).
static MUTE_WHILE_WATCHED: AtomicBool = AtomicBool::new(true);

pub fn set_mute_while_watched(on: bool) {
    MUTE_WHILE_WATCHED.store(on, Ordering::Relaxed);
}

/// The PC's sound going to a phone that watches one of its players (as
/// Phone speaker sends it), with the PC's speakers muted if the user wants
/// (capturing the sound doesn't depend on them), for as long as this lives;
/// then as before.
/// The PC's sound goes to the phone while it watches, and comes back
/// afterwards. A restart starts a new one before the old one ends, so
/// the settings from before the first are kept here, and only the newest
/// puts them back.
pub(super) struct SoundToPhone {
    generation: u64,
}

/// Whether the sound went to the phone, and where, before any of this;
/// and whether this muted the speakers (they weren't already).
static BEFORE: Mutex<Option<(bool, Option<DeviceId>, bool)>> = Mutex::new(None);
static NEWEST: AtomicU64 = AtomicU64::new(0);

impl SoundToPhone {
    pub(super) fn start(peer: DeviceId) -> SoundToPhone {
        let generation = NEWEST.fetch_add(1, Ordering::AcqRel) + 1;
        let mut before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
        if before.is_none() {
            let muted = MUTE_WHILE_WATCHED.load(Ordering::Relaxed)
                && sys::audio::speaker_state().is_some_and(|(_, muted)| !muted)
                && sys::audio::set_speaker_mute(true).is_ok();
            *before = Some((crate::pc_audio_stream::is_enabled(), crate::pc_audio_stream::target(), muted));
        }
        crate::pc_audio_stream::set_target(Some(peer));
        crate::pc_audio_stream::set_enabled(true);
        SoundToPhone { generation }
    }
}

impl Drop for SoundToPhone {
    fn drop(&mut self) {
        if NEWEST.load(Ordering::Acquire) != self.generation {
            return;
        }
        let Some((was_on, was_target, muted)) = BEFORE.lock().unwrap_or_else(|e| e.into_inner()).take()
        else {
            return;
        };
        crate::pc_audio_stream::set_target(was_target);
        crate::pc_audio_stream::set_enabled(was_on);
        // Unmuted only if this muted it.
        if muted {
            let _ = sys::audio::set_speaker_mute(false);
        }
    }
}
