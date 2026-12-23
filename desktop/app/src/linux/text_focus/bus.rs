// SPDX-License-Identifier: GPL-3.0-or-later
//! The accessibility bus: connecting to it, and asking an object of an app one thing.

use std::sync::atomic::Ordering;
use std::time::Duration;

use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::follow::sync_text_events;
use super::read::object_at;
use super::{Object, READER, WATCHING};

pub(super) const REGISTRY: &str = "org.a11y.atspi.Registry";
pub(super) const REGISTRY_PATH: &str = "/org/a11y/atspi/registry";
pub(super) const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
pub(super) const ACTION: &str = "org.a11y.atspi.Action";
pub(super) const SELECTION: &str = "org.a11y.atspi.Selection";
pub(super) const TEXT: &str = "org.a11y.atspi.Text";
pub(super) const HYPERTEXT: &str = "org.a11y.atspi.Hypertext";
pub(super) const HYPERLINK: &str = "org.a11y.atspi.Hyperlink";
pub(super) const APPLICATION: &str = "org.a11y.atspi.Application";
pub(super) const DOCUMENT: &str = "org.a11y.atspi.Document";
pub(super) const ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `ATSPI_STATE_*` used here.
pub(super) const STATE_ACTIVE: u32 = 1;
pub(super) const STATE_EDITABLE: u32 = 7;
pub(super) const STATE_FOCUSED: u32 = 12;
pub(super) const STATE_MULTI_LINE: u32 = 17;
pub(super) const STATE_SELECTED: u32 = 23;
pub(super) const STATE_SHOWING: u32 = 25;
/// `ATSPI_ROLE_PASSWORD_TEXT`, `ATSPI_ROLE_TERMINAL` (VTE terminals such as
/// GNOME Terminal and Ptyxis publish it), `ATSPI_ROLE_PARAGRAPH`,
/// `ATSPI_ROLE_APPLICATION` and `ATSPI_ROLE_DOCUMENT_WEB`.
pub(super) const ROLE_PASSWORD_TEXT: u32 = 40;
/// `ATSPI_ROLE_PAGE_TAB`, `ATSPI_ROLE_PAGE_TAB_LIST` and `ATSPI_ROLE_PANEL`.
pub(super) const ROLE_PAGE_TAB: u32 = 37;
pub(super) const ROLE_PAGE_TAB_LIST: u32 = 38;
pub(super) const ROLE_PANEL: u32 = 39;
pub(super) const ROLE_TERMINAL: u32 = 60;
pub(super) const ROLE_PARAGRAPH: u32 = 73;
pub(super) const ROLE_APPLICATION: u32 = 75;
pub(super) const ROLE_DOCUMENT_WEB: u32 = 95;
/// An app that doesn't answer in this time is taken as not taking text.
const CALL_TIMEOUT: Duration = Duration::from_millis(500);

/// The accessibility bus, which is separate from the session bus.
pub(super) fn a11y_bus() -> Option<zbus::blocking::Connection> {
    a11y_bus_waiting(CALL_TIMEOUT)
}

/// [`a11y_bus`], where an app has `timeout` to answer each call.
pub(super) fn a11y_bus_waiting(timeout: Duration) -> Option<zbus::blocking::Connection> {
    let session = zbus::blocking::Connection::session().ok()?;
    let reply = session
        .call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &())
        .ok()?;
    let address: String = reply.body().deserialize().ok()?;
    zbus::blocking::connection::Builder::address(address.as_str()).ok()?.method_timeout(timeout).build().ok()
}

/// The reading connection, made again after it failed. It's also the one
/// that asks apps for text events while a phone watches.
pub(super) fn reader() -> Option<zbus::blocking::Connection> {
    let made = {
        let mut reader = READER.lock().unwrap_or_else(|e| e.into_inner());
        if reader.is_none() {
            *reader = a11y_bus().map(|conn| (conn, false));
        }
        reader.as_ref().map(|(conn, registered)| (conn.clone(), *registered))
    };
    let (conn, registered) = made?;
    if !registered && WATCHING.load(Ordering::SeqCst) {
        sync_text_events();
    }
    Some(conn)
}

pub(super) fn drop_reader() {
    *READER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(super) fn children(conn: &zbus::blocking::Connection, object: &Object) -> Option<Vec<Object>> {
    call::<Vec<(String, OwnedObjectPath)>>(conn, object, ACCESSIBLE, "GetChildren", &())
        .map(|children| children.into_iter().map(object_at).collect())
}

pub(super) fn role(conn: &zbus::blocking::Connection, object: &Object) -> Option<u32> {
    call(conn, object, ACCESSIBLE, "GetRole", &())
}

pub(super) fn has_text(conn: &zbus::blocking::Connection, object: &Object) -> bool {
    call::<Vec<String>>(conn, object, ACCESSIBLE, "GetInterfaces", &())
        .is_some_and(|interfaces| interfaces.iter().any(|i| i == TEXT))
}

pub(super) fn parent(conn: &zbus::blocking::Connection, object: &Object) -> Option<Object> {
    let value: OwnedValue = call(conn, object, PROPERTIES, "Get", &(ACCESSIBLE, "Parent"))?;
    let (sender, path) = <(String, OwnedObjectPath)>::try_from(value).ok()?;
    (!sender.is_empty() && path.as_str() != "/org/a11y/atspi/null")
        .then(|| Object { sender, path: path.to_string() })
}

pub(super) fn call<T>(
    conn: &zbus::blocking::Connection,
    object: &Object,
    interface: &str,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> Option<T>
where
    T: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    conn.call_method(Some(object.sender.as_str()), object.path.as_str(), Some(interface), method, body)
        .ok()?
        .body()
        .deserialize::<T>()
        .ok()
}

pub(super) fn property<T: TryFrom<OwnedValue>>(
    conn: &zbus::blocking::Connection,
    object: &Object,
    interface: &str,
    name: &str,
) -> Option<T> {
    let value: OwnedValue = call(conn, object, PROPERTIES, "Get", &(interface, name))?;
    T::try_from(value).ok()
}

/// The accessibility bus root of the app with `pid`.
pub(super) fn app_of(conn: &zbus::blocking::Connection, pid: u32) -> Option<Object> {
    if pid == 0 {
        return None;
    }
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    let name = dbus.list_names().ok()?.into_iter().find(|name| {
        name.starts_with(':') && dbus.get_connection_unix_process_id(name.inner().clone()).ok() == Some(pid)
    })?;
    let root = Object { sender: name.to_string(), path: ROOT_PATH.into() };
    (role(conn, &root) == Some(ROLE_APPLICATION)).then_some(root)
}

/// Whether `state` is set in AT-SPI's state set (32-bit words, lowest first).
pub(super) fn has_state(words: &[u32], state: u32) -> bool {
    words.get((state / 32) as usize).is_some_and(|word| word >> (state % 32) & 1 == 1)
}
