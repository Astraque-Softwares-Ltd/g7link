// SPDX-License-Identifier: GPL-3.0-or-later
//! The listener: follows the focus, and the focused window, as apps tell of them.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use g7link_core::{TextFieldKind, remote_limits};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::bus::{
    ACCESSIBLE, REGISTRY, REGISTRY_PATH, ROLE_APPLICATION, ROLE_PASSWORD_TEXT, ROLE_TERMINAL, STATE_ACTIVE,
    STATE_EDITABLE, STATE_MULTI_LINE, a11y_bus, call, drop_reader, has_state, has_text, parent, role,
};
use super::read::{cut, stable_key};
use super::wake::wake;
use super::{
    EDITABLE, EDITABLE_CHANGED, FOCUSED_WINDOW, IN_TERMINAL, MAX_ANCESTORS, Object, READER, WATCHING, focus,
    mark_dirty, with_fields,
};
use crate::sys::shell_windows::Window;

const OBJECT_EVENTS: &str = "org.a11y.atspi.Event.Object";
const FOCUS_EVENT: &str = "object:state-changed:focused";
/// Asked for only while a phone watches: apps send these for every change.
const TEXT_EVENTS: [&str; 3] =
    ["object:text-changed", "object:text-caret-moved", "object:text-selection-changed"];
const TEXT_MEMBERS: [&str; 3] = ["TextChanged", "TextCaretMoved", "TextSelectionChanged"];
/// How long after a window gets the focus an app has to tell of its focused
/// field before the window is taken as the field.
const WINDOW_GRACE: Duration = Duration::from_millis(150);

/// Asks apps for text events while a phone watches and stops asking when
/// none does, once per reading connection.
pub(super) fn sync_text_events() {
    let mut reader = READER.lock().unwrap_or_else(|e| e.into_inner());
    if reader.is_none() {
        *reader = a11y_bus().map(|conn| (conn, false));
    }
    let Some((conn, registered)) = reader.as_mut() else { return };
    let wanted = WATCHING.load(Ordering::SeqCst);
    if *registered != wanted {
        register_text_events(conn, wanted);
        *registered = wanted;
    }
}

fn register_text_events(conn: &zbus::blocking::Connection, on: bool) {
    let method = if on { "RegisterEvent" } else { "DeregisterEvent" };
    for event in TEXT_EVENTS {
        let with_filters = (event, Vec::<String>::new(), "");
        let done = conn
            .call_method(Some(REGISTRY), REGISTRY_PATH, Some(REGISTRY), method, &with_filters)
            .or_else(|_| conn.call_method(Some(REGISTRY), REGISTRY_PATH, Some(REGISTRY), method, &(event,)));
        if let Err(error) = done {
            tracing::debug!(%error, event, "text focus: the accessibility registry refused");
        }
    }
}

fn event_rule(member: &str, focused_only: bool) -> Option<zbus::MatchRule<'static>> {
    let builder = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(OBJECT_EVENTS)
        .ok()?
        .member(member.to_owned())
        .ok()?;
    let builder = if focused_only { builder.arg(0, "focused").ok()? } else { builder };
    Some(builder.build())
}

/// Tells whether the focus takes text, when that changed.
pub(super) fn report_editable(now: bool) {
    if EDITABLE.swap(now, Ordering::SeqCst) != now
        && let Some(changed) = EDITABLE_CHANGED.get()
    {
        changed(now);
    }
}

