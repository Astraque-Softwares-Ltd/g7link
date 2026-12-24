// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn remote_input_validates_and_round_trips() {
    // Datagram round-trip for move, scroll, and laser.
    let mv = RemoteInput::Move { dx: 12.5, dy: -8.0 };
    assert!(mv.is_valid() && mv.is_datagram_allowed() && !mv.is_lane_allowed());
    let dgram = mv.to_datagram();
    assert_eq!(dgram[0], crate::DATAGRAM_INPUT);
    assert_eq!(RemoteInput::from_datagram(&dgram).unwrap(), mv);

    let scroll = RemoteInput::Scroll { dx: -0.25, dy: 1.375 };
    assert!(scroll.is_valid() && scroll.is_datagram_allowed());
    assert_eq!(RemoteInput::from_datagram(&scroll.to_datagram()).unwrap(), scroll);

    let laser = RemoteInput::Laser { on: true, x: 0.25, y: 0.75 };
    assert_eq!(RemoteInput::from_datagram(&laser.to_datagram()).unwrap(), laser);
    let laser_off = RemoteInput::Laser { on: false, x: 0.0, y: 0.0 };
    assert_eq!(RemoteInput::from_datagram(&laser_off.to_datagram()).unwrap(), laser_off);

    // Button or key in a datagram is rejected.
    let click = RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Click };
    assert!(click.is_valid() && click.is_lane_allowed() && !click.is_datagram_allowed());
    assert!(RemoteInput::from_datagram(&click.to_datagram()).is_err());

    // Bounds checks.
    assert!(!RemoteInput::Move { dx: 5000.0, dy: 0.0 }.is_valid());
    assert!(!RemoteInput::Move { dx: f32::NAN, dy: 0.0 }.is_valid());
    assert!(!RemoteInput::Scroll { dx: 0.0, dy: 250.0 }.is_valid());
    assert!(!RemoteInput::Laser { on: true, x: 1.2, y: 0.5 }.is_valid());
    assert!(!RemoteInput::Laser { on: true, x: -0.1, y: 0.5 }.is_valid());

    // Text and keys.
    let text = RemoteInput::Text { text: "Hello 🐝 नमस्ते".into() };
    assert!(text.is_valid());
    assert!(!format!("{text:?}").contains("Hello"));
    assert!(!RemoteInput::Text { text: String::new() }.is_valid());
    assert!(!RemoteInput::Text { text: "bad\nnewline".into() }.is_valid());
    assert!(!RemoteInput::Text { text: "x".repeat(input::MAX_TEXT_BYTES + 1) }.is_valid());

    for k in remote_keys::NAMED {
        assert!(RemoteInput::Key { key: (*k).into(), mods: vec![] }.is_valid(), "{k}");
    }
    for s in remote_keys::SHORTCUTS {
        assert!(RemoteInput::Key { key: (*s).into(), mods: vec![] }.is_valid(), "{s}");
        assert!(!RemoteInput::Key { key: (*s).into(), mods: vec![KeyMod::Ctrl] }.is_valid(), "{s}");
    }
    assert!(RemoteInput::Key { key: "c".into(), mods: vec![KeyMod::Ctrl] }.is_valid());
    assert!(RemoteInput::Key { key: "z".into(), mods: vec![KeyMod::Ctrl, KeyMod::Shift] }.is_valid());
    assert!(!RemoteInput::Key { key: "c".into(), mods: vec![] }.is_valid(), "unmodified letter uses Text");
    assert!(!RemoteInput::Key { key: "c".into(), mods: vec![KeyMod::Ctrl, KeyMod::Ctrl] }.is_valid());
    assert!(!RemoteInput::Key { key: "f13".into(), mods: vec![] }.is_valid());
    assert!(!RemoteInput::Key { key: "power".into(), mods: vec![] }.is_valid());

    // Slide round-trip on the input lane.
    let slide = RemoteInput::Slide { action: SlideAction::Next };
    let env = Envelope::new(types::INPUT_EVENT, &slide).unwrap();
    assert_eq!(env.body::<RemoteInput>().unwrap(), slide);
}

