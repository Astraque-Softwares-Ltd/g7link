// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use g7link_core::MediaAction;
use zbus::zvariant::OwnedValue;

use super::artwork::PNG_SIGNATURE;
use super::call::{CALL_PAUSE_TTL, PausedForCall};
use super::command_line::{
    parse_gdbus_player_properties, parse_gdbus_position, parse_mpris_bus_names, parse_playerctl_line,
};
use super::commands::{LOOP_STATUSES, Setting, compute_seek_offset_us, loop_from_mpris, loop_to_mpris};
use super::icons::{IconStore, KEPT_ICONS};
use super::session_bus::{owner_rule, parse_zbus_player_properties};
use super::*;

mod artwork;

#[test]
fn only_players_names_wake_the_owner_watch() {
    let changed = |name: &str| {
        zbus::Message::signal("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged")
            .unwrap()
            .build(&(name, "", ":1.7"))
            .unwrap()
    };
    let players = owner_rule(true).unwrap();
    assert!(players.to_string().contains("arg0namespace='org.mpris.MediaPlayer2'"));
    assert!(players.matches(&changed("org.mpris.MediaPlayer2.spotify")).unwrap());
    assert!(players.matches(&changed("org.mpris.MediaPlayer2.firefox.instance_1_23")).unwrap());
    assert!(!players.matches(&changed("org.mpris.MediaPlayer2Other")).unwrap());
    assert!(!players.matches(&changed(":1.7")).unwrap());
    assert!(owner_rule(false).unwrap().matches(&changed(":1.7")).unwrap());
}

fn sample_player(id: &str, playing: bool, position: Option<u64>) -> LocalPlayer {
    LocalPlayer {
        player: MediaPlayer {
            id: id.to_owned(),
            app: "Spotify".to_owned(),
            title: Some("Track 1".to_owned()),
            artist: Some("Artist".to_owned()),
            album: Some("Album".to_owned()),
            playing,
            duration: Some(200_000),
            position,
            actions: vec!["play".to_owned(), "pause".to_owned(), "seek".to_owned()],
            art_key: None,
            art: None,
            rate_milli: None,
            age: None,
            art_full: None,
            icon: None,
            shuffle: None,
            repeat: None,
        },
        sampled_at: None,
    }
}

#[test]
fn parses_playerctl_line_and_filters_self_player() {
    let line = "spotify\tPlaying\t/com/spotify/track/123\tMidnight City\tM83\tHurry Up, We're Dreaming\t243000000\t61500000\tfile:///tmp/cover%20art.jpg";
    let parsed = parse_playerctl_line(line).expect("valid playerctl line");
    assert_eq!(parsed.id, "spotify");
    assert_eq!(parsed.app, "Spotify");
    assert_eq!(parsed.title, "Midnight City");
    assert_eq!(parsed.artist.as_deref(), Some("M83"));
    assert_eq!(parsed.album.as_deref(), Some("Hurry Up, We're Dreaming"));
    assert!(parsed.playing);
    assert_eq!(parsed.duration, Some(243_000));
    assert_eq!(parsed.position, Some(61_500));
    assert_eq!(parsed.art_url.as_deref(), Some("file:///tmp/cover%20art.jpg"));

    // Self-player and playerctld must be ignored
    let self_line = "g7link\tPlaying\t/1\tPhone Song\tArtist\tAlbum\t1000000\t0\t";
    assert!(parse_playerctl_line(self_line).is_none());
    let daemon_line = "playerctld\tPlaying\t/1\tPhone Song\tArtist\tAlbum\t1000000\t0\t";
    assert!(parse_playerctl_line(daemon_line).is_none());
}

#[test]
fn parses_mpris_bus_names_and_excludes_g7link() {
    let gdbus_out = "([':1.0', 'org.freedesktop.DBus', 'org.mpris.MediaPlayer2.spotify', 'org.mpris.MediaPlayer2.g7link', 'org.mpris.MediaPlayer2.playerctld', 'org.mpris.MediaPlayer2.vlc.instance42'],)";
    let buses = parse_mpris_bus_names(gdbus_out);
    assert_eq!(
        buses,
        vec!["org.mpris.MediaPlayer2.spotify".to_owned(), "org.mpris.MediaPlayer2.vlc.instance42".to_owned(),]
    );
}