/// Follows focus changes until the accessibility bus connection ends.
pub(super) fn follow() {
    let Some(conn) = a11y_bus() else { return };
    let messages = zbus::blocking::MessageIterator::from(&conn);
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return };
    let rules = std::iter::once(event_rule("StateChanged", true))
        .chain(TEXT_MEMBERS.iter().map(|member| event_rule(member, false)));
    for rule in rules {
        let Some(rule) = rule else { return };
        if dbus.add_match_rule(rule).is_err() {
            return;
        }
    }
    // Apps send focus events only once someone has asked for them. Newer
    // registries take the properties to include and an app filter too.
    let with_filters = (FOCUS_EVENT, Vec::<String>::new(), "");
    let registered = conn
        .call_method(Some(REGISTRY), REGISTRY_PATH, Some(REGISTRY), "RegisterEvent", &with_filters)
        .or_else(|_| {
            conn.call_method(Some(REGISTRY), REGISTRY_PATH, Some(REGISTRY), "RegisterEvent", &(FOCUS_EVENT,))
        });
    if let Err(error) = registered {
        tracing::debug!(%error, "text focus: the accessibility registry refused");
        return;
    }
    // A new bus: the reading connection is made again too.
    drop_reader();

    let mut pids: HashMap<String, u32> = HashMap::new();
    for message in messages {
        let Ok(message) = message else { break };
        let header = message.header();
        let (Some(sender), Some(path), Some(member)) = (header.sender(), header.path(), header.member())
        else {
            continue;
        };
        let object = Object { sender: sender.to_string(), path: path.to_string() };
        if member.as_str() != "StateChanged" {
            // Text, caret or selection of the focused field, or of a part of it.
            let focus = focus();
            if focus.object.as_ref() == Some(&object) || focus.pieces.contains(&object) {
                drop(focus);
                mark_dirty();
            }
            continue;
        }
        let Some(gained) = focus_gained(&message) else { continue };
        if gained && !in_focused_window(&conn, &dbus, &object, &mut pids) {
            // Another app's focus (a background window, the Shell's own) isn't
            // where the keys go.
            continue;
        }
        let now = if gained {
            focus_moved(&conn, object)
        } else {
            focus_left(&object);
            false
        };
        report_editable(now);
    }
    IN_TERMINAL.store(false, Ordering::Relaxed);
}

/// Whether a `StateChanged` signal is the focus arriving (`Some(true)`) or
/// leaving (`Some(false)`) its object.
fn focus_gained(message: &zbus::Message) -> Option<bool> {
    let body = message.body();
    let (detail, gained) = body
        .deserialize::<(String, i32, i32, OwnedValue, HashMap<String, OwnedValue>)>()
        .map(|(detail, gained, ..)| (detail, gained))
        .or_else(|_| {
            body.deserialize::<(String, i32, i32, OwnedValue, (String, OwnedObjectPath))>()
                .map(|(detail, gained, ..)| (detail, gained))
        })
        .ok()?;
    (detail == "focused").then_some(gained == 1)
}

