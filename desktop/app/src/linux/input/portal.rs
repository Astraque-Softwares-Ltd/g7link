// SPDX-License-Identifier: GPL-3.0-or-later
//! The Wayland desktop's own way in: `org.freedesktop.portal.RemoteDesktop`.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

use super::has_wayland_display;

// ---- Wayland `org.freedesktop.portal.RemoteDesktop` backend ----
pub(super) struct RemoteDesktopPortal {
    conn: zbus::blocking::Connection,
    session_path: zbus::zvariant::OwnedObjectPath,
}

impl RemoteDesktopPortal {
    fn connect() -> Option<Self> {
        let conn = zbus::blocking::Connection::session().ok()?;
        if !super::super::dbus_name_has_owner(&conn, "org.freedesktop.portal.Desktop") {
            return None;
        }
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .and_then(|b| b.member("Response"))
            .map(|b| b.build())
            .ok()?;
        let mut iter = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None).ok()?;

        let pid = std::process::id();
        let session_token = format!("g7link_rd_sess_{pid}");
        let create_token = format!("g7link_rd_create_{pid}");

        let mut create_opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        create_opts.insert("handle_token", zbus::zvariant::Value::from(create_token));
        create_opts.insert("session_handle_token", zbus::zvariant::Value::from(session_token));

        let create_reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "CreateSession",
                &(&create_opts,),
            )
            .ok()?;
        let create_req_path =
            create_reply.body().deserialize::<zbus::zvariant::OwnedObjectPath>().ok().map(|p| p.to_string());
        let create_results = Self::wait_portal_response(&mut iter, create_req_path.as_deref())?;
        let session_str =
            create_results.get("session_handle").and_then(|v| <&str>::try_from(v).ok())?.to_owned();
        let session_path = zbus::zvariant::OwnedObjectPath::try_from(session_str).ok()?;

        // SelectDevices: types = 3 (1 = KEYBOARD | 2 = POINTER).
        let select_token = format!("g7link_rd_select_{pid}");
        let mut select_opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        select_opts.insert("handle_token", zbus::zvariant::Value::from(select_token));
        select_opts.insert("types", zbus::zvariant::Value::U32(3));

        let select_reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "SelectDevices",
                &(&session_path, &select_opts),
            )
            .ok()?;
        let select_req_path =
            select_reply.body().deserialize::<zbus::zvariant::OwnedObjectPath>().ok().map(|p| p.to_string());
        Self::wait_portal_response(&mut iter, select_req_path.as_deref())?;

        // Start session.
        let start_token = format!("g7link_rd_start_{pid}");
        let mut start_opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        start_opts.insert("handle_token", zbus::zvariant::Value::from(start_token));

        let start_reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "Start",
                &(&session_path, "", &start_opts),
            )
            .ok()?;
        let start_req_path =
            start_reply.body().deserialize::<zbus::zvariant::OwnedObjectPath>().ok().map(|p| p.to_string());
        Self::wait_portal_response(&mut iter, start_req_path.as_deref())?;

        Some(Self { conn, session_path })
    }

    fn wait_portal_response(
        iter: &mut zbus::blocking::MessageIterator,
        expected_path: Option<&str>,
    ) -> Option<HashMap<String, zbus::zvariant::OwnedValue>> {
        for msg in iter.take(32) {
            let msg = msg.ok()?;
            if let Some(expected) = expected_path
                && msg.header().path().map(|p| p.as_str()) != Some(expected)
            {
                continue;
            }
            if let Ok((code, results)) =
                msg.body().deserialize::<(u32, HashMap<String, zbus::zvariant::OwnedValue>)>()
            {
                return (code == 0).then_some(results);
            }
        }
        None
    }

    pub(super) fn move_relative(&self, dx: f64, dy: f64) -> bool {
        let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        self.conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "NotifyPointerMotion",
                &(&self.session_path, &opts, dx, dy),
            )
            .is_ok()
    }

    pub(super) fn move_absolute(&self, x: f64, y: f64) -> bool {
        let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        self.conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "NotifyPointerMotionAbsolute",
                &(&self.session_path, &opts, 0u32, x, y),
            )
            .is_ok()
    }

    pub(super) fn button(&self, evdev_btn: i32, down: bool) -> bool {
        let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let state: u32 = u32::from(down);
        self.conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "NotifyPointerButton",
                &(&self.session_path, &opts, evdev_btn, state),
            )
            .is_ok()
    }

    pub(super) fn scroll(&self, nx: i32, ny: i32) -> bool {
        let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let mut ok = true;
        if ny != 0 {
            ok &= self
                .conn
                .call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    "/org/freedesktop/portal/desktop",
                    Some("org.freedesktop.portal.RemoteDesktop"),
                    "NotifyPointerAxisDiscrete",
                    &(&self.session_path, &opts, 0u32, ny),
                )
                .is_ok();
        }
        if nx != 0 {
            ok &= self
                .conn
                .call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    "/org/freedesktop/portal/desktop",
                    Some("org.freedesktop.portal.RemoteDesktop"),
                    "NotifyPointerAxisDiscrete",
                    &(&self.session_path, &opts, 1u32, nx),
                )
                .is_ok();
        }
        ok
    }

    pub(super) fn keycode(&self, evdev_key: i32, down: bool) -> bool {
        let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let state: u32 = u32::from(down);
        self.conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "NotifyKeyboardKeycode",
                &(&self.session_path, &opts, evdev_key, state),
            )
            .is_ok()
    }

    pub(super) fn keysym(&self, keysym: i32, down: bool) -> bool {
        let opts: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let state: u32 = u32::from(down);
        self.conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.RemoteDesktop"),
                "NotifyKeyboardKeysym",
                &(&self.session_path, &opts, keysym, state),
            )
            .is_ok()
    }
}

pub(super) fn with_wayland_portal<F: FnOnce(&RemoteDesktopPortal) -> bool + Send>(f: F) -> bool {
    if !has_wayland_display() {
        return false;
    }
    super::super::non_tokio(|| {
        static PORTAL: OnceLock<Mutex<Option<RemoteDesktopPortal>>> = OnceLock::new();
        let mutex = PORTAL.get_or_init(|| Mutex::new(RemoteDesktopPortal::connect()));
        let guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().is_some_and(f)
    })
}

pub(super) fn has_remote_desktop_portal() -> bool {
    super::super::non_tokio(|| {
        let Ok(conn) = zbus::blocking::Connection::session() else {
            return false;
        };
        if !super::super::dbus_name_has_owner(&conn, "org.freedesktop.portal.Desktop") {
            return false;
        }
        let Ok(msg) = conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.portal.RemoteDesktop", "AvailableDeviceTypes"),
        ) else {
            return false;
        };
        if let Ok(val) = msg.body().deserialize::<zbus::zvariant::OwnedValue>()
            && let Ok(types) = u32::try_from(val)
        {
            return types != 0;
        }
        true
    })
}
