// SPDX-License-Identifier: GPL-3.0-or-later
//! Text typed for a phone, by the keyboard layout in use.

use std::{
    ffi::{c_uint, c_ulong},
    time::Duration,
};

use g7link_core::KeyMod;

use super::{
    has_wayland_display,
    lock::session_locked_cached,
    portal::with_wayland_portal,
    run_with_stdin,
    uinput::{UinputDevice, evdev_key_for_mod, press_mods, with_uinput},
    xtest::{char_to_x11_keysym, with_xtest},
};

/// A pause after each character typed through uinput, so the desktop reads
/// every key before the next (a burst can overflow its buffer and lose
/// keys), and a longer one after a character typed by its code, which the
/// input method handles on its own.
const KEY_PACE: Duration = Duration::from_millis(2);
const UNICODE_PACE: Duration = Duration::from_millis(12);

pub(super) const KEY_BACKSPACE: u16 = 14;
pub(super) const KEY_TAB: u16 = 15;
pub(super) const KEY_ENTER: u16 = 28;
pub(super) const KEY_SPACE: u16 = 57;
pub(super) const KEY_LEFT: u16 = 105;
pub(super) const KEY_RIGHT: u16 = 106;

/// One key the virtual keyboard presses while typing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Stroke {
    Key {
        code: u16,
        mods: Vec<u16>,
    },
    /// A character the layout has no key for, typed by its code point.
    Unicode(char),
}

/// What a new line is: Enter in a terminal; elsewhere Shift+Enter, a line
/// break in chat boxes, where Enter alone sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NewLine {
    Enter,
    ShiftEnter,
}

/// The keys that type `text` on `keymap`. With Caps Lock on, letters are
/// pressed with Shift the other way round.
pub(super) fn text_strokes(
    keymap: &super::super::keymap::Keymap,
    text: &str,
    caps_lock: bool,
    new_line: NewLine,
) -> Vec<Stroke> {
    let shift = evdev_key_for_mod(KeyMod::Shift);
    text.chars()
        .filter(|&c| c != '\r')
        .map(|ch| match ch {
            '\n' => Stroke::Key {
                code: KEY_ENTER,
                mods: if new_line == NewLine::ShiftEnter { vec![shift] } else { Vec::new() },
            },
            '\t' => Stroke::Key { code: KEY_TAB, mods: Vec::new() },
            _ => match keymap.press_for(ch) {
                Some(mut press) => {
                    if caps_lock && has_case(ch) {
                        press.shift = !press.shift;
                    }
                    Stroke::Key { code: press.code, mods: press_mods(&press) }
                }
                None => Stroke::Unicode(ch),
            },
        })
        .collect()
}

/// Whether Caps Lock changes what typing `ch` gives.
fn has_case(ch: char) -> bool {
    ch.is_alphabetic() && (ch.is_lowercase() || ch.is_uppercase())
}

/// Presses `strokes` one at a time, at a pace the desktop keeps up with.
/// A character the layout lacks goes through the input method's
/// Ctrl+Shift+U entry, which GTK, Qt, Firefox and Chromium all take.
fn write_strokes(u: &UinputDevice, keymap: &super::super::keymap::Keymap, strokes: &[Stroke]) -> bool {
    for stroke in strokes {
        let (ok, pace) = match stroke {
            Stroke::Key { code, mods } => (u.key_combo(*code, mods), KEY_PACE),
            Stroke::Unicode(ch) => (unicode_entry(u, keymap, *ch), UNICODE_PACE),
        };
        if !ok {
            return false;
        }
        std::thread::sleep(pace);
    }
    true
}

/// Types `ch` as Ctrl+Shift+U, its code point in hex, then Space.
fn unicode_entry(u: &UinputDevice, keymap: &super::super::keymap::Keymap, ch: char) -> bool {
    let Some(start) = keymap.press_for('u').filter(|p| !p.shift && !p.altgr) else { return false };
    let hex = format!("{:x}", u32::from(ch));
    let Some(digits) = hex.chars().map(|d| keymap.press_for(d)).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let entry = [evdev_key_for_mod(KeyMod::Ctrl), evdev_key_for_mod(KeyMod::Shift)];
    if !u.key_combo(start.code, &entry) {
        return false;
    }
    for digit in digits {
        std::thread::sleep(KEY_PACE);
        if !u.key_combo(digit.code, &press_mods(&digit)) {
            return false;
        }
    }
    std::thread::sleep(KEY_PACE);
    u.key_combo(KEY_SPACE, &[])
}

