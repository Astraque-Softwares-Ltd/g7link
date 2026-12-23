// SPDX-License-Identifier: GPL-3.0-or-later

use super::message::{build_actions_list, build_hints_map, escape_notification_markup};
use super::session::Capabilities;
use super::signals::{MonitorSignal, parse_dbus_signal};
use super::*;

#[test]
fn builds_actions_and_hints_without_gvariant_text_mangling() {
    let actions = vec![("mark_read".to_string(), "Mark 'read' [1]".to_string())];
    let reply = ("direct_reply".to_string(), "Reply \"now\"".to_string());
    let kde = Capabilities { body_markup: true, actions: true, inline_reply: true };
    let list = build_actions_list(&actions, Some(&reply), kde);
    assert_eq!(
        list,
        vec!["default", "Open", "mark_read", "Mark 'read' [1]", "inline-reply", "Reply \"now\""]
    );

    let gnome = Capabilities { body_markup: true, actions: true, inline_reply: false };
    assert_eq!(
        build_actions_list(&actions, Some(&reply), gnome),
        vec!["default", "Open", "mark_read", "Mark 'read' [1]"],
        "no reply field where the server can't show one"
    );
    assert!(build_actions_list(&actions, Some(&reply), Capabilities::default()).is_empty());
    assert_eq!(
        Capabilities::from_list(&["actions".into(), "body".into(), "body-markup".into()]),
        Capabilities { body_markup: true, actions: true, inline_reply: false }
    );

    let prog = Progress { status: "Transferring".to_string(), value: Some(0.42), label: String::new() };
    let hints = build_hints_map(Some(&prog), true, false, Some("/tmp/photo.jpg"));
    assert_eq!(hints.get("desktop-entry"), Some(&zbus::zvariant::Value::from("g7link")));
    assert_eq!(hints.get("urgency"), Some(&zbus::zvariant::Value::U8(0)));
    assert_eq!(hints.get("suppress-sound"), Some(&zbus::zvariant::Value::Bool(true)));
    assert_eq!(hints.get("value"), Some(&zbus::zvariant::Value::I32(42)));
    assert_eq!(hints.get("image-path"), Some(&zbus::zvariant::Value::from("/tmp/photo.jpg")));

    let call_hints = build_hints_map(None, false, true, None);
    assert_eq!(call_hints.get("desktop-entry"), Some(&zbus::zvariant::Value::from("g7link")));
    assert_eq!(call_hints.get("category"), Some(&zbus::zvariant::Value::from("call.incoming")));
    assert_eq!(call_hints.get("urgency"), Some(&zbus::zvariant::Value::U8(2)));
    assert_eq!(call_hints.get("resident"), Some(&zbus::zvariant::Value::Bool(true)));
}

#[test]
fn the_body_is_only_the_message_escaped_for_markup() {
    assert_eq!(escape_notification_markup("5 < 10 & 20 > 3"), "5 &lt; 10 &amp; 20 &gt; 3");
    assert_eq!(format_body("Meet at <Cafe & Bar>", None, true), "Meet at &lt;Cafe &amp; Bar&gt;");
    assert_eq!(
        format_body("Meet at <Cafe & Bar>", None, false),
        "Meet at <Cafe & Bar>",
        "no markup for servers without it"
    );
    let prog = Progress { status: "Sending".into(), value: None, label: "photo.jpg".into() };
    assert_eq!(format_body("", Some(&prog), false), "Sending · photo.jpg");
}

#[test]
fn toast_and_snapshot_debug_redact_title_and_body() {
    let toast = Toast {
        device: "phone-1".to_string(),
        key: "notif-secret".to_string(),
        title: "Secret Sender Name".to_string(),
        body: "Super confidential message body 12345".to_string(),
        attribution: "Signal · Pixel".to_string(),
        icon: None,
        image: None,
        actions: vec![("reply".to_string(), "Reply".to_string())],
        reply: None,
        silent: false,
        progress: None,
        call: false,
    };
    let debug_str = format!("{toast:?}");
    assert!(!debug_str.contains("Secret Sender Name"), "raw title leaked: {debug_str}");
    assert!(!debug_str.contains("Super confidential message body"), "raw body leaked: {debug_str}");
    assert!(debug_str.contains("<redacted>"), "{debug_str}");
    assert!(debug_str.contains("title_len"), "{debug_str}");
    assert!(debug_str.contains("body_len"), "{debug_str}");

    let snapshot = ToastSnapshot {
        title: "Private Title".to_string(),
        body: "Private Body Content".to_string(),
        attribution: "Signal · Pixel".to_string(),
        icon_path: "/tmp/icon.png".to_string(),
        image_path: None,
        actions: Vec::new(),
        reply: None,
        silent: false,
        call: false,
    };
    let snap_debug = format!("{snapshot:?}");
    assert!(!snap_debug.contains("Private Title"), "raw snapshot title leaked: {snap_debug}");
    assert!(!snap_debug.contains("Private Body Content"), "raw snapshot body leaked: {snap_debug}");
    assert!(snap_debug.contains("<redacted>"), "{snap_debug}");
}

