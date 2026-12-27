// SPDX-License-Identifier: GPL-3.0-or-later
//! Rings where the mouse is clicked, on GNOME: no app is told about clicks in
//! others there, so G7 Linux's companion GNOME Shell extension (1.6 and later)
//! draws them on the screen, for as long as this app asks for them.

use std::time::Duration;

use zbus::blocking::{Connection, connection::Builder};

const SHELL: &str = "org.gnome.Shell";
const PATH: &str = "/org/gnome/Shell/Extensions/G7Linux/Clicks";
const INTERFACE: &str = "org.gnome.Shell.Extensions.Clicks";
const CALL_TIMEOUT: Duration = Duration::from_secs(1);

fn call(bus: &Connection, method: &str) -> zbus::Result<()> {
    bus.call_method(Some(SHELL), PATH, Some(INTERFACE), method, &()).map(|_| ())
}

fn session() -> zbus::Result<Connection> {
    Builder::session()?.method_timeout(CALL_TIMEOUT).build()
}

/// Whether the extension is there and knows how.
pub(crate) fn possible() -> bool {
    let ask = || {
        let properties = "org.freedesktop.DBus.Properties";
        session()?.call_method(Some(SHELL), PATH, Some(properties), "Get", &(INTERFACE, "Shown"))
    };
    ask().is_ok()
}

/// They're shown while this lives. The extension also ends it by itself when
/// the connection is gone.
#[derive(Debug)]
pub(crate) struct Rings(Connection);

impl Rings {
    pub(crate) fn show() -> Option<Self> {
        let begin = || {
            let bus = session()?;
            call(&bus, "Show")?;
            Ok::<_, zbus::Error>(Self(bus))
        };
        begin().inspect_err(|error| tracing::warn!(%error, "can't show where the mouse is clicked")).ok()
    }
}

impl Drop for Rings {
    fn drop(&mut self) {
        if let Err(error) = call(&self.0, "Hide") {
            tracing::debug!(%error, "the rings go with the connection");
        }
    }
}
