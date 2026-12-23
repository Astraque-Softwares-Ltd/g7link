// SPDX-License-Identifier: GPL-3.0-or-later
//! What a sample phone holds: conversations, contacts, calls and quick settings.

use crate::pictures::sample_icon;
use g7link_core::{
    Node, Notification, NotificationAction, NotificationChatMessage, NotificationConversation,
};

/// A sample text for `texts`: (thread, number, name, incoming, body, Unix ms).
pub(super) type SampleText = (u32, String, String, bool, String, i64);
pub(super) static TEXTS: std::sync::Mutex<Vec<SampleText>> = std::sync::Mutex::new(Vec::new());
/// Set by `texts`, to tell PCs when the samples changed.
pub(super) static TEXTS_NODE: std::sync::OnceLock<Node> = std::sync::OnceLock::new();

pub(super) fn sample_texts(main_thread_count: usize) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let min = 60_000;
    let mut rows: Vec<SampleText> = Vec::with_capacity(main_thread_count + 8);
    if main_thread_count > 3 {
        let extra = main_thread_count - 3;
        let phrases = [
            "Here are the notes from the design sync earlier today.",
            "Looks good! Did you check the layout at 760x540 too?",
            "Yes, everything fits cleanly without clipping.",
            "Nice, how about dark mode and Bloom theme?",
            "Tested both, and contrast on the cards and headers is solid.",
            "Can we also test scrolling through a long thread?",
            "On it right now, generating 500 messages to check frame pacing.",
            "Awesome, let me know when you're ready for dinner.",
        ];
        for i in 0..extra {
            let incoming = i % 2 == 0;
            let body = format!("{} (#{})", phrases[i % phrases.len()], i + 1);
            let date = now - (55 + ((extra - i) as i64) * 12) * min;
            rows.push((1, "+15550100".into(), "Sam Rivera".into(), incoming, body, date));
        }
    }
    let samples = [
        (1, "+15550100", "Sam Rivera", true, "Are we still on for dinner tonight?", now - 50 * min),
        (1, "+15550100", "Sam Rivera", false, "Yes! 7:30 at the usual place", now - 48 * min),
        (1, "+15550100", "Sam Rivera", true, "Perfect. I'll book a table 🍜", now - 47 * min),
        (
            2,
            "+15550123",
            "",
            true,
            "Your parcel will arrive tomorrow between 9:00 and 13:00.",
            now - 26 * 60 * min,
        ),
        (2, "+15550123", "", true, "Track it at https://example.com/track?id=42.", now - 26 * 60 * min + min),
        (4, "JD-BANK", "", true, "243928 is your one time password (OTP). Do not share it.", now - 5 * min),
        (3, "+15550188", "Alex", false, "Can you send me the photos from Saturday?", now - 3 * 24 * 60 * min),
        (3, "+15550188", "Alex", true, "Sure, uploading them now", now - 3 * 24 * 60 * min + 5 * min),
    ];
    rows.extend(
        samples.into_iter().map(|(t, n, name, incoming, body, date)| {
            (t, n.into(), name.into(), incoming, body.into(), date)
        }),
    );
    *TEXTS.lock().unwrap() = rows;
}

pub(super) static CHAT_NOTES: std::sync::Mutex<Vec<Notification>> = std::sync::Mutex::new(Vec::new());

pub(super) fn sample_chat_notifications() -> Vec<Notification> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let min = 60_000i64;
    let reply_actions = || {
        vec![
            NotificationAction { id: "reply".into(), title: "Reply".into(), reply: true },
            NotificationAction { id: "read".into(), title: "Mark as read".into(), reply: false },
        ]
    };
    let notes = vec![
        Notification {
            key: "chat|whatsapp|maya".into(),
            app: "com.whatsapp".into(),
            app_name: "WhatsApp".into(),
            title: Some("Maya Lin".into()),
            text: Some("Sent over the deck too".into()),
            sub: None,
            when: now - 12 * min,
            actions: reply_actions(),
            silent: true,
            ongoing: false,
            icon: Some(sample_icon(2)),
            image: None,
            live: None,
            conversation: Some(NotificationConversation {
                v: 1,
                id: None,
                title: "Maya Lin".into(),
                group: false,
                avatar: None,
                messages: vec![
                    NotificationChatMessage {
                        sender: Some("Maya Lin".into()),
                        text: "Hey! Are you free for a quick call after lunch?".into(),
                        time: now - 14 * min,
                        self_sent: false,
                        avatar: None,
                    },
                    NotificationChatMessage {
                        sender: Some("Maya Lin".into()),
                        text: "Sent over the deck too".into(),
                        time: now - 12 * min,
                        self_sent: false,
                        avatar: None,
                    },
                ],
            }),
        },
        Notification {
            key: "chat|signal|weekend".into(),
            app: "org.thoughtcrime.securesms".into(),
            app_name: "Signal".into(),
            title: Some("Weekend Hike 🥾".into()),
            text: Some("Priya: Meet at the trailhead by 8:30?".into()),
            sub: None,
            when: now - 22 * min,
            actions: reply_actions(),
            silent: true,
            ongoing: false,
            icon: Some(sample_icon(1)),
            image: None,
            live: None,
            conversation: Some(NotificationConversation {
                v: 1,
                id: None,
                title: "Weekend Hike 🥾".into(),
                group: true,
                avatar: None,
                messages: vec![
                    NotificationChatMessage {
                        sender: Some("Liam".into()),
                        text: "Weather looks clear all Saturday morning!".into(),
                        time: now - 28 * min,
                        self_sent: false,
                        avatar: None,
                    },
                    NotificationChatMessage {
                        sender: None,
                        text: "I'll bring trail mix and the thermos".into(),
                        time: now - 25 * min,
                        self_sent: true,
                        avatar: None,
                    },
                    NotificationChatMessage {
                        sender: Some("Priya".into()),
                        text: "Meet at the trailhead by 8:30?".into(),
                        time: now - 22 * min,
                        self_sent: false,
                        avatar: None,
                    },
                ],
            }),
        },
    ];
    *CHAT_NOTES.lock().unwrap() = notes.clone();
    notes
}

