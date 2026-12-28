// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

use g7link_core::{Notification, NotificationLive};

use super::{
    pictures::{MAX_WAITING_PICTURES, Picture, Pictures, over_cap},
    quiet::{hold_change, locked_now, stays_quiet},
    toasts::{for_toast, live_toast_progress, pops_up, toast_title},
    *,
};
use crate::sys::{lock_state::LockState, toast::ToastEvent};

#[test]
fn only_a_click_that_shows_a_window_keeps_its_token_for_it() {
    let opened = |device: &str| ToastEvent::Opened { device: device.into(), key: "k".into() };
    let action = |device: &str, action: &str| ToastEvent::Action {
        device: device.into(),
        key: "k".into(),
        action: action.into(),
    };
    // The phone app's window or the main one, a received file, a photo, a call.
    for device in
        ["0123abcd", crate::transfers::TOAST_GROUP, crate::photos::TOAST_GROUP, crate::calls::TOAST_GROUP]
    {
        assert!(opens_window(&opened(device)), "{device}");
    }
    assert!(!opens_window(&opened(crate::hotspot::TOAST_GROUP)));
    assert!(!opens_window(&opened(crate::links::PROMPT_GROUP)));
    // Mark as read, Copy, Answer: nothing opens.
    assert!(!opens_window(&action("0123abcd", "mark_read")));
    assert!(!opens_window(&action(crate::photos::TOAST_GROUP, crate::photos::ACTION_COPY)));
    assert!(!opens_window(&action(crate::calls::TOAST_GROUP, crate::sys::toast::CALL_ANSWER)));
    // The update's Open shows its dialog, in the main window.
    assert!(opens_window(&opened(crate::updater::TOAST_GROUP)));
    assert!(opens_window(&action(crate::updater::TOAST_GROUP, crate::updater::ACTION_OPEN)));
    let reply = ToastEvent::Reply {
        device: "0123abcd".into(),
        key: "k".into(),
        action: "r".into(),
        text: "t".into(),
    };
    assert!(!opens_window(&reply));
}

#[test]
fn the_oldest_pictures_go_first_once_over_the_caps() {
    let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
    let files = || {
        vec![
            (PathBuf::from("b.jpg"), at(20), 10),
            (PathBuf::from("a.jpg"), at(10), 10),
            (PathBuf::from("c.jpg"), at(30), 10),
        ]
    };
    assert!(over_cap(files(), 3, 30).is_empty());
    assert_eq!(over_cap(files(), 2, 30), [PathBuf::from("a.jpg")]);
    assert_eq!(over_cap(files(), 3, 15), [PathBuf::from("b.jpg"), PathBuf::from("a.jpg")]);
    assert_eq!(over_cap(files(), 0, 30).len(), 3);
    assert!(over_cap(Vec::new(), 0, 0).is_empty());
}

#[test]
fn a_newer_picture_takes_a_waiting_ones_place_and_too_many_wait_for_none() {
    let picture = |key: &str, name: &str| Picture {
        key: (DeviceId([1; 32]), key.to_owned()),
        path: PathBuf::from(name),
        bytes: vec![1; 4],
    };
    let mut pictures = Pictures::default();
    assert!(pictures.want(picture("a", "old.jpg")));
    assert!(pictures.want(picture("a", "new.jpg")));
    let taken = pictures.take();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].path, PathBuf::from("new.jpg"));
    assert!(pictures.shows(&taken[0].key, &taken[0].path));
    assert!(!pictures.shows(&taken[0].key, std::path::Path::new("old.jpg")));
    assert!(pictures.take().is_empty());

    for i in 0..MAX_WAITING_PICTURES {
        assert!(pictures.want(picture(&format!("k{i}"), "p.jpg")));
    }
    assert!(!pictures.want(picture("one more", "p.jpg")));
    // A newer picture for one already waiting still takes its place.
    assert!(pictures.want(picture("k0", "q.jpg")));
    assert_eq!(pictures.waiting(), MAX_WAITING_PICTURES);
}

#[test]
fn a_toast_job_keeps_no_icon_or_picture() {
    let mut posted = make_note(Some("Ana"), Some("Look"));
    posted.icon = Some(vec![1; 64]);
    posted.image = Some(vec![2; 64]);
    let event = NodeEvent::NotificationPosted { device: DeviceId([1; 32]), notification: posted };
    let NodeEvent::NotificationPosted { notification, .. } = for_toast(&event) else { unreachable!() };
    assert!(notification.icon.is_none() && notification.image.is_none());
    assert_eq!(notification.text.as_deref(), Some("Look"));
}

