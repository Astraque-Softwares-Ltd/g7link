// SPDX-License-Identifier: GPL-3.0-or-later
//! The mouse's buttons, told by the server as they're pressed. Asked now and
//! then, a tap on a touchpad would be over before anyone looks.

use std::{
    ffi::{c_int, c_ulong},
    mem::MaybeUninit,
};

use super::{
    Connection,
    api::{self, Event, EventCookie, EventMask, Input, RawEvent},
};

/// The left, middle and right one. Those after them scroll.
const BUTTONS: std::ops::RangeInclusive<c_int> = 1..=3;

#[derive(Debug, Default)]
pub(super) struct Buttons {
    /// The input extension's number, if it tells about the buttons.
    extension: Option<c_int>,
    was_down: bool,
}

impl Buttons {
    pub(super) fn listen(connection: &Connection) -> Self {
        Self { extension: Input::get().and_then(|input| subscribe(connection, input)), was_down: false }
    }

    /// Whether one was pressed since the last time. `down` is whether one is
    /// now.
    pub(super) fn pressed(&mut self, connection: &Connection, down: bool) -> bool {
        let told = self.extension.is_some_and(|extension| any_press(connection, extension));
        let new = down && !std::mem::replace(&mut self.was_down, down);
        told || (new && self.extension.is_none())
    }
}

fn subscribe(connection: &Connection, input: &Input) -> Option<c_int> {
    let Connection { xlib, display, root } = *connection;
    let (mut extension, mut first, mut second) = (0, 0, 0);
    let mut bits = [0; 4];
    bits[api::RAW_BUTTON_PRESS as usize / 8] = 1 << (api::RAW_BUTTON_PRESS % 8);
    let mut mask =
        EventMask { device: api::ALL_MASTERS, length: bits.len() as c_int, bits: bits.as_mut_ptr() };
    // SAFETY: Xlib fills in the numbers, and reads the mask before it returns.
    unsafe {
        let name = c"XInputExtension".as_ptr();
        if (xlib.extension)(display, name, &raw mut extension, &raw mut first, &raw mut second) == 0 {
            return None;
        }
        // Before 2.1 a click in an open menu isn't told.
        (first, second) = (2, 1);
        let knows = (input.version)(display, &raw mut first, &raw mut second) == 0;
        (knows && (input.select)(display, root, &raw mut mask, 1) == 0).then_some(extension)
    }
}

/// Takes what the server has sent by now.
fn any_press(connection: &Connection, extension: c_int) -> bool {
    let Connection { xlib, display, .. } = *connection;
    let mut any = false;
    // SAFETY: an event is as large as the largest, and one of the input
    // extension's has more to it, which is given back once it's read.
    unsafe {
        while (xlib.pending)(display) > 0 {
            let mut event = MaybeUninit::<Event>::zeroed();
            (xlib.next_event)(display, event.as_mut_ptr());
            let cookie = event.as_mut_ptr().cast::<EventCookie>();
            let ours = (*cookie).kind == api::GENERIC_EVENT && (*cookie).extension == extension;
            if ours && (xlib.event_data)(display, cookie) != 0 {
                if (*cookie).what == api::RAW_BUTTON_PRESS {
                    any |= BUTTONS.contains(&(*(*cookie).data.cast::<RawEvent>()).detail);
                }
                (xlib.free_event_data)(display, cookie);
            }
        }
    }
    any
}

const _: () = assert!(size_of::<Event>() == 24 * size_of::<c_ulong>());
