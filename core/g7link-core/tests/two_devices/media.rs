// SPDX-License-Identifier: MPL-2.0
use std::sync::atomic::Ordering;

use g7link_core::{DeviceKind, Error, MediaAction, MediaPlayer, NodeEvent};

use crate::files::data;
use crate::harness::{TestDevice, device, device_with, pair_qr, wait_for, with_timeout};

pub(crate) fn player(id: &str, title: &str, art: Option<(&str, Vec<u8>)>) -> MediaPlayer {
    MediaPlayer {
        id: id.into(),
        app: "Music".into(),
        title: Some(title.into()),
        artist: Some("Artist".into()),
        album: None,
        playing: true,
        duration: Some(200_000),
        position: Some(12_000),
        actions: vec!["play".into(), "pause".into(), "next".into(), "seek".into(), "bogus".into()],
        art_key: art.as_ref().map(|(key, _)| (*key).into()),
        art: art.map(|(_, bytes)| bytes),
        rate_milli: None,
        age: None,
        art_full: None,
        icon: None,
        shuffle: None,
        repeat: None,
    }
}

pub(crate) fn media_of(device: g7link_core::DeviceId) -> impl FnMut(&NodeEvent) -> Option<Vec<MediaPlayer>> {
    move |e| match e {
        NodeEvent::MediaChanged { device: d, players } if *d == device => Some(players.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn media_is_shared_and_controlled_with_consent() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // The phone plays something; the PC gets it with its artwork.
    let art = data(30_000, 7);
    phone.node.media_changed(vec![player("com.music", "Song", Some(("a1", art.clone())))]).await;
    let players = wait_for(&mut pc, "media", media_of(phone_id)).await;
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].title.as_deref(), Some("Song"));
    assert_eq!(players[0].art.as_deref(), Some(&art[..]));
    assert_eq!(players[0].actions, ["play", "pause", "next", "seek"], "unknown actions are dropped");

    // Artwork goes once per session; a new picture goes again.
    phone.node.media_changed(vec![player("com.music", "Song", Some(("a1", art.clone())))]).await;
    let players = wait_for(&mut pc, "same art", media_of(phone_id)).await;
    assert_eq!((players[0].art_key.as_deref(), players[0].art.as_ref()), (Some("a1"), None));
    phone.node.media_changed(vec![player("com.music", "Next song", Some(("a2", vec![9; 10])))]).await;
    // (A state sent as the session started may arrive in between.)
    let players = wait_for(&mut pc, "new art", |e| {
        media_of(phone_id)(e).filter(|p| p.first().is_some_and(|p| p.title.as_deref() == Some("Next song")))
    })
    .await;
    assert_eq!(players[0].art.as_deref(), Some(&[9; 10][..]));

    // The PC controls it.
    with_timeout("pause", pc.node.media_command(phone_id, "com.music".into(), MediaAction::Pause, None))
        .await
        .expect("paused");
    with_timeout(
        "seek",
        pc.node.media_command(phone_id, "com.music".into(), MediaAction::Seek, Some(60_000)),
    )
    .await
    .expect("sought");
    assert_eq!(
        *phone.platform.media.lock().unwrap(),
        [
            ("com.music".to_owned(), MediaAction::Pause, None),
            ("com.music".to_owned(), MediaAction::Seek, Some(60_000))
        ]
    );
    let gone = pc.node.media_command(phone_id, "gone".into(), MediaAction::Play, None).await;
    assert!(matches!(gone, Err(Error::NotFound)), "{gone:?}");
    let no_position = pc.node.media_command(phone_id, "com.music".into(), MediaAction::Seek, None).await;
    assert!(no_position.is_err(), "{no_position:?}");

    // The PC turns media off for the phone: it's cleared there at once,
    // and the phone stops taking its commands only if the phone turns it off.
    pc.node.set_device_toggle(phone_id, "media", false).unwrap();
    assert!(wait_for(&mut pc, "cleared", media_of(phone_id)).await.is_empty());
    let off = pc.node.media_command(phone_id, "com.music".into(), MediaAction::Play, None).await;
    assert!(matches!(off, Err(Error::Denied)), "{off:?}");
    // On again: the PC asks for what plays now.
    pc.node.set_device_toggle(phone_id, "media", true).unwrap();
    let players = wait_for(&mut pc, "synced", media_of(phone_id)).await;
    assert_eq!(players[0].title.as_deref(), Some("Next song"));

    // The phone turns it off for the PC: the PC is told nothing plays, and
    // commands are refused.
    phone.node.set_device_toggle(pc_id, "media", false).unwrap();
    assert!(wait_for(&mut pc, "cleared by the phone", media_of(phone_id)).await.is_empty());
    let denied = pc.node.media_command(phone_id, "com.music".into(), MediaAction::Play, None).await;
    assert!(matches!(denied, Err(Error::Denied)), "{denied:?}");

    // And the other way: the PC's own players reach the phone once the
    // phone allows media again.
    phone.node.set_device_toggle(pc_id, "media", true).unwrap();
    pc.node.media_changed(vec![player("spotify", "On the PC", None)]).await;
    let players = wait_for(&mut phone, "pc media", |e| match e {
        NodeEvent::MediaChanged { device, players } if *device == pc_id && !players.is_empty() => {
            Some(players.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(players[0].title.as_deref(), Some("On the PC"));
    with_timeout(
        "phone controls the pc",
        phone.node.media_command(pc_id, "spotify".into(), MediaAction::Next, None),
    )
    .await
    .expect("next");
    assert_eq!(pc.platform.media.lock().unwrap()[0], ("spotify".to_owned(), MediaAction::Next, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn pc_playback_reaches_both_phones_with_large_artwork() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut first = device("Pixel", DeviceKind::Phone).await;
    let mut second = device("Tablet", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut first).await;
    let pc_id = pc.node.device_id();

    let players = (0..4)
        .map(|i| {
            let mut p = player(
                &format!("player-{i}"),
                &format!("Video {i}"),
                Some((&format!("art-{i}"), vec![i; 256 * 1024])),
            );
            p.playing = i == 3;
            p
        })
        .collect::<Vec<_>>();
    pc.node.media_changed(players.clone()).await;
    let state = wait_for(&mut first, "first phone sees video", media_of(pc_id)).await;
    assert_eq!(state.len(), 4);
    assert!(state[3].playing && state[3].art.is_some());

    // The second phone joins after playback started. Use a separate event
    // subscription so waiting for pairing can't consume its first snapshot.
    let mut events = second.node.events();
    pair_qr(&mut pc, &mut second).await;
    let state = with_timeout("second phone sees the already playing video", async {
        loop {
            if let Some(players) = media_of(pc_id)(&events.recv().await.unwrap()) {
                break players;
            }
        }
    })
    .await;
    assert_eq!(state.len(), 4);
    assert!(state[3].playing && state[3].art.is_some());

    let mut paused = players;
    paused[3].playing = false;
    pc.node.media_changed(paused).await;
    for phone in [&mut first, &mut second] {
        let state = wait_for(phone, "phone sees the pause", |event| {
            media_of(pc_id)(event).filter(|players| players.len() == 4 && !players[3].playing)
        })
        .await;
        assert_eq!(state[3].title.as_deref(), Some("Video 3"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pc_audio_volume_mute_output_devices_and_smart_clipboard_context_chips_flow_end_to_end() {
    use g7link_core::{AudioOutputDevice, ClipKind, DECK_ACTIONS, DeckState, PC_AUDIO};

    let mut pc =
        device_with("Desktop", DeviceKind::Desktop, &[DECK_ACTIONS, PC_AUDIO, "clipboard.sync"]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &["clipboard.sync"]).await;

    let initial_state = DeckState {
        playing: false,
        volume: 75,
        muted: false,
        mic_muted: Some(false),
        output_devices: vec![
            AudioOutputDevice {
                id: "{0.0.0.00000000}.{speakers-id}".into(),
                name: "Speakers (Realtek Audio)".into(),
                is_default: true,
            },
            AudioOutputDevice {
                id: "{0.0.0.00000000}.{headphones-id}".into(),
                name: "Headphones (USB DAC)".into(),
                is_default: false,
            },
        ],
    };
    pc.node.set_deck_state(initial_state.clone()).await.unwrap();

    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Initial DeckState with active output devices arrives on connect.
    let got_state = wait_for(&mut phone, "initial deck state with output devices", |e| match e {
        NodeEvent::DeckState { device, state } if *device == pc_id && *state == initial_state => {
            Some(state.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(got_state.default_output_name(), Some("Speakers (Realtek Audio)"));
    assert_eq!(got_state.output_devices.len(), 2);

    // Phone sets PC volume and mute (`pc_actions` is ON by default).
    with_timeout("set pc volume 40", phone.node.set_pc_audio(pc_id, Some(40), None)).await.unwrap();
    let after_vol = wait_for(&mut phone, "deck state volume 40", |e| match e {
        NodeEvent::DeckState { device, state } if *device == pc_id && state.volume == 40 => {
            Some(state.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(after_vol.volume, 40);
    assert!(!after_vol.muted);

    with_timeout("set pc mute true", phone.node.set_pc_audio(pc_id, None, Some(true))).await.unwrap();
    let after_mute = wait_for(&mut phone, "deck state muted true", |e| match e {
        NodeEvent::DeckState { device, state } if *device == pc_id && state.muted => Some(state.clone()),
        _ => None,
    })
    .await;
    assert!(after_mute.muted);
    assert_eq!(*pc.platform.pc_audio_changes.lock().unwrap(), vec![(Some(40), None), (None, Some(true))]);

    // Out-of-range volume or empty request is rejected as a protocol error.
    assert!(matches!(phone.node.set_pc_audio(pc_id, Some(101), None).await, Err(Error::Protocol(_))));
    assert!(matches!(phone.node.set_pc_audio(pc_id, None, None).await, Err(Error::Protocol(_))));

    // When both `pc_actions` and `remote_input` are off, `set_pc_audio` is denied.
    pc.node.set_device_toggle(phone_id, "pc_actions", false).unwrap();
    assert!(matches!(phone.node.set_pc_audio(pc_id, Some(50), None).await, Err(Error::Denied)));

    // Switching the output is a PC action too.
    let headphones = "{0.0.0.00000000}.{headphones-id}".to_owned();
    assert!(matches!(phone.node.set_pc_audio_output(pc_id, headphones.clone()).await, Err(Error::Denied)));
    assert!(pc.platform.pc_audio_outputs.lock().unwrap().is_empty());

    // Turning `pc_actions` back on re-enables `set_pc_audio`.
    pc.node.set_device_toggle(phone_id, "pc_actions", true).unwrap();

    // The phone switches the PC to the headphones; its list then shows them as the default.
    with_timeout("switch pc output", phone.node.set_pc_audio_output(pc_id, headphones.clone()))
        .await
        .unwrap();
    let switched = wait_for(&mut phone, "deck state with headphones default", |e| match e {
        NodeEvent::DeckState { device, state }
            if *device == pc_id && state.default_output_name() == Some("Headphones (USB DAC)") =>
        {
            Some(state.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(switched.output_devices.iter().filter(|d| d.is_default).count(), 1);
    assert_eq!(*pc.platform.pc_audio_outputs.lock().unwrap(), vec![headphones]);
    assert!(matches!(phone.node.set_pc_audio_output(pc_id, String::new()).await, Err(Error::Protocol(_))));
    with_timeout("set pc audio unmute + 65", phone.node.set_pc_audio(pc_id, Some(65), Some(false)))
        .await
        .unwrap();

    // Phone as speaker needs the phone's `media` permission to start; stopping is always allowed.
    pc.node.set_device_toggle(phone_id, "media", false).unwrap();
    assert!(matches!(
        phone.node.set_pc_audio(pc_id, Some(g7link_core::deck::PHONE_SPEAKER_ON), None).await,
        Err(Error::Denied)
    ));
    with_timeout(
        "phone speaker off while media is off",
        phone.node.set_pc_audio(pc_id, Some(g7link_core::deck::PHONE_SPEAKER_OFF), None),
    )
    .await
    .unwrap();
    pc.node.set_device_toggle(phone_id, "media", true).unwrap();
    with_timeout(
        "phone speaker on",
        phone.node.set_pc_audio(pc_id, Some(g7link_core::deck::PHONE_SPEAKER_ON), None),
    )
    .await
    .unwrap();

    // Smart clipboard context chips: phone sends different text clips to PC,
    // and PC classifies each into at most 1 context chip (and None for OTP).
    let cases = [
        ("https://g7.astraque.io/docs?ref=clip", Some((ClipKind::WebLink, "Open"))),
        (
            "1600 Amphitheatre Parkway, Mountain View, CA 94043",
            Some((ClipKind::StreetAddress, "Open in Maps")),
        ),
        ("+1 (415) 555-0199", Some((ClipKind::PhoneNumber, "Call"))),
        ("1Z999AA10123456784", Some((ClipKind::TrackingNumber, "Track"))),
        ("hello@g7link.app", Some((ClipKind::Email, "Email"))),
        ("Your verification code is 482910", None),
        ("Just a regular sentence with no special action.", None),
    ];

    for (text, expected) in cases {
        with_timeout("send clipboard", phone.node.send_clipboard(pc_id, text.into())).await.unwrap();
        wait_for(&mut pc, "clipboard received", |e| match e {
            NodeEvent::ClipboardReceived { device } if *device == phone_id => Some(()),
            _ => None,
        })
        .await;
        let suggestion = pc.node.last_clip_suggestion();
        match expected {
            Some((kind, label)) => {
                let (from, s) = suggestion.unwrap_or_else(|| panic!("expected chip for {text:?}"));
                assert_eq!(from, phone_id);
                assert_eq!(s.kind, kind, "wrong kind for {text:?}");
                assert_eq!(s.action_label(), label, "wrong label for {text:?}");
                assert!(!format!("{s:?}").contains(&s.target), "Debug must not leak target");
            }
            None => {
                assert!(suggestion.is_none(), "expected no chip for {text:?}, got {suggestion:?}");
            }
        }
    }
}

/// Play on phone for a video file: the phone reads only the file the PC
/// offered, in ranges, while the offer is open.
#[tokio::test(flavor = "multi_thread")]
async fn play_on_phone_offers_a_video_file_the_phone_reads_in_ranges() {
    use g7link_core::{MEDIA_STREAM, MEDIA_WATCH, MEDIA_WATCH_MAX_READ};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[MEDIA_STREAM]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[MEDIA_WATCH, g7link_core::MIRROR_VIEW]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Nothing offered yet: nothing to read.
    let early = phone.node.watch_file_read(pc_id, 0, 1024).await;
    assert!(matches!(early, Err(Error::Denied)), "{early:?}");

    let dir = tempfile::tempdir().unwrap();
    let movie = dir.path().join("Holiday.mp4");
    let bytes: Vec<u8> = (0..(MEDIA_WATCH_MAX_READ as usize + 300_000)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&movie, &bytes).unwrap();
    with_timeout(
        "offer the file",
        pc.node.offer_watch_file(phone_id, "vlc".into(), Some("Holiday".into()), movie.clone(), 61_500),
    )
    .await
    .unwrap();
    let offered = format!("vlc: Holiday [Holiday.mp4 {} at 61500]", bytes.len());
    assert_eq!(*phone.platform.watch_offers.lock().unwrap(), [offered]);

    // Ranges come back as they are on the PC, capped at one read's worth.
    let (size, head) =
        with_timeout("read the start", phone.node.watch_file_read(pc_id, 0, 1000)).await.unwrap();
    assert_eq!((size, head.as_slice()), (bytes.len() as u64, &bytes[..1000]));
    let (_, big) = with_timeout("read a lot", phone.node.watch_file_read(pc_id, 10, u64::MAX)).await.unwrap();
    assert_eq!(big.len() as u64, MEDIA_WATCH_MAX_READ);
    assert_eq!(big.as_slice(), &bytes[10..10 + MEDIA_WATCH_MAX_READ as usize]);
    let tail_at = bytes.len() as u64 - 100;
    let (_, tail) =
        with_timeout("read the end", phone.node.watch_file_read(pc_id, tail_at, 4096)).await.unwrap();
    assert_eq!(tail.as_slice(), &bytes[tail_at as usize..]);
    let (_, past) =
        with_timeout("read past it", phone.node.watch_file_read(pc_id, bytes.len() as u64 + 5, 10))
            .await
            .unwrap();
    assert!(past.is_empty());

    // A streamed offer replaces it: the file can't be read any more.
    with_timeout("offer a stream", pc.node.offer_watch(phone_id, "Chrome".into(), None)).await.unwrap();
    let after = phone.node.watch_file_read(pc_id, 0, 10).await;
    assert!(matches!(after, Err(Error::Denied)), "{after:?}");

    // Turning media off for the phone takes the offer back, and turning it on again doesn't restore it.
    with_timeout(
        "offer the file again",
        pc.node.offer_watch_file(phone_id, "vlc".into(), None, movie.clone(), 0),
    )
    .await
    .unwrap();
    with_timeout("read it again", phone.node.watch_file_read(pc_id, 0, 10)).await.unwrap();
    pc.node.set_device_toggle(phone_id, "media", false).unwrap();
    let off = phone.node.watch_file_read(pc_id, 0, 10).await;
    assert!(matches!(off, Err(Error::Denied)), "{off:?}");
    pc.node.set_device_toggle(phone_id, "media", true).unwrap();
    let on_again = phone.node.watch_file_read(pc_id, 0, 10).await;
    assert!(matches!(on_again, Err(Error::Denied)), "{on_again:?}");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn play_on_phone_lets_the_phone_watch_only_what_the_pc_offered() {
    use g7link_core::{MEDIA_STREAM, MEDIA_WATCH, MIRROR_SCREEN, MirrorStart};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[MEDIA_STREAM]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[MEDIA_WATCH, g7link_core::MIRROR_VIEW]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let watch = |player: &str| MirrorStart {
        max_size: 1280,
        fps: 30,
        bitrate: 4_000_000,
        audio: true,
        session: MIRROR_SCREEN,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: Some(player.into()),
        sound_only: false,
        apps_only: false,
        agent: None,
    };

    // Not offered: the phone can't watch, and the PC isn't asked to share its screen.
    let early = phone.node.mirror_start(pc_id, watch("Chrome")).await;
    assert!(matches!(early, Err(Error::Denied)), "{early:?}");
    assert!(pc.platform.mirror_asks.lock().unwrap().is_empty());

    with_timeout("offer", pc.node.offer_watch(phone_id, "Chrome".into(), Some("A video".into())))
        .await
        .unwrap();
    assert_eq!(*phone.platform.watch_offers.lock().unwrap(), ["Chrome: A video"]);

    // Another player than the one offered: no.
    let other = phone.node.mirror_start(pc_id, watch("Spotify")).await;
    assert!(matches!(other, Err(Error::Denied)), "{other:?}");

    // The one offered: the PC streams it, with its sound.
    with_timeout("watch", phone.node.mirror_start(pc_id, watch("Chrome"))).await.unwrap();
    assert_eq!(*pc.platform.mirror_asks.lock().unwrap(), ["start 1280 with sound watching Chrome"]);
    // The PC may open the stream to it, though screen sharing is off for the phone.
    let stream = with_timeout("open", pc.node.mirror_open(phone_id)).await.unwrap();
    drop(stream);

    // Stopped and started again (the phone rotated): still allowed.
    with_timeout("stop", phone.node.mirror_stop(pc_id, MIRROR_SCREEN)).await;
    with_timeout("watch again", phone.node.mirror_start(pc_id, watch("Chrome"))).await.unwrap();

    // The screen itself stays off limits.
    let screen = MirrorStart { watch: None, audio: false, ..watch("Chrome") };
    let denied = phone.node.mirror_start(pc_id, screen).await;
    assert!(matches!(denied, Err(Error::Denied)), "{denied:?}");

    // With media off for the phone, the PC can't offer.
    pc.node.set_device_toggle(phone_id, "media", false).unwrap();
    let off = pc.node.offer_watch(phone_id, "Chrome".into(), None).await;
    assert!(matches!(off, Err(Error::Denied)), "{off:?}");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn play_on_phone_needs_a_phone_that_can_watch() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MEDIA_STREAM]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[]).await;
    pair_qr(&mut pc, &mut phone).await;
    let offer = pc.node.offer_watch(phone.node.device_id(), "Chrome".into(), None).await;
    assert!(matches!(offer, Err(Error::Unsupported)), "{offer:?}");
    assert!(phone.platform.watch_offers.lock().unwrap().is_empty());
    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

// ---- Media: large artwork, icons, rate and age (docs/protocol/media.md §2.1-2.3) ----

/// A JPEG's first bytes, then filler, `len` bytes in all.
pub(crate) fn jpeg(len: usize) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
    bytes.resize(len, 7);
    bytes
}

fn png(len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(len, 3);
    bytes
}

const ICON_KEY: &str = "00112233aabbccdd";

/// A PC and a phone that see its media, the PC playing `player`.
async fn media_pair(playing: MediaPlayer) -> (TestDevice, TestDevice) {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();
    pc.node.media_changed(vec![playing]).await;
    wait_for(&mut phone, "pc media", |e| match e {
        NodeEvent::MediaChanged { device, players } if *device == pc_id && !players.is_empty() => Some(()),
        _ => None,
    })
    .await;
    (pc, phone)
}

#[tokio::test(flavor = "multi_thread")]
async fn media_art_is_fetched_once_and_bounded() {
    let small = jpeg(2_000);
    let shown = MediaPlayer {
        art_full: Some("big1".into()),
        ..player("spotify", "On the PC", Some(("small1", small)))
    };
    let (pc, mut phone) = media_pair(shown).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let large = jpeg(1_500_000);
    *pc.platform.media_art.lock().unwrap() = Some((large.clone(), g7link_core::ArtFormat::Jpeg));

    let (bytes, format) = with_timeout("art", phone.node.media_art(pc_id, "big1".into())).await.unwrap();
    assert_eq!((bytes.len(), format), (large.len(), g7link_core::ArtFormat::Jpeg));
    assert_eq!(bytes, large);
    assert_eq!(pc.platform.media_art_asks.load(Ordering::SeqCst), 1, "one fetch, one ask");
    // The state never carries it: only the small picture and the key.
    pc.node
        .media_changed(vec![MediaPlayer {
            art_full: Some("big1".into()),
            ..player("spotify", "Again", None)
        }])
        .await;
    let players = wait_for(&mut phone, "state", |e| match e {
        NodeEvent::MediaChanged { players, .. }
            if players.first().is_some_and(|p| p.title.as_deref() == Some("Again")) =>
        {
            Some(players.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(players[0].art_full.as_deref(), Some("big1"));
    assert!(players[0].art.as_ref().is_none_or(|a| a.len() < 256 * 1024));

    // A key no player names isn't asked of the platform.
    assert!(matches!(phone.node.media_art(pc_id, "other".into()).await, Err(Error::NotFound)));
    assert_eq!(pc.platform.media_art_asks.load(Ordering::SeqCst), 1);
    // Over 2 MiB, or not what it says it is, is never sent.
    *pc.platform.media_art.lock().unwrap() = Some((jpeg(3 * 1024 * 1024), g7link_core::ArtFormat::Jpeg));
    assert!(matches!(phone.node.media_art(pc_id, "big1".into()).await, Err(Error::Protocol(_))));
    *pc.platform.media_art.lock().unwrap() = Some((png(1_000), g7link_core::ArtFormat::Jpeg));
    assert!(matches!(phone.node.media_art(pc_id, "big1".into()).await, Err(Error::Protocol(_))));
    *pc.platform.media_art.lock().unwrap() = None;
    assert!(matches!(phone.node.media_art(pc_id, "big1".into()).await, Err(Error::NotFound)));
    // Media off for the phone: refused.
    *pc.platform.media_art.lock().unwrap() = Some((large, g7link_core::ArtFormat::Jpeg));
    pc.node.set_device_toggle(phone_id, "media", false).unwrap();
    assert!(matches!(phone.node.media_art(pc_id, "big1".into()).await, Err(Error::Denied)));
}

#[tokio::test(flavor = "multi_thread")]
async fn media_icon_needs_the_media_toggle() {
    let shown = MediaPlayer { icon: Some(ICON_KEY.into()), ..player("spotify", "On the PC", None) };
    let (pc, phone) = media_pair(shown).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let icon = png(900);
    *pc.platform.media_icon.lock().unwrap() = Some(icon.clone());

    assert_eq!(with_timeout("icon", phone.node.media_icon(pc_id, ICON_KEY.into())).await.unwrap(), icon);
    assert!(matches!(phone.node.media_icon(pc_id, "ffffffffffffffff".into()).await, Err(Error::NotFound)));
    assert!(matches!(phone.node.media_icon(pc_id, "NOT-HEX".into()).await, Err(Error::Protocol(_))));
    // Too large, or not a PNG: not sent.
    *pc.platform.media_icon.lock().unwrap() = Some(png(17 * 1024));
    assert!(matches!(phone.node.media_icon(pc_id, ICON_KEY.into()).await, Err(Error::Protocol(_))));
    *pc.platform.media_icon.lock().unwrap() = Some(icon.clone());

    pc.node.set_device_toggle(phone_id, "media", false).unwrap();
    assert!(matches!(phone.node.media_icon(pc_id, ICON_KEY.into()).await, Err(Error::Denied)));
    pc.node.set_device_toggle(phone_id, "media", true).unwrap();
    phone.node.set_device_toggle(pc_id, "media", false).unwrap();
    assert!(matches!(phone.node.media_icon(pc_id, ICON_KEY.into()).await, Err(Error::Denied)));
}

#[tokio::test(flavor = "multi_thread")]
async fn position_uses_rate_and_age() {
    let playing = MediaPlayer {
        rate_milli: Some(1_500),
        age: Some(200),
        shuffle: Some(true),
        repeat: Some("track".into()),
        ..player("spotify", "Fast", None)
    };
    let (pc, mut phone) = media_pair(playing.clone()).await;
    let pc_id = pc.node.device_id();
    pc.node.media_changed(vec![MediaPlayer { title: Some("Faster".into()), ..playing }]).await;
    let got = wait_for(&mut phone, "state", |e| match e {
        NodeEvent::MediaChanged { device, players } if *device == pc_id => {
            players.iter().find(|p| p.title.as_deref() == Some("Faster")).cloned()
        }
        _ => None,
    })
    .await;
    assert_eq!(got.rate_milli, Some(1_500));
    assert_eq!((got.shuffle, got.repeat.as_deref()), (Some(true), Some("track")));
    let age = got.age.unwrap();
    assert!((200..5_000).contains(&age), "the sender's own age, and the wait before sending ({age})");
    let expected = 12_000 + (age + 1_000) * 3 / 2;
    assert_eq!(got.position_at(1_000), Some(expected));
    assert_eq!(got.position_at(10_000_000), Some(200_000), "never past the end");

    // A rate out of range is dropped before it's sent.
    pc.node
        .media_changed(vec![MediaPlayer { rate_milli: Some(9_000), ..player("spotify", "Silly", None) }])
        .await;
    let silly = wait_for(&mut phone, "state", |e| match e {
        NodeEvent::MediaChanged { players, .. } => {
            players.iter().find(|p| p.title.as_deref() == Some("Silly")).cloned()
        }
        _ => None,
    })
    .await;
    assert_eq!(silly.rate_milli, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn shuffle_and_loop_need_a_value() {
    let (pc, phone) = media_pair(player("spotify", "On the PC", None)).await;
    let pc_id = pc.node.device_id();

    with_timeout(
        "loop",
        phone.node.media_command_value(pc_id, "spotify".into(), MediaAction::Loop, "track".into()),
    )
    .await
    .unwrap();
    with_timeout(
        "shuffle",
        phone.node.media_command_value(pc_id, "spotify".into(), MediaAction::Shuffle, "off".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        *pc.platform.media_values.lock().unwrap(),
        [
            ("spotify".to_owned(), MediaAction::Loop, "track".to_owned()),
            ("spotify".to_owned(), MediaAction::Shuffle, "off".to_owned())
        ]
    );
    // Without a value, the PC refuses it as a bad message.
    match phone.node.media_command(pc_id, "spotify".into(), MediaAction::Shuffle, None).await {
        Err(Error::Protocol(reason)) => assert!(reason.contains("BAD_MESSAGE"), "{reason}"),
        other => panic!("not a bad message: {other:?}"),
    }
    // A value the action doesn't take never leaves the phone.
    assert!(matches!(
        phone.node.media_command_value(pc_id, "spotify".into(), MediaAction::Loop, "forever".into()).await,
        Err(Error::Protocol(_))
    ));
    assert_eq!(pc.platform.media_values.lock().unwrap().len(), 2);
    assert_eq!(pc.platform.media.lock().unwrap().len(), 2, "the refused ones never reached the player");
}
