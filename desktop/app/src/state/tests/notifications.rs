// SPDX-License-Identifier: GPL-3.0-or-later

use g7link_core::NodeEvent;

use super::super::*;

fn note(key: &str, when: i64) -> Notification {
    Notification {
        key: key.into(),
        app: "com.chat".into(),
        app_name: "Chat".into(),
        title: Some(key.to_uppercase()),
        text: Some("hi".into()),
        sub: None,
        when,
        actions: Vec::new(),
        silent: false,
        ongoing: false,
        icon: Some(vec![1, 2, 3]),
        image: None,
        live: None,
        conversation: None,
    }
}

#[test]
fn a_new_post_under_a_reused_key_never_shows_the_old_picture() {
    let mut s = AppState::default();
    let phone = DeviceId([1; 32]);
    let key = (phone, "x".to_owned());
    let pic = PathBuf::from("helicopter.jpg");
    let mut first = note("x", 100);
    first.image = Some(vec![9]);
    s.apply_with_images(
        &NodeEvent::NotificationPosted { device: phone, notification: first.clone() },
        vec![(key.clone(), Some(pic.clone()))],
    );
    assert_eq!(s.notification_images.get(&key), Some(&pic));

    // A reconnect snapshot that left the same post's picture out keeps it.
    let mut same = first.clone();
    same.image = None;
    s.apply_with_images(
        &NodeEvent::NotificationsReset { device: phone, items: vec![same] },
        vec![(key.clone(), None)],
    );
    assert_eq!(s.notification_images.get(&key), Some(&pic), "same post, picture kept");

    // A new post under the same key without a picture drops the old one.
    let mut next = note("x", 200);
    next.text = Some("Day 8".into());
    s.apply_with_images(
        &NodeEvent::NotificationPosted { device: phone, notification: next.clone() },
        vec![(key.clone(), None)],
    );
    assert_eq!(s.notification_images.get(&key), None, "new post, no stale picture");

    // And a snapshot with a different post under that key does the same.
    s.set_notification_image(key.clone(), pic);
    let mut other = note("x", 300);
    other.text = Some("another post".into());
    s.apply_with_images(
        &NodeEvent::NotificationsReset { device: phone, items: vec![other] },
        vec![(key.clone(), None)],
    );
    assert_eq!(s.notification_images.get(&key), None);
}

fn keys(s: &AppState) -> Vec<&str> {
    s.notifications.iter().map(|n| n.notification.key.as_str()).collect()
}

#[test]
fn live_notifications_stay_at_top_and_update_in_place() {
    let mut s = AppState::default();
    let phone = DeviceId([1; 32]);
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("msg1", 100) });

    let mut live1 = note("ride", 50);
    live1.live = Some(g7link_core::NotificationLive {
        v: 1,
        progress: Some(20),
        max: Some(100),
        indeterminate: false,
        chip: Some("8 min".into()),
        segments: Vec::new(),
        points: Vec::new(),
        chronometer: false,
        countdown: false,
    });
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: live1.clone() });
    assert_eq!(keys(&s), ["ride", "msg1"], "live notification sits above newer regular notification");

    // Even when a newer regular notification arrives, live stays at the top.
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("msg2", 200) });
    assert_eq!(keys(&s), ["ride", "msg2", "msg1"]);

    // Updating live progress keeps it in place at index 0.
    let mut live2 = live1;
    live2.live.as_mut().unwrap().progress = Some(65);
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: live2 });
    assert_eq!(keys(&s), ["ride", "msg2", "msg1"]);
    assert_eq!(s.notifications[0].notification.live.as_ref().unwrap().progress, Some(65));
}

