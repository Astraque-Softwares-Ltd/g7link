// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{
    quality::{app_options, screen_options},
    *,
};

#[test]
fn app_windows_apply_smoother_and_keep_android_size_limits() {
    let smoother = app_options(Quality::Smoother, false);
    assert_eq!((smoother.max_size, smoother.bitrate, smoother.fps), (1280, 4_000_000, 60));
    let sharper = app_options(Quality::Sharper, false);
    assert_eq!((sharper.max_size, sharper.bitrate), (1920, 20_000_000));
    assert_eq!(app_options(Quality::Smoother, true).max_size, OPTIONS.max_size);
}

#[test]
fn balanced_is_exactly_what_mirroring_always_asked_for() {
    assert_eq!(OPTIONS.max_size, 1920);
    assert_eq!(OPTIONS.fps, 60);
    assert_eq!(OPTIONS.bitrate, 8_000_000);
    let balanced = screen_options(Quality::Balanced, false);
    assert_eq!((balanced.max_size, balanced.fps, balanced.bitrate), (1920, 60, 8_000_000));
}

#[test]
fn a_settings_file_without_a_quality_or_with_an_unknown_one_is_balanced() {
    assert_eq!(Quality::parse(""), Quality::Balanced);
    assert_eq!(Quality::parse("ultra"), Quality::Balanced);
    for quality in [Quality::Balanced, Quality::Sharper, Quality::Smoother] {
        assert_eq!(Quality::parse(quality.name()), quality);
    }
}

#[test]
fn the_relay_always_gets_balanced_and_every_option_keeps_the_frame_rate() {
    for quality in [Quality::Sharper, Quality::Smoother] {
        let relayed = screen_options(quality, true);
        assert_eq!((relayed.max_size, relayed.bitrate), (OPTIONS.max_size, OPTIONS.bitrate));
        assert_eq!(screen_options(quality, false).fps, OPTIONS.fps);
        assert!(screen_options(quality, false).is_valid());
    }
    assert!(screen_options(Quality::Sharper, false).max_size > OPTIONS.max_size);
    assert!(screen_options(Quality::Smoother, false).bitrate < OPTIONS.bitrate);
}

#[test]
fn only_a_started_stream_with_no_picture_asks_again() {
    assert!(retry_at_balanced(true, true));
    assert!(!retry_at_balanced(false, true), "it showed a picture, or asked for Balanced");
    assert!(!retry_at_balanced(true, false), "declined on the phone, or closed here");
}
