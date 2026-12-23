// SPDX-License-Identifier: GPL-3.0-or-later
//! A notification as the `Notify` call takes it: summary, body, actions and hints.

use std::collections::HashMap;

use super::Progress;
use super::session::{Capabilities, capabilities, with_session_connection};

/// Escapes XML/Pango entities (`&`, `<`, `>`) so notification body text cannot
/// break Pango markup parsing in Freedesktop notification daemons.
pub fn escape_notification_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// The summary line: the title, or where the notification came from when
/// there's no title.
pub(super) fn format_summary(title: &str, attribution: &str) -> String {
    if !title.trim().is_empty() {
        title.trim().to_string()
    } else if !attribution.trim().is_empty() {
        attribution.trim().to_string()
    } else {
        "G7 Link".to_string()
    }
}

/// The body: the message and a progress line, escaped when the server shows
/// markup. Where it came from is the title's and the image's job.
pub(super) fn format_body(body: &str, progress: Option<&Progress>, markup: bool) -> String {
    let text = |s: &str| if markup { escape_notification_markup(s.trim()) } else { s.trim().to_owned() };
    let mut parts = Vec::new();
    if !body.trim().is_empty() {
        parts.push(text(body));
    }
    if let Some(prog) = progress {
        let mut prog_line = String::new();
        if !prog.status.trim().is_empty() {
            prog_line.push_str(&text(&prog.status));
        }
        if !prog.label.trim().is_empty() {
            if !prog_line.is_empty() {
                prog_line.push_str(" · ");
            }
            prog_line.push_str(&text(&prog.label));
        } else if let Some(val) = prog.value {
            let pct = (val.clamp(0.0, 1.0) * 100.0).round() as i32;
            if !prog_line.is_empty() {
                prog_line.push_str(&format!(" ({pct}%)"));
            } else {
                prog_line.push_str(&format!("{pct}%"));
            }
        }
        if !prog_line.is_empty() {
            parts.push(prog_line);
        }
    }
    parts.join("\n")
}

fn compute_progress_percent(progress: &Progress) -> i32 {
    progress.value.map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as i32).unwrap_or(0)
}

/// The `actions` argument of `Notify`: pairs of action key and label. Only
/// what the server can show: no buttons without `actions`, and a reply field
/// only with `inline-reply` (elsewhere clicking the notification opens the
/// conversation in the app, where the reply goes).
pub(super) fn build_actions_list(
    actions: &[(String, String)],
    reply: Option<&(String, String)>,
    caps: Capabilities,
) -> Vec<String> {
    if !caps.actions {
        return Vec::new();
    }
    let mut items = Vec::with_capacity(2 + actions.len() * 2 + 2);
    items.push("default".to_string());
    items.push(crate::i18n::tr!("Notifications", "Open"));
    for (id, label) in actions {
        if !id.trim().is_empty() {
            items.push(id.clone());
            items.push(label.clone());
        }
    }
    if caps.inline_reply
        && let Some((_action_id, placeholder)) = reply
    {
        let label = if placeholder.trim().is_empty() {
            crate::i18n::tr!("Notifications", "Reply")
        } else {
            placeholder.trim().to_owned()
        };
        items.push("inline-reply".to_string());
        items.push(label);
    }
    items
}

pub(super) fn build_hints_map(
    progress: Option<&Progress>,
    silent: bool,
    call: bool,
    image_path: Option<&str>,
) -> HashMap<&'static str, zbus::zvariant::Value<'static>> {
    let mut hints = HashMap::new();
    hints.insert("desktop-entry", zbus::zvariant::Value::from("g7link"));
    if call {
        hints.insert("category", zbus::zvariant::Value::from("call.incoming"));
        hints.insert("urgency", zbus::zvariant::Value::U8(2));
        hints.insert("resident", zbus::zvariant::Value::Bool(true));
    } else {
        let urgency: u8 = if silent { 0 } else { 1 };
        hints.insert("urgency", zbus::zvariant::Value::U8(urgency));
        if silent {
            hints.insert("suppress-sound", zbus::zvariant::Value::Bool(true));
        }
    }
    if let Some(img) = image_path.filter(|s| !s.is_empty()) {
        hints.insert("image-path", zbus::zvariant::Value::from(img.to_owned()));
    }
    if let Some(prog) = progress {
        let pct = compute_progress_percent(prog);
        hints.insert("value", zbus::zvariant::Value::I32(pct));
    }
    hints
}

#[allow(clippy::too_many_arguments)]
pub(super) fn send_notification(
    replaces_id: u32,
    icon_path: &str,
    image_path: Option<&str>,
    summary: &str,
    body: &str,
    actions: &[(String, String)],
    reply: Option<&(String, String)>,
    progress: Option<&Progress>,
    silent: bool,
    call: bool,
) -> Option<u32> {
    if cfg!(test) {
        return None;
    }

    let actions_list = build_actions_list(actions, reply, capabilities());
    let hints_map = build_hints_map(progress, silent, call, image_path);
    let expire_timeout: i32 = if call { 0 } else { -1 };

    with_session_connection(|conn| {
        let reply_msg = conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &("G7 Link", replaces_id, icon_path, summary, body, &actions_list, &hints_map, expire_timeout),
        )?;
        let msg_body = reply_msg.body();
        msg_body.deserialize::<u32>().or_else(|_| msg_body.deserialize::<(u32,)>().map(|(id,)| id))
    })
}

pub(super) fn close_dbus_notification(id: u32) {
    if cfg!(test) || id == 0 {
        return;
    }
    let _ = with_session_connection(|conn| {
        conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "CloseNotification",
            &(id,),
        )
        .map(|_| ())
    });
}
