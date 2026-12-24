// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn sound_only_is_the_phones_sound_and_nothing_else() {
    let sound = MirrorStart {
        max_size: 0,
        fps: 0,
        bitrate: 0,
        audio: true,
        session: mirror::SCREEN,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: true,
        apps_only: false,
        agent: None,
    };
    assert!(sound.is_valid());
    assert!(!MirrorStart { audio: false, ..sound.clone() }.is_valid(), "the sound is the point");
    assert!(!MirrorStart { session: 2, app: Some("com.example.app".into()), ..sound.clone() }.is_valid());
    assert!(!MirrorStart { watch: Some("Chrome".into()), ..sound.clone() }.is_valid());
    assert!(!MirrorStart { screen_off: true, ..sound.clone() }.is_valid(), "nothing about the screen");
    // It survives the trip, and a request without it is the screen, as before.
    let env = crate::Envelope::new(types::MIRROR_START, &sound).unwrap();
    assert!(env.body::<MirrorStart>().unwrap().sound_only);
    let screen =
        crate::Envelope::new(types::MIRROR_START, &MirrorStart { sound_only: false, ..sound.clone() })
            .unwrap();
    let screen = screen.body::<MirrorStart>().unwrap();
    assert!(!screen.sound_only && !screen.apps_only);
    // Only the app windows' sound: it's always said with `sound_only`.
    let apps = MirrorStart { apps_only: true, ..sound.clone() };
    assert!(apps.is_valid());
    let env = crate::Envelope::new(types::MIRROR_START, &apps).unwrap();
    assert!(env.body::<MirrorStart>().unwrap().apps_only);
    assert!(!MirrorStart { sound_only: false, ..apps }.is_valid());
}

#[test]
fn mirror_input_is_checked() {
    let touch = MirrorInput::Touch { action: TouchAction::Down, x: 0.5, y: 1.0 };
    assert!(touch.is_valid());
    let env = Envelope::new(types::MIRROR_INPUT, &touch).unwrap();
    assert_eq!(env.body::<MirrorInput>().unwrap(), touch);
    assert!(!MirrorInput::Touch { action: TouchAction::Up, x: 1.5, y: 0.0 }.is_valid());
    assert!(!MirrorInput::Touch { action: TouchAction::Up, x: f32::NAN, y: 0.0 }.is_valid());
    assert!(MirrorInput::Key { key: "back".into() }.is_valid());
    assert!(!MirrorInput::Key { key: "power".into() }.is_valid());
    for key in [mirror_keys::COPY, mirror_keys::CUT, mirror_keys::SELECT_ALL] {
        assert!(MirrorInput::Key { key: key.into() }.is_valid());
    }
    assert!(!MirrorInput::Text { text: String::new() }.is_valid());
    assert!(!format!("{:?}", MirrorInput::Text { text: "secret".into() }).contains("secret"));
}

#[test]
fn mirror_input_gamepad_round_trips_and_validates() {
    let gp =
        MirrorInput::Gamepad { buttons: 0x1001, lx: -12345, ly: 23456, rx: 0, ry: -32768, lt: 128, rt: 255 };
    assert!(gp.is_valid());
    assert_eq!(format!("{gp:?}"), "Gamepad(0x1001)");
    let env = mirror_input_envelope(&gp, mirror::SCREEN).unwrap();
    let back: MirrorInput = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, gp);

    let env_app = mirror_input_envelope(&gp, 2).unwrap();
    let back_app: MirrorInput = Envelope::from_cbor(&env_app.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back_app, gp);
}

#[test]
fn mirror_notices_carry_a_short_code() {
    let notice = MirrorNotice { session: 3, code: mirror::NOTICE_INPUT_BLOCKED.into() };
    assert!(notice.is_valid());
    let env = crate::Envelope::new(types::MIRROR_NOTICE, &notice).unwrap();
    let decoded: MirrorNotice = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(decoded, notice);
    for code in ["", "Input_Blocked", "input blocked", &"a".repeat(33), "über"] {
        assert!(!MirrorNotice { session: 0, code: code.into() }.is_valid(), "{code}");
    }
    // The PC's to the phone.
    for code in [mirror::NOTICE_PROMPT, mirror::NOTICE_NO_WINDOW] {
        assert!(MirrorNotice { session: mirror::SCREEN, code: code.into() }.is_valid(), "{code}");
    }
}

#[test]
fn the_mirror_clock_answers_with_the_pcs_microseconds() {
    let env = crate::Envelope::new(types::MIRROR_CLOCK, &MirrorClock { now_us: 86_400_000_123_456 }).unwrap();
    let decoded: MirrorClock = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(decoded.now_us, 86_400_000_123_456);
    assert!(crate::Envelope::from_cbor(&crate::Envelope::empty(types::MIRROR_CLOCK).to_cbor()).is_ok());
}