pub(super) static CONTACTS: std::sync::Mutex<Vec<g7link_core::Contact>> = std::sync::Mutex::new(Vec::new());
pub(super) static CALL_LOG: std::sync::Mutex<Vec<g7link_core::CallLogEntry>> =
    std::sync::Mutex::new(Vec::new());

pub(super) fn sample_contacts() {
    use g7link_core::{Contact, ContactNumber};
    let num = |number: &str, label: &str| ContactNumber {
        number: number.into(),
        label: (!label.is_empty()).then(|| label.into()),
    };
    *CONTACTS.lock().unwrap() = vec![
        Contact {
            id: "1".into(),
            name: "Sam Rivera".into(),
            numbers: vec![num("+15550100", "Mobile"), num("+15550144", "Work")],
            starred: true,
            photo: None,
        },
        Contact {
            id: "2".into(),
            name: "Alex Chen".into(),
            numbers: vec![num("+15550188", "Mobile")],
            starred: true,
            photo: None,
        },
        Contact {
            id: "3".into(),
            name: "Mom".into(),
            numbers: vec![num("+15550199", "Mobile")],
            starred: true,
            photo: None,
        },
        Contact {
            id: "4".into(),
            name: "City Bakery".into(),
            numbers: vec![num("+15550130", "Work")],
            starred: false,
            photo: None,
        },
        Contact {
            id: "5".into(),
            name: "Jordan Patel".into(),
            numbers: vec![num("+15550155", "Mobile"), num("+15550156", "Home")],
            starred: false,
            photo: None,
        },
        Contact {
            id: "6".into(),
            name: "Priya Nair".into(),
            numbers: vec![num("+15550172", "Mobile")],
            starred: false,
            photo: None,
        },
    ];
}

pub(super) fn sample_call_log() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let min = 60_000;
    let entry = |id: &str, number: &str, name: Option<&str>, direction: &str, date: i64, duration: u32| {
        g7link_core::CallLogEntry {
            id: id.into(),
            number: number.into(),
            name: name.map(Into::into),
            direction: direction.into(),
            date,
            duration,
            photo: None,
        }
    };
    *CALL_LOG.lock().unwrap() = vec![
        entry("call:1", "+15550100", Some("Sam Rivera"), "missed", now - 18 * min, 0),
        entry("call:2", "+15550188", Some("Alex Chen"), "incoming", now - 2 * 60 * min, 254),
        entry("call:3", "+15550199", Some("Mom"), "outgoing", now - 4 * 60 * min, 612),
        entry("call:4", "+15550123", None, "missed", now - 25 * 60 * min, 0),
        entry("call:5", "+15550155", Some("Jordan Patel"), "outgoing", now - 28 * 60 * min, 95),
        entry("call:6", "+15550190", None, "rejected", now - 30 * 60 * min, 0),
        entry("call:7", "+15550172", Some("Priya Nair"), "incoming", now - 3 * 24 * 60 * min, 180),
    ];
}

pub(super) fn contact_name_for(number: &str) -> Option<String> {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    CONTACTS.lock().unwrap().iter().find_map(|c| {
        c.numbers
            .iter()
            .any(|n| {
                n.number == number || {
                    let nd: String = n.number.chars().filter(char::is_ascii_digit).collect();
                    !digits.is_empty() && nd == digits
                }
            })
            .then(|| c.name.clone())
    })
}

/// The call `incoming-call` pretends to have, and how to tell PCs it changed.
pub(super) static CALL: std::sync::Mutex<Option<g7link_core::CallState>> = std::sync::Mutex::new(None);
pub(super) static CALL_NODE: std::sync::OnceLock<Node> = std::sync::OnceLock::new();
/// Whether `incoming-call` offers in-call controls (without --basic).
pub(super) static CALL_CONTROLS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sample quick settings for a test phone (`demo` or `--as-phone`).
pub(super) static TOGGLES: std::sync::Mutex<Option<g7link_core::PhoneToggles>> = std::sync::Mutex::new(None);
pub(super) static TOGGLES_NODE: std::sync::OnceLock<Node> = std::sync::OnceLock::new();

pub(super) fn sample_toggles() -> g7link_core::PhoneToggles {
    let mut lock = TOGGLES.lock().unwrap();
    lock.get_or_insert_with(|| g7link_core::PhoneToggles {
        dnd: false,
        ringer: "ring".into(),
        flashlight: Some(false),
        volume: 60,
        brightness: 70,
        wifi: true,
        bluetooth: true,
        hotspot: Some(false),
    })
    .clone()
}
