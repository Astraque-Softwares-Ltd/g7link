// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

fn notification() -> Notification {
    Notification {
        key: "0|com.example|1|null|10123".into(),
        app: "com.example".into(),
        app_name: "Example".into(),
        title: Some("Sam".into()),
        text: Some("Lunch?".into()),
        sub: None,
        when: 1_760_000_000_000,
        actions: vec![NotificationAction { id: "0".into(), title: "Reply".into(), reply: true }],
        silent: false,
        ongoing: false,
        icon: Some(vec![0x89, b'P', b'N', b'G']),
        image: None,
        live: None,
        conversation: None,
    }
}

#[test]
fn ongoing_is_only_sent_when_set_and_older_phones_read_as_dismissable() {
    let has_field = |env: &Envelope| match &env.b {
        Some(ciborium::Value::Map(fields)) => fields.iter().any(|(k, _)| k.as_text() == Some("ongoing")),
        _ => false,
    };
    let plain = Envelope::new(types::NOTIFY_POSTED, &notification()).unwrap();
    assert!(!has_field(&plain));
    assert!(!plain.body::<Notification>().unwrap().ongoing);
    let sticky =
        Envelope::new(types::NOTIFY_POSTED, &Notification { ongoing: true, ..notification() }).unwrap();
    assert!(has_field(&sticky));
    assert!(sticky.body::<Notification>().unwrap().ongoing);
}

#[test]
fn notifications_round_trip_with_binary_icons() {
    let n = notification();
    let env = Envelope::new(types::NOTIFY_POSTED, &n).unwrap();
    // The icon travels as a CBOR byte string, not an array of numbers.
    let icon = match &env.b {
        Some(ciborium::Value::Map(fields)) => fields.iter().find(|(k, _)| k.as_text() == Some("icon")),
        _ => None,
    };
    assert!(matches!(icon, Some((_, ciborium::Value::Bytes(_)))));
    let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, n);
}

#[test]
fn sanitizing_enforces_the_limits() {
    let mut n = notification();
    n.title = Some("é".repeat(300));
    n.text = Some("  ".into());
    n.actions =
        (0..8).map(|i| NotificationAction { id: i.to_string(), title: "Go".into(), reply: false }).collect();
    n.actions.push(NotificationAction { id: String::new(), title: "No id".into(), reply: false });
    n.icon = Some(vec![0; notify_limits::ICON_BYTES + 1]);
    n.image = Some(vec![0; notify_limits::IMAGE_BYTES + 1]);
    let n = n.sanitized().unwrap();
    assert_eq!(n.title.unwrap().chars().count(), notify_limits::TITLE_CHARS);
    assert_eq!(n.text, None, "blank text is dropped");
    assert_eq!(n.actions.len(), notify_limits::ACTIONS);
    assert_eq!(n.icon, None);
    assert_eq!(n.image, None);
}

#[test]
fn conversation_notifications_are_sanitized_and_hide_content_in_debug() {
    let mut n = notification();
    n.conversation = Some(NotificationConversation {
        v: 1,
        id: Some("c0nv-ID_1".into()),
        title: "Design Team".into(),
        group: true,
        avatar: Some(vec![0xff, 0xd8]),
        messages: (0..30)
            .map(|i| NotificationChatMessage {
                sender: Some(format!("Sender {i}")),
                text: format!("Message {i}"),
                time: 1_760_000_000_000 + i,
                self_sent: i % 2 == 0,
                avatar: Some(vec![0; if i == 29 { notify_limits::AVATAR_BYTES + 1 } else { 4 }]),
            })
            .collect(),
    });
    let shown = format!("{n:?} {:?}", n.conversation);
    assert!(
        !shown.contains("Design Team") && !shown.contains("Message 29") && !shown.contains("c0nv-ID_1"),
        "{shown}"
    );
    let clean = n.sanitized().unwrap();
    let conv = clean.conversation.unwrap();
    assert_eq!(conv.id.as_deref(), Some("c0nv-ID_1"));
    assert_eq!(conv.messages.len(), notify_limits::CONVERSATION_MESSAGES);
    assert_eq!(conv.messages[0].text, "Message 5", "keeps newest messages");
    assert_eq!(conv.messages[1].sender, None, "self-sent messages drop sender name");
    assert_eq!(conv.messages.last().unwrap().avatar, None, "oversized avatar is dropped");
}

fn chat(id: Option<&str>, title: &str) -> Notification {
    let mut n = notification();
    n.title = Some(title.into());
    n.conversation = Some(NotificationConversation {
        v: 1,
        id: id.map(Into::into),
        title: title.into(),
        group: true,
        avatar: None,
        messages: vec![NotificationChatMessage {
            sender: Some("Ana".into()),
            text: "Bring snacks".into(),
            time: 1_760_000_000_000,
            self_sent: false,
            avatar: None,
        }],
    });
    n
}

#[test]
fn a_malformed_conversation_id_is_dropped_and_the_conversation_kept() {
    let too_long = "a".repeat(notify_limits::CONVERSATION_ID_BYTES + 1);
    for bad in ["", "has space", "slash/es", "colon:s", "é", too_long.as_str()] {
        let conv = chat(Some(bad), "Book Club").sanitized().unwrap().conversation.expect("kept");
        assert_eq!(conv.id, None, "{bad:?}");
        assert_eq!(conv.title, "Book Club");
        assert_eq!(conv.messages.len(), 1);
    }
    let longest = "Z".repeat(notify_limits::CONVERSATION_ID_BYTES);
    let conv = chat(Some(&longest), "Book Club").sanitized().unwrap().conversation.unwrap();
    assert_eq!(conv.id.as_deref(), Some(longest.as_str()));
    // Absent stays absent, on the wire too.
    let plain = chat(None, "Book Club");
    let env = Envelope::new(types::NOTIFY_POSTED, &plain).unwrap();
    let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.conversation.unwrap().id, None);
    let with_id = chat(Some("k3Y_-"), "Book Club");
    let env = Envelope::new(types::NOTIFY_POSTED, &with_id).unwrap();
    let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, with_id);
}