#[test]
fn notifications_stay_newest_first_and_follow_the_phone() {
    let mut s = AppState::default();
    let (phone, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    let reset = NodeEvent::NotificationsReset { device: phone, items: vec![note("a", 10), note("b", 30)] };
    assert_eq!(s.apply(&reset), Changes::NOTIFICATIONS | Changes::APPS, "and the app is new");
    s.apply(&NodeEvent::NotificationPosted { device: other, notification: note("c", 20) });
    assert_eq!(keys(&s), ["b", "c", "a"]);
    assert!(s.notifications.iter().all(|n| n.notification.icon.is_none()), "icons live on disk");

    // An update replaces the old version and moves to its new time.
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("a", 40) });
    assert_eq!(keys(&s), ["a", "b", "c"]);

    assert_eq!(
        s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "b".into() }),
        Changes::NOTIFICATIONS
    );
    assert_eq!(s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "b".into() }), Changes::NONE);

    // A snapshot replaces only that phone's notifications.
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: Vec::new() });
    assert_eq!(keys(&s), ["c"]);
    assert_eq!(s.apply(&NodeEvent::NotificationsReset { device: phone, items: Vec::new() }), Changes::NONE);

    // Unpairing forgets them.
    assert!(s.apply(&NodeEvent::DeviceRemoved(other)).intersects(Changes::NOTIFICATIONS));
    assert!(s.notifications.is_empty());
}

#[test]
fn replies_show_until_their_notification_goes() {
    let mut s = AppState::default();
    let phone = DeviceId([1; 32]);
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("a", 10) });
    s.reply_sending(phone, "a", "On my way");
    s.reply_sending(phone, "a", "Five minutes");
    s.reply_done(phone, "a", "On my way", true);
    s.reply_done(phone, "a", "Five minutes", false);
    let replies = &s.replies[&(phone, "a".to_owned())];
    assert_eq!(replies, &[SentReply { text: "On my way".into(), pending: false }], "failed ones are dropped");

    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "a".into() });
    assert!(s.replies.is_empty());
}

#[test]
fn the_feed_is_bounded() {
    let mut s = AppState::default();
    for i in 0..(MAX_NOTIFICATIONS as i64 + 10) {
        s.apply(&NodeEvent::NotificationPosted {
            device: DeviceId([1; 32]),
            notification: note(&i.to_string(), i),
        });
    }
    assert_eq!(s.notifications.len(), MAX_NOTIFICATIONS);
    assert_eq!(s.notifications[0].notification.when, MAX_NOTIFICATIONS as i64 + 9, "the oldest go first");
}

#[test]
fn gone_notifications_are_kept_for_a_day() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState { history_enabled: true, ..AppState::default() };
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![note("a", 10), note("b", 20)] });
    assert!(s.history.is_empty());

    // Removed on the phone (or dismissed here).
    let changes = s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "a".into() });
    assert!(changes.intersects(Changes::HISTORY));
    assert_eq!(s.history.iter().map(|h| h.notification.key.as_str()).collect::<Vec<_>>(), ["a"]);

    // Gone while disconnected: the next full list leaves it out.
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![note("c", 30)] });
    assert_eq!(s.history.iter().map(|h| h.notification.key.as_str()).collect::<Vec<_>>(), ["b", "a"]);

    // Old entries go.
    let later = s.history[0].removed_at + HISTORY_MS + 1;
    assert!(s.prune_history(later).intersects(Changes::HISTORY));
    assert!(s.history.is_empty());

    // Turned off: nothing kept, and what was is cleared.
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "c".into() });
    assert_eq!(s.history.len(), 1);
    s.set_history_enabled(false);
    assert!(s.history.is_empty());
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("d", 40) });
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "d".into() });
    assert!(s.history.is_empty());
}

#[test]
fn pictures_go_with_the_history_they_belong_to() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState { history_enabled: true, ..AppState::default() };
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![note("a", 10), note("b", 20)] });
    for key in ["a", "b"] {
        s.set_notification_image((phone, key.into()), PathBuf::from(format!("{key}.jpg")));
    }

    // Showing, or gone into history: kept.
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "a".into() });
    assert_eq!(s.notification_images.len(), 2);

    // Out of history: its picture goes too.
    let later = s.history[0].removed_at + HISTORY_MS + 1;
    s.prune_history(later);
    assert!(s.history.is_empty());
    assert_eq!(s.notification_images.get(&(phone, "a".to_owned())), None);
    assert_eq!(s.notification_images.get(&(phone, "b".to_owned())), Some(&PathBuf::from("b.jpg")));
}

