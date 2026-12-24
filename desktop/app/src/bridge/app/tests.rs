// SPDX-License-Identifier: GPL-3.0-or-later

use g7link_core::{DeviceId, Error, Side};

use super::{refresh::selected_row, shelf_items::unix_ms, tasks::format_tray_device_summary, *};

#[test]
fn the_selected_phone_stays_selected_when_the_list_sorts_again() {
    let [a, b, c] = [1, 2, 3].map(|n| DeviceId([n; 32]));
    // B connects and goes above A, which is selected.
    assert_eq!(selected_row(&[(a, true), (b, false)], &[(b, true), (a, true)], 0), 1);
    // A drops for a moment and goes below B.
    assert_eq!(selected_row(&[(a, true), (b, true)], &[(b, true), (a, false)], 0), 1);
    assert_eq!(selected_row(&[(b, true), (a, false)], &[(a, true), (b, true)], 1), 0);
    // All were offline and another than the one selected connects: that one.
    assert_eq!(selected_row(&[(a, false), (b, false)], &[(b, true), (a, false)], 0), 0);
    // Picked though another was online: C connecting changes nothing.
    assert_eq!(selected_row(&[(a, true), (b, false), (c, false)], &[(a, true), (c, true), (b, false)], 1), 2);
    // One is unpaired: the one selected, or else whichever took its place.
    assert_eq!(selected_row(&[(a, true), (b, true), (c, true)], &[(b, true), (c, true)], 2), 1);
    assert_eq!(selected_row(&[(a, true), (b, true)], &[(a, true)], 1), 0);
    assert_eq!(selected_row(&[(a, true)], &[], 0), 0);
    // The first list, and a row there isn't.
    assert_eq!(selected_row(&[], &[(a, false), (b, false)], 0), 0);
    assert_eq!(selected_row(&[(a, true)], &[(a, true)], -1), 0);
}

#[test]
fn a_busy_device_is_worth_another_try_and_an_old_one_needs_updating() {
    assert_eq!(describe(&Error::Busy), "The device is busy. Try again in a moment.");
    assert_ne!(describe(&Error::Busy), describe(&Error::Denied), "busy isn't a refusal");
    assert_eq!(describe(&Error::VersionTooOld { side: Side::Remote }), "Update G7 Link on the device.");
    assert_eq!(describe(&Error::VersionTooOld { side: Side::Local }), "Update G7 Link on this PC.");
}

#[test]
fn one_job_runs_at_a_time_and_one_more_after_it() {
    let mut jobs = OneAtATime::default();
    assert!(jobs.start());
    assert!(!jobs.start());
    assert!(!jobs.start());
    // Asked twice meanwhile: one more, and it's running.
    assert!(jobs.finish());
    assert!(!jobs.start());
    assert!(jobs.finish());
    // Nothing asked meanwhile: done.
    assert!(!jobs.finish());
    assert!(jobs.start());
}

#[test]
fn shelf_times_compare_in_milliseconds() {
    assert_eq!(unix_ms(1_761_800_000), 1_761_800_000_000, "the timeline's seconds");
    assert_eq!(unix_ms(1_761_800_000_123), 1_761_800_000_123, "already milliseconds");
}

#[test]
fn tray_summary_includes_battery_and_signal_strength() {
    let b = g7link_core::Battery {
        level: 85,
        charging: true,
        plugged: Some("usb".into()),
        full_in: Some(25),
        cell_bars: Some(4),
        cell_type: Some("5G".into()),
        wifi_bars: Some(3),
    };
    assert_eq!(format_tray_device_summary("Pixel 9", &b), "Pixel 9 · 85%, charging · Wi-Fi 3/4 · 5G 4/4");

    let basic = g7link_core::Battery {
        level: 40,
        charging: false,
        plugged: None,
        full_in: None,
        cell_bars: Some(2),
        cell_type: None,
        wifi_bars: None,
    };
    assert_eq!(format_tray_device_summary("Galaxy", &basic), "Galaxy · 40% · Cell 2/4");
}
