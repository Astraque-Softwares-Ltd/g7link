// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn play_on_phone_messages_validate() {
    let offer = MediaWatch { player: "Chrome".into(), title: Some("A video".into()), file: None };
    assert!(offer.is_valid());
    assert!(!MediaWatch { player: String::new(), title: None, file: None }.is_valid());
    assert!(!MediaWatch { player: "p".repeat(257), title: None, file: None }.is_valid());
    assert!(!MediaWatch { player: "Chrome".into(), title: Some("t".repeat(257)), file: None }.is_valid());

    // A file offer: a plain name and a size; it goes over the wire as is.
    let file = WatchFile { name: "Holiday.mp4".into(), size: 1_000, position: 61_500 };
    let with_file = MediaWatch { player: "vlc".into(), title: None, file: Some(file.clone()) };
    assert!(with_file.is_valid());
    let env = Envelope::new(types::MEDIA_WATCH, &with_file).unwrap();
    assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<MediaWatch>().unwrap(), with_file);
    for bad in [
        WatchFile { name: String::new(), ..file.clone() },
        WatchFile { name: "a/b.mp4".into(), ..file.clone() },
        WatchFile { name: "a\\b.mp4".into(), ..file.clone() },
        WatchFile { size: 0, ..file.clone() },
    ] {
        assert!(!MediaWatch { file: Some(bad.clone()), ..with_file.clone() }.is_valid(), "{bad:?}");
    }

    let screen = MirrorStart {
        max_size: 1280,
        fps: 30,
        bitrate: 4_000_000,
        audio: true,
        session: mirror::SCREEN,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: Some("Chrome".into()),
        sound_only: false,
        apps_only: false,
        agent: None,
    };
    let claude = || MirrorAgent { name: "Claude".into(), thread: "t1a2b3".into() };
    assert!(screen.is_valid());
    // Watching is of the PC's screen session only, never with an app.
    assert!(!MirrorStart { session: 3, ..screen.clone() }.is_valid());
    assert!(
        !MirrorStart { agent: Some(claude()), ..screen.clone() }.is_valid(),
        "an agent uses an app, not the screen"
    );
    let window =
        MirrorStart { session: 3, app: Some("com.example.app".into()), watch: None, ..screen.clone() };
    assert!(MirrorStart { agent: Some(claude()), ..window.clone() }.is_valid());
    for odd in [
        MirrorAgent { name: " ".into(), ..claude() },
        MirrorAgent { name: "a\nb".into(), ..claude() },
        MirrorAgent { name: "a".repeat(41), ..claude() },
        MirrorAgent { thread: String::new(), ..claude() },
        MirrorAgent { thread: "../x".into(), ..claude() },
    ] {
        assert!(!MirrorStart { agent: Some(odd), ..window.clone() }.is_valid());
    }
    assert!(!MirrorStart { session: 3, app: Some("com.example.app".into()), ..screen.clone() }.is_valid());
    assert!(!MirrorStart { watch: Some(String::new()), ..screen.clone() }.is_valid());
    // Older PCs and phones leave it out.
    let plain = MirrorStart { watch: None, ..screen };
    let mut bytes = Vec::new();
    ciborium::into_writer(&plain, &mut bytes).unwrap();
    let back: MirrorStart = ciborium::from_reader(bytes.as_slice()).unwrap();
    assert_eq!(back, plain);
}

fn media_player() -> super::MediaPlayer {
    super::MediaPlayer {
        id: "spotify".into(),
        app: "Spotify".into(),
        title: Some("Song".into()),
        artist: None,
        album: None,
        playing: true,
        duration: Some(200_000),
        position: Some(10_000),
        actions: vec!["play".into(), "shuffle".into(), "loop".into()],
        art_key: Some("0123456789abcdef".into()),
        art: None,
        rate_milli: Some(1500),
        age: Some(300),
        art_full: Some("fedcba9876543210".into()),
        icon: Some("00112233aabbccdd".into()),
        shuffle: Some(true),
        repeat: Some(super::media_loop::PLAYLIST.into()),
    }
}

#[test]
fn media_players_carry_rate_age_art_icon_shuffle_and_loop() {
    use super::{MediaState, types};
    let player = media_player();
    let state = MediaState { players: vec![player.clone()] };
    round_trip(types::MEDIA_STATE, &state);
    // On the wire: `rate` is a float and `loop` is the name.
    let env = crate::Envelope::new(types::MEDIA_STATE, &state).unwrap();
    let players = env.b.as_ref().unwrap().as_map().unwrap()[0].1.as_array().unwrap();
    let fields = players[0].as_map().unwrap();
    let field = |name: &str| fields.iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v.clone());
    assert_eq!(field("rate").and_then(|v| v.as_float()), Some(1.5));
    assert_eq!(field("loop").and_then(|v| v.as_text().map(str::to_owned)).as_deref(), Some("playlist"));
    assert!(field("rate_milli").is_none() && field("repeat").is_none());
    assert_eq!(player.clone().sanitized(), Some(player.clone()));

    // A player from an older version has none of them.
    let mut old = player.clone();
    (old.rate_milli, old.age, old.art_full, old.icon, old.shuffle, old.repeat) =
        (None, None, None, None, None, None);
    let env = crate::Envelope::new(types::MEDIA_STATE, &MediaState { players: vec![old.clone()] }).unwrap();
    let body = env.b.as_ref().unwrap();
    let fields = body.as_map().unwrap()[0].1.as_array().unwrap()[0].as_map().unwrap().len();
    assert_eq!(fields, 8, "only what was there before");
    round_trip(types::MEDIA_STATE, &MediaState { players: vec![old] });
}