#[test]
fn edits_validate_and_round_trip() {
    let relative =
        RemoteInput::Edit { focus: 3, seq: 9, range: None, moves: -2, backspaces: 1, text: "é\nb".into() };
    assert!(relative.is_valid() && relative.is_lane_allowed() && !relative.is_datagram_allowed());
    assert!(!format!("{relative:?}").contains('é'));
    let env = Envelope::new(types::INPUT_EVENT, &relative).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<RemoteInput>().unwrap(), relative);

    let mirrored = RemoteInput::Edit {
        focus: 3,
        seq: 10,
        range: Some((4, 7)),
        moves: 0,
        backspaces: 0,
        text: String::new(),
    };
    assert!(mirrored.is_valid());
    let env = Envelope::new(types::INPUT_EVENT, &mirrored).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<RemoteInput>().unwrap(), mirrored);

    let edit = |range, moves, backspaces, text: &str| RemoteInput::Edit {
        focus: 0,
        seq: 1,
        range,
        moves,
        backspaces,
        text: text.into(),
    };
    assert!(!edit(None, 0, 0, "").is_valid(), "an edit changes something");
    assert!(!edit(Some((5, 4)), 0, 0, "x").is_valid());
    assert!(!edit(Some((0, 2)), 1, 0, "x").is_valid(), "a range doesn't move too");
    assert!(!edit(None, 600, 0, "").is_valid());
    assert!(!edit(None, 0, 513, "").is_valid());
    assert!(!edit(None, 0, 0, "bell\u{7}").is_valid());
    assert!(!edit(None, 0, 0, &"x".repeat(input::MAX_EDIT_TEXT_BYTES + 1)).is_valid());
    assert!(edit(None, 0, 0, "tab\tand\nline").is_valid());

    let caret = RemoteInput::Caret { focus: 3, seq: 11, caret: 5, anchor: 2 };
    let env = Envelope::new(types::INPUT_EVENT, &caret).unwrap();
    assert_eq!(env.body::<RemoteInput>().unwrap(), caret);
}

#[test]
fn text_state_round_trips_and_keeps_its_text_out_of_logs() {
    let state = RemoteTextState {
        focus: 2,
        field: 0x1234_5678_9abc,
        epoch: 1,
        rev: 5,
        applied: 9,
        kind: TextFieldKind::Mirror,
        app: Some("Firefox".into()),
        label: Some("Secret plans".into()),
        window: false,
        multiline: true,
        start: 10,
        before: "hello wor".into(),
        after: "ld".into(),
        anchor: Some(12),
        more_before: true,
        more_after: false,
        icon: Some("0123456789abcdef".into()),
    };
    assert!(state.is_valid());
    assert_eq!(state.caret(), 19);
    assert!(!format!("{state:?}").contains("hello"));
    assert!(!format!("{state:?}").contains("Secret"));
    assert!(!RemoteTextState { window: true, ..state.clone() }.is_valid(), "a window has no text to mirror");
    let env = Envelope::new(types::INPUT_TEXT_STATE, &state).unwrap();
    let back: RemoteTextState = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, state);

    let opaque = RemoteTextState { kind: TextFieldKind::Opaque, ..state.clone() };
    assert!(!opaque.is_valid(), "only a mirrored field carries text");
    let opaque = RemoteTextState { before: String::new(), after: String::new(), anchor: None, ..opaque };
    assert!(opaque.is_valid());
    for icon in ["0123456789ABCDEF", "0123456789abcde", "../../etc/passwd"] {
        assert!(!RemoteTextState { icon: Some(icon.into()), ..state.clone() }.is_valid(), "{icon}");
    }
    let long = RemoteTextState { before: "x".repeat(input::MAX_STATE_BEFORE + 1), ..state };
    assert!(!long.is_valid());

    // No icon, as from an older PC: the key isn't sent at all.
    let plain = RemoteTextState { icon: None, ..opaque.clone() };
    let env = Envelope::new(types::INPUT_TEXT_STATE, &plain).unwrap();
    let map = env.body::<ciborium::Value>().unwrap();
    assert!(!map.as_map().unwrap().iter().any(|(k, _)| k.as_text() == Some("icon")));
    assert_eq!(env.body::<RemoteTextState>().unwrap(), plain);

    let ask = RemoteAppIcon { key: "0123456789abcdef".into() };
    let env = Envelope::new(types::INPUT_APP_ICON, &ask).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<RemoteAppIcon>().unwrap(), ask);
    let icon = RemoteAppIconData { png: b"\x89PNG\r\n\x1a\nrest".to_vec() };
    assert!(icon.is_valid());
    assert!(!format!("{icon:?}").contains("PNG"));
    assert!(!RemoteAppIconData { png: b"GIF89a".to_vec() }.is_valid());
    assert!(!RemoteAppIconData { png: vec![0x89; input::MAX_ICON_BYTES + 1] }.is_valid());

    let watch = RemoteTextWatch { on: true };
    let env = Envelope::new(types::INPUT_TEXT_WATCH, &watch).unwrap();
    assert_eq!(env.body::<RemoteTextWatch>().unwrap(), watch);
}

