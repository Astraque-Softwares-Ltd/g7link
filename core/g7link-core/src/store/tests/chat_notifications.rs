// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::messages::Notification;

use super::*;

#[test]
fn chat_notifications_deduplicate_reply_and_prune() {
    use g7link_protocol::messages::{
        Notification, NotificationAction, NotificationChatMessage, NotificationConversation,
    };
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([7u8; 32]);
    let now_ms = 1_760_000_000_000i64;

    let conv = NotificationConversation {
        v: 1,
        id: None,
        title: "Design Team".into(),
        group: true,
        avatar: Some(vec![0xff, 0xd8, 1]),
        messages: vec![
            NotificationChatMessage {
                sender: Some("Maya".into()),
                text: "Standup in 5?".into(),
                time: now_ms - 120_000,
                self_sent: false,
                avatar: Some(vec![0xff, 0xd8, 2]),
            },
            NotificationChatMessage {
                sender: None,
                text: "Joining now".into(),
                time: now_ms - 60_000,
                self_sent: true,
                avatar: None,
            },
        ],
    };
    let note = Notification {
        key: "wa|design".into(),
        app: "com.whatsapp".into(),
        app_name: "WhatsApp".into(),
        title: Some("Design Team".into()),
        text: Some("Joining now".into()),
        sub: None,
        when: now_ms - 60_000,
        actions: vec![NotificationAction { id: "reply".into(), title: "Reply".into(), reply: true }],
        silent: false,
        ongoing: false,
        icon: Some(vec![0x89, b'P', b'N', b'G']),
        image: None,
        live: None,
        conversation: Some(conv),
    };

    let tid = store.upsert_chat_notification(&peer, &note, None, false).unwrap().unwrap();
    // Repeated snapshot of the exact same notification must not duplicate messages or bump unread.
    let tid_again = store.upsert_chat_notification(&peer, &note, None, true).unwrap().unwrap();
    assert_eq!(tid, tid_again);

    let threads = store.chat_threads(&peer).unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].thread_id, tid);
    assert_eq!(threads[0].title, "Design Team");
    assert!(threads[0].is_group);
    assert_eq!(threads[0].unread, 1, "only incoming message increments unread");
    assert!(threads[0].can_reply());
    assert!(threads[0].app_icon.is_some());
    assert!(threads[0].avatar.is_some());

    let msgs = store.chat_messages(&peer, &tid, 20).unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].text, "Joining now");
    assert!(msgs[0].self_sent);
    assert_eq!(msgs[1].text, "Standup in 5?");
    assert_eq!(msgs[1].sender.as_deref(), Some("Maya"));

    // Replying appends an outgoing message and resets unread count.
    assert!(store.append_chat_reply(&peer, &tid, "See you there!", now_ms + 5_000).unwrap());
    let thread = store.chat_thread(&peer, &tid).unwrap().unwrap();
    assert_eq!(thread.unread, 0);
    assert_eq!(thread.snippet, "You: See you there!");
    let msgs = store.chat_messages(&peer, &tid, 20).unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].text, "See you there!");
    assert!(msgs[0].self_sent);

    // Removing the notification clears the active reply target while keeping history.
    let cleared = store.mark_chat_notification_removed(&peer, "wa|design").unwrap();
    assert_eq!(cleared, vec![tid.clone()]);
    let thread = store.chat_thread(&peer, &tid).unwrap().unwrap();
    assert!(!thread.can_reply());
    assert_eq!(store.chat_messages(&peer, &tid, 20).unwrap().len(), 3);

    assert!(store.delete_chat_thread(&peer, &tid).unwrap());
    assert!(store.chat_threads(&peer).unwrap().is_empty());
}

#[test]
fn an_older_notification_doesnt_replace_the_newest_snippet() {
    use g7link_protocol::messages::{NotificationChatMessage, NotificationConversation};
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([8u8; 32]);
    let now_ms = crate::now_unix() * 1000;
    let chat = |text: &str, time: i64| Notification {
        key: "chat|Maya".into(),
        app: "com.whatsapp".into(),
        app_name: "WhatsApp".into(),
        title: Some("Maya".into()),
        text: Some(text.into()),
        sub: None,
        when: time,
        actions: Vec::new(),
        silent: false,
        ongoing: false,
        icon: None,
        image: None,
        live: None,
        conversation: Some(NotificationConversation {
            v: 1,
            id: None,
            title: "Maya".into(),
            group: false,
            avatar: None,
            messages: vec![NotificationChatMessage {
                sender: Some("Maya".into()),
                text: text.into(),
                time,
                self_sent: false,
                avatar: None,
            }],
        }),
    };
    store.upsert_chat_notification(&peer, &chat("see you at 6", now_ms), None, false).unwrap();
    // The same chat's older notification, replayed after a reconnect.
    store.upsert_chat_notification(&peer, &chat("on my way", now_ms - 60_000), None, false).unwrap();
    let thread = store.chat_threads(&peer).unwrap().into_iter().next().unwrap();
    assert_eq!(thread.snippet, "see you at 6");
}

#[test]
fn a_chat_stamped_in_the_future_does_not_age_out_the_others() {
    use g7link_protocol::messages::{NotificationChatMessage, NotificationConversation};
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([7u8; 32]);
    let now_ms = crate::now_unix() * 1000;
    let chat = |title: &str, time: i64| Notification {
        key: format!("chat|{title}"),
        app: "com.whatsapp".into(),
        app_name: "WhatsApp".into(),
        title: Some(title.into()),
        text: Some("hi".into()),
        sub: None,
        when: time,
        actions: Vec::new(),
        silent: false,
        ongoing: false,
        icon: None,
        image: None,
        live: None,
        conversation: Some(NotificationConversation {
            v: 1,
            id: None,
            title: title.into(),
            group: false,
            avatar: None,
            messages: vec![NotificationChatMessage {
                sender: Some(title.into()),
                text: "hi".into(),
                time,
                self_sent: false,
                avatar: None,
            }],
        }),
    };
    store.upsert_chat_notification(&peer, &chat("Maya", now_ms - 86_400_000), None, false).unwrap();
    // A phone with its clock a year ahead.
    store.upsert_chat_notification(&peer, &chat("Sam", now_ms + 365 * 86_400_000), None, false).unwrap();
    let titles: Vec<String> = store.chat_threads(&peer).unwrap().into_iter().map(|t| t.title).collect();
    assert!(titles.contains(&"Maya".to_owned()), "{titles:?}");
}
