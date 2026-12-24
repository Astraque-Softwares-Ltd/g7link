// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use g7link_core::{ButtonAction, KeyMod, MouseButton};

use super::{
    idle::parse_idle_output_ms,
    keys::{format_xdotool_combo, resolve_key},
    lock::allowed_while_locked,
    motion::{InputState, WheelState, scroll_events},
    pointer::normalized_to_pixels,
    reply::reply_chord,
    typing::{KEY_ENTER, KEY_SPACE, KEY_TAB, NewLine, Stroke, text_strokes},
    uinput::{
        EV_REL, REL_HWHEEL, REL_HWHEEL_HI_RES, REL_WHEEL, REL_WHEEL_HI_RES, evdev_key_for_mod,
        evdev_key_for_sym,
    },
    xtest::char_to_x11_keysym,
    *,
};

#[test]
fn typing_follows_the_layout_caps_lock_and_new_lines() {
    let us = super::super::keymap::compile(&super::super::keymap::Layout {
        layout: "us".into(),
        ..Default::default()
    })
    .expect("libxkbcommon and xkeyboard-config are installed wherever Qt is");
    let shift = evdev_key_for_mod(KeyMod::Shift);
    let key = |code: u16, mods: Vec<u16>| Stroke::Key { code, mods };

    assert_eq!(
        text_strokes(&us, "aZ1", false, NewLine::ShiftEnter),
        vec![key(30, vec![]), key(44, vec![shift]), key(2, vec![])]
    );
    // Caps Lock turns letters the other way; digits and symbols stay.
    assert_eq!(
        text_strokes(&us, "aZ1!", true, NewLine::ShiftEnter),
        vec![key(30, vec![shift]), key(44, vec![]), key(2, vec![]), key(2, vec![shift])]
    );
    // A new line is Shift+Enter in a chat box, Enter in a terminal; a tab is Tab.
    assert_eq!(text_strokes(&us, "\n", false, NewLine::ShiftEnter), vec![key(KEY_ENTER, vec![shift])]);
    assert_eq!(
        text_strokes(&us, "\r\n\t", false, NewLine::Enter),
        vec![key(KEY_ENTER, vec![]), key(KEY_TAB, vec![])]
    );
    // What the layout lacks is typed by its code, in place, not dropped.
    assert_eq!(
        text_strokes(&us, "it’s 🐝", false, NewLine::Enter),
        vec![
            key(23, vec![]),
            key(20, vec![]),
            Stroke::Unicode('’'),
            key(31, vec![]),
            key(KEY_SPACE, vec![]),
            Stroke::Unicode('🐝'),
        ]
    );
}

#[test]
fn resolves_named_keys_and_shortcuts() {
    assert_eq!(resolve_key("enter"), Some(("Return".to_owned(), &[][..])));
    assert_eq!(resolve_key("up"), Some(("Up".to_owned(), &[][..])));
    assert_eq!(resolve_key("copy"), Some(("c".to_owned(), &[KeyMod::Ctrl][..])));
    assert_eq!(resolve_key("paste"), Some(("v".to_owned(), &[KeyMod::Ctrl][..])));
    assert_eq!(resolve_key("task_view"), Some(("Tab".to_owned(), &[KeyMod::Win][..])));
    assert_eq!(resolve_key("a"), Some(("a".to_owned(), &[][..])));
    assert_eq!(resolve_key("A"), Some(("a".to_owned(), &[][..])));
    assert_eq!(resolve_key("5"), Some(("5".to_owned(), &[][..])));
    assert_eq!(resolve_key("f5"), Some(("F5".to_owned(), &[][..])));
    assert_eq!(resolve_key("play_pause"), Some(("XF86AudioPlay".to_owned(), &[][..])));
    assert_eq!(resolve_key("volume_up"), Some(("XF86AudioRaiseVolume".to_owned(), &[][..])));
    assert_eq!(resolve_key("print"), Some(("Print".to_owned(), &[][..])));
    assert!(resolve_key("unknown_key").is_none());
}

#[test]
fn only_media_and_volume_keys_pass_while_locked() {
    let allowed = |key: &str, mods: &[KeyMod]| {
        let (sym, preset) = resolve_key(key).expect("a known key");
        let all: Vec<KeyMod> = preset.iter().chain(mods).copied().collect();
        allowed_while_locked(&sym, &all)
    };
    for key in ["volume_up", "volume_down", "volume_mute", "play_pause", "next_track", "prev_track"] {
        assert!(allowed(key, &[]), "{key}");
    }
    assert!(allowed("XF86AudioMute", &[]));
    for key in ["a", "1", "enter", "backspace", "escape", "tab", "space", "paste", "f5", "page_down"] {
        assert!(!allowed(key, &[]), "{key}");
    }
    assert!(!allowed("volume_up", &[KeyMod::Ctrl]));
    assert!(!allowed("d", &[KeyMod::Win]));
}