#[test]
fn text_focus_says_whether_the_pc_takes_text() {
    for editable in [true, false] {
        let focus = RemoteTextFocus { editable };
        let env = crate::Envelope::new(types::INPUT_TEXT_FOCUS, &focus).unwrap();
        let decoded: RemoteTextFocus = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(decoded, focus);
    }
}

/// A text state with every field at its longest, and `before`/`after`
/// of `before` and `after` bytes made of `unit`.
fn longest_state(unit: &str, before: usize, after: usize) -> RemoteTextState {
    RemoteTextState {
        focus: u32::MAX,
        field: u64::MAX,
        epoch: u32::MAX,
        rev: u32::MAX,
        applied: u32::MAX,
        kind: TextFieldKind::Mirror,
        app: Some("a".repeat(input::MAX_STATE_APP)),
        label: Some("l".repeat(input::MAX_STATE_LABEL)),
        window: false,
        multiline: true,
        start: u32::MAX,
        before: unit.repeat(before / unit.len()),
        after: unit.repeat(after / unit.len()),
        anchor: Some(u32::MAX),
        more_before: true,
        more_after: true,
        icon: Some("0123456789abcdef".into()),
    }
}

#[test]
fn a_trimmed_text_state_fits_a_bluetooth_message() {
    // bluetooth.md §4.4: 345 bytes besides the text, so 2048 + 512 is 2905.
    const { assert!(2905 <= crate::ble::MAX_PLAIN) };
    for unit in ["x", "\u{1F600}"] {
        let state = longest_state(unit, input::MAX_BLE_STATE_BEFORE, input::MAX_BLE_STATE_AFTER);
        assert!(state.is_valid());
        let len = Envelope::new(types::INPUT_TEXT_STATE, &state).unwrap().to_cbor().len();
        assert!(len <= 2905, "{len} bytes");
        let small = longest_state(unit, input::MAX_BLE_STATE_SMALL_BEFORE, input::MAX_BLE_STATE_SMALL_AFTER);
        let len = Envelope::new(types::INPUT_TEXT_STATE, &small).unwrap().to_cbor().len();
        assert!(len <= 985, "{len} bytes");
    }
    // The full window doesn't fit: it has to be trimmed.
    let full = longest_state("x", input::MAX_STATE_BEFORE, input::MAX_STATE_AFTER);
    assert!(Envelope::new(types::INPUT_TEXT_STATE, &full).unwrap().to_cbor().len() > crate::ble::MAX_PLAIN);
    let trimmed = full.trimmed(input::MAX_BLE_STATE_BEFORE, input::MAX_BLE_STATE_AFTER);
    let len = Envelope::new(types::INPUT_TEXT_STATE, &trimmed).unwrap().to_cbor().len();
    assert!(len <= 2905, "{len} bytes");
}

#[test]
fn trimming_cuts_on_characters_and_keeps_the_caret() {
    let state = RemoteTextState {
        focus: 1,
        field: 0,
        epoch: 0,
        rev: 1,
        applied: 0,
        kind: TextFieldKind::Mirror,
        app: None,
        label: None,
        window: false,
        multiline: false,
        start: 10,
        // 1 + 2 + 3 + 4 bytes, then the caret, then 4 + 3 + 2 + 1.
        before: "aé漢😀".into(),
        after: "😀漢éa".into(),
        anchor: Some(12),
        more_before: false,
        more_after: false,
        icon: None,
    };
    assert_eq!(state.trimmed(100, 100), state, "nothing to cut");

    let cut = state.trimmed(5, 5);
    assert_eq!(cut.before, "😀", "the last whole characters within 5 bytes");
    assert_eq!(cut.start, 13);
    assert_eq!(cut.after, "😀");
    assert!(cut.more_before && cut.more_after);
    assert_eq!(cut.caret(), state.caret());
    assert_eq!(cut.anchor, state.anchor);
    assert!(cut.is_valid());

    let cut = state.trimmed(7, 0);
    assert_eq!((cut.before.as_str(), cut.start), ("漢😀", 12));
    assert_eq!(cut.after, "");
    assert!(cut.more_after);
    assert_eq!(cut.caret(), state.caret());
    assert_eq!(cut_text_front("", 0), ("", 0));
    assert_eq!(cut_text("é", 1), "");
}
