// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys of a phone's reply into a session, pressed on the virtual keyboard only.

use super::{
    lock::lock_state,
    typing::KEY_ENTER,
    uinput::{uinput_writable, with_uinput},
};

/// A key a phone's reply into a session presses (`agents::reply`): the
/// paste chord and Enter, nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKey {
    /// Shift+Insert: VTE terminals paste PRIMARY.
    Paste,
    Enter,
}

const KEY_INSERT: u16 = 110;

/// The evdev key and modifiers of a reply's key.
pub(super) fn reply_chord(key: ReplyKey) -> (u16, &'static [u16]) {
    const SHIFT: &[u16] = &[42];
    match key {
        ReplyKey::Paste => (KEY_INSERT, SHIFT),
        ReplyKey::Enter => (KEY_ENTER, &[]),
    }
}

/// Makes the virtual keyboard a reply presses its keys with, waiting for the
/// desktop to take it; false when this PC can't have one.
pub fn reply_keyboard() -> bool {
    with_uinput(|_| true)
}

/// Whether a reply's virtual keyboard can be made: `/dev/uinput` is writable.
pub fn reply_keyboard_possible() -> bool {
    uinput_writable()
}

/// Presses a reply's key through the virtual keyboard only: never the
/// portal or a helper program, and never while this PC is locked or logind
/// doesn't say.
pub fn press_reply(key: ReplyKey) -> bool {
    if lock_state() != Some(false) {
        tracing::debug!("not pressing a reply's key: this PC is locked");
        return false;
    }
    let (code, mods) = reply_chord(key);
    with_uinput(|u| u.key_combo(code, mods))
}
