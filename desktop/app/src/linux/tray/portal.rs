// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop portal: global shortcuts on Wayland, and changes of appearance.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{
    SharedHandler, TrayEvent,
    hotkeys::{
        HOTKEY_GENERATION, HOTKEY_SPECS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, parse_hotkey,
        run_x11_hotkey_loop,
    },
    windows::record_foreground_window,
};

/// Maps an `org.freedesktop.portal.GlobalShortcuts` shortcut identifier to [`TrayEvent`].
pub(crate) fn parse_portal_shortcut_id(id: &str) -> Option<TrayEvent> {
    match id.trim() {
        "take-photo" => Some(TrayEvent::TakePhoto),
        "scan-document" => Some(TrayEvent::ScanDocument),
        "command-palette" => Some(TrayEvent::CommandPalette),
        "shelf" => Some(TrayEvent::Shelf),
        "record-screen" => Some(TrayEvent::Record),
        "pause-recording" => Some(TrayEvent::PauseRecording),
        "mute-recording" => Some(TrayEvent::MuteRecording),
        "recording-camera" => Some(TrayEvent::NextCamera),
        "draw-recording" => Some(TrayEvent::Draw),
        _ => None,
    }
}

/// Converts a G7 Link hotkey spec (e.g. `"Ctrl+Alt+C"`) into an XDG GlobalShortcuts
/// `preferred_trigger` string (e.g. `"CTRL+ALT+c"`).
pub(crate) fn hotkey_to_portal_trigger(spec: &str) -> Option<String> {
    let (mods, vk) = parse_hotkey(spec)?;
    let mut parts: Vec<String> = Vec::new();
    if (mods & MOD_CONTROL) != 0 {
        parts.push("CTRL".into());
    }
    if (mods & MOD_ALT) != 0 {
        parts.push("ALT".into());
    }
    if (mods & MOD_SHIFT) != 0 {
        parts.push("SHIFT".into());
    }
    if (mods & MOD_WIN) != 0 {
        parts.push("LOGO".into());
    }
    let key_name: String = match vk {
        0x20 => "space".into(),
        0x09 => "Tab".into(),
        0x0D => "Return".into(),
        0x1B => "Escape".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page_Up".into(),
        0x22 => "Page_Down".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xBB => "equal".into(),
        0xBD => "minus".into(),
        0xBC => "comma".into(),
        0xBE => "period".into(),
        0x30..=0x39 => char::from(vk as u8).to_string(),
        0x41..=0x5A => char::from((vk as u8).to_ascii_lowercase()).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        _ => return None,
    };
    parts.push(key_name);
    Some(parts.join("+"))
}

fn bind_portal_global_shortcuts(
    conn: &zbus::blocking::Connection,
    session_path: zbus::zvariant::ObjectPath<'_>,
    bind_seq: &mut u64,
) -> bool {
    use zbus::zvariant::Value;

    let hotkeys = HOTKEY_SPECS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let specs = [
        ("take-photo", "Take photo with phone", hotkeys.photo.as_str()),
        ("scan-document", "Scan document with phone", hotkeys.scan.as_str()),
        ("command-palette", "Open Command Palette", hotkeys.palette.as_str()),
        ("shelf", "Open File Shelf", hotkeys.shelf.as_str()),
        ("record-screen", "Record the screen, or stop", hotkeys.record.as_str()),
        ("pause-recording", "Pause or resume the recording", hotkeys.record_pause.as_str()),
        ("mute-recording", "Switch the recording's microphone off or on", hotkeys.record_mute.as_str()),
        ("recording-camera", "Show the recording's camera another way", hotkeys.record_camera.as_str()),
        ("draw-recording", "Draw on the screen while recording", hotkeys.record_draw.as_str()),
    ];

    let mut shortcuts: Vec<(&str, HashMap<&str, Value<'_>>)> = Vec::new();
    let mut triggers: Vec<String> = Vec::new();
    for (_, _, spec) in specs {
        triggers.push(hotkey_to_portal_trigger(spec).unwrap_or_default());
    }
    for ((id, desc, _), trigger) in specs.iter().zip(triggers.iter()) {
        if trigger.is_empty() {
            continue;
        }
        let mut meta: HashMap<&str, Value<'_>> = HashMap::new();
        meta.insert("description", Value::from(*desc));
        meta.insert("preferred_trigger", Value::from(trigger.as_str()));
        shortcuts.push((*id, meta));
    }
    if shortcuts.is_empty() {
        return true;
    }

    *bind_seq += 1;
    let token = format!("g7link_gs_bind_{}", *bind_seq);
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));

    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.GlobalShortcuts"),
        "BindShortcuts",
        &(&session_path, shortcuts, "", options),
    )
    .is_ok()
}

