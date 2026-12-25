// SPDX-License-Identifier: MPL-2.0

use g7link_core::NodeEvent;

use super::*;

#[test]
fn address_results_and_away_reach_reach_kotlin_one_to_one() {
    use g7link_core::reach::{AwayReach as R, PeerAddressOutcome as O};
    let outcomes = [
        (O::Cleared, PeerAddressResult::Cleared),
        (O::Ready, PeerAddressResult::Ready),
        (O::NotFound, PeerAddressResult::NotFound),
        (O::NotAllowed, PeerAddressResult::NotAllowed),
        (O::Invalid, PeerAddressResult::Invalid),
    ];
    for (outcome, result) in outcomes {
        assert_eq!(PeerAddressResult::from(outcome), result);
    }
    let reaches = [
        (R::Tailscale, AwayReach::Tailscale),
        (R::MobileData, AwayReach::MobileData),
        (R::TailscaleOff, AwayReach::TailscaleOff),
        (R::HomeOnly, AwayReach::HomeOnly),
    ];
    for (reach, kotlin) in reaches {
        assert_eq!(AwayReach::from(reach), kotlin);
    }
}

#[test]
fn only_tailscale_ip_literals_are_tailnet_addresses() {
    for yes in [
        "100.64.0.1",
        "100.101.102.103",
        " 100.127.255.254 ",
        "fd7a:115c:a1e0::5d01:7fd5",
        "fd7a:115c:a1e0::1%tun0",
    ] {
        assert!(is_tailnet_address(yes.into()), "{yes}");
    }
    for no in [
        "",
        "100.63.255.255",
        "100.128.0.1",
        "192.168.1.20",
        "fd7a:115c:a1e1::1",
        "guchu",
        "100.64.0.1:7718",
        "fe80::1%wlan0",
    ] {
        assert!(!is_tailnet_address(no.into()), "{no}");
    }
}

#[test]
fn a_media_player_keeps_rate_age_art_icon_shuffle_and_repeat() {
    let player = MediaPlayer {
        id: "spotify".into(),
        app: "Spotify".into(),
        title: Some("Song".into()),
        artist: None,
        album: None,
        playing: true,
        duration: Some(200_000),
        position: Some(1_000),
        actions: vec![MediaAction::Play, MediaAction::Shuffle, MediaAction::Repeat],
        art_key: None,
        art: None,
        rate_milli: Some(1_250),
        age_ms: Some(40),
        art_full: Some("big".into()),
        icon: Some("00112233aabbccdd".into()),
        shuffle: Some(false),
        repeat: Some(MediaRepeat::Playlist),
    };
    let core: core::MediaPlayer = player.clone().into();
    assert_eq!(core.actions, ["play", "shuffle", "loop"]);
    assert_eq!((core.repeat.as_deref(), core.age), (Some("playlist"), Some(40)));
    assert_eq!(MediaPlayer::from(core.clone()), player);
    let unknown = core::MediaPlayer { repeat: Some("forever".into()), ..core };
    assert_eq!(MediaPlayer::from(unknown).repeat, None);
    assert_eq!(core::MediaAction::from(MediaAction::Repeat), core::MediaAction::Loop);
}

#[test]
fn errors_map_to_actionable_variants() {
    assert_eq!(G7LinkError::from(core::Error::Offline), G7LinkError::Offline);
    assert_eq!(
        G7LinkError::from(core::Error::VersionTooOld { side: core::Side::Remote }),
        G7LinkError::VersionTooOld { this_device: false }
    );
    assert!(matches!(
        G7LinkError::from(core::Error::Internal("x".into())),
        G7LinkError::Internal { reason } if reason == "x"
    ));
}

#[test]
fn a_busy_peer_is_busy_not_denied() {
    assert_eq!(G7LinkError::from(core::Error::Busy), G7LinkError::Busy);
    assert_eq!(G7LinkError::from(core::Error::Denied), G7LinkError::Denied);
}

