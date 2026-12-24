// SPDX-License-Identifier: MPL-2.0
use std::sync::Arc;

use g7link_core::{DeviceKind, Error, NodeEvent, Notification};

use crate::harness::{TestDevice, apart, device, pair_qr, start_in, together, until, wait_for, with_timeout};
use crate::notifications::{grant_notification_access, note};
use crate::platform::Gate;

#[tokio::test(flavor = "multi_thread")]
async fn messaging_style_notifications_populate_unified_chat_threads_and_reply() {
    use g7link_core::{NotificationChatMessage, NotificationConversation};

    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    grant_notification_access(&phone).await;

    let now_ms = 1_760_000_000_000i64;
    let mut wa_note = note("wa|maya", "com.whatsapp", "Maya Lin", true);
    wa_note.app_name = "WhatsApp".into();
    wa_note.when = now_ms - 60_000;
    wa_note.conversation = Some(NotificationConversation {
        v: 1,
        id: None,
        title: "Maya Lin".into(),
        group: false,
        avatar: Some(vec![0xff, 0xd8, 1, 2]),
        messages: vec![
            NotificationChatMessage {
                sender: Some("Maya Lin".into()),
                text: "Are you free for a quick sync?".into(),
                time: now_ms - 120_000,
                self_sent: false,
                avatar: None,
            },
            NotificationChatMessage {
                sender: Some("Maya Lin".into()),
                text: "Sent over the deck too".into(),
                time: now_ms - 60_000,
                self_sent: false,
                avatar: None,
            },
        ],
    });

    phone.node.notification_posted(wa_note).await;
    let changed_thread = wait_for(&mut pc, "chat thread updated from notification", |e| match e {
        NodeEvent::SmsChanged { device, thread: Some(tid) }
            if *device == phone_id && tid.starts_with("chat:") =>
        {
            Some(tid.clone())
        }
        _ => None,
    })
    .await;

    let threads = pc.node.chat_threads(phone_id);
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].thread_id, changed_thread);
    assert_eq!(threads[0].app, "com.whatsapp");
    assert_eq!(threads[0].app_name, "WhatsApp");
    assert_eq!(threads[0].title, "Maya Lin");
    assert!(!threads[0].is_group);
    assert_eq!(threads[0].unread, 2);
    assert!(threads[0].can_reply());
    assert!(threads[0].app_icon.is_some());
    assert!(threads[0].avatar.is_some());

    let msgs = pc.node.chat_messages(phone_id, &changed_thread, 20);
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].text, "Sent over the deck too");
    assert_eq!(msgs[1].text, "Are you free for a quick sync?");

    // Reply directly from the unified conversation thread.
    with_timeout(
        "reply_chat_thread",
        pc.node.reply_chat_thread(phone_id, &changed_thread, "Give me 5 minutes!".into()),
    )
    .await
    .unwrap();
    assert_eq!(
        *phone.platform.actions.lock().unwrap(),
        vec![("wa|maya".into(), "0".into(), Some("Give me 5 minutes!".into()))]
    );

    let after_reply = pc.node.chat_thread(phone_id, &changed_thread).unwrap();
    assert_eq!(after_reply.unread, 0);
    assert_eq!(after_reply.snippet, "You: Give me 5 minutes!");
    let msgs = pc.node.chat_messages(phone_id, &changed_thread, 20);
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].text, "Give me 5 minutes!");
    assert!(msgs[0].self_sent);

    // A second chat, never replied to from the PC.
    let mut sam_note = note("wa|sam", "com.whatsapp", "Sam", false);
    sam_note.app_name = "WhatsApp".into();
    sam_note.conversation = Some(NotificationConversation {
        v: 1,
        id: None,
        title: "Sam".into(),
        group: false,
        avatar: None,
        messages: vec![NotificationChatMessage {
            sender: Some("Sam".into()),
            text: "Lunch?".into(),
            time: now_ms,
            self_sent: false,
            avatar: None,
        }],
    });
    phone.node.notification_posted(sam_note).await;
    wait_for(&mut pc, "the second chat", |e| match e {
        NodeEvent::SmsChanged { device, thread: Some(tid) }
            if *device == phone_id && *tid != changed_thread =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(pc.node.chat_threads(phone_id).len(), 2);

    // Their notifications leave the phone: the replied-to chat is kept, without
    // a reply box; the other leaves the list.
    for key in ["wa|maya", "wa|sam"] {
        phone.node.notification_removed(key.into()).await;
        wait_for(&mut pc, "notification removed", |e| match e {
            NodeEvent::NotificationRemoved { device, key: removed }
                if *device == phone_id && removed == key =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
    }
    let listed: Vec<String> = pc.node.chat_threads(phone_id).into_iter().map(|t| t.thread_id).collect();
    assert_eq!(listed, [changed_thread.as_str()]);
    let after_removed = pc.node.chat_thread(phone_id, &changed_thread).unwrap();
    assert!(after_removed.kept && !after_removed.active);
    assert!(!after_removed.can_reply());
    assert!(matches!(
        pc.node.reply_chat_thread(phone_id, &changed_thread, "Still there?".into()).await,
        Err(Error::NotFound)
    ));
}

/// A WhatsApp chat notification, as the phone's app wrote it.
fn chat_note(key: &str, id: Option<&str>, title: &str, messages: &[(&str, &str, i64)]) -> Notification {
    let mut n = note(key, "com.whatsapp", title, false);
    n.app_name = "WhatsApp".into();
    n.when = messages.last().map_or(n.when, |m| m.2);
    n.conversation = Some(g7link_core::NotificationConversation {
        v: 1,
        id: id.map(Into::into),
        title: title.into(),
        group: true,
        avatar: None,
        messages: messages
            .iter()
            .map(|(sender, text, time)| g7link_core::NotificationChatMessage {
                sender: Some((*sender).into()),
                text: (*text).into(),
                time: *time,
                self_sent: false,
                avatar: None,
            })
            .collect(),
    });
    n
}

fn listed_chats(dev: &TestDevice, phone: g7link_core::DeviceId) -> Vec<String> {
    let mut ids: Vec<String> = dev.node.chat_threads(phone).into_iter().map(|t| t.thread_id).collect();
    ids.sort();
    ids
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_cleared_while_the_pc_was_away_is_gone_after_reconnect() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    grant_notification_access(&phone).await;
    let t0 = 1_760_000_000_000i64;
    phone
        .node
        .notifications_reset(vec![
            chat_note(
                "wa|club",
                Some("g1"),
                "Book Club (2 messages)",
                &[("Ana", "Hi", t0), ("Ben", "Yo", t0 + 1)],
            ),
            chat_note("wa|maya", None, "Maya", &[("Maya", "Lunch?", t0)]),
        ])
        .await;
    wait_for(&mut pc, "the snapshot", |e| match e {
        NodeEvent::NotificationsReset { device, items } if *device == phone_id && items.len() == 2 => {
            Some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(listed_chats(&pc, phone_id), ["chat:com.whatsapp:i:g1", "chat:com.whatsapp:t:maya"]);

    apart(&pc, &phone).await;
    phone.node.notification_removed("wa|club".into()).await;
    together(&pc, &phone).await;
    wait_for(&mut pc, "the snapshot after reconnecting", |e| match e {
        NodeEvent::NotificationsReset { device, items } if *device == phone_id && items.len() == 1 => {
            Some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(listed_chats(&pc, phone_id), ["chat:com.whatsapp:t:maya"]);
    let club = pc.node.chat_thread(phone_id, "chat:com.whatsapp:i:g1").expect("stored for the grace");
    assert!(!club.active && club.retired_ms.is_some() && club.unread == 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_whose_title_counts_up_stays_one_thread_end_to_end() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    grant_notification_access(&phone).await;
    let t0 = 1_760_000_000_000i64;
    let said = [("Ana", "Hi", t0), ("Ben", "Yo", t0 + 1), ("Cy", "Late", t0 + 2), ("Ana", "Go", t0 + 3)];
    for (n, id) in [(2, Some("g1")), (3, Some("g1")), (4, Some("g1")), (2, None), (3, None)] {
        let (key, title) = if id.is_some() { ("wa|club", "Book Club") } else { ("wa|hike", "Hiking") };
        phone
            .node
            .notification_posted(chat_note(key, id, &format!("{title} ({n} messages)"), &said[..n]))
            .await;
        wait_for(&mut pc, "posted", |e| match e {
            NodeEvent::NotificationPosted { device, notification }
                if *device == phone_id && notification.key == key =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
    }
    let threads = pc.node.chat_threads(phone_id);
    let mut seen: Vec<(String, String, u32)> =
        threads.into_iter().map(|t| (t.thread_id, t.title, t.unread)).collect();
    seen.sort();
    assert_eq!(
        seen,
        [
            ("chat:com.whatsapp:i:g1".to_owned(), "Book Club".to_owned(), 4),
            ("chat:com.whatsapp:t:hiking".to_owned(), "Hiking".to_owned(), 3),
        ]
    );
    assert_eq!(pc.node.chat_messages(phone_id, "chat:com.whatsapp:i:g1", 50).len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_chat_on_the_pc_dismisses_it_on_the_phone() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    grant_notification_access(&phone).await;
    let t0 = 1_760_000_000_000i64;
    let (club, maya, sam) = ("chat:com.whatsapp:i:g1", "chat:com.whatsapp:t:maya", "chat:com.whatsapp:i:s1");
    phone.node.notification_posted(chat_note("wa|club", Some("g1"), "Book Club", &[("Ana", "Hi", t0)])).await;
    phone.node.notification_posted(chat_note("wa|maya", None, "Maya", &[("Maya", "Lunch?", t0)])).await;
    until("both chats on the PC", || pc.node.chat_threads(phone_id).len() == 2).await;

    // A live chat: gone here, and its notification dismissed on the phone.
    with_timeout("remove", pc.node.remove_chat_thread(phone_id, club)).await.expect("removed");
    assert!(pc.node.chat_thread(phone_id, club).is_none());
    assert!(pc.node.chat_messages(phone_id, club, 10).is_empty());
    assert_eq!(*phone.platform.dismissed.lock().unwrap(), ["wa|club"]);

    // A kept chat whose notification already left: removed here only.
    assert!(pc.node.set_chat_kept(phone_id, maya, true));
    phone.node.notification_removed("wa|maya".into()).await;
    wait_for(&mut pc, "removed", |e| match e {
        NodeEvent::NotificationRemoved { device, key } if *device == phone_id && key == "wa|maya" => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(listed_chats(&pc, phone_id), [maya]);
    with_timeout("remove kept", pc.node.remove_chat_thread(phone_id, maya)).await.expect("removed");
    assert!(pc.node.chat_threads(phone_id).is_empty());
    with_timeout("remove again", pc.node.remove_chat_thread(phone_id, maya))
        .await
        .expect("already gone is fine");
    assert_eq!(*phone.platform.dismissed.lock().unwrap(), ["wa|club"], "nothing more sent");

    // Cancelled while the phone dismisses, and the PC closes: the delete stands.
    phone.node.notification_posted(chat_note("wa|sam", Some("s1"), "Sam", &[("Sam", "Hey", t0)])).await;
    until("the third chat on the PC", || pc.node.chat_thread(phone_id, sam).is_some()).await;
    let gate = Arc::new(Gate::default());
    *phone.platform.dismiss_gate.lock().unwrap() = Some(gate.clone());
    let remove = {
        let node = pc.node.clone();
        tokio::spawn(async move { node.remove_chat_thread(phone_id, sam).await })
    };
    until("the dismiss on the phone", || gate.held() == 1).await;
    remove.abort();
    let pc_dir = pc.dir;
    pc.node.shutdown().await;
    drop(pc.node);
    gate.open();
    let pc = start_in(pc_dir, "Desktop", DeviceKind::Desktop).await;
    assert!(pc.node.chat_thread(phone_id, sam).is_none(), "deleted before the dismiss was awaited");
    assert!(pc.node.chat_messages(phone_id, sam, 10).is_empty());
    assert_eq!(*phone.platform.dismissed.lock().unwrap(), ["wa|club", "wa|sam"]);
}
