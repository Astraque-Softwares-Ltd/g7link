// SPDX-License-Identifier: GPL-3.0-or-later
//! Named keys and shortcuts, a phone's edits, and slides.

use std::ffi::{CStr, CString, c_uint};

use g7link_core::{KeyMod, PowerAction, SlideAction};

use super::{
    has_wayland_display,
    lock::{LOCKED, allowed_while_locked, session_locked_cached},
    portal::with_wayland_portal,
    run_quiet,
    typing::{
        KEY_BACKSPACE, KEY_LEFT, KEY_RIGHT, NewLine, Stroke, text_strokes, type_text_checked,
        type_through_uinput,
    },
    uinput::{evdev_key_for_mod, key_code_for_sym, with_uinput},
    xtest::with_xtest,
};

/// Resolves a protocol key or shortcut name into `(keysym, extra_mods)`.
pub(crate) fn resolve_key(key: &str) -> Option<(String, &'static [KeyMod])> {
    const CTRL: &[KeyMod] = &[KeyMod::Ctrl];
    const WIN: &[KeyMod] = &[KeyMod::Win];
    const NONE: &[KeyMod] = &[];

    let trimmed = key.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (sym, mods): (&str, &'static [KeyMod]) = match lower.as_str() {
        "copy" => ("c", CTRL),
        "paste" => ("v", CTRL),
        "cut" => ("x", CTRL),
        "undo" => ("z", CTRL),
        "redo" => ("y", CTRL),
        "select_all" => ("a", CTRL),
        "task_view" => ("Tab", WIN),
        "enter" | "return" => ("Return", NONE),
        "backspace" => ("BackSpace", NONE),
        "tab" => ("Tab", NONE),
        "escape" | "esc" => ("Escape", NONE),
        "space" => ("space", NONE),
        "delete" | "del" => ("Delete", NONE),
        "insert" | "ins" => ("Insert", NONE),
        "up" => ("Up", NONE),
        "down" => ("Down", NONE),
        "left" => ("Left", NONE),
        "right" => ("Right", NONE),
        "home" => ("Home", NONE),
        "end" => ("End", NONE),
        "page_up" | "pageup" | "pgup" | "prior" => ("Prior", NONE),
        "page_down" | "pagedown" | "pgdn" | "next" => ("Next", NONE),
        "print" | "printscreen" | "sysrq" => ("Print", NONE),
        "f1" => ("F1", NONE),
        "f2" => ("F2", NONE),
        "f3" => ("F3", NONE),
        "f4" => ("F4", NONE),
        "f5" => ("F5", NONE),
        "f6" => ("F6", NONE),
        "f7" => ("F7", NONE),
        "f8" => ("F8", NONE),
        "f9" => ("F9", NONE),
        "f10" => ("F10", NONE),
        "f11" => ("F11", NONE),
        "f12" => ("F12", NONE),
        "volume_up" | "xf86audioraisevolume" => ("XF86AudioRaiseVolume", NONE),
        "volume_down" | "xf86audiolowervolume" => ("XF86AudioLowerVolume", NONE),
        "volume_mute" | "xf86audiomute" => ("XF86AudioMute", NONE),
        "play_pause" | "xf86audioplay" => ("XF86AudioPlay", NONE),
        "next_track" | "xf86audionext" => ("XF86AudioNext", NONE),
        "prev_track" | "xf86audioprev" => ("XF86AudioPrev", NONE),
        s if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if b.is_ascii_lowercase() || b.is_ascii_digit() {
                return Some((s.to_owned(), NONE));
            }
            return None;
        }
        _ => return None,
    };
    Some((sym.to_owned(), mods))
}

fn mod_name(m: KeyMod) -> &'static str {
    match m {
        KeyMod::Ctrl => "ctrl",
        KeyMod::Alt => "alt",
        KeyMod::Shift => "shift",
        KeyMod::Win => "super",
    }
}

/// Formats an `xdotool key` combo string (e.g. `"ctrl+shift+k"` or `"super+Tab"`)
/// for a protocol key and modifier list.
pub(crate) fn format_xdotool_combo(key: &str, mods: &[KeyMod]) -> Option<String> {
    let (sym, preset_mods) = resolve_key(key)?;
    let mut all_mods: Vec<KeyMod> = Vec::with_capacity(4);
    for &m in preset_mods.iter().chain(mods.iter()) {
        if !all_mods.contains(&m) {
            all_mods.push(m);
        }
    }
    if all_mods.is_empty() {
        return Some(sym);
    }
    let mut parts: Vec<&str> = all_mods.iter().map(|&m| mod_name(m)).collect();
    parts.push(&sym);
    Some(parts.join("+"))
}

fn mod_x11_keysym_name(m: KeyMod) -> &'static CStr {
    match m {
        KeyMod::Ctrl => c"Control_L",
        KeyMod::Alt => c"Alt_L",
        KeyMod::Shift => c"Shift_L",
        KeyMod::Win => c"Super_L",
    }
}

/// Presses a named key or shortcut with optional modifiers. While this PC is
/// locked only media and volume keys go through.
pub fn press_key(key: &str, mods: &[KeyMod]) {
    let _ = press_key_checked(key, mods);
}