#[test]
fn a_peer_that_needs_an_update_is_an_event() {
    let id = DeviceId([9u8; 32]);
    assert_eq!(
        Event::from_node(NodeEvent::PeerNeedsUpdate { device: id }),
        Some(Event::PeerNeedsUpdate { id: id.to_string() })
    );
}

#[test]
fn device_info_round_trips() {
    let info = DeviceInfo {
        name: "Pixel".into(),
        kind: DeviceKind::Phone,
        os: "android".into(),
        os_version: "16".into(),
        model: Some("Google Pixel 9".into()),
        accent: Some(0xFF8A5100),
        screen: Some(ScreenShape {
            v: 1,
            aspect: 0.45,
            corners: Some(ScreenCorners { tl: 0.088, tr: 0.088, br: 0.088, bl: 0.088 }),
            cutouts: vec![ScreenRect { x: 0.46, y: 0.018, w: 0.08, h: 0.036 }],
            cutout_path: None,
        }),
        install_id: None,
        maker: Some("google".into()),
        distro: None,
    };
    assert_eq!(DeviceInfo::from(core::DeviceInfo::from(info.clone())), info);
    let pc = DeviceInfo {
        kind: DeviceKind::Laptop,
        os: "linux".into(),
        maker: None,
        distro: Some("fedora".into()),
        ..info.clone()
    };
    assert_eq!(DeviceInfo::from(core::DeviceInfo::from(pc.clone())), pc);
    // What the app passes in is checked like what a peer sends.
    let unlisted = DeviceInfo { maker: Some("Google".into()), distro: Some("../fedora".into()), ..info };
    let checked = core::DeviceInfo::from(unlisted);
    assert_eq!((checked.maker, checked.distro), (None, None));
}

#[test]
fn maker_token_takes_the_build_properties_as_they_are() {
    assert_eq!(maker_token("google".into(), "Google".into()).as_deref(), Some("google"));
    assert_eq!(maker_token("Redmi".into(), "Xiaomi".into()).as_deref(), Some("redmi"));
    assert_eq!(maker_token("".into(), "TECNO MOBILE LIMITED".into()).as_deref(), Some("tecno"));
    assert_eq!(maker_token("Unknown".into(), "TRANSSION".into()), None);
    assert_eq!(maker_token("".into(), "".into()), None);
}

#[test]
fn a_conversation_id_crosses_the_ffi_both_ways_and_stays_out_of_debug() {
    let conv = NotificationConversation {
        v: 1,
        title: "Book Club".into(),
        group: true,
        avatar: None,
        messages: vec![NotificationChatMessage {
            sender: Some("Ana".into()),
            text: "Bring snacks".into(),
            time: 1_760_000_000_000,
            self_sent: false,
            avatar: None,
        }],
        id: Some("h4sh3d_ID-1".into()),
    };
    let core = core::NotificationConversation::from(conv.clone());
    assert_eq!(core.id.as_deref(), Some("h4sh3d_ID-1"));
    assert_eq!(NotificationConversation::from(core), conv);
    assert!(!format!("{conv:?}").contains("h4sh3d"));
    let none = NotificationConversation { id: None, ..conv };
    assert_eq!(core::NotificationConversation::from(none).id, None);
}

#[test]
fn batteries_are_clamped() {
    let b: core::Battery = Battery {
        level: 140,
        charging: true,
        plugged: None,
        full_in: Some(30),
        cell_bars: Some(7),
        cell_type: Some("  5G\n".into()),
        wifi_bars: Some(9),
    }
    .into();
    assert_eq!(b.level, 100);
    assert_eq!(b.full_in, Some(30));
    assert_eq!(b.cell_bars, Some(4));
    assert_eq!(b.cell_type.as_deref(), Some("5G"));
    assert_eq!(b.wifi_bars, Some(4));
    let back = Battery::from(b);
    assert_eq!(back.cell_bars, Some(4));
    assert_eq!(back.cell_type.as_deref(), Some("5G"));
    assert_eq!(back.wifi_bars, Some(4));
}
