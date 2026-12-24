// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::messages::{
    Notification, NotificationAction, NotificationChatMessage, NotificationConversation,
};
use rusqlite::params;

use super::super::chats::ChatSnapshotChanges;
use super::*;

// ---- Conversations: identity, lifetime, kept (Direction B) ----

pub(super) const T0: i64 = 1_760_000_000_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;

pub(super) fn said(sender: &str, text: &str, time: i64) -> NotificationChatMessage {
    NotificationChatMessage {
        sender: Some(sender.into()),
        text: text.into(),
        time,
        self_sent: false,
        avatar: None,
    }
}

pub(super) fn sent(text: &str, time: i64) -> NotificationChatMessage {
    NotificationChatMessage { sender: None, text: text.into(), time, self_sent: true, avatar: None }
}

/// A WhatsApp chat notification, as the phone wrote it (counts and all).
pub(super) fn chat_note(
    key: &str,
    id: Option<&str>,
    title: &str,
    messages: Vec<NotificationChatMessage>,
) -> Notification {
    let when = messages.iter().map(|m| m.time).max().unwrap_or(T0);
    Notification {
        key: key.into(),
        app: "com.whatsapp".into(),
        app_name: "WhatsApp".into(),
        title: Some(title.into()),
        text: None,
        sub: None,
        when,
        actions: vec![NotificationAction { id: "reply".into(), title: "Reply".into(), reply: true }],
        silent: false,
        ongoing: false,
        icon: None,
        image: None,
        live: None,
        conversation: Some(NotificationConversation {
            v: 1,
            id: id.map(Into::into),
            title: title.into(),
            group: true,
            avatar: None,
            messages,
        }),
    }
}

fn post(store: &Store, peer: &DeviceId, n: &Notification) -> String {
    store.upsert_chat_notification(peer, n, None, false).unwrap().expect("a chat")
}

fn listed(store: &Store, peer: &DeviceId) -> Vec<String> {
    store.chat_threads(peer).unwrap().into_iter().map(|t| t.thread_id).collect()
}

fn thread(store: &Store, peer: &DeviceId, thread_id: &str) -> ChatThreadRecord {
    store.chat_thread(peer, thread_id).unwrap().expect("stored")
}

fn texts(store: &Store, peer: &DeviceId, thread_id: &str) -> Vec<String> {
    let mut texts: Vec<String> =
        store.chat_messages(peer, thread_id, 200).unwrap().into_iter().map(|m| m.text).collect();
    texts.reverse();
    texts
}

/// Moves a thread's clocks back: as if it retired, or last changed, `ago` ms before now.
fn backdate(store: &Store, peer: &DeviceId, thread_id: &str, column: &str, ago: i64) {
    let at = crate::now_unix_ms() - ago;
    store
        .with(|c| {
            c.execute(
                &format!("UPDATE chat_threads SET {column} = ?3 WHERE peer = ?1 AND thread_id = ?2"),
                params![peer.to_string(), thread_id, at],
            )
        })
        .unwrap();
}

fn snapshot(store: &Store, peer: &DeviceId, items: &[&Notification], truncated: bool) -> ChatSnapshotChanges {
    let items: Vec<(&Notification, Option<&[u8]>)> = items.iter().map(|n| (*n, None)).collect();
    store.apply_chat_snapshot(peer, &items, truncated).unwrap()
}

pub(super) fn assert_live_and_retired_agree(store: &Store) {
    let disagree: i64 = store
        .with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM chat_threads WHERE (active = 1) != (retired_ms IS NULL)",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(disagree, 0, "active = 1 exactly when retired_ms is NULL");
}

#[test]
fn a_count_in_the_title_is_the_same_conversation() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([21; 32]);
    let (a, b, c) = (
        said("Ana", "Bring snacks", T0),
        said("Ben", "On it", T0 + 1_000),
        said("Ana", "Thanks", T0 + 2_000),
    );
    let first = post(
        &store,
        &peer,
        &chat_note("wa|club", None, "Book Club (2 messages)", vec![a.clone(), b.clone()]),
    );
    let second = post(
        &store,
        &peer,
        &chat_note("wa|club", None, "BOOK CLUB (3 MESSAGES)", vec![a, b.clone(), c.clone()]),
    );
    let third = post(&store, &peer, &chat_note("wa|club", None, "Book Club", vec![b, c]));
    assert_eq!(first, "chat:com.whatsapp:t:book club");
    assert_eq!((second.as_str(), third.as_str()), (first.as_str(), first.as_str()));
    let threads = store.chat_threads(&peer).unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].title, "Book Club");
    assert_eq!(threads[0].unread, 3, "each distinct incoming message once");
    assert_eq!(texts(&store, &peer, &first), ["Bring snacks", "On it", "Thanks"]);
}