#[test]
fn parses_gdbus_getall_player_properties() {
    let gdbus_props = "({'PlaybackStatus': <'Playing'>, 'Position': <int64 30000000>, 'Metadata': <{'mpris:length': <int64 180000000>, 'mpris:artUrl': <'file:///home/user/Album%20Cover.png'>, 'xesam:title': <'Starlight'>, 'xesam:artist': <['Muse']>, 'xesam:album': <'Black Holes and Revelations'>}>, 'CanPlay': <true>, 'CanPause': <true>, 'CanSeek': <true>},)";
    assert_eq!(parse_gdbus_position("(<int64 1500000>,)\n"), Some(1_500_000));
    assert_eq!(parse_gdbus_position("(<<int64 7>>,)"), Some(7));
    assert_eq!(parse_gdbus_position("(<'nope'>,)"), None);

    let player = parse_gdbus_player_properties("org.mpris.MediaPlayer2.vlc", gdbus_props)
        .expect("parse gdbus properties");
    assert_eq!(player.id, "vlc");
    assert_eq!(player.app, "VLC");
    assert_eq!(player.title, "Starlight");
    assert_eq!(player.artist.as_deref(), Some("Muse"));
    assert_eq!(player.album.as_deref(), Some("Black Holes and Revelations"));
    assert!(player.playing);
    assert_eq!(player.duration, Some(180_000));
    assert_eq!(player.position, Some(30_000));
}

#[test]
fn players_meaningfully_changed_ignores_linear_progress_and_detects_seeks() {
    let old = vec![sample_player("spotify", true, Some(10_000))];
    assert!(!players_meaningfully_changed(&old, &old, Duration::ZERO));
    // 2 seconds later, position is 12_100 ms (within 1500 ms of expected 12_000 ms)
    let normal_tick = vec![sample_player("spotify", true, Some(12_100))];
    assert!(!players_meaningfully_changed(&old, &normal_tick, Duration::from_secs(2)));

    // User seeked forward to 45_000 ms
    let seeked = vec![sample_player("spotify", true, Some(45_000))];
    assert!(players_meaningfully_changed(&old, &seeked, Duration::from_secs(2)));

    // Playback paused
    let paused = vec![sample_player("spotify", false, Some(12_000))];
    assert!(players_meaningfully_changed(&old, &paused, Duration::from_secs(2)));
}

#[test]
fn progress_counts_at_the_players_rate_and_a_changed_rate_is_a_change() {
    let start = Instant::now();
    let timed = |position: u64, rate: Option<u32>, after: Duration| {
        let mut p = sample_player("vlc", true, Some(position));
        p.player.rate_milli = rate;
        p.sampled_at = Some(start + after);
        p
    };
    let old = [timed(10_000, Some(2000), Duration::ZERO)];
    // Read 4 s apart (artwork took a while), 2 s since the last state: the
    // reads' own times count, at twice the speed.
    let steady = [timed(18_000, Some(2000), Duration::from_secs(4))];
    assert!(!players_meaningfully_changed(&old, &steady, Duration::from_secs(2)));
    let at_normal_speed = [timed(14_000, Some(2000), Duration::from_secs(4))];
    assert!(players_meaningfully_changed(&old, &at_normal_speed, Duration::from_secs(2)));
    let slowed = [timed(18_000, None, Duration::from_secs(4))];
    assert!(players_meaningfully_changed(&old, &slowed, Duration::from_secs(2)));

    let base = [sample_player("vlc", false, Some(0))];
    let changes: [fn(&mut MediaPlayer); 5] = [
        |p| p.shuffle = Some(true),
        |p| p.repeat = Some("track".into()),
        |p| p.art_full = Some("0011223344556677".into()),
        |p| p.icon = Some("8899aabbccddeeff".into()),
        |p| p.rate_milli = Some(1500),
    ];
    for change in changes {
        let mut changed = base.clone();
        change(&mut changed[0].player);
        assert!(players_meaningfully_changed(&base, &changed, Duration::ZERO));
    }
}

#[test]
fn rates_are_carried_in_thousandths_when_a_receiver_takes_them() {
    assert_eq!(protocol_rate(1.5), Some(1500));
    assert_eq!(protocol_rate(0.25), Some(250));
    assert_eq!(protocol_rate(4.0), Some(4000));
    assert_eq!(protocol_rate(1.0), None, "absent means 1");
    for dropped in [0.0, -1.0, 0.1, 8.0, f64::NAN, f64::INFINITY] {
        assert_eq!(protocol_rate(dropped), None, "{dropped}");
    }
}

