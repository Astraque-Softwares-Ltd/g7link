// SPDX-License-Identifier: GPL-3.0-or-later

use g7link_core::{NodeEvent, Notification, NotificationAction};

use super::{
    rows::{Group, Kind},
    *,
};
use crate::state::SentReply;

#[test]
fn roles_describe_the_notification() {
    let row = Row::new(
        NotificationView {
            device: DeviceId([7; 32]),
            notification: Notification {
                key: "k".into(),
                app: "com.chat".into(),
                app_name: "Chat".into(),
                title: Some("Sam".into()),
                text: Some("Your verification code is 482913".into()),
                sub: None,
                when: 1_760_000_000_000,
                actions: vec![
                    NotificationAction { id: "r".into(), title: "Reply".into(), reply: true },
                    NotificationAction { id: "m".into(), title: "Mute".into(), reply: false },
                ],
                silent: false,
                ongoing: false,
                icon: None,
                image: None,
                live: Some(g7link_core::NotificationLive {
                    v: 1,
                    progress: Some(40),
                    max: Some(100),
                    indeterminate: false,
                    chip: Some("5 min".into()),
                    segments: Vec::new(),
                    points: Vec::new(),
                    chronometer: false,
                    countdown: false,
                }),
                conversation: None,
            },
        },
        "Pixel".into(),
        String::new(),
        "file:///C:/data/cache/images/1.jpg".into(),
        &[SentReply { text: "On my way".into(), pending: true }],
        Group { count: 3, summary: "Alex · Taylor".into(), ..Group::default() },
    );
    let text = |role| role_value(&row, role).value::<QString>().map(String::from).unwrap_or_default();
    assert_eq!(text("title"), "Sam");
    assert_eq!(text("text"), "Your verification code is 482913");
    assert_eq!(text("otpCode"), "482913");
    assert_eq!(text("replyAction"), "r");
    assert_eq!(text("actions"), r#"[{"id":"m","title":"Mute"}]"#);
    assert_eq!(role_value(&row, "when").value::<f64>(), Some(1_760_000_000_000.0));
    assert_eq!(text("replies"), r#"[{"pending":true,"text":"On my way"}]"#);
    assert!(text("live").contains(r#""chip":"5 min""#));
    assert_eq!(role_value(&row, "groupCount").value::<i32>(), Some(3));
    assert_eq!(role_value(&row, "groupIndex").value::<i32>(), Some(0));
    assert_eq!(role_value(&row, "groupExpanded").value::<bool>(), Some(false));
    assert_eq!(text("groupSummary"), "Alex · Taylor");
}

fn note(key: &str, app: &str, title: &str, when: i64) -> Notification {
    Notification {
        key: key.into(),
        app: app.into(),
        app_name: app.into(),
        title: Some(title.into()),
        text: Some("body".into()),
        sub: None,
        when,
        actions: Vec::new(),
        silent: false,
        ongoing: false,
        icon: None,
        image: None,
        live: None,
        conversation: None,
    }
}

fn post(s: &mut AppState, device: DeviceId, notification: Notification) {
    s.apply(&NodeEvent::NotificationPosted { device, notification });
}

fn shape(rows: &[Row]) -> Vec<(&'static str, &str)> {
    rows.iter()
        .map(|r| {
            let n = &r.view.notification;
            (r.kind.name(), if r.kind == Kind::Item { n.key.as_str() } else { n.app.as_str() })
        })
        .collect()
}

#[test]
fn one_row_per_app_newest_first_and_opening_shows_the_latest_few() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState::default();
    for (i, key) in ["c1", "c2", "c3", "c4", "c5"].into_iter().enumerate() {
        post(&mut s, phone, note(key, "com.chat", key, 10 * i as i64));
    }
    post(&mut s, phone, note("m1", "com.mail", "Invoice", 25));
    let filter = Filter { device: Some(phone), ..Filter::default() };

    let rows = build_rows(&Snapshot::of(&s), &filter);
    assert_eq!(shape(&rows), [("group", "com.chat"), ("group", "com.mail")]);
    assert_eq!((rows[0].group_count, rows[0].view.notification.key.as_str()), (5, "c5"));
    assert_eq!(rows[0].group_summary, "c4 · c3");
    assert_eq!((rows[0].group_ordinal, rows[1].group_ordinal), (0, 1));

    // Opened: the latest three, then Show all / Clear.
    s.toggle_app_expanded("com.chat");
    let rows = build_rows(&Snapshot::of(&s), &filter);
    assert_eq!(
        shape(&rows),
        [
            ("group", "com.chat"),
            ("item", "c5"),
            ("item", "c4"),
            ("item", "c3"),
            ("more", "com.chat"),
            ("group", "com.mail")
        ]
    );
    assert_eq!(rows[1].group_index, 1);
    assert_eq!((rows[4].group_index, rows[4].group_count), (3, 5), "3 of 5 show");
    assert!(rows.iter().take(5).all(|r| r.group_ordinal == 0 && r.group_expanded));

    // Show all: every one of them.
    let all = Filter { show_all: HashSet::from(["com.chat".to_owned()]), ..filter };
    let rows = build_rows(&Snapshot::of(&s), &all);
    assert_eq!(rows.iter().filter(|r| r.kind == Kind::Item).count(), 5);
    assert!(rows[0].showing_all);
}

#[test]
fn filters_sort_apps_into_messages_calls_and_apps() {
    let (phone, tablet) = (DeviceId([1; 32]), DeviceId([2; 32]));
    let mut s = AppState::default();
    post(&mut s, phone, note("w1", "com.whatsapp", "Amina", 10));
    post(&mut s, phone, note("w2", "com.whatsapp", "Brian", 20));
    post(&mut s, phone, note("d1", "com.google.android.dialer", "Missed call", 30));
    post(&mut s, phone, note("g1", "com.google.android.gm", "Invoice", 40));
    // A reply box makes an unknown app a chat app.
    let mut chat = note("x1", "com.example.chat", "Sam", 50);
    chat.actions = vec![NotificationAction { id: "r".into(), title: "Reply".into(), reply: true }];
    post(&mut s, phone, chat);
    // The phone's own SMS app, by what it reported.
    post(&mut s, phone, note("t1", "com.example.sms", "Bank", 60));
    // Another phone's don't count here.
    post(&mut s, tablet, note("o1", "com.whatsapp", "Other", 70));

    let snapshot = Snapshot::of(&s);
    assert_eq!(category_counts(&snapshot, Some(phone), Some("com.example.sms")), [6, 4, 1, 1]);
    assert_eq!(category_counts(&snapshot, Some(phone), None), [6, 3, 1, 2], "unknown SMS app: an app");
    assert_eq!(category_counts(&snapshot, None, Some("com.example.sms"))[0], 7);

    let apps = |category| {
        let filter = Filter {
            device: Some(phone),
            category,
            sms_app: Some("com.example.sms".into()),
            ..Filter::default()
        };
        build_rows(&snapshot, &filter).iter().map(|r| r.view.notification.app.clone()).collect::<Vec<_>>()
    };
    assert_eq!(apps(Category::Messages), ["com.example.sms", "com.example.chat", "com.whatsapp"]);
    assert_eq!(apps(Category::Calls), ["com.google.android.dialer"]);
    assert_eq!(apps(Category::Apps), ["com.google.android.gm"]);
    assert_eq!(apps(Category::All).len(), 5);
    assert_eq!(Category::named("calls"), Category::Calls);
    assert_eq!(Category::named(""), Category::All);
}

#[test]
fn a_live_update_is_a_row_of_its_own() {
    let phone = DeviceId([1; 32]);
    let mut s = AppState::default();
    post(&mut s, phone, note("c1", "com.chat", "Ann", 10));
    let mut ride = note("r1", "com.ride", "Ride", 50);
    ride.live = Some(g7link_core::NotificationLive {
        v: 1,
        progress: Some(1),
        max: Some(4),
        indeterminate: false,
        chip: None,
        segments: Vec::new(),
        points: Vec::new(),
        chronometer: false,
        countdown: false,
    });
    post(&mut s, phone, ride);
    let rows = build_rows(&Snapshot::of(&s), &Filter::default());
    assert_eq!(shape(&rows), [("item", "r1"), ("group", "com.chat")]);
    assert_eq!((rows[0].group_count, rows[0].group_index, rows[1].group_ordinal), (1, 0, 1));
}