/// The window that has the focus, when the Shell extension tells.
pub(super) fn focused_window() -> Option<Window> {
    FOCUSED_WINDOW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether `object` is in the window that has the focus: its app's process
/// has it, or, for an app reached through a proxy (Flatpak), its own window
/// is the active one. Without the Shell extension, every object is.
fn in_focused_window(
    conn: &zbus::blocking::Connection,
    dbus: &zbus::blocking::fdo::DBusProxy<'_>,
    object: &Object,
    pids: &mut HashMap<String, u32>,
) -> bool {
    let Some(window) = focused_window().filter(|window| window.pid != 0) else { return true };
    let pid = *pids.entry(object.sender.clone()).or_insert_with(|| {
        zbus::names::BusName::try_from(object.sender.as_str())
            .ok()
            .and_then(|name| dbus.get_connection_unix_process_id(name).ok())
            .unwrap_or(0)
    });
    pid == window.pid || top_level_active(conn, object).unwrap_or(true)
}

/// Whether the top-level window `object` is in is its app's active one.
fn top_level_active(conn: &zbus::blocking::Connection, object: &Object) -> Option<bool> {
    let mut at = object.clone();
    for _ in 0..MAX_ANCESTORS {
        let up = parent(conn, &at)?;
        if role(conn, &up) == Some(ROLE_APPLICATION) {
            let states = call::<Vec<u32>>(conn, &at, ACCESSIBLE, "GetState", &())?;
            return Some(has_state(&states, STATE_ACTIVE));
        }
        at = up;
    }
    None
}

/// The focus arrived at `object`: what it is, and which field. Returns
/// whether it takes text.
pub(super) fn focus_moved(conn: &zbus::blocking::Connection, object: Object) -> bool {
    let role = role(conn, &object).unwrap_or(0);
    let states = call::<Vec<u32>>(conn, &object, ACCESSIBLE, "GetState", &()).unwrap_or_default();
    let editable = has_state(&states, STATE_EDITABLE);
    let kind = if role == ROLE_PASSWORD_TEXT {
        TextFieldKind::Secret
    } else if role == ROLE_TERMINAL {
        TextFieldKind::Opaque
    } else if editable && has_text(conn, &object) {
        TextFieldKind::Mirror
    } else if editable {
        TextFieldKind::Opaque
    } else {
        TextFieldKind::None
    };
    IN_TERMINAL.store(role == ROLE_TERMINAL, Ordering::Relaxed);
    let takes_text = editable || matches!(kind, TextFieldKind::Secret | TextFieldKind::Opaque);

    let (app, label, field) = if kind == TextFieldKind::None {
        (None, None, 0)
    } else {
        let key = stable_key(conn, &object, role);
        let label = (!key.name.is_empty()).then(|| cut(&key.name, remote_limits::MAX_STATE_LABEL));
        let app = (!key.app.is_empty()).then(|| cut(&key.app, remote_limits::MAX_STATE_APP));
        let field = with_fields(|fields| fields.identify(&object.sender, &object.path, &key));
        (app, label, field)
    };

    let mut focus = focus();
    // Found in the window that stood for it: what the phone typed for the
    // window still lands here.
    focus.alias = focus.window.then(|| (focus.id, Instant::now()));
    focus.id = focus.id.wrapping_add(1);
    focus.object = Some(object);
    focus.kind = kind;
    focus.multiline = has_state(&states, STATE_MULTI_LINE);
    focus.app = app;
    focus.label = if kind == TextFieldKind::Secret { None } else { label };
    focus.window = false;
    focus.field = field;
    focus.told_at = Some(Instant::now());
    focus.window_pending = None;
    focus.watched_since = Some(Instant::now());
    focus.pieces.clear();
    drop(focus);
    mark_dirty();
    takes_text
}

/// The focus left `object`: until another one tells, nothing has it.
fn focus_left(object: &Object) {
    let mut focus = focus();
    if focus.object.as_ref() != Some(object) {
        return;
    }
    focus.id = focus.id.wrapping_add(1);
    focus.object = None;
    focus.kind = TextFieldKind::None;
    focus.app = None;
    focus.label = None;
    focus.window = false;
    focus.field = 0;
    focus.pieces.clear();
    focus.alias = None;
    drop(focus);
    IN_TERMINAL.store(false, Ordering::Relaxed);
    mark_dirty();
}

/// A window got the focus: unless its app tells of a field soon, the
/// window is the field.
pub(super) fn window_focused(window: Window) {
    *FOCUSED_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(window.clone());
    focus().window_pending = Some((Instant::now(), window));
    mark_dirty();
}

/// Takes a window whose app told of no field in time as the field.
pub(super) fn settle_window(now: Instant) -> Option<Duration> {
    let mut focus = focus();
    let (since, _) = focus.window_pending.as_ref()?;
    let due = *since + WINDOW_GRACE;
    if now < due {
        return Some(due - now);
    }
    let (since, window) = focus.window_pending.take()?;
    if focus.told_at.is_some_and(|told| told >= since) {
        return None;
    }
    let field = with_fields(|fields| fields.window_field(&window.class, window.id));
    focus.id = focus.id.wrapping_add(1);
    focus.object = None;
    focus.kind = TextFieldKind::Opaque;
    focus.multiline = false;
    focus.app = (!window.class.is_empty()).then(|| cut(&window.class, remote_limits::MAX_STATE_APP));
    focus.label = (!window.title.is_empty()).then(|| cut(&window.title, remote_limits::MAX_STATE_LABEL));
    focus.window = true;
    focus.field = field;
    focus.watched_since = Some(now);
    focus.pieces.clear();
    focus.alias = None;
    drop(focus);
    if WATCHING.load(Ordering::SeqCst) {
        let _ = std::thread::Builder::new().name("text-wake".into()).spawn(move || wake(&window));
    }
    None
}
