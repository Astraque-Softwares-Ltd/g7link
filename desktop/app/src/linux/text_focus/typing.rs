// SPDX-License-Identifier: GPL-3.0-or-later
//! Whose typing it is: a phone's, injected here, or someone's at the PC.

use std::time::{Duration, Instant};

use super::BURSTS;

/// Input this long after the phone's own was typed, or this long before it
/// started, is still the phone's: a busy compositor handles keys late.
const OURS_FOR: Duration = Duration::from_millis(400);
const OURS_BEFORE: Duration = Duration::from_millis(50);

/// The phone's input being typed and when, so activity at the PC then isn't
/// taken as someone at the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bursts {
    pub(super) active: usize,
    pub(super) started: Option<Instant>,
    pub(super) ended: Option<Instant>,
}

impl Bursts {
    /// Whether input at `activity` was the phone's: while it types, or in
    /// the time around its last burst.
    pub(super) fn holds(&self, activity: Instant) -> bool {
        if self.active > 0 {
            return true;
        }
        match (self.started, self.ended) {
            (Some(started), Some(ended)) => activity + OURS_BEFORE >= started && activity <= ended + OURS_FOR,
            _ => false,
        }
    }

    /// Whether the PC's last input, at `activity`, was someone at the PC
    /// rather than the phone, when the phone has watched since `since`.
    pub(super) fn someone_else(&self, activity: Instant, since: Option<Instant>) -> bool {
        if self.active > 0 || since.is_none_or(|since| activity <= since) {
            return false;
        }
        let ours = match (self.started, self.ended) {
            (Some(started), Some(ended)) => activity + OURS_BEFORE >= started && activity <= ended + OURS_FOR,
            _ => false,
        };
        !ours
    }
}

/// How long until nobody will have used this PC's own keyboard or mouse
/// for `within`, if nobody touches them meanwhile: zero when nobody has (a
/// phone's input doesn't count); `None` when the desktop doesn't say how
/// long it has been idle.
pub fn free_in(within: Duration) -> Option<Duration> {
    let idle = Duration::from_millis(super::super::input::idle_ms()?);
    let ours = idle < within
        && Instant::now()
            .checked_sub(idle)
            .is_some_and(|activity| BURSTS.lock().unwrap_or_else(|e| e.into_inner()).holds(activity));
    Some(free_after(idle, within, ours))
}

/// [`free_in`] for input `idle` ago, which was the phone's own when `ours`.
pub(super) fn free_after(idle: Duration, within: Duration, ours: bool) -> Duration {
    if ours { Duration::ZERO } else { within.saturating_sub(idle) }
}

/// Whether a phone's input is being typed now.
pub fn phone_typing() -> bool {
    BURSTS.lock().unwrap_or_else(|e| e.into_inner()).active > 0
}

/// While this lives, the phone's input is being typed.
pub struct Injecting(());

/// The phone's input starts being typed: until the returned guard goes,
/// and a little after, activity at the PC is the phone's.
pub fn injecting() -> Injecting {
    let mut bursts = BURSTS.lock().unwrap_or_else(|e| e.into_inner());
    if bursts.active == 0 {
        bursts.started = Some(Instant::now());
    }
    bursts.active += 1;
    Injecting(())
}

impl Drop for Injecting {
    fn drop(&mut self) {
        let mut bursts = BURSTS.lock().unwrap_or_else(|e| e.into_inner());
        bursts.active = bursts.active.saturating_sub(1);
        bursts.ended = Some(Instant::now());
    }
}