#[test]
fn a_quiet_update_of_a_shown_notification_does_not_pop_up_again() {
    // WhatsApp re-posts an older chat, quietly, when another one gets a message.
    assert!(!pops_up(true, false, true));
    // A new message that alerts on the phone pops up, shown before or not.
    assert!(pops_up(false, false, true));
    assert!(pops_up(false, false, false));
    // Quiet but never shown here: it still goes to the list as before.
    assert!(pops_up(true, false, false));
    // A live one updates its pop-up in place.
    assert!(pops_up(true, true, true));
}

#[test]
fn phones_are_told_only_when_the_hold_changes() {
    assert_eq!(hold_change(false, true, || true), Some(true));
    assert_eq!(hold_change(true, true, || true), None);
    assert_eq!(hold_change(true, true, || false), Some(false));
    assert_eq!(hold_change(false, true, || false), None);
    // Switched off while locked: carry on straight away.
    assert_eq!(hold_change(true, false, || true), Some(false));
    assert_eq!(hold_change(false, false, || panic!("no need to look")), None);
}

fn make_note(title: Option<&str>, text: Option<&str>) -> Notification {
    Notification {
        key: "k1".into(),
        app: "com.google.android.apps.messaging".into(),
        app_name: "Messages".into(),
        title: title.map(Into::into),
        text: text.map(Into::into),
        sub: None,
        when: 1_760_000_000_000,
        actions: Vec::new(),
        silent: false,
        ongoing: false,
        icon: None,
        image: None,
        live: None,
        conversation: None,
    }
}

#[test]
fn logind_is_asked_only_when_its_signals_dont_say() {
    assert!(locked_now(LockState::Locked, || panic!("already known")));
    assert!(!locked_now(LockState::Unlocked, || panic!("already known")));
    assert!(locked_now(LockState::Unknown, || true));
    assert!(!locked_now(LockState::Unknown, || false));
}

#[test]
fn paused_or_locked_notifications_stay_quiet() {
    assert!(stays_quiet(true, false, || false));
    assert!(stays_quiet(false, true, || true));
    assert!(!stays_quiet(false, true, || false));
    assert!(!stays_quiet(false, false, || panic!("no need to ask if it is locked")));
}

#[test]
fn extracts_otp_from_body_or_title_plus_body_without_confusing_sender_number() {
    assert_eq!(
        notification_otp(&make_note(Some("5550100"), Some("Your verification code is 482913"))),
        Some("482913".into())
    );
    assert_eq!(
        notification_otp(&make_note(Some("Verification code"), Some("482913"))),
        Some("482913".into())
    );
    assert_eq!(
        notification_otp(&make_note(Some("5550100"), Some("Please enter your login code"))),
        None,
        "sender phone number in title must not be extracted as an OTP"
    );
}

#[test]
fn builds_toast_progress_for_live_notifications() {
    let mut n = make_note(Some("Ride"), Some("Arriving in 4 min"));
    assert!(live_toast_progress(&n).is_none());

    n.live = Some(NotificationLive {
        v: 1,
        progress: Some(45),
        max: Some(100),
        indeterminate: false,
        chip: Some("4 min".into()),
        segments: Vec::new(),
        points: Vec::new(),
        chronometer: false,
        countdown: false,
    });
    let p = live_toast_progress(&n).unwrap();
    assert_eq!(p.status, "4 min");
    assert_eq!(p.value, Some(0.45));
    assert_eq!(p.label, "45%");
}

#[test]
fn toast_title_is_the_sender_and_names_the_phone_only_when_there_are_several() {
    assert_eq!(toast_title(Some("Sharon Karwitha"), "WhatsApp", None), "Sharon Karwitha");
    assert_eq!(toast_title(Some("  "), "WhatsApp", None), "WhatsApp");
    assert_eq!(toast_title(None, "WhatsApp", Some("Pixel 8 Pro")), "WhatsApp · Pixel 8 Pro");
    assert_eq!(toast_title(Some("Sharon"), "WhatsApp", Some(" ")), "Sharon");
}