#[test]
fn maps_evdev_keys_and_unicode_keysyms() {
    assert_eq!(evdev_key_for_sym("Return"), Some(28));
    // A reply's keys: Shift+Insert and Enter, nothing else.
    assert_eq!(reply_chord(ReplyKey::Paste), (110, &[evdev_key_for_mod(KeyMod::Shift)][..]));
    assert_eq!(reply_chord(ReplyKey::Paste).0, evdev_key_for_sym("Insert").unwrap());
    assert_eq!(reply_chord(ReplyKey::Enter), (28, &[][..]));
    assert_eq!(evdev_key_for_sym("Escape"), Some(1));
    assert_eq!(evdev_key_for_sym("F5"), Some(63));
    assert_eq!(evdev_key_for_sym("XF86AudioPlay"), Some(164));
    assert_eq!(evdev_key_for_mod(KeyMod::Win), 125);

    assert_eq!(char_to_x11_keysym('a'), 0x61);
    assert_eq!(char_to_x11_keysym('\n'), 0xff0d);
    assert_eq!(char_to_x11_keysym('é'), 0x00e9);
    assert_eq!(char_to_x11_keysym('€'), 0x0100_20ac);
}

#[test]
fn formats_xdotool_combos_with_preset_and_explicit_modifiers() {
    assert_eq!(format_xdotool_combo("copy", &[]), Some("ctrl+c".to_owned()));
    assert_eq!(format_xdotool_combo("k", &[KeyMod::Ctrl, KeyMod::Shift]), Some("ctrl+shift+k".to_owned()));
    assert_eq!(format_xdotool_combo("tab", &[KeyMod::Alt]), Some("alt+Tab".to_owned()));
    assert_eq!(format_xdotool_combo("d", &[KeyMod::Win]), Some("super+d".to_owned()));
    assert_eq!(format_xdotool_combo("f5", &[]), Some("F5".to_owned()));
}

#[test]
fn accumulates_subpixel_move_and_scroll_remainders() {
    let mut s = InputState::default();
    assert_eq!(s.accumulate_move(0.4, -0.4), (0, 0));
    assert_eq!(s.accumulate_move(0.4, -0.4), (1, -1));
    assert_eq!(s.accumulate_move(0.4, -0.4), (0, 0));

    let now = Instant::now();
    assert_eq!(s.accumulate_scroll(0.3, 0.3, now), (0, 0));
    assert_eq!(s.accumulate_scroll(0.3, 0.3, now), (1, 1));
    assert_eq!(s.accumulate_scroll(0.8, 0.8, now), (0, 0));
    // After a pause the last gesture's 0.4 is gone: 0.4 + 0.2 would round to a click.
    assert_eq!(s.accumulate_scroll(0.2, 0.2, now + Duration::from_millis(300)), (0, 0));
}

#[test]
fn scrolls_smoothly_with_a_whole_click_for_older_programs() {
    let mut wheel = WheelState::IDLE;
    let now = Instant::now();
    let first = scroll_events(&mut wheel, 0.0, 0.5, now);
    let second = scroll_events(&mut wheel, 0.0, 0.5, now + Duration::from_millis(16));
    assert_eq!(first, [(EV_REL, REL_WHEEL_HI_RES, -60)]);
    assert_eq!(second, [(EV_REL, REL_WHEEL_HI_RES, -60), (EV_REL, REL_WHEEL, -1)]);

    let right = scroll_events(&mut wheel, 1.0, 0.0, now + Duration::from_millis(32));
    assert_eq!(right, [(EV_REL, REL_HWHEEL_HI_RES, 120), (EV_REL, REL_HWHEEL, 1)]);

    // Back and forth adds up, without a whole click.
    let up = scroll_events(&mut wheel, 0.0, -0.75, now + Duration::from_millis(48));
    let down = scroll_events(&mut wheel, 0.0, 0.75, now + Duration::from_millis(64));
    assert_eq!(up, [(EV_REL, REL_WHEEL_HI_RES, 90)]);
    assert_eq!(down, [(EV_REL, REL_WHEEL_HI_RES, -90)]);
}

#[test]
fn a_pause_starts_the_next_scroll_afresh() {
    let mut wheel = WheelState::IDLE;
    let now = Instant::now();
    assert_eq!(scroll_events(&mut wheel, 0.0, 0.9, now), [(EV_REL, REL_WHEEL_HI_RES, -108)]);
    // Without the pause this would complete a whole click.
    let later = scroll_events(&mut wheel, 0.0, 0.2, now + Duration::from_millis(400));
    assert_eq!(later, [(EV_REL, REL_WHEEL_HI_RES, -24)]);
    assert!(scroll_events(&mut wheel, 0.0, 0.001, now + Duration::from_millis(410)).is_empty());
    assert!(scroll_events(&mut wheel, f32::NAN, 1.0, now + Duration::from_millis(420)).is_empty());
}

#[test]
fn tracks_held_mouse_buttons_and_resets_on_release() {
    let mut s = InputState::default();
    s.record_button(MouseButton::Left, ButtonAction::Down);
    s.record_button(MouseButton::Right, ButtonAction::Click);
    assert!(s.held_left);
    assert!(!s.held_right);

    let held = s.take_held_and_reset();
    assert_eq!(held, (true, false, false));
    assert!(!s.held_left);
}

#[test]
fn maps_normalized_coordinates_and_parses_idle_output() {
    assert_eq!(normalized_to_pixels(0.0, 0.0, 1920, 1080), (0, 0));
    assert_eq!(normalized_to_pixels(1.0, 1.0, 1920, 1080), (1919, 1079));
    assert_eq!(normalized_to_pixels(0.5, 0.5, 1921, 1081), (960, 540));

    assert_eq!(parse_idle_output_ms("8801\n", false), Some(8801));
    assert_eq!(parse_idle_output_ms("(uint64 4250,)", false), Some(4250));
    assert_eq!(parse_idle_output_ms("(uint32 19,)", true), Some(19_000));
    assert_eq!(parse_idle_output_ms("12", true), Some(12_000));
}