#[test]
fn apps_and_their_rules() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState::default();
    let changes = s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("a", 10) });
    assert!(changes.intersects(Changes::APPS), "a new app");
    let app = s.notifications[0].notification.app.clone();
    assert!(s.app_names.contains_key(&app));
    assert_eq!(s.app_rule(&app), AppRule::Show);
    assert!(s.set_app_rule(&app, AppRule::Hidden).intersects(Changes::NOTIFICATIONS));
    assert_eq!(s.app_rule(&app), AppRule::Hidden);
    assert_eq!(s.set_app_rule(&app, AppRule::Hidden), Changes::NONE);
    s.set_app_rule(&app, AppRule::Show);
    assert!(s.app_rules.is_empty(), "the default isn't stored");
}

#[test]
fn cleared_notifications_stay_cleared_until_a_new_post() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState::default();
    let missed_call = note("call", 10);
    let alarm = note("alarm", 20);
    s.apply(&NodeEvent::NotificationsReset {
        device: phone,
        items: vec![missed_call.clone(), alarm.clone()],
    });

    // Cleared here; the phone couldn't remove it (or wasn't reachable).
    s.mark_cleared(phone, "call");
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "call".into() });
    assert_eq!(keys(&s), ["alarm"]);

    // A reconnect or Refresh sends the phone's list again: it stays gone.
    s.apply(&NodeEvent::NotificationsReset {
        device: phone,
        items: vec![missed_call.clone(), alarm.clone()],
    });
    assert_eq!(keys(&s), ["alarm"]);
    // So does the same post sent again on its own.
    assert_eq!(
        s.apply(&NodeEvent::NotificationPosted { device: phone, notification: missed_call.clone() }),
        Changes::NONE
    );
    assert_eq!(keys(&s), ["alarm"]);

    // A newer post under the same key (another missed call) shows.
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("call", 30) });
    assert!(keys(&s).contains(&"call"));
    assert!(s.cleared.is_empty());
}

#[test]
fn clears_are_forgotten_once_the_phone_drops_them() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState::default();
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![note("a", 10)] });
    s.mark_cleared(phone, "a");
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "a".into() });
    assert_eq!(s.cleared.len(), 1);
    // Gone from the phone too: nothing left to hold back.
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![] });
    assert!(s.cleared.is_empty());
}

#[test]
fn undo_brings_a_cleared_notification_back_for_good() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState { history_enabled: true, ..AppState::default() };
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![note("a", 10)] });
    let views = s.notifications.clone();
    s.mark_cleared(phone, "a");
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "a".into() });
    s.record_dismissed(views, "Notification dismissed".into());
    s.undo_dismiss();
    assert_eq!(keys(&s), ["a"]);
    s.apply(&NodeEvent::NotificationsReset { device: phone, items: vec![note("a", 10)] });
    assert_eq!(keys(&s), ["a"]);
}

#[test]
fn app_group_expansion_and_undo_dismiss_work() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState { history_enabled: true, ..AppState::default() };
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("a", 10) });
    s.apply(&NodeEvent::NotificationPosted { device: phone, notification: note("b", 20) });
    let app = s.notifications[0].notification.app.clone();

    assert!(!s.is_app_expanded(&app));
    assert!(s.toggle_app_expanded(&app).intersects(Changes::NOTIFICATIONS | Changes::APPS));
    assert!(s.is_app_expanded(&app));
    assert!(s.toggle_app_expanded(&app).intersects(Changes::NOTIFICATIONS | Changes::APPS));
    assert!(!s.is_app_expanded(&app));

    let dismissed = s.notifications.clone();
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "a".into() });
    s.apply(&NodeEvent::NotificationRemoved { device: phone, key: "b".into() });
    s.record_dismissed(dismissed, "Dismissed 2 from Chat".into());
    assert!(s.notifications.is_empty());
    assert_eq!(s.history.len(), 2);
    assert_eq!(s.last_dismissed_label, "Dismissed 2 from Chat");

    let changes = s.undo_dismiss();
    assert!(changes.intersects(Changes::NOTIFICATIONS));
    assert_eq!(keys(&s), ["b", "a"]);
    assert!(s.history.is_empty());
    assert!(s.last_dismissed_label.is_empty());
}