#[test]
fn a_renamed_group_with_the_same_id_is_one_conversation() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([22; 32]);
    let a = said("Ana", "Bring snacks", T0);
    let before = post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![a.clone()]));
    let after = post(
        &store,
        &peer,
        &chat_note(
            "wa|club",
            Some("g1"),
            "Reading Circle (2 messages)",
            vec![a, said("Ben", "New name!", T0 + 1)],
        ),
    );
    assert_eq!(before, "chat:com.whatsapp:i:g1");
    assert_eq!(after, before);
    let threads = store.chat_threads(&peer).unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].title, "Reading Circle");
    assert_eq!(threads[0].unread, 2);
    // Another conversation of the same name is another thread.
    let other =
        post(&store, &peer, &chat_note("wa|club2", Some("g2"), "Reading Circle", vec![said("Cy", "Hi", T0)]));
    assert_ne!(other, before);
    assert_eq!(listed(&store, &peer).len(), 2);
}

#[test]
fn a_title_thread_adopts_its_id_and_keeps_its_messages_and_kept() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([23; 32]);
    let (a, b) = (said("Ana", "Bring snacks", T0), said("Ben", "On it", T0 + 1_000));
    let by_title = post(
        &store,
        &peer,
        &chat_note("wa|club", None, "Book Club (2 messages)", vec![a.clone(), b.clone()]),
    );
    assert!(store.append_chat_reply(&peer, &by_title, "See you", T0 + 1_500).unwrap());
    let by_id = post(
        &store,
        &peer,
        &chat_note(
            "wa|club",
            Some("Gx_1"),
            "Book Club (3 messages)",
            vec![a, b, said("Ana", "Thanks", T0 + 2_000)],
        ),
    );
    assert_eq!(by_id, "chat:com.whatsapp:i:Gx_1");
    assert!(store.chat_thread(&peer, &by_title).unwrap().is_none(), "moved, not copied");
    let t = thread(&store, &peer, &by_id);
    assert!(t.kept, "kept goes with it");
    assert_eq!(t.unread, 1, "moved messages aren't new");
    assert_eq!(texts(&store, &peer, &by_id), ["Bring snacks", "On it", "See you", "Thanks"]);
    assert_eq!(listed(&store, &peer), [by_id.as_str()]);
}

#[test]
fn a_repost_with_nothing_new_adds_no_unread() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([24; 32]);
    let (a, b) = (said("Ana", "Bring snacks", T0), said("Ben", "On it", T0 + 1_000));
    let note = chat_note("wa|club", Some("g1"), "Book Club (2 messages)", vec![a.clone(), b.clone()]);
    let tid = post(&store, &peer, &note);
    assert_eq!(thread(&store, &peer, &tid).unread, 2);
    post(&store, &peer, &note);
    post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club (7 messages)", vec![b.clone()]));
    assert_eq!(thread(&store, &peer, &tid).unread, 2, "nothing new, nothing added");
    assert!(store.mark_chat_thread_read(&peer, &tid).unwrap());
    post(&store, &peer, &note);
    assert_eq!(thread(&store, &peer, &tid).unread, 0);
    post(
        &store,
        &peer,
        &chat_note("wa|club", Some("g1"), "Book Club", vec![a, b, said("Cy", "Late", T0 + 2_000)]),
    );
    assert_eq!(thread(&store, &peer, &tid).unread, 1);
    assert_eq!(texts(&store, &peer, &tid).len(), 3);
}