/// Whether Caps Lock is on, from the keyboards' LEDs, which the desktop
/// keeps in step.
fn caps_lock_on() -> bool {
    let Ok(leds) = std::fs::read_dir("/sys/class/leds") else { return false };
    leds.flatten().filter(|led| led.file_name().to_string_lossy().ends_with("::capslock")).any(|led| {
        std::fs::read_to_string(led.path().join("brightness")).is_ok_and(|level| level.trim() != "0")
    })
}

/// Types `strokes` through uinput: `None` when there's no uinput device or
/// no known layout (try another way), `Some(false)` when writing failed
/// part-way (don't type it again another way).
pub(super) fn type_through_uinput(
    build: impl FnOnce(&super::super::keymap::Keymap, bool) -> Vec<Stroke>,
) -> Option<bool> {
    let keymap = super::super::keymap::current()?;
    let strokes = build(&keymap, caps_lock_on());
    let mut tried = false;
    let typed = with_uinput(|u| {
        tried = true;
        write_strokes(u, &keymap, &strokes)
    });
    tried.then_some(typed)
}

/// Types arbitrary Unicode text (filtering carriage returns `\r`) without
/// exposing the text on any subprocess command line (`ps` / `/proc/<pid>/cmdline`).
/// Nothing is typed while this PC is locked.
pub fn type_text(text: &str) {
    let _ = type_text_checked(text);
}

/// [`type_text`], saying whether the text was typed.
pub fn type_text_checked(text: &str) -> bool {
    let cleaned: String = text.chars().filter(|&c| c != '\r').collect();
    if cleaned.is_empty() {
        return true;
    }
    if session_locked_cached() {
        tracing::debug!("not typing text from a phone: this PC is locked");
        return false;
    }

    // 1. `/dev/uinput`, pressing the keys that type each character on the
    //    user's layout. Without a known layout, skip it: a guessed layout
    //    types the wrong characters.
    if let Some(typed) =
        type_through_uinput(|keymap, caps| text_strokes(keymap, &cleaned, caps, NewLine::Enter))
    {
        return typed;
    }

    // 2. On Wayland, try `org.freedesktop.portal.RemoteDesktop.NotifyKeyboardKeysym`.
    if with_wayland_portal(|p| {
        cleaned.chars().all(|ch| {
            let ks = char_to_x11_keysym(ch) as i32;
            p.keysym(ks, true) && p.keysym(ks, false)
        })
    }) {
        return true;
    }

    // 3. On X11, try in-process XTest key injection when all characters map to keycodes.
    let mut xtest_typed = false;
    let _ = with_xtest(|api, dpy| unsafe {
        let shift_ks = (api.string_to_keysym)(c"Shift_L".as_ptr());
        let shift_kc = c_uint::from((api.keysym_to_keycode)(dpy, shift_ks));
        let mut steps: Vec<(c_uint, bool)> = Vec::with_capacity(cleaned.len());
        for ch in cleaned.chars() {
            let ks = c_ulong::from(char_to_x11_keysym(ch));
            let kc = (api.keysym_to_keycode)(dpy, ks);
            if kc == 0 {
                return;
            }
            let needs_shift = if let Some(kc_to_ks) = api.keycode_to_keysym {
                let unshifted = kc_to_ks(dpy, kc, 0);
                let shifted = kc_to_ks(dpy, kc, 1);
                unshifted != ks && shifted == ks
            } else {
                ch.is_ascii_uppercase()
                    || matches!(
                        ch,
                        '!' | '@'
                            | '#'
                            | '$'
                            | '%'
                            | '^'
                            | '&'
                            | '*'
                            | '('
                            | ')'
                            | '_'
                            | '+'
                            | '{'
                            | '}'
                            | '|'
                            | ':'
                            | '"'
                            | '<'
                            | '>'
                            | '?'
                            | '~'
                    )
            };
            steps.push((c_uint::from(kc), needs_shift));
        }
        for (kc, shift) in steps {
            if shift && shift_kc != 0 {
                let _ = (api.fake_key)(dpy, shift_kc, 1, 0);
            }
            let _ = (api.fake_key)(dpy, kc, 1, 0);
            let _ = (api.fake_key)(dpy, kc, 0, 0);
            if shift && shift_kc != 0 {
                let _ = (api.fake_key)(dpy, shift_kc, 0, 0);
            }
        }
        xtest_typed = true;
    });
    if xtest_typed {
        return true;
    }

    // 4. Pipe text over stdin (`wtype -` or `xdotool type --file -`) so it is never on argv.
    if has_wayland_display() && run_with_stdin("wtype", &["-"], cleaned.as_bytes()) {
        return true;
    }
    run_with_stdin(
        "xdotool",
        &["type", "--clearmodifiers", "--delay", "0", "--file", "-"],
        cleaned.as_bytes(),
    ) || run_with_stdin("wtype", &["-"], cleaned.as_bytes())
}
