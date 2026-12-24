// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;

use serde_json::Value;

use super::{
    attachments::{format_attachment_size, url_to_path},
    files::prune_chat_assets,
    loading::apply_open_chat,
    opening::{match_key, switch_to},
    page::{SMS_TAB, thread_json, view_of},
    sending::send_problem,
    *,
};

#[test]
fn recent_conversations_are_bounded_and_keep_the_latest() {
    let mut s = super::State::default();
    let message = |id: &str| super::SmsMessage {
        id: id.into(),
        thread: "t".into(),
        address: "a".into(),
        body: "b".into(),
        date: 1,
        outgoing: false,
        status: None,
        parts: Vec::new(),
    };
    for i in 0..(super::RECENT_CONVERSATIONS + 3) {
        super::remember_recent(&mut s, i.to_string(), vec![message("m")]);
    }
    assert_eq!(s.recent.len(), super::RECENT_CONVERSATIONS);
    assert!(!s.recent.iter().any(|(t, _)| t == "0"), "the oldest went");
    super::remember_recent(&mut s, "5".into(), vec![message("new")]);
    assert_eq!(s.recent.last().unwrap().0, "5", "reading one again makes it the latest");
    assert_eq!(s.recent.iter().filter(|(t, _)| t == "5").count(), 1);
}

#[test]
fn a_conversation_read_here_stops_counting_until_something_newer_arrives() {
    let mut s = super::State::default();
    assert!(super::files::note_seen(&mut s, "t", 100).is_none(), "no phone open, nothing to save");
    assert_eq!(s.seen["t"], 100);
    assert!(super::files::note_seen(&mut s, "t", 100).is_none(), "already known");
    super::files::note_seen(&mut s, "t", 200);
    assert_eq!(s.seen["t"], 200);
}

fn thread(addresses: &[&str], names: &[&str]) -> SmsThread {
    SmsThread {
        id: "1".into(),
        addresses: addresses.iter().map(|a| (*a).into()).collect(),
        names: names.iter().map(|n| (*n).into()).collect(),
        snippet: String::new(),
        date: 0,
        unread: 0,
        photo: None,
    }
}

fn chat(id: &str, app: &str, app_name: &str, updated_ms: i64) -> ChatThreadRecord {
    ChatThreadRecord {
        peer: DeviceId([1; 32]),
        thread_id: id.into(),
        app: app.into(),
        app_name: app_name.into(),
        notification_key: String::new(),
        reply_action_id: None,
        title: id.into(),
        is_group: false,
        snippet: String::new(),
        last_sender: None,
        updated_ms,
        unread: 0,
        active: true,
        avatar: None,
        app_icon: None,
        kept: false,
        retired_ms: None,
    }
}

/// A chat whose notification left the phone, kept on this PC.
fn kept(chat: ChatThreadRecord) -> ChatThreadRecord {
    ChatThreadRecord { active: false, kept: true, retired_ms: Some(chat.updated_ms + 1), ..chat }
}

fn listed(s: &State) -> Vec<String> {
    let view = view_of(s);
    view.threads.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect()
}