#[test]
fn app_icons_are_kept_by_key_and_bad_ones_refused() {
    fn lookup(entry: &str) -> Option<(String, Vec<u8>)> {
        let png = [PNG_SIGNATURE, entry.as_bytes()].concat();
        match entry {
            "spotify" => Some(("0123456789abcdef".into(), png)),
            "upper" => Some(("0123456789ABCDEF".into(), png)),
            "short" => Some(("0123".into(), png)),
            "huge" => Some(("fedcba9876543210".into(), [PNG_SIGNATURE, &[0u8; 16 * 1024][..]].concat())),
            "gif" => Some(("00000000000000ff".into(), b"GIF89a".to_vec())),
            _ => None,
        }
    }
    let icons_store: &'static Mutex<IconStore> = Box::leak(Box::new(Mutex::new(IconStore::new())));
    let mut icons = IconCache::new(icons_store, lookup);
    assert_eq!(icons.key_for("spotify").as_deref(), Some("0123456789abcdef"));
    assert_eq!(icons.key_for("spotify").as_deref(), Some("0123456789abcdef"));
    let png = lock(icons_store).get("0123456789abcdef").map(|png| png.to_vec());
    assert_eq!(png, Some([PNG_SIGNATURE, &b"spotify"[..]].concat()));
    for refused in ["upper", "short", "huge", "gif", "missing"] {
        assert_eq!(icons.key_for(refused), None, "{refused}");
    }
    for n in 0..KEPT_ICONS + 1 {
        lock(icons_store).insert(format!("{n:016x}"), PNG_SIGNATURE.to_vec());
    }
    assert_eq!(lock(icons_store).pngs.len(), KEPT_ICONS);
}

#[test]
fn shuffle_and_loop_take_only_their_values() {
    let of = Setting::of;
    assert_eq!(of(MediaAction::Shuffle, Some("on")), Ok(Some(Setting::Shuffle(true))));
    assert_eq!(of(MediaAction::Shuffle, Some("off")), Ok(Some(Setting::Shuffle(false))));
    assert_eq!(of(MediaAction::Loop, Some("none")), Ok(Some(Setting::Loop("None"))));
    assert_eq!(of(MediaAction::Loop, Some("track")), Ok(Some(Setting::Loop("Track"))));
    assert_eq!(of(MediaAction::Loop, Some("playlist")), Ok(Some(Setting::Loop("Playlist"))));
    for (action, value) in [
        (MediaAction::Shuffle, None),
        (MediaAction::Shuffle, Some("yes")),
        (MediaAction::Loop, None),
        (MediaAction::Loop, Some("Track")),
        (MediaAction::Loop, Some("on")),
    ] {
        assert!(of(action, value).is_err(), "{action:?} {value:?}");
    }
    assert_eq!(of(MediaAction::Play, Some("on")), Ok(None), "ignored for the rest");
    for (mpris, wire) in LOOP_STATUSES {
        assert_eq!(loop_from_mpris(mpris), Some(wire));
        assert_eq!(loop_to_mpris(wire), Some(mpris));
    }
    assert_eq!(loop_from_mpris("track"), None);
}

#[test]
fn paused_for_call_expires_after_ttl() {
    let start = Instant::now();
    let mut state = PausedForCall { players: vec!["spotify".to_string()], paused_at: start };
    let expired = state.take_valid(start + CALL_PAUSE_TTL + Duration::from_secs(1));
    assert!(expired.is_empty());
}

