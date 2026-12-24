// SPDX-License-Identifier: GPL-3.0-or-later
//! The feed's filters, and which one an app's notifications are under.

use crate::state::NotificationView;

/// The feed's filters. Messages: chat apps and texts; Calls: the phone app;
/// Apps: everything else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Category {
    #[default]
    All,
    Messages,
    Calls,
    Apps,
}

impl Category {
    pub(super) fn named(name: &str) -> Category {
        match name {
            "messages" => Category::Messages,
            "calls" => Category::Calls,
            "apps" => Category::Apps,
            _ => Category::All,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Category::All => "",
            Category::Messages => "messages",
            Category::Calls => "calls",
            Category::Apps => "apps",
        }
    }
}

/// Chat and texting apps, by package, for when their notifications don't
/// say so themselves (a conversation, or a reply box).
const MESSAGING_APPS: &[&str] = &[
    "ch.threema.app",
    "com.android.messaging",
    "com.android.mms",
    "com.beeper.android",
    "com.discord",
    "com.facebook.mlite",
    "com.facebook.orca",
    "com.google.android.apps.dynamite",
    "com.google.android.apps.messaging",
    "com.kakao.talk",
    "com.microsoft.teams",
    "com.samsung.android.messaging",
    "com.skype.raider",
    "com.Slack",
    "com.snapchat.android",
    "com.tencent.mm",
    "com.viber.voip",
    "com.whatsapp",
    "com.whatsapp.w4b",
    "im.vector.app",
    "jp.naver.line.android",
    "org.telegram.messenger",
    "org.telegram.messenger.web",
    "org.thoughtcrime.securesms",
];

/// Phone (dialer and in-call) apps, by package.
const PHONE_APPS: &[&str] = &["com.android.phone", "com.android.server.telecom"];

/// Which filter an app's notifications are under: the phone app's under
/// Calls; chat apps, texting apps and the phone's SMS app under Messages;
/// the rest under Apps.
pub(super) fn category_of(app: &str, members: &[&NotificationView], sms_app: Option<&str>) -> Category {
    if PHONE_APPS.contains(&app) || app.contains(".dialer") || app.contains("incallui") {
        return Category::Calls;
    }
    let chat = members
        .iter()
        .any(|v| v.notification.conversation.is_some() || v.notification.actions.iter().any(|a| a.reply));
    if chat || MESSAGING_APPS.contains(&app) || sms_app == Some(app) {
        Category::Messages
    } else {
        Category::Apps
    }
}