#[test]
fn parses_zbus_notification_signals() {
    let action_msg = zbus::message::Message::signal(
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "ActionInvoked",
    )
    .unwrap()
    .build(&(15u32, "mark_read"))
    .unwrap();
    assert_eq!(
        parse_dbus_signal(&action_msg),
        Some(MonitorSignal::ActionInvoked { id: 15, action_key: "mark_read".to_string() })
    );

    let reply_msg = zbus::message::Message::signal(
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "NotificationReplied",
    )
    .unwrap()
    .build(&(15u32, "Sounds good's!\nLine 2 [true]"))
    .unwrap();
    assert_eq!(
        parse_dbus_signal(&reply_msg),
        Some(MonitorSignal::NotificationReplied {
            id: 15,
            text: "Sounds good's!\nLine 2 [true]".to_string(),
        })
    );

    let closed_msg = zbus::message::Message::signal(
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "NotificationClosed",
    )
    .unwrap()
    .build(&(15u32, 2u32))
    .unwrap();
    assert_eq!(parse_dbus_signal(&closed_msg), Some(MonitorSignal::NotificationClosed { id: 15, reason: 2 }));
}

#[test]
fn toaster_tracks_lifecycle_and_routes_signals() {
    let mut toaster = Toaster::new(PathBuf::from("/tmp/icon.png"), None);
    let snap = ToastSnapshot {
        title: "Messages".to_string(),
        body: "Hi there".to_string(),
        attribution: "Messages · Pixel 9".to_string(),
        icon_path: "/tmp/icon.png".to_string(),
        image_path: None,
        actions: vec![("archive".to_string(), "Archive".to_string())],
        reply: Some(("direct_reply".to_string(), "Type a message".to_string())),
        silent: false,
        call: false,
    };

    toaster.record_shown("phone-1".to_string(), "notif-a".to_string(), 77, snap);

    assert_eq!(
        toaster.handle_signal(MonitorSignal::ActionInvoked { id: 77, action_key: "default".to_string() }),
        Some(ToastEvent::Opened { device: "phone-1".to_string(), key: "notif-a".to_string() })
    );

    assert_eq!(
        toaster.handle_signal(MonitorSignal::ActionInvoked { id: 77, action_key: "archive".to_string() }),
        Some(ToastEvent::Action {
            device: "phone-1".to_string(),
            key: "notif-a".to_string(),
            action: "archive".to_string(),
        })
    );

    assert_eq!(
        toaster.handle_signal(MonitorSignal::NotificationReplied { id: 77, text: "On my way".to_string() }),
        Some(ToastEvent::Reply {
            device: "phone-1".to_string(),
            key: "notif-a".to_string(),
            action: "direct_reply".to_string(),
            text: "On my way".to_string(),
        })
    );

    assert_eq!(
        toaster.handle_signal(MonitorSignal::NotificationClosed { id: 77, reason: 2 }),
        Some(ToastEvent::Dismissed { device: "phone-1".to_string(), key: "notif-a".to_string() })
    );

    assert!(toaster.active_ids.is_empty());
    assert!(toaster.id_to_target.is_empty());
}

fn plain_snapshot() -> ToastSnapshot {
    ToastSnapshot {
        title: "Messages".to_string(),
        body: "Hi there".to_string(),
        attribution: "Messages".to_string(),
        icon_path: "/tmp/icon.png".to_string(),
        image_path: None,
        actions: vec![("archive".to_string(), "Archive".to_string())],
        reply: None,
        silent: false,
        call: false,
    }
}

