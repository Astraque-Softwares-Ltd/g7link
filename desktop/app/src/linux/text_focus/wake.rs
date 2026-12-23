// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking Chromium and Electron apps to publish their fields.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::bus::{
    ACCESSIBLE, APPLICATION, ROOT_PATH, STATE_ACTIVE, STATE_EDITABLE, STATE_FOCUSED, STATE_SHOWING, call,
    children, has_state, property, reader,
};
use super::follow::{focus_moved, report_editable};
use super::{Object, WAKE_CHROMIUM, WOKEN, focus};
use crate::sys::shell_windows::Window;

/// The toolkit Chromium and Electron apps publish.
const CHROMIUM: &str = "Chromium";
/// Looking for the focused field of an app just asked to publish it: tries,
/// the gap between them, and how far one look goes.
const WAKE_TRIES: u32 = 6;
const WAKE_GAP: Duration = Duration::from_millis(250);
const WAKE_NODES: usize = 2000;
const WAKE_TIME: Duration = Duration::from_millis(300);

/// Asks the Chromium or Electron app that has `window` to publish its fields
/// (once per app: it can't be asked to stop, it stops when it quits), then
/// finds the field that has the focus in it, which the app won't tell of
/// again on its own.
pub(super) fn wake(window: &Window) {
    if !WAKE_CHROMIUM.load(Ordering::SeqCst) || window.pid == 0 {
        return;
    }
    let Some(conn) = reader() else { return };
    let Some(app) = chromium_app(&conn, window.pid) else { return };
    let fresh =
        WOKEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(app.clone());
    let root = Object { sender: app, path: ROOT_PATH.into() };
    if fresh {
        // Being asked for attributes is what makes Chromium build its tree.
        let _ = call::<HashMap<String, String>>(&conn, &root, ACCESSIBLE, "GetAttributes", &());
    }
    let focus_id = focus().id;
    let still_window = || {
        let focus = focus();
        focus.id == focus_id && focus.window
    };
    for _ in 0..WAKE_TRIES {
        if let Some(field) = find_focused(&conn, &root) {
            if still_window() {
                let takes_text = focus_moved(&conn, field);
                report_editable(takes_text);
            }
            return;
        }
        std::thread::sleep(WAKE_GAP);
        if !still_window() {
            return;
        }
    }
}

/// The accessibility bus name of the Chromium or Electron app with `pid`.
fn chromium_app(conn: &zbus::blocking::Connection, pid: u32) -> Option<String> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    dbus.list_names().ok()?.into_iter().find_map(|name| {
        if !name.starts_with(':') || dbus.get_connection_unix_process_id(name.inner().clone()).ok()? != pid {
            return None;
        }
        let root = Object { sender: name.to_string(), path: ROOT_PATH.into() };
        (property::<String>(conn, &root, APPLICATION, "ToolkitName").as_deref() == Some(CHROMIUM))
            .then(|| name.to_string())
    })
}

/// The focused editable object under `root`, looked for in its active window
/// within [`WAKE_NODES`] objects and [`WAKE_TIME`].
fn find_focused(conn: &zbus::blocking::Connection, root: &Object) -> Option<Object> {
    let deadline = Instant::now() + WAKE_TIME;
    let windows = children(conn, root)?;
    let active: Vec<Object> = windows
        .iter()
        .filter(|window| {
            call::<Vec<u32>>(conn, window, ACCESSIBLE, "GetState", &())
                .is_some_and(|states| has_state(&states, STATE_ACTIVE))
        })
        .cloned()
        .collect();
    let mut stack = if active.is_empty() { windows } else { active };
    stack.reverse();
    let mut seen = 0;
    while let Some(object) = stack.pop() {
        seen += 1;
        if seen > WAKE_NODES || Instant::now() > deadline {
            return None;
        }
        let states = call::<Vec<u32>>(conn, &object, ACCESSIBLE, "GetState", &()).unwrap_or_default();
        if has_state(&states, STATE_FOCUSED) && has_state(&states, STATE_EDITABLE) {
            return Some(object);
        }
        if !has_state(&states, STATE_SHOWING) {
            continue;
        }
        if let Some(mut kids) = children(conn, &object) {
            kids.reverse();
            stack.extend(kids);
        }
    }
    None
}
