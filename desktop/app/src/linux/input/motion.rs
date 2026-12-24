// SPDX-License-Identifier: GPL-3.0-or-later
//! What pointer moves and scrolls leave over for the next one, and the mouse buttons a
//! phone holds down.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use g7link_core::{ButtonAction, MouseButton};

use super::uinput::{EV_REL, HI_RES_PER_CLICK, REL_HWHEEL, REL_HWHEEL_HI_RES, REL_WHEEL, REL_WHEEL_HI_RES};

/// A pause this long ends a scroll gesture: what's left of it doesn't carry into the next.
const SCROLL_IDLE: Duration = Duration::from_millis(250);
/// The most wheel clicks one scroll event moves.
const MAX_SCROLL_CLICKS: f32 = 100.0;

/// Where a smooth scroll on the virtual device stands: the fraction of a
/// hi-res unit not sent yet, and the hi-res units sent since the last whole
/// click (for programs that only read `REL_WHEEL`).
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub(super) struct WheelState {
    hi_res_rem_x: f32,
    hi_res_rem_y: f32,
    legacy_x: i32,
    legacy_y: i32,
    last: Option<Instant>,
}

impl WheelState {
    pub(super) const IDLE: Self =
        Self { hi_res_rem_x: 0.0, hi_res_rem_y: 0.0, legacy_x: 0, legacy_y: 0, last: None };
}

/// One axis: hi-res units to send for `clicks`, and the whole clicks that completes.
fn wheel_axis(rem: &mut f32, legacy: &mut i32, clicks: f32) -> (i32, i32) {
    let total = *rem + clicks.clamp(-MAX_SCROLL_CLICKS, MAX_SCROLL_CLICKS) * HI_RES_PER_CLICK as f32;
    let hi_res = total.round() as i32;
    *rem = total - hi_res as f32;
    *legacy = legacy.saturating_add(hi_res);
    let whole = *legacy / HI_RES_PER_CLICK;
    *legacy -= whole * HI_RES_PER_CLICK;
    (hi_res, whole)
}

/// The `EV_REL` events that scroll by (`dx`, `dy`) wheel clicks (`dy > 0` down,
/// `dx > 0` right) in one frame: hi-res units for smooth scrolling, plus a
/// legacy `REL_WHEEL`/`REL_HWHEEL` each time a whole click adds up. A pause of
/// [`SCROLL_IDLE`] starts over, so one gesture's leftovers don't leak into the next.
pub(super) fn scroll_events(state: &mut WheelState, dx: f32, dy: f32, now: Instant) -> Vec<(u16, u16, i32)> {
    if state.last.is_none_or(|last| now.saturating_duration_since(last) > SCROLL_IDLE) {
        *state = WheelState::IDLE;
    }
    state.last = Some(now);
    let mut events = Vec::with_capacity(4);
    if !dx.is_finite() || !dy.is_finite() {
        return events;
    }
    let (hi_y, whole_y) = wheel_axis(&mut state.hi_res_rem_y, &mut state.legacy_y, dy);
    let (hi_x, whole_x) = wheel_axis(&mut state.hi_res_rem_x, &mut state.legacy_x, dx);
    // In evdev a positive wheel value scrolls up; our `dy > 0` scrolls down.
    if hi_y != 0 {
        events.push((EV_REL, REL_WHEEL_HI_RES, -hi_y));
    }
    if whole_y != 0 {
        events.push((EV_REL, REL_WHEEL, -whole_y));
    }
    if hi_x != 0 {
        events.push((EV_REL, REL_HWHEEL_HI_RES, hi_x));
    }
    if whole_x != 0 {
        events.push((EV_REL, REL_HWHEEL, whole_x));
    }
    events
}

/// Fractional remainders for sub-pixel pointer motion and sub-notch scrolling,
/// plus which mouse buttons are currently held down by remote input.
#[derive(Default, Debug, Clone, PartialEq)]
pub(super) struct InputState {
    move_rem_x: f32,
    move_rem_y: f32,
    scroll_rem_x: f32,
    scroll_rem_y: f32,
    last_scroll: Option<Instant>,
    pub(super) wheel: WheelState,
    pub(super) held_left: bool,
    pub(super) held_right: bool,
    held_middle: bool,
}

impl InputState {
    pub(super) fn accumulate_move(&mut self, dx: f32, dy: f32) -> (i32, i32) {
        let total_x = self.move_rem_x + dx;
        let total_y = self.move_rem_y + dy;
        let ix = total_x.round() as i32;
        let iy = total_y.round() as i32;
        self.move_rem_x = total_x - (ix as f32);
        self.move_rem_y = total_y - (iy as f32);
        (ix, iy)
    }

    pub(super) fn accumulate_scroll(&mut self, dx: f32, dy: f32, now: Instant) -> (i32, i32) {
        if self.last_scroll.is_none_or(|last| now.saturating_duration_since(last) > SCROLL_IDLE) {
            self.scroll_rem_x = 0.0;
            self.scroll_rem_y = 0.0;
        }
        self.last_scroll = Some(now);
        let total_x = self.scroll_rem_x + dx;
        let total_y = self.scroll_rem_y + dy;
        let nx = total_x.round() as i32;
        let ny = total_y.round() as i32;
        self.scroll_rem_x = total_x - (nx as f32);
        self.scroll_rem_y = total_y - (ny as f32);
        (nx, ny)
    }

    pub(super) fn record_button(&mut self, button: MouseButton, action: ButtonAction) {
        let slot = match button {
            MouseButton::Left => &mut self.held_left,
            MouseButton::Right => &mut self.held_right,
            MouseButton::Middle => &mut self.held_middle,
        };
        *slot = matches!(action, ButtonAction::Down);
    }

    pub(super) fn take_held_and_reset(&mut self) -> (bool, bool, bool) {
        let held = (self.held_left, self.held_right, self.held_middle);
        self.held_left = false;
        self.held_right = false;
        self.held_middle = false;
        self.move_rem_x = 0.0;
        self.move_rem_y = 0.0;
        self.scroll_rem_x = 0.0;
        self.scroll_rem_y = 0.0;
        self.last_scroll = None;
        self.wheel = WheelState::IDLE;
        held
    }
}

pub(super) static STATE: Mutex<InputState> = Mutex::new(InputState {
    move_rem_x: 0.0,
    move_rem_y: 0.0,
    scroll_rem_x: 0.0,
    scroll_rem_y: 0.0,
    last_scroll: None,
    wheel: WheelState::IDLE,
    held_left: false,
    held_right: false,
    held_middle: false,
});