fn toaster_showing(id: u32) -> Toaster {
    let mut toaster = Toaster::new(PathBuf::from("/tmp/icon.png"), None);
    toaster.record_shown("phone-1".to_string(), "notif-a".to_string(), id, plain_snapshot());
    toaster
}

fn token_for(id: u32, token: &str) -> MonitorSignal {
    MonitorSignal::ActivationToken { id, token: token.to_string() }
}

fn invoked(id: u32, action: &str) -> MonitorSignal {
    MonitorSignal::ActionInvoked { id, action_key: action.to_string() }
}

/// As GNOME Shell makes them on X11; on Wayland it's a UUID.
const TOKEN: &str = "gnome-shell/G7 Link/1234-5-guchu_TIME678";

#[test]
fn opening_a_notification_hands_its_activation_token_to_the_window() {
    let token_msg = zbus::message::Message::signal(
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "ActivationToken",
    )
    .unwrap()
    .build(&(77u32, TOKEN))
    .unwrap();
    let token = parse_dbus_signal(&token_msg).unwrap();
    assert_eq!(token, token_for(77, TOKEN));

    let mut toaster = toaster_showing(77);
    // Nothing with a line break in it goes into the environment.
    assert_eq!(toaster.handle_signal(token_for(77, "token\nXDG_X=1")), None);
    assert_eq!(toaster.activation, None);

    assert_eq!(toaster.handle_signal(token), None);
    assert!(toaster.handle_signal(invoked(77, "default")).is_some());
    assert_eq!(toaster.window_token.take().as_deref(), Some(TOKEN));
    assert_eq!(toaster.activation, None, "a token is used once");
}

#[test]
fn a_button_or_another_notification_never_gets_the_token() {
    let mut toaster = toaster_showing(77);

    // A button opens no window: the token isn't kept for the next window,
    // the desktop is told the click is done.
    toaster.handle_signal(token_for(77, TOKEN));
    toaster.handle_signal(invoked(77, "archive"));
    assert_eq!(toaster.window_token, None);
    assert_eq!(toaster.done_token.take().as_deref(), Some(TOKEN));
    assert_eq!(toaster.activation, None);

    // A token for a notification that isn't ours is ignored.
    toaster.handle_signal(token_for(5, TOKEN));
    assert_eq!(toaster.activation, None);

    // A token for one notification doesn't open another.
    toaster.record_shown("phone-1".to_string(), "notif-b".to_string(), 78, plain_snapshot());
    toaster.handle_signal(token_for(77, TOKEN));
    toaster.handle_signal(invoked(78, "default"));
    assert_eq!(toaster.window_token, None);
    assert_eq!(toaster.done_token, None);
}

#[test]
fn a_click_that_opens_no_window_ends_the_desktops_wait() {
    // The hotspot offer, clicked, turns the hotspot on and shows nothing.
    let mut toaster = Toaster::new(PathBuf::from("/tmp/icon.png"), None);
    let hotspot = crate::hotspot::TOAST_GROUP.to_string();
    toaster.record_shown(hotspot.clone(), "offer".to_string(), 90, plain_snapshot());
    toaster.handle_signal(token_for(90, TOKEN));
    assert_eq!(
        toaster.handle_signal(invoked(90, "default")),
        Some(ToastEvent::Opened { device: hotspot, key: "offer".to_string() })
    );
    assert_eq!(toaster.window_token, None);
    assert_eq!(toaster.done_token.take().as_deref(), Some(TOKEN));

    // A reply typed into the notification opens nothing either.
    let mut toaster = toaster_showing(77);
    toaster.handle_signal(token_for(77, TOKEN));
    toaster.handle_signal(MonitorSignal::NotificationReplied { id: 77, text: "On my way".to_string() });
    assert_eq!(toaster.done_token.take().as_deref(), Some(TOKEN));

    // The notification closed between the token and the click: nothing
    // of ours opens, and the desktop isn't left waiting.
    let mut toaster = toaster_showing(77);
    toaster.handle_signal(token_for(77, TOKEN));
    toaster.handle_signal(MonitorSignal::NotificationClosed { id: 77, reason: 3 });
    assert_eq!(toaster.handle_signal(invoked(77, "archive")), None);
    assert_eq!(toaster.done_token.take().as_deref(), Some(TOKEN));
}