#[test]
fn a_sanitized_conversation_title_has_no_count() {
    let n = chat(Some("k3Y"), "Book Club (5 messages)").sanitized().unwrap();
    assert_eq!(n.conversation.unwrap().title, "Book Club");
    assert_eq!(n.title.as_deref(), Some("Book Club (5 messages)"), "the notification's own title stays");
    let n = chat(None, "  (3) Book Club ").sanitized().unwrap();
    assert_eq!(n.conversation.unwrap().title, "Book Club");
    // Sanitizing twice (the phone, then the PC) gives the same title.
    let once = chat(None, "Book Club: 4 new messages").sanitized().unwrap();
    assert_eq!(once.clone().sanitized().unwrap(), once);
}

#[test]
fn a_long_conversation_title_loses_its_count_before_it_is_cut() {
    let name = "B".repeat(notify_limits::TITLE_CHARS - 6);
    let titles: Vec<String> = ["(2 messages)", "(10 messages)", "(125 messages)"]
        .iter()
        .map(|count| chat(None, &format!("{name} {count}")).sanitized().unwrap().conversation.unwrap().title)
        .collect();
    assert!(titles.iter().all(|t| *t == name), "every count leaves the same title: {titles:?}");
}

#[test]
fn a_snapshot_says_when_it_is_truncated() {
    for truncated in [false, true] {
        let snapshot = NotifySnapshot { items: vec![chat(Some("k3Y"), "Book Club")], truncated };
        let env = Envelope::new(types::NOTIFY_SNAPSHOT, &snapshot).unwrap();
        let back: NotifySnapshot = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, snapshot);
    }
    // It's required: a snapshot that doesn't say can't be told from a complete one.
    let mut fields =
        match Envelope::new(types::NOTIFY_SNAPSHOT, &NotifySnapshot { items: vec![], truncated: false })
            .unwrap()
            .b
        {
            Some(ciborium::Value::Map(fields)) => fields,
            other => panic!("a map: {other:?}"),
        };
    fields.retain(|(k, _)| k.as_text() != Some("truncated"));
    let env = Envelope { b: Some(ciborium::Value::Map(fields)), ..Envelope::empty(types::NOTIFY_SNAPSHOT) };
    assert!(env.body::<NotifySnapshot>().is_err());
}

#[test]
fn notifications_without_content_or_key_are_dropped() {
    let mut n = notification();
    n.title = None;
    n.text = Some(" ".into());
    assert_eq!(n.sanitized(), None);
    let mut n = notification();
    n.key = String::new();
    assert_eq!(n.sanitized(), None);
}

#[test]
fn debug_output_hides_content() {
    let shown = format!("{:?}", notification());
    assert!(!shown.contains("Lunch") && !shown.contains("Sam"), "{shown}");
    let action = NotifyAction { key: "k".into(), action: "0".into(), reply: Some("secret".into()) };
    assert!(!format!("{action:?}").contains("secret"));
}

#[test]
fn live_notification_round_trips_and_sanitizes() {
    let live = NotificationLive {
        v: 1,
        progress: Some(72),
        max: Some(100),
        indeterminate: false,
        chip: Some("4 min".into()),
        segments: vec![
            LiveSegment { length: 50, color: Some(0xFF4C_AF50) },
            LiveSegment { length: 50, color: None },
        ],
        points: vec![LivePoint { position: 50, color: Some(0xFFFF_C107) }],
        chronometer: true,
        countdown: true,
    };
    let mut n = notification();
    n.live = Some(live.clone());
    assert!(!format!("{live:?}").contains("4 min"));
    let env = Envelope::new(types::NOTIFY_POSTED, &n).unwrap();
    let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.sanitized(), Some(n));

    // Unknown schema version or empty live metadata drops cleanly.
    assert!(NotificationLive { v: 2, ..live.clone() }.sanitized().is_none());
    assert!(NotificationLive::default().sanitized().is_none());

    // Indeterminate clears determinate progress/max; progress > max clamps to max.
    let ind = NotificationLive {
        v: 1,
        progress: Some(40),
        max: Some(100),
        indeterminate: true,
        ..Default::default()
    }
    .sanitized()
    .unwrap();
    assert_eq!(ind.progress, None);
    assert_eq!(ind.max, None);
    assert!(ind.indeterminate);

    let clamped = NotificationLive {
        v: 1,
        progress: Some(150),
        max: Some(100),
        chip: Some("  Arriving\nsoon  ".into()),
        segments: vec![LiveSegment { length: 0, color: None }, LiveSegment { length: 100, color: None }],
        countdown: true,
        chronometer: false,
        ..Default::default()
    }
    .sanitized()
    .unwrap();
    assert_eq!(clamped.progress, Some(100));
    assert_eq!(clamped.chip.as_deref(), Some("Arrivingsoon"));
    assert_eq!(clamped.segments, vec![LiveSegment { length: 100, color: None }]);
    assert!(!clamped.countdown);
}