fn try_run_wayland_portal_shortcuts(stop: &AtomicBool, handler: &SharedHandler) -> bool {
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    if !super::super::dbus_name_has_owner(&conn, "org.freedesktop.portal.Desktop") {
        return false;
    }
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else {
        return false;
    };
    let Ok(activated_rule) = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.GlobalShortcuts")
        .and_then(|b| b.member("Activated"))
        .and_then(|b| b.path("/org/freedesktop/portal/desktop"))
        .map(|b| b.build())
    else {
        return false;
    };
    if dbus.add_match_rule(activated_rule).is_err() {
        return false;
    }
    if let Ok(resp_rule) = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|b| b.member("Response"))
        .map(|b| b.build())
    {
        let _ = dbus.add_match_rule(resp_rule);
    }

    let pid = std::process::id();
    let req_token = format!("g7link_gs_req_{pid}");
    let session_token = format!("g7link_gs_sess_{pid}");
    let mut create_opts: HashMap<&str, Value<'_>> = HashMap::new();
    create_opts.insert("handle_token", Value::from(req_token.as_str()));
    create_opts.insert("session_handle_token", Value::from(session_token.as_str()));

    let Ok(reply) = conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.GlobalShortcuts"),
        "CreateSession",
        &(create_opts,),
    ) else {
        return false;
    };

    let predicted_session_path =
        conn.unique_name().map(|u| u.as_str().trim_start_matches(':').replace('.', "_")).and_then(|sender| {
            ObjectPath::try_from(format!("/org/freedesktop/portal/desktop/session/{sender}/{session_token}"))
                .ok()
                .map(OwnedObjectPath::from)
        });

    let mut session_path: Option<OwnedObjectPath> = reply
        .body()
        .deserialize::<OwnedObjectPath>()
        .ok()
        .filter(|p| p.as_str().contains("/session/"))
        .or(predicted_session_path);

    let mut applied_gen: u64 = 0;
    let mut bind_seq: u64 = 0;

    if let Some(ref sp) = session_path {
        let gen_now = HOTKEY_GENERATION.load(Ordering::Acquire);
        let _ = bind_portal_global_shortcuts(&conn, sp.as_ref(), &mut bind_seq);
        applied_gen = gen_now;
    }

    for msg in zbus::blocking::MessageIterator::from(&conn) {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(msg) = msg else {
            break;
        };
        let hdr = msg.header();
        let iface = hdr.interface().map(|i| i.as_str());
        let member = hdr.member().map(|m| m.as_str());

        if iface == Some("org.freedesktop.portal.Request")
            && member == Some("Response")
            && let Ok((code, results)) = msg.body().deserialize::<(u32, HashMap<String, OwnedValue>)>()
        {
            if code != 0 && session_path.is_none() {
                return false;
            }
            if let Some(val) = results.get("session_handle") {
                if let Ok(s) = <&str>::try_from(val)
                    && let Ok(op) = ObjectPath::try_from(s)
                {
                    session_path = Some(OwnedObjectPath::from(op));
                    applied_gen = 0;
                } else if let Ok(op) = <ObjectPath<'_>>::try_from(&**val) {
                    session_path = Some(OwnedObjectPath::from(op));
                    applied_gen = 0;
                }
            }
        }

        let current_gen = HOTKEY_GENERATION.load(Ordering::Acquire);
        if current_gen != applied_gen
            && let Some(ref sp) = session_path
        {
            let _ = bind_portal_global_shortcuts(&conn, sp.as_ref(), &mut bind_seq);
            applied_gen = current_gen;
        }

        if iface == Some("org.freedesktop.portal.GlobalShortcuts")
            && member == Some("Activated")
            && let Ok((_sess, shortcut_id, _ts, _opts)) =
                msg.body().deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>()
            && let Some(ev) = parse_portal_shortcut_id(&shortcut_id)
        {
            record_foreground_window();
            handler.emit(ev);
        }
    }
    true
}

pub(super) fn spawn_wayland_global_shortcuts_listener(stop: Arc<AtomicBool>, handler: Arc<SharedHandler>) {
    let _ = std::thread::Builder::new().name("tray-wayland-shortcuts".into()).spawn(move || {
        if !try_run_wayland_portal_shortcuts(&stop, &handler) && !stop.load(Ordering::Acquire) {
            run_x11_hotkey_loop(&stop, &handler);
        }
    });
}

/// Returns true when an `org.freedesktop.portal.Settings.SettingChanged`
/// signal (`namespace`, `key`) affects desktop appearance: the color scheme,
/// contrast or accent, or how much things animate (reduced motion, GNOME's
/// animations switch, KDE's animation speed).
pub fn is_portal_appearance_setting(namespace: &str, key: &str) -> bool {
    matches!(
        (namespace.trim(), key.trim()),
        ("org.freedesktop.appearance", "color-scheme" | "contrast" | "accent-color" | "reduced-motion")
            | ("org.gnome.desktop.interface", "enable-animations")
            | ("org.kde.kdeglobals.KDE", "AnimationDurationFactor")
    )
}

pub(super) fn spawn_portal_appearance_listener(stop: Arc<AtomicBool>, handler: Arc<SharedHandler>) {
    let _ = std::thread::Builder::new().name("tray-portal-monitor".into()).spawn(move || {
        let Ok(conn) = zbus::blocking::Connection::session() else { return };
        let Ok(rule) = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Settings")
            .and_then(|b| b.member("SettingChanged"))
            .map(|b| b.build())
        else {
            return;
        };
        let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return };
        if dbus.add_match_rule(rule).is_err() {
            return;
        }
        for msg in zbus::blocking::MessageIterator::from(&conn) {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok(msg) = msg else { break };
            let hdr = msg.header();
            if hdr.interface().map(|i| i.as_str()) == Some("org.freedesktop.portal.Settings")
                && hdr.member().map(|m| m.as_str()) == Some("SettingChanged")
                && let Ok((namespace, key, _val)) =
                    msg.body().deserialize::<(String, String, zbus::zvariant::OwnedValue)>()
                && is_portal_appearance_setting(&namespace, &key)
            {
                handler.emit(TrayEvent::AppearanceChanged);
            }
        }
    });
}