fn sections(s: &State) -> Vec<String> {
    let view = view_of(s);
    view.threads.as_array().unwrap().iter().map(|t| t["section"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn tabs_filter_texts_and_each_chat_app() {
    let mut s = State {
        threads: vec![SmsThread { id: "sms1".into(), date: 30, ..thread(&["+1555"], &[]) }],
        // On the phone now, then kept: a tab filters both sections.
        chat_threads: vec![
            chat("chat:wa:Sam", "com.whatsapp", "WhatsApp", 40),
            kept(chat("chat:tg:Ana", "org.telegram.messenger", "", 20)),
            kept(chat("chat:wa:Family", "com.whatsapp", "WhatsApp", 10)),
        ],
        sms_app: Some("com.google.android.apps.messaging".into()),
        ..State::default()
    };
    assert_eq!(
        listed(&s),
        ["chat:wa:Sam", "sms1", "chat:tg:Ana", "chat:wa:Family"],
        "All: on the phone now, then the rest newest first"
    );
    s.app_filter = SMS_TAB.into();
    assert_eq!(listed(&s), ["sms1"]);
    s.app_filter = "com.whatsapp".into();
    assert_eq!(listed(&s), ["chat:wa:Sam", "chat:wa:Family"]);

    let tabs = view_of(&s).available_apps;
    let keys: Vec<&str> = tabs.as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["", "sms", "com.whatsapp", "org.telegram.messenger"], "one tab per app, once");
    assert_eq!(tabs[2]["label"], "WhatsApp");
    assert_eq!(tabs[3]["label"], "org.telegram.messenger", "no name: the package");
}

#[test]
fn texts_carry_the_phone_sms_app() {
    let mut s = State {
        threads: vec![thread(&["+1555"], &[])],
        sms_app: Some("com.google.android.apps.messaging".into()),
        ..State::default()
    };
    let row = |s: &State| view_of(s).threads[0].clone();
    assert_eq!(row(&s)["app"], "com.google.android.apps.messaging");
    assert_eq!(row(&s)["appIcon"], "", "no icon yet: QML shows the glyph");
    s.sms_app_icon = Some(PathBuf::from("/icons/com.google.android.apps.messaging.png"));
    assert!(row(&s)["appIcon"].as_str().unwrap().ends_with("com.google.android.apps.messaging.png"));
    assert!(view_of(&s).available_apps[1]["icon"].as_str().unwrap().ends_with(".png"));
}

#[test]
fn conversations_are_named_by_contact_or_number() {
    assert_eq!(title_of(&thread(&["+1555"], &["Sam"])), "Sam");
    assert_eq!(title_of(&thread(&["+1555", "+1666"], &["Sam", ""])), "Sam, +1666");
    assert_eq!(title_of(&thread(&["+1555"], &[])), "+1555");
}

#[test]
fn one_time_codes_are_found() {
    let found = |body: &str| one_time_code(body);
    assert_eq!(
        found(
            "Dear Customer,
243928 is your one time password (OTP)."
        ),
        Some("243928".into())
    );
    assert_eq!(found("840941 is your OTP to create JioID"), Some("840941".into()));
    assert_eq!(found("740421 is OTP for Aadhaar (XX3465) valid for 10 mins"), Some("740421".into()));
    // Google's "G-482193" is typed without the "G-".
    assert_eq!(found("G-482193 is your Google verification code."), Some("482193".into()));
    assert_eq!(found("Your code is AB4821CD"), None, "letters stuck to it");
    assert_eq!(found("Use code 1234-5678"), Some("12345678".into()));
    assert_eq!(found("Payment received for Rs. 2000 - thanks"), None, "no code words");
    assert_eq!(found("Your code is ready. Pay Rs.5000 at the counter"), None, "an amount");
    assert_eq!(found("OTP 12"), None, "too short");
    assert_eq!(found("PIN 1,234 used"), None, "a formatted number");
}

#[test]
fn numbers_match_however_they_are_written() {
    assert_eq!(digits("+1 (555) 010-0100"), digits("5550100100"));
    assert_eq!(digits("12"), "12");
    assert_eq!(match_key("+1 (555) 010-0100"), match_key("5550100100"));
    assert_eq!(match_key("0712 345 678"), match_key("+254712345678"));
    assert_eq!(match_key("M-PESA"), match_key("mpesa"));
    assert_ne!(match_key("M-PESA"), match_key("KCB"));
    assert!(!match_key("KCB").is_empty());
}

#[test]
fn only_conversations_with_numbers_take_replies() {
    let replies = |addresses: &[&str]| thread_json(&thread(addresses, &[]), None)["canReply"] == true;
    assert!(replies(&["+254712345678"]));
    assert!(replies(&["22141"]));
    assert!(!replies(&["M-PESA"]));
    assert!(!replies(&["+254712345678", "Safaricom"]), "a group with a sender name");
    assert_eq!(thread_json(&thread(&["22141"], &[]), None)["shortCode"], true);
    assert_eq!(thread_json(&thread(&["+254712345678"], &[]), None)["shortCode"], false);
    let refused = Error::Protocol("invalid text".into());
    assert!(send_problem(&refused, &["KCB".to_owned()]).contains("replies"));
}

#[test]
fn a_busy_phone_reads_as_before_when_sending_and_retryable_when_loading() {
    let to = ["+254712345678".to_owned()];
    // The phone's limit on texts a minute says what it always said.
    assert_eq!(send_problem(&Error::Busy, &to), send_problem(&Error::Denied, &to));
    // A list the phone was too busy to load is worth another try, not "off".
    assert_eq!(Status::of(&Error::Busy), Status::Failed);
    assert_eq!(Status::of(&Error::Denied), Status::Off);
}

fn message(id: i64, thread: &str, text: &str) -> ChatMessageRecord {
    ChatMessageRecord {
        id,
        peer: DeviceId([1; 32]),
        thread_id: thread.into(),
        sender: Some("Ana".into()),
        text: text.into(),
        time_ms: id,
        self_sent: false,
        avatar: None,
    }
}

#[test]
fn live_chats_come_first_and_texts_and_kept_chats_follow() {
    let s = State {
        threads: vec![
            SmsThread { id: "sms-new".into(), date: 90, ..thread(&["+1555"], &[]) },
            SmsThread { id: "sms-old".into(), date: 10, ..thread(&["+1666"], &[]) },
        ],
        chat_threads: vec![
            kept(ChatThreadRecord {
                snippet: "See you".into(),
                ..chat("chat:wa:i:kept", "com.whatsapp", "WhatsApp", 50)
            }),
            chat("chat:wa:i:live-old", "com.whatsapp", "WhatsApp", 20),
            chat("chat:tg:i:live-new", "org.telegram.messenger", "Telegram", 30),
            // Cleared on the phone and not kept: not the list's, even if handed one.
            ChatThreadRecord {
                active: false,
                retired_ms: Some(70),
                ..chat("chat:wa:i:gone", "com.whatsapp", "WhatsApp", 60)
            },
        ],
        ..State::default()
    };
    assert_eq!(
        listed(&s),
        ["chat:tg:i:live-new", "chat:wa:i:live-old", "sms-new", "chat:wa:i:kept", "sms-old"]
    );
    assert_eq!(sections(&s), ["live", "live", "kept", "kept", "kept"]);
    let rows = view_of(&s).threads;
    let row = |id: &str| rows.as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(row("chat:wa:i:kept")["line"], "See you · Not on the phone now");
    assert_eq!(row("chat:wa:i:kept")["live"], false);
    assert_eq!(row("chat:wa:i:kept")["kept"], true);
    assert_eq!(row("chat:tg:i:live-new")["live"], true);
    assert_eq!(row("sms-new")["kept"], false, "a text isn't a kept chat");
}

#[test]
fn a_chat_that_is_live_and_kept_is_listed_once_under_live() {
    let s = State {
        chat_threads: vec![ChatThreadRecord {
            kept: true,
            snippet: "Saa tatu".into(),
            ..chat("chat:wa:i:both", "com.whatsapp", "WhatsApp", 40)
        }],
        ..State::default()
    };
    assert_eq!(listed(&s), ["chat:wa:i:both"]);
    assert_eq!(sections(&s), ["live"]);
    let view = view_of(&s);
    assert_eq!(view.threads[0]["kept"], true, "its pin shows as on");
    assert_eq!(view.threads[0]["line"], "Saa tatu", "nothing says it left the phone");
    assert_eq!(view.live_count, 1);
}

#[test]
fn the_open_chat_stays_when_its_row_retires() {
    let id = "chat:com.whatsapp:i:family";
    let live = ChatThreadRecord {
        reply_action_id: Some("reply".into()),
        is_group: true,
        ..chat(id, "com.whatsapp", "WhatsApp", 40)
    };
    let read =
        |chat: &ChatThreadRecord| (id.to_owned(), Some(chat.clone()), vec![message(1, id, "Saa tatu")]);
    let mut s = State { online: true, thread: Some(id.into()), open_chat_new: 6, ..State::default() };
    s.chat_threads = vec![live.clone()];
    apply_open_chat(&mut s, read(&live));
    let view = view_of(&s);
    assert_eq!(view.current["id"], id);
    assert_eq!(view.current["live"], true);
    assert_eq!(view.current["cleared"], false);
    assert_eq!(view.current["newCount"], 6);
    assert!(view.current_can_reply);
    assert!(view.current_is_group);

    // Cleared on the phone: the store stops listing it, and has it retired.
    let retired = ChatThreadRecord { active: false, retired_ms: Some(50), ..live.clone() };
    s.chat_threads.clear();
    apply_open_chat(&mut s, read(&retired));
    let view = view_of(&s);
    assert!(listed(&s).is_empty(), "it leaves the list at once");
    assert_eq!(view.current["id"], id, "and stays open");
    assert_eq!(view.current["cleared"], true);
    assert_eq!(view.current["canKeep"], true);
    assert_eq!(view.current["retiredMs"], 50);
    assert!(!view.current_can_reply);
    assert!(view.current_is_group);
    assert_eq!(view.current_app_name, "WhatsApp");
    assert_eq!(view.messages.as_array().unwrap().len(), 1);

    // Kept on this PC: under Conversations, and it isn't leaving.
    let pinned = ChatThreadRecord { kept: true, ..retired.clone() };
    s.chat_threads = vec![pinned.clone()];
    apply_open_chat(&mut s, read(&pinned));
    assert_eq!(sections(&s), ["kept"]);
    assert_eq!(view_of(&s).current["cleared"], false);
    assert_eq!(view_of(&s).current["kept"], true);

    // Unpinned again, then open for over a day: the store lets it go.
    s.chat_threads.clear();
    apply_open_chat(&mut s, read(&retired));
    apply_open_chat(&mut s, (id.to_owned(), None, Vec::new()));
    let view = view_of(&s);
    assert_eq!(view.current["cleared"], true, "still shown");
    assert_eq!(view.current["canKeep"], false, "nothing to keep now");
    assert_eq!(view.messages.as_array().unwrap().len(), 1, "its messages stay until it's closed");

    // A new message brings it back on the phone.
    s.chat_threads = vec![live.clone()];
    apply_open_chat(&mut s, read(&live));
    let view = view_of(&s);
    assert_eq!(view.current["cleared"], false);
    assert_eq!(view.current["live"], true);
    assert!(view.current_can_reply);
    assert_eq!(listed(&s), [id]);
}

#[test]
fn a_chat_deleted_while_open_takes_no_reply() {
    let id = "chat:com.whatsapp:i:sam";
    let live = ChatThreadRecord {
        reply_action_id: Some("reply".into()),
        ..chat(id, "com.whatsapp", "WhatsApp", 40)
    };
    let mut s = State { online: true, thread: Some(id.into()), ..State::default() };
    apply_open_chat(&mut s, (id.to_owned(), Some(live), Vec::new()));
    assert!(view_of(&s).current_can_reply);
    // Gone from the store (its cache cleared, say) with nothing retiring it first.
    apply_open_chat(&mut s, (id.to_owned(), None, Vec::new()));
    let view = view_of(&s);
    assert!(!view.current_can_reply);
    assert_eq!(view.current["cleared"], true);
    assert_eq!(view.current["canKeep"], false);
    assert_eq!(view.current["unread"], 0);
}

#[test]
fn the_cleared_chat_goes_when_it_is_closed() {
    let id = "chat:com.whatsapp:i:family";
    let retired =
        ChatThreadRecord { active: false, retired_ms: Some(50), ..chat(id, "com.whatsapp", "WhatsApp", 40) };
    let open_cleared = |s: &mut State| {
        assert!(switch_to(s, id));
        apply_open_chat(s, (id.to_owned(), Some(retired.clone()), vec![message(1, id, "Saa tatu")]));
        assert_eq!(view_of(s).current["cleared"], true);
    };
    let mut s = State {
        threads: vec![SmsThread { id: "sms1".into(), ..thread(&["+1555"], &[]) }],
        ..State::default()
    };

    open_cleared(&mut s);
    close(&mut s);
    let view = view_of(&s);
    assert_eq!(view.current, Value::Null);
    assert!(view.messages.as_array().unwrap().is_empty());
    assert_eq!(listed(&s), ["sms1"]);

    // Opening another conversation lets it go as well.
    open_cleared(&mut s);
    assert!(switch_to(&mut s, "sms1"));
    assert!(s.open_chat.is_none());
    assert_eq!(view_of(&s).current["id"], "sms1");
    assert_eq!(listed(&s), ["sms1"]);
}

#[test]
fn the_footer_counts_live_chats_and_unread() {
    let mut s = State {
        threads: vec![
            SmsThread { id: "sms1".into(), date: 30, unread: 2, ..thread(&["+1555"], &[]) },
            // Read here, though the phone still counts it.
            SmsThread { id: "sms2".into(), date: 20, unread: 3, ..thread(&["+1666"], &[]) },
        ],
        chat_threads: vec![
            ChatThreadRecord { unread: 4, ..chat("chat:wa:i:a", "com.whatsapp", "WhatsApp", 40) },
            chat("chat:wa:i:b", "com.whatsapp", "WhatsApp", 35),
            kept(chat("chat:tg:i:c", "org.telegram.messenger", "Telegram", 10)),
        ],
        seen: HashMap::from([("sms2".to_owned(), 20)]),
        ..State::default()
    };
    let counts = |s: &State| {
        let view = view_of(s);
        (view.live_count, view.unread_count)
    };
    assert_eq!(counts(&s), (2, 6));
    s.app_filter = SMS_TAB.into();
    assert_eq!(counts(&s), (0, 2), "a tab counts what it shows");
    s.app_filter = "org.telegram.messenger".into();
    assert_eq!(counts(&s), (0, 0));
    s.app_filter.clear();
    s.threads.clear();
    s.chat_threads.clear();
    assert_eq!(counts(&s), (0, 0));
}

#[test]
fn a_live_chat_waits_for_the_phone_to_reply_or_be_removed() {
    let id = "chat:com.whatsapp:i:sam";
    let live = ChatThreadRecord {
        reply_action_id: Some("reply".into()),
        ..chat(id, "com.whatsapp", "WhatsApp", 40)
    };
    let mut s = State {
        thread: Some(id.into()),
        chat_threads: vec![live, kept(chat("chat:wa:i:kept", "com.whatsapp", "WhatsApp", 30))],
        ..State::default()
    };
    let view = view_of(&s);
    assert!(!view.online);
    assert_eq!(listed(&s), [id, "chat:wa:i:kept"], "the rows stay");
    assert!(!view.current_can_reply);
    assert_eq!(view.current["canReply"], false);
    assert_eq!(view.current["canRemove"], false, "removed here alone, the phone would bring it back");

    s.online = true;
    let view = view_of(&s);
    assert!(view.current_can_reply);
    assert_eq!(view.current["canRemove"], true);

    // A kept chat already gone from the phone is removed from here alone.
    s.online = false;
    s.thread = Some("chat:wa:i:kept".into());
    assert_eq!(view_of(&s).current["canRemove"], true);
}

#[test]
fn chat_pictures_nothing_shows_are_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, b"x").unwrap();
        path
    };
    let avatar = file("chat-avatar-0000000000000001.png");
    let old_avatar = file("chat-avatar-0000000000000002.jpg");
    let icon = file("chat-app-0000000000000003.png");
    let old_icon = file("chat-app-0000000000000004.png");
    let text_photo = file("sms-0000000000000005.jpg");
    let other = file("notification-picture.png");
    prune_chat_assets(dir.path(), &HashSet::from([avatar.clone(), icon.clone()]));
    assert!(avatar.exists() && icon.exists());
    assert!(!old_avatar.exists() && !old_icon.exists());
    assert!(text_photo.exists() && other.exists(), "only chat pictures go");
}

#[test]
fn attachment_sizes_and_url_paths_are_formatted() {
    assert_eq!(format_attachment_size(512), "512 B");
    assert_eq!(format_attachment_size(245 * 1024), "245 KB");
    assert_eq!(format_attachment_size(1_468_006), "1.4 MB");
    assert_eq!(
        url_to_path("file:///C:/Users/Sam/My%20Photo.png"),
        PathBuf::from("C:/Users/Sam/My Photo.png")
    );
}
