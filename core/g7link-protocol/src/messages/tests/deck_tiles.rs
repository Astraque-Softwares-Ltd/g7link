// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn deck_layout_state_and_press_validate_sanitize_and_round_trip() {
    let layout = DeckLayout::default_layout();
    assert!(layout.is_valid());
    assert_eq!(layout.pages.len(), 1);
    assert!(layout.tile("play_pause").is_some());
    assert!(layout.tile("mic_mute").is_some());
    assert!(layout.tile("lock_pc").is_some());
    assert!(layout.tile("screenshot").is_some());
    assert!(layout.tile("show_desktop").is_some());

    // Debug output hides user labels and page names.
    let dbg = format!("{layout:?}");
    assert!(!dbg.contains("Play / pause") && !dbg.contains("Main"), "{dbg}");

    let env = Envelope::new(types::DECK_LAYOUT, &layout).unwrap();
    let back: DeckLayout = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, layout);

    // Duplicate tile IDs across pages are invalid and deduplicated by sanitized().
    let dup_tile = layout.pages[0].tiles[0].clone();
    let with_dup = DeckLayout {
        pages: vec![
            layout.pages[0].clone(),
            DeckPage { id: "page2".into(), name: "Second".into(), tiles: vec![dup_tile] },
        ],
    };
    assert!(!with_dup.is_valid());
    let clean = with_dup.sanitized().unwrap();
    assert!(clean.is_valid());
    assert!(clean.pages[1].tiles.is_empty());

    // Unknown icon/color fall back to the action kind's default in sanitized().
    let fallback = DeckTile {
        id: "cmd1".into(),
        label: "  Build\nnow  ".into(),
        icon: "unknown_icon".into(),
        color: "unknown_color".into(),
        kind: deck_kinds::RUN_COMMAND.into(),
    }
    .sanitized()
    .unwrap();
    assert_eq!(fallback.label, "Buildnow");
    assert_eq!(fallback.icon, deck_icons::TERMINAL);
    assert_eq!(fallback.color, deck_colors::CORAL);

    // Empty pages list is rejected.
    assert!(!DeckLayout { pages: vec![] }.is_valid());
    assert_eq!(DeckLayout { pages: vec![] }.sanitized(), None);

    // Live state round-trip and status formatting.
    let state = DeckState {
        playing: true,
        volume: 72,
        muted: false,
        mic_muted: Some(true),
        output_devices: vec![
            AudioOutputDevice {
                id: "out:speakers".into(),
                name: "Speakers (Realtek Audio)".into(),
                is_default: true,
            },
            AudioOutputDevice { id: "out:headphones".into(), name: "Headphones".into(), is_default: false },
        ],
    };
    assert!(state.is_valid());
    assert_eq!(state.default_output_name(), Some("Speakers (Realtek Audio)"));
    assert!(!format!("{:?}", state.output_devices[0]).contains("Realtek"));
    assert_eq!(state.tile_status(deck_kinds::MEDIA_PLAY_PAUSE).as_deref(), Some("Playing"));
    assert_eq!(state.tile_status(deck_kinds::VOLUME_UP).as_deref(), Some("72%"));
    assert_eq!(state.tile_status(deck_kinds::MIC_MUTE).as_deref(), Some("Muted"));
    assert_eq!(state.tile_status(deck_kinds::LOCK_PC), None);
    let env = Envelope::new(types::DECK_STATE, &state).unwrap();
    let back: DeckState = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, state);

    // PC audio set validation and round-trip.
    let audio_set = PcAudioSet { volume: Some(65), muted: Some(false), output: None };
    assert!(audio_set.is_valid());
    let env = Envelope::new(types::DECK_AUDIO_SET, &audio_set).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PcAudioSet>().unwrap(), audio_set);
    assert!(!PcAudioSet::default().is_valid());
    assert!(!PcAudioSet { volume: Some(101), ..Default::default() }.is_valid());

    // Switching the output: an ID on its own is enough, and goes over the wire.
    let switch = PcAudioSet { output: Some("{0.0.0.00000000}.{headphones}".into()), ..Default::default() };
    assert!(switch.is_valid());
    let env = Envelope::new(types::DECK_AUDIO_SET, &switch).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PcAudioSet>().unwrap(), switch);
    assert!(!format!("{switch:?}").contains("headphones"), "the device ID stays out of logs");
    for bad in [String::new(), "  ".into(), "a\nb".into(), "x".repeat(deck::MAX_DEVICE_ID_BYTES + 1)] {
        assert!(!PcAudioSet { output: Some(bad), ..Default::default() }.is_valid());
    }

    // Press validation.
    let press = DeckPress { tile: "play_pause".into() };
    assert!(press.is_valid());
    let env = Envelope::new(types::DECK_PRESS, &press).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<DeckPress>().unwrap(), press);
    assert!(!DeckPress { tile: String::new() }.is_valid());
    assert!(!DeckPress { tile: "bad tile!".into() }.is_valid());
}