#[test]
fn a_bad_rate_is_dropped_and_other_fields_cleaned() {
    use super::{MediaState, media_limits, types};
    let with_rate = |rate: ciborium::Value| {
        let state = MediaState { players: vec![media_player()] };
        let mut value = crate::Envelope::new(types::MEDIA_STATE, &state).unwrap().b.unwrap();
        let ciborium::Value::Map(top) = &mut value else { unreachable!() };
        let ciborium::Value::Array(players) = &mut top[0].1 else { unreachable!() };
        let ciborium::Value::Map(fields) = &mut players[0] else { unreachable!() };
        for (k, v) in fields.iter_mut() {
            if k.as_text() == Some("rate") {
                *v = rate.clone();
            }
        }
        let state: MediaState = value.deserialized().unwrap();
        state.players[0].rate_milli
    };
    assert_eq!(with_rate(ciborium::Value::Float(0.25)), Some(250));
    assert_eq!(with_rate(ciborium::Value::Float(4.0)), Some(4000));
    assert_eq!(with_rate(ciborium::Value::Integer(2.into())), Some(2000), "an integer is a rate too");
    assert_eq!(with_rate(ciborium::Value::Float(0.2)), None);
    assert_eq!(with_rate(ciborium::Value::Float(4.5)), None);
    assert_eq!(with_rate(ciborium::Value::Float(f64::NAN)), None);
    assert_eq!(with_rate(ciborium::Value::Float(f64::INFINITY)), None);
    assert_eq!(with_rate(ciborium::Value::Integer((-1).into())), None);
    assert_eq!(with_rate(ciborium::Value::Text("fast".into())), None, "not a number: no rate");

    let mut player = media_player();
    player.rate_milli = Some(5000);
    player.icon = Some("NOTHEX0123456789".into());
    player.art_full = Some("k".repeat(media_limits::ART_KEY_BYTES + 1));
    player.repeat = Some("forever".into());
    player.actions.push("bogus".into());
    let clean = player.sanitized().unwrap();
    assert_eq!((clean.rate_milli, clean.icon, clean.art_full, clean.repeat), (None, None, None, None));
    assert_eq!(clean.actions, ["play", "shuffle", "loop"]);
}

#[test]
fn position_moves_on_with_rate_and_age() {
    let mut player = media_player();
    // 10 s, sampled 300 ms before sending, 1 s since it arrived, at 1.5×.
    assert_eq!(player.position_at(1_000), Some(10_000 + 1_950));
    player.rate_milli = None;
    assert_eq!(player.position_at(1_000), Some(11_300), "no rate is 1");
    player.age = None;
    assert_eq!(player.position_at(0), Some(10_000));
    assert_eq!(player.position_at(500_000), Some(200_000), "never past the end");
    player.playing = false;
    assert_eq!(player.position_at(5_000), Some(10_000), "paused stays put");
    player.position = None;
    assert_eq!(player.position_at(5_000), None);
}

#[test]
fn shuffle_and_loop_commands_need_a_value() {
    use super::{MediaArtMeta, MediaCommand, MediaIcon, MediaKey, is_media_icon_key, media_limits, types};
    let command = |action: &str, value: Option<&str>| MediaCommand {
        player: "spotify".into(),
        action: action.into(),
        position: None,
        value: value.map(str::to_owned),
    };
    assert!(command("shuffle", Some("on")).value_fits() && command("shuffle", Some("off")).value_fits());
    assert!(!command("shuffle", None).value_fits() && !command("shuffle", Some("yes")).value_fits());
    assert!(command("loop", Some("track")).value_fits() && !command("loop", Some("all")).value_fits());
    assert!(!command("loop", None).value_fits());
    assert!(command("play", None).value_fits() && command("play", Some("x")).value_fits());
    round_trip(types::MEDIA_COMMAND, &command("loop", Some("none")));

    round_trip(types::MEDIA_ICON, &MediaKey { key: "00112233aabbccdd".into() });
    round_trip(types::MEDIA_ICON, &MediaIcon { png: vec![0x89, b'P', b'N', b'G'] });
    assert!(is_media_icon_key("00112233aabbccdd"));
    assert!(!is_media_icon_key("00112233AABBCCDD") && !is_media_icon_key("0011") && !is_media_icon_key(""));
    let meta = |length: u64, format: &str| MediaArtMeta { length, format: format.into() };
    assert!(meta(1, "jpeg").is_valid() && meta(media_limits::ART_FULL_BYTES as u64, "png").is_valid());
    assert!(!meta(media_limits::ART_FULL_BYTES as u64 + 1, "png").is_valid());
    assert!(!meta(0, "png").is_valid() && !meta(10, "gif").is_valid());
    round_trip(types::MEDIA_ART_META, &meta(10, "png"));
}