/// [`press_key`], saying whether the key was pressed.
pub fn press_key_checked(key: &str, mods: &[KeyMod]) -> bool {
    if key.eq_ignore_ascii_case("lock") {
        return crate::links::power(PowerAction::Lock).is_ok();
    }
    let Some((sym, preset_mods)) = resolve_key(key) else {
        return false;
    };
    let mut all_mods: Vec<KeyMod> = Vec::with_capacity(4);
    for &m in preset_mods.iter().chain(mods.iter()) {
        if !all_mods.contains(&m) {
            all_mods.push(m);
        }
    }
    if !allowed_while_locked(&sym, &all_mods) && session_locked_cached() {
        tracing::debug!("not pressing a key from a phone: this PC is locked");
        return false;
    }

    if let Some(evdev_code) = key_code_for_sym(&sym) {
        let mod_codes: Vec<u16> = all_mods.iter().map(|&m| evdev_key_for_mod(m)).collect();
        if with_uinput(|u| u.key_combo(evdev_code, &mod_codes)) {
            return true;
        }
        if with_wayland_portal(|p| {
            let mut ok = true;
            for &mc in &mod_codes {
                ok &= p.keycode(i32::from(mc), true);
            }
            ok &= p.keycode(i32::from(evdev_code), true);
            ok &= p.keycode(i32::from(evdev_code), false);
            for &mc in mod_codes.iter().rev() {
                ok &= p.keycode(i32::from(mc), false);
            }
            ok
        }) {
            return true;
        }
    }

    if has_wayland_display() {
        let mut wtype_args: Vec<String> = Vec::new();
        for &m in &all_mods {
            let wm = match m {
                KeyMod::Ctrl => "ctrl",
                KeyMod::Alt => "alt",
                KeyMod::Shift => "shift",
                KeyMod::Win => "logo",
            };
            wtype_args.push("-M".into());
            wtype_args.push(wm.into());
        }
        wtype_args.push("-k".into());
        wtype_args.push(sym.clone());
        let refs: Vec<&str> = wtype_args.iter().map(String::as_str).collect();
        if run_quiet("wtype", &refs) {
            return true;
        }
    }
    if let Ok(c_sym) = CString::new(sym.as_str()) {
        let mut injected = false;
        let _ = with_xtest(|api, dpy| unsafe {
            let ks = (api.string_to_keysym)(c_sym.as_ptr());
            if ks == 0 {
                return;
            }
            let kc = (api.keysym_to_keycode)(dpy, ks);
            if kc == 0 {
                return;
            }
            let mut mod_kcs: Vec<c_uint> = Vec::with_capacity(all_mods.len());
            for &m in &all_mods {
                let mks = (api.string_to_keysym)(mod_x11_keysym_name(m).as_ptr());
                let mkc = (api.keysym_to_keycode)(dpy, mks);
                if mkc != 0 {
                    mod_kcs.push(c_uint::from(mkc));
                }
            }
            for &mkc in &mod_kcs {
                let _ = (api.fake_key)(dpy, mkc, 1, 0);
            }
            let _ = (api.fake_key)(dpy, c_uint::from(kc), 1, 0);
            let _ = (api.fake_key)(dpy, c_uint::from(kc), 0, 0);
            for &mkc in mod_kcs.iter().rev() {
                let _ = (api.fake_key)(dpy, mkc, 0, 0);
            }
            injected = true;
        });
        if injected {
            return true;
        }
    }
    format_xdotool_combo(key, mods)
        .is_some_and(|combo| run_quiet("xdotool", &["key", "--clearmodifiers", &combo]))
}

/// Edits the focused text from a phone (`RemoteInput::Edit` without a
/// range): moves the caret `moves` characters (negative: left), deletes
/// `backspaces` characters before it, then types `text`, all through one
/// device so nothing overtakes anything else. A new line is Shift+Enter,
/// except where Enter can't send early ([`super::text_focus::plain_enter`]).
/// `Err` holds the reason for the phone.
pub fn edit(moves: i32, backspaces: u16, text: &str) -> Result<(), &'static str> {
    if session_locked_cached() {
        return Err(LOCKED);
    }
    let new_line = if super::super::text_focus::plain_enter() { NewLine::Enter } else { NewLine::ShiftEnter };
    let typed = type_through_uinput(|keymap, caps| {
        let arrow = if moves < 0 { KEY_LEFT } else { KEY_RIGHT };
        let mut strokes =
            Vec::with_capacity(moves.unsigned_abs() as usize + usize::from(backspaces) + text.len());
        strokes.extend((0..moves.unsigned_abs()).map(|_| Stroke::Key { code: arrow, mods: Vec::new() }));
        strokes.extend((0..backspaces).map(|_| Stroke::Key { code: KEY_BACKSPACE, mods: Vec::new() }));
        strokes.extend(text_strokes(keymap, text, caps, new_line));
        strokes
    });
    match typed {
        Some(true) => return Ok(()),
        Some(false) => return Err(g7link_core::remote_limits::NOT_INJECTED),
        None => {}
    }
    // Without uinput: the same, a key at a time.
    let arrow = if moves < 0 { "left" } else { "right" };
    let steps = (0..moves.unsigned_abs()).map(|_| arrow).chain((0..backspaces).map(|_| "backspace"));
    for key in steps {
        if !press_key_checked(key, &[]) {
            return Err(g7link_core::remote_limits::NOT_INJECTED);
        }
    }
    let line_break: &[KeyMod] = if new_line == NewLine::Enter { &[] } else { &[KeyMod::Shift] };
    for (i, line) in text.split('\n').enumerate() {
        if (i > 0 && !press_key_checked("enter", line_break)) || !type_text_checked(line) {
            return Err(g7link_core::remote_limits::NOT_INJECTED);
        }
    }
    Ok(())
}

/// Executes a presentation slide action.
pub fn slide(action: SlideAction) {
    let key = match action {
        SlideAction::Next => "page_down",
        SlideAction::Previous => "page_up",
        SlideAction::Start => "f5",
        SlideAction::Stop => "escape",
        SlideAction::Black => "b",
    };
    press_key(key, &[]);
}