#[test]
fn removal_retires_every_row_for_the_key() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([25; 32]);
    // One notification under two threads (one from before its ID, say).
    let by_title = post(&store, &peer, &chat_note("wa|club", None, "Book Club", vec![said("Ana", "Hi", T0)]));
    let by_id = post(
        &store,
        &peer,
        &chat_note("wa|club", Some("g1"), "Book Club Two", vec![said("Ben", "Yo", T0 + 1)]),
    );
    let other = post(&store, &peer, &chat_note("wa|maya", None, "Maya", vec![said("Maya", "Lunch?", T0)]));
    let before = crate::now_unix_ms();
    let mut retired = store.mark_chat_notification_removed(&peer, "wa|club").unwrap();
    retired.sort();
    let mut both = vec![by_title.clone(), by_id.clone()];
    both.sort();
    assert_eq!(retired, both);
    for tid in [&by_title, &by_id] {
        let t = thread(&store, &peer, tid);
        assert!(!t.active && t.unread == 0 && !t.can_reply());
        assert!(t.retired_ms.is_some_and(|at| at >= before));
    }
    assert_eq!(listed(&store, &peer), [other]);
    assert!(store.mark_chat_notification_removed(&peer, "wa|club").unwrap().is_empty(), "once");
    assert_live_and_retired_agree(&store);
}

#[test]
fn a_snapshot_retires_what_it_omits() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([26; 32]);
    let (club, maya) = (
        chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]),
        chat_note("wa|maya", None, "Maya", vec![said("Maya", "Lunch?", T0)]),
    );
    let (club_id, maya_id) = (post(&store, &peer, &club), post(&store, &peer, &maya));
    let changes = snapshot(&store, &peer, &[&maya], false);
    assert_eq!(
        changes,
        ChatSnapshotChanges { stored: vec![maya_id.clone()], retired: vec![club_id.clone()] }
    );
    assert_eq!(listed(&store, &peer), [maya_id]);
    assert!(thread(&store, &peer, &club_id).retired_ms.is_some());
    assert_live_and_retired_agree(&store);
}

#[test]
fn a_truncated_snapshot_retires_nothing() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([27; 32]);
    let (club, maya) = (
        chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]),
        chat_note("wa|maya", None, "Maya", vec![said("Maya", "Lunch?", T0)]),
    );
    let (club_id, maya_id) = (post(&store, &peer, &club), post(&store, &peer, &maya));
    assert!(snapshot(&store, &peer, &[&maya], true).retired.is_empty());
    assert!(snapshot(&store, &peer, &[], true).retired.is_empty());
    let mut both = vec![club_id, maya_id];
    both.sort();
    let mut now = listed(&store, &peer);
    now.sort();
    assert_eq!(now, both);
}