#[test]
fn parses_zbus_getall_player_properties_and_seek_offset() {
    use zbus::zvariant::Value;

    let mut meta: HashMap<&str, Value<'_>> = HashMap::new();
    meta.insert("xesam:title", Value::from("Instant Crush"));
    meta.insert("xesam:artist", Value::from(vec!["Daft Punk", "Julian Casablancas"]));
    meta.insert("xesam:album", Value::from("Random Access Memories"));
    meta.insert("mpris:length", Value::from(337_000_000_i64));
    meta.insert("mpris:artUrl", Value::from("file:///tmp/ram.jpg"));

    let mut player_props: HashMap<String, OwnedValue> = HashMap::new();
    player_props.insert("PlaybackStatus".to_owned(), OwnedValue::try_from(Value::from("Playing")).unwrap());
    player_props.insert("Position".to_owned(), OwnedValue::try_from(Value::from(45_000_000_i64)).unwrap());
    player_props.insert("Metadata".to_owned(), OwnedValue::try_from(Value::from(meta)).unwrap());
    player_props.insert("CanPlay".to_owned(), OwnedValue::try_from(Value::from(true)).unwrap());
    player_props.insert("CanPause".to_owned(), OwnedValue::try_from(Value::from(true)).unwrap());
    player_props.insert("CanSeek".to_owned(), OwnedValue::try_from(Value::from(true)).unwrap());

    let parsed = parse_zbus_player_properties("org.mpris.MediaPlayer2.spotify", None, &player_props).unwrap();
    assert_eq!(parsed.id, "spotify");
    assert_eq!(parsed.app, "Spotify");
    assert_eq!(parsed.title, "Instant Crush");
    assert_eq!(parsed.artist.as_deref(), Some("Daft Punk, Julian Casablancas"));
    assert_eq!(parsed.album.as_deref(), Some("Random Access Memories"));
    assert!(parsed.playing);
    assert_eq!(parsed.duration, Some(337_000));
    assert_eq!(parsed.position, Some(45_000));
    assert_eq!(parsed.art_url.as_deref(), Some("file:///tmp/ram.jpg"));
    assert_eq!((parsed.rate_milli, parsed.shuffle, parsed.repeat), (None, None, None));
    assert_eq!(parsed.actions, ["play", "pause", "next", "previous", "seek"]);
    assert_eq!(parsed.desktop_entry, None);

    let value = |v: Value<'_>| OwnedValue::try_from(v).unwrap();
    let mut root: HashMap<String, OwnedValue> = HashMap::new();
    root.insert("Identity".to_owned(), value(Value::from("Spotify Premium")));
    root.insert("DesktopEntry".to_owned(), value(Value::from("com.spotify.Client")));
    player_props.insert("Rate".to_owned(), value(Value::from(1.5_f64)));
    player_props.insert("Shuffle".to_owned(), value(Value::from(true)));
    player_props.insert("LoopStatus".to_owned(), value(Value::from("Playlist")));
    let parsed =
        parse_zbus_player_properties("org.mpris.MediaPlayer2.spotify", Some(&root), &player_props).unwrap();
    assert_eq!(parsed.app, "Spotify Premium");
    assert_eq!(parsed.desktop_entry.as_deref(), Some("com.spotify.Client"));
    assert_eq!(
        (parsed.rate_milli, parsed.shuffle, parsed.repeat),
        (Some(1500), Some(true), Some("playlist"))
    );
    assert_eq!(parsed.actions, ["play", "pause", "next", "previous", "seek", "shuffle", "loop"]);

    // Read-only without CanControl; a rate of 0 or 1 is none; an
    // unknown LoopStatus isn't offered.
    player_props.insert("CanControl".to_owned(), value(Value::from(false)));
    player_props.insert("Rate".to_owned(), value(Value::from(0.0_f64)));
    player_props.insert("LoopStatus".to_owned(), value(Value::from("Forever")));
    let parsed =
        parse_zbus_player_properties("org.mpris.MediaPlayer2.spotify", Some(&root), &player_props).unwrap();
    assert_eq!((parsed.rate_milli, parsed.shuffle, parsed.repeat), (None, Some(true), None));
    assert!(!parsed.actions.iter().any(|a| a == "shuffle" || a == "loop"));
    player_props.insert("Rate".to_owned(), value(Value::from(1.0_f64)));
    let parsed = parse_zbus_player_properties("org.mpris.MediaPlayer2.spotify", None, &player_props).unwrap();
    assert_eq!(parsed.rate_milli, None);

    assert_eq!(compute_seek_offset_us(60_000_000, 45_000_000), 15_000_000);
    assert_eq!(compute_seek_offset_us(10_000_000, 45_000_000), -35_000_000);
}

#[test]
fn paused_for_call_returns_players_within_ttl() {
    let start = Instant::now();
    let mut state =
        PausedForCall { players: vec!["spotify".to_string(), "vlc".to_string()], paused_at: start };
    let valid = state.take_valid(start + Duration::from_secs(10));
    assert_eq!(valid, vec!["spotify".to_string(), "vlc".to_string()]);
    assert!(state.take_valid(start + Duration::from_secs(11)).is_empty());
}