#[test]
fn an_empty_snapshot_retires_everything_and_kept_chats_stay_listed() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([28; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    let maya = post(&store, &peer, &chat_note("wa|maya", None, "Maya", vec![said("Maya", "Lunch?", T0)]));
    assert!(store.append_chat_reply(&peer, &maya, "Sure", T0 + 5).unwrap());
    let changes = snapshot(&store, &peer, &[], false);
    assert_eq!(changes.retired.len(), 2);
    let threads = store.chat_threads(&peer).unwrap();
    assert_eq!(threads.len(), 1, "only the kept one");
    assert_eq!(threads[0].thread_id, maya);
    assert!(threads[0].kept && !threads[0].active && !threads[0].can_reply());
    assert!(store.chat_thread(&peer, &club).unwrap().is_some(), "kept for the grace");
    assert_live_and_retired_agree(&store);
}

#[test]
fn a_notification_without_a_conversation_still_counts_as_present() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([29; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    let mut plain = chat_note("wa|club", None, "Book Club", Vec::new());
    plain.conversation = None;
    plain.text = Some("2 new messages".into());
    let changes = snapshot(&store, &peer, &[&plain], false);
    assert_eq!(changes, ChatSnapshotChanges::default());
    assert_eq!(listed(&store, &peer), [club.as_str()]);
    assert!(thread(&store, &peer, &club).active);
}

#[test]
fn a_cleared_chat_is_unlisted_at_once_and_deleted_after_the_grace() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([30; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    store.mark_chat_notification_removed(&peer, "wa|club").unwrap();
    assert!(listed(&store, &peer).is_empty(), "unlisted at once");
    assert_eq!(texts(&store, &peer, &club), ["Hi"], "its messages stay for now");
    backdate(&store, &peer, &club, "retired_ms", 23 * HOUR_MS);
    store.prune_chats().unwrap();
    assert!(store.chat_thread(&peer, &club).unwrap().is_some(), "inside the grace");
    backdate(&store, &peer, &club, "retired_ms", CHAT_RETIRED_GRACE_SECS * 1000 + HOUR_MS);
    store.prune_chats().unwrap();
    assert!(store.chat_thread(&peer, &club).unwrap().is_none());
    assert_eq!(store.chat_cache_counts().unwrap(), (0, 0), "its messages went with it");
}

#[test]
fn a_rebind_within_the_grace_brings_the_messages_back() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([31; 32]);
    let note = chat_note(
        "wa|club",
        Some("g1"),
        "Book Club (2 messages)",
        vec![said("Ana", "Hi", T0), said("Ben", "Yo", T0 + 1)],
    );
    let club = post(&store, &peer, &note);
    // The listener rebinds: an empty snapshot, then a full one.
    snapshot(&store, &peer, &[], false);
    assert!(listed(&store, &peer).is_empty());
    backdate(&store, &peer, &club, "retired_ms", 20 * HOUR_MS);
    let changes = snapshot(&store, &peer, &[&note], false);
    assert_eq!(changes.stored, [club.as_str()]);
    assert_eq!(listed(&store, &peer), [club.as_str()]);
    let t = thread(&store, &peer, &club);
    assert!(t.active && t.retired_ms.is_none() && t.can_reply());
    assert_eq!(t.unread, 0, "nothing new came");
    assert_eq!(texts(&store, &peer, &club), ["Hi", "Yo"]);
}

#[test]
fn a_reply_from_the_pc_keeps_the_chat() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([32; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    assert!(!thread(&store, &peer, &club).kept);
    assert!(store.append_chat_reply(&peer, &club, "Hello", T0 + 10).unwrap());
    assert!(thread(&store, &peer, &club).kept);
    store.mark_chat_notification_removed(&peer, "wa|club").unwrap();
    assert_eq!(listed(&store, &peer), [club.as_str()]);
    // A reply from the PC's notification, by its key, keeps it too.
    let maya = post(&store, &peer, &chat_note("wa|maya", None, "Maya", vec![said("Maya", "Lunch?", T0)]));
    assert_eq!(store.append_chat_reply_by_key(&peer, "wa|maya", "Yes", T0 + 20).unwrap(), Some(maya.clone()));
    assert!(thread(&store, &peer, &maya).kept);
}

#[test]
fn a_message_sent_on_the_phone_does_not() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([33; 32]);
    let club = post(
        &store,
        &peer,
        &chat_note(
            "wa|club",
            Some("g1"),
            "Book Club",
            vec![said("Ana", "Hi", T0), sent("Hello from the phone", T0 + 1)],
        ),
    );
    assert!(!thread(&store, &peer, &club).kept);
    store.mark_chat_notification_removed(&peer, "wa|club").unwrap();
    assert!(listed(&store, &peer).is_empty());
}

#[test]
fn a_kept_chat_leaves_after_thirty_idle_days() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([34; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    assert!(store.append_chat_reply(&peer, &club, "Hello", T0 + 10).unwrap());
    store.mark_chat_notification_removed(&peer, "wa|club").unwrap();
    let idle = CHAT_KEPT_IDLE_SECS * 1000;
    // The later of its last message and its retirement counts.
    backdate(&store, &peer, &club, "retired_ms", idle + DAY_MS);
    backdate(&store, &peer, &club, "updated_ms", idle - DAY_MS);
    store.prune_chats().unwrap();
    assert_eq!(listed(&store, &peer), [club.as_str()]);
    backdate(&store, &peer, &club, "updated_ms", idle + DAY_MS);
    backdate(&store, &peer, &club, "retired_ms", idle - DAY_MS);
    store.prune_chats().unwrap();
    assert_eq!(listed(&store, &peer), [club.as_str()]);
    backdate(&store, &peer, &club, "retired_ms", idle + HOUR_MS);
    store.prune_chats().unwrap();
    assert!(store.chat_thread(&peer, &club).unwrap().is_none());
    assert_eq!(store.chat_cache_counts().unwrap(), (0, 0));
}

#[test]
fn a_live_chat_never_ages_out() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([35; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    let maya = post(&store, &peer, &chat_note("wa|maya", None, "Maya", vec![said("Maya", "Lunch?", T0)]));
    assert!(store.set_chat_kept(&peer, &maya, true).unwrap());
    for tid in [&club, &maya] {
        backdate(&store, &peer, tid, "updated_ms", 400 * DAY_MS);
    }
    store.prune_chats().unwrap();
    // An upsert prunes too.
    post(&store, &peer, &chat_note("wa|sam", None, "Sam", vec![said("Sam", "Hey", T0)]));
    let now = listed(&store, &peer);
    assert!(now.contains(&club) && now.contains(&maya), "{now:?}");
}

#[test]
fn unpinning_a_cleared_chat_lets_it_go() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([36; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    assert!(store.set_chat_kept(&peer, &club, true).unwrap());
    assert!(!store.set_chat_kept(&peer, &club, true).unwrap(), "already kept");
    assert!(!store.set_chat_kept(&peer, "chat:com.whatsapp:t:nobody", true).unwrap());
    store.mark_chat_notification_removed(&peer, "wa|club").unwrap();
    assert_eq!(listed(&store, &peer), [club.as_str()], "pinned: stays listed");
    backdate(&store, &peer, &club, "retired_ms", 2 * DAY_MS);
    store.prune_chats().unwrap();
    assert!(store.chat_thread(&peer, &club).unwrap().is_some());
    assert!(store.set_chat_kept(&peer, &club, false).unwrap());
    assert!(listed(&store, &peer).is_empty(), "unpinned: unlisted at once");
    store.prune_chats().unwrap();
    assert!(store.chat_thread(&peer, &club).unwrap().is_none(), "and gone at the next prune");
}

#[test]
fn removing_a_chat_returns_what_it_was_and_takes_its_messages() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([37; 32]);
    let club =
        post(&store, &peer, &chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]));
    let taken = store.take_chat_thread(&peer, &club).unwrap().expect("it was there");
    assert!(taken.active);
    assert_eq!(taken.notification_key, "wa|club");
    assert_eq!(store.chat_cache_counts().unwrap(), (0, 0));
    assert!(store.take_chat_thread(&peer, &club).unwrap().is_none());
}

#[test]
fn active_and_retired_ms_always_agree() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([38; 32]);
    let club_note = chat_note("wa|club", Some("g1"), "Book Club", vec![said("Ana", "Hi", T0)]);
    let maya_note = chat_note("wa|maya", None, "Maya (2 messages)", vec![said("Maya", "Lunch?", T0)]);
    type Step<'a> = Box<dyn Fn(&Store) + 'a>;
    let steps: Vec<Step<'_>> = vec![
        Box::new(|s| {
            post(s, &peer, &club_note);
        }),
        Box::new(|s| {
            s.upsert_chat_notification(&peer, &maya_note, None, true).unwrap();
        }),
        Box::new(|s| {
            s.append_chat_reply(&peer, "chat:com.whatsapp:t:maya", "Sure", T0 + 1).unwrap();
        }),
        Box::new(|s| {
            s.mark_chat_notification_removed(&peer, "wa|club").unwrap();
        }),
        Box::new(|s| {
            snapshot(s, &peer, &[&club_note], false);
        }),
        Box::new(|s| {
            snapshot(s, &peer, &[], true);
        }),
        Box::new(|s| {
            snapshot(s, &peer, &[], false);
        }),
        Box::new(|s| {
            s.set_chat_kept(&peer, "chat:com.whatsapp:i:g1", true).unwrap();
        }),
        Box::new(|s| {
            post(s, &peer, &maya_note);
        }),
        Box::new(|s| {
            s.mark_chat_thread_read(&peer, "chat:com.whatsapp:t:maya").unwrap();
        }),
        Box::new(|s| {
            s.prune_chats().unwrap();
        }),
        Box::new(|s| {
            s.set_chat_kept(&peer, "chat:com.whatsapp:i:g1", false).unwrap();
        }),
    ];
    for step in steps {
        step(&store);
        assert_live_and_retired_agree(&store);
    }
}
