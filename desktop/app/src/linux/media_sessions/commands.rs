// SPDX-License-Identifier: GPL-3.0-or-later
//! A phone's commands to a player: play, seek, shuffle and the rest.

use std::process::Command;

use g7link_core::{MediaAction, MediaError};
use zbus::zvariant::ObjectPath;

use super::command_line::{gdbus_player_call, gdbus_position_us, list_gdbus_mpris_buses, mpris_bus_name};
use super::session_bus::{
    deserialize_property_value, list_zbus_mpris_buses, val_as_dict, val_as_i64, val_as_str,
};

/// MPRIS `LoopStatus` values and the protocol's `loop` ones (`media_loop`).
pub(super) const LOOP_STATUSES: [(&str, &str); 3] =
    [("None", "none"), ("Track", "track"), ("Playlist", "playlist")];

/// The protocol's `loop` for an MPRIS `LoopStatus`.
pub(super) fn loop_from_mpris(status: &str) -> Option<&'static str> {
    LOOP_STATUSES.iter().find(|(mpris, _)| *mpris == status).map(|&(_, wire)| wire)
}

/// The MPRIS `LoopStatus` for a `loop` command's value.
pub(super) fn loop_to_mpris(value: &str) -> Option<&'static str> {
    LOOP_STATUSES.iter().find(|(_, wire)| *wire == value).map(|&(mpris, _)| mpris)
}

/// Computes the relative MPRIS2 `Seek(Offset: x)` delta in microseconds from a
/// target position (`target_us`) and current position (`current_us`).
pub(crate) fn compute_seek_offset_us(target_us: i64, current_us: i64) -> i64 {
    target_us.saturating_sub(current_us)
}

fn resolve_zbus_target_bus(conn: &zbus::blocking::Connection, player: &str) -> Option<String> {
    let trimmed = player.trim();
    let buses = list_zbus_mpris_buses(conn).unwrap_or_default();
    if trimmed.is_empty() {
        return buses.into_iter().next();
    }
    let exact = mpris_bus_name(trimmed);
    if buses.iter().any(|b| b == &exact) {
        return Some(exact);
    }
    let prefix = format!("{exact}.");
    if let Some(found) = buses.into_iter().find(|b| b.starts_with(&prefix)) {
        return Some(found);
    }
    Some(exact)
}

/// A property a `shuffle` or `loop` command sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Shuffle(bool),
    /// An MPRIS `LoopStatus`.
    Loop(&'static str),
}

impl Setting {
    /// What `action` sets with `value`; `None` for actions that aren't settings.
    pub(super) fn of(action: MediaAction, value: Option<&str>) -> Result<Option<Setting>, MediaError> {
        let unknown = || MediaError::Failed(format!("{} needs a value it takes", action.as_str()));
        match action {
            MediaAction::Shuffle => match value {
                Some("on") => Ok(Some(Setting::Shuffle(true))),
                Some("off") => Ok(Some(Setting::Shuffle(false))),
                _ => Err(unknown()),
            },
            MediaAction::Loop => {
                value.and_then(loop_to_mpris).map(|s| Some(Setting::Loop(s))).ok_or_else(unknown)
            }
            MediaAction::Play
            | MediaAction::Pause
            | MediaAction::Next
            | MediaAction::Previous
            | MediaAction::Seek => Ok(None),
        }
    }

    fn property(self) -> (&'static str, zbus::zvariant::Value<'static>) {
        match self {
            Setting::Shuffle(on) => ("Shuffle", zbus::zvariant::Value::from(on)),
            Setting::Loop(status) => ("LoopStatus", zbus::zvariant::Value::from(status)),
        }
    }
}

fn zbus_set(conn: &zbus::blocking::Connection, bus_name: &str, setting: Setting) -> bool {
    let (name, value) = setting.property();
    conn.call_method(
        Some(bus_name),
        "/org/mpris/MediaPlayer2",
        Some("org.freedesktop.DBus.Properties"),
        "Set",
        &("org.mpris.MediaPlayer2.Player", name, value),
    )
    .is_ok()
}

fn zbus_player_command(
    conn: &zbus::blocking::Connection,
    bus_name: &str,
    action: MediaAction,
    position: Option<u64>,
) -> bool {
    match action {
        // Settings, never sent here.
        MediaAction::Shuffle | MediaAction::Loop => false,
        MediaAction::Play => conn
            .call_method(
                Some(bus_name),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2.Player"),
                "Play",
                &(),
            )
            .is_ok(),
        MediaAction::Pause => conn
            .call_method(
                Some(bus_name),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2.Player"),
                "Pause",
                &(),
            )
            .is_ok(),
        MediaAction::Next => conn
            .call_method(
                Some(bus_name),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2.Player"),
                "Next",
                &(),
            )
            .is_ok(),
        MediaAction::Previous => conn
            .call_method(
                Some(bus_name),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2.Player"),
                "Previous",
                &(),
            )
            .is_ok(),
        MediaAction::Seek => {
            let pos_us = i64::try_from(position.unwrap_or(0)).unwrap_or(0).saturating_mul(1000);
            if let Ok(meta_msg) = conn.call_method(
                Some(bus_name),
                "/org/mpris/MediaPlayer2",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.mpris.MediaPlayer2.Player", "Metadata"),
            ) && let Some(meta_val) = deserialize_property_value(&meta_msg)
                && let Some(meta_dict) = val_as_dict(&meta_val)
                && let Some(track_id_str) = meta_dict.get("mpris:trackid").and_then(val_as_str)
                && let Ok(track_id) = ObjectPath::try_from(track_id_str.as_str())
                && conn
                    .call_method(
                        Some(bus_name),
                        "/org/mpris/MediaPlayer2",
                        Some("org.mpris.MediaPlayer2.Player"),
                        "SetPosition",
                        &(track_id, pos_us),
                    )
                    .is_ok()
            {
                return true;
            }

            let cur_us = conn
                .call_method(
                    Some(bus_name),
                    "/org/mpris/MediaPlayer2",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.mpris.MediaPlayer2.Player", "Position"),
                )
                .ok()
                .and_then(|msg| deserialize_property_value(&msg))
                .and_then(|v| val_as_i64(&v))
                .unwrap_or(0);
            let offset_us = compute_seek_offset_us(pos_us, cur_us);
            conn.call_method(
                Some(bus_name),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2.Player"),
                "Seek",
                &(offset_us,),
            )
            .is_ok()
        }
    }
}

pub fn command(player: &str, action: MediaAction, position: Option<u64>) -> Result<(), MediaError> {
    command_value(player, action, position, None)
}

/// Runs `action` on one of this PC's players: `position` is a seek's,
/// `value` a `shuffle`'s (`on`, `off`) or a `loop`'s (`none`, `track`,
/// `playlist`). Shuffle and loop are set over D-Bus only.
pub fn command_value(
    player: &str,
    action: MediaAction,
    position: Option<u64>,
    value: Option<&str>,
) -> Result<(), MediaError> {
    let trimmed = player.trim();
    if trimmed.starts_with('-') || trimmed.chars().any(char::is_control) {
        return Err(MediaError::Failed("invalid player identifier".into()));
    }
    if let Some(setting) = Setting::of(action, value)? {
        return super::super::non_tokio(|| {
            let conn = zbus::blocking::Connection::session().map_err(|_| MediaError::Unsupported)?;
            let bus = resolve_zbus_target_bus(&conn, trimmed).ok_or(MediaError::NotFound)?;
            if zbus_set(&conn, &bus, setting) { Ok(()) } else { Err(MediaError::Unsupported) }
        });
    }

    if super::super::non_tokio(|| {
        let Ok(conn) = zbus::blocking::Connection::session() else {
            return false;
        };
        let Some(target_bus) = resolve_zbus_target_bus(&conn, trimmed) else {
            return false;
        };
        zbus_player_command(&conn, &target_bus, action, position)
    }) {
        return Ok(());
    }

    let mut cmd = Command::new("playerctl");
    if !trimmed.is_empty() {
        cmd.args(["--player", trimmed]);
    }
    match action {
        MediaAction::Play => {
            cmd.arg("play");
        }
        MediaAction::Pause => {
            cmd.arg("pause");
        }
        MediaAction::Next => {
            cmd.arg("next");
        }
        MediaAction::Previous => {
            cmd.arg("previous");
        }
        MediaAction::Seek => {
            let secs = (position.unwrap_or(0) as f64) / 1000.0;
            cmd.args(["position", &format!("{secs:.2}")]);
        }
        MediaAction::Shuffle | MediaAction::Loop => return Err(MediaError::Unsupported),
    }
    if cmd.status().is_ok_and(|s| s.success()) {
        return Ok(());
    }

    // Fallback to direct `gdbus` MPRIS2 call when D-Bus session or `playerctl` fails.
    let target_bus = if trimmed.is_empty() {
        list_gdbus_mpris_buses().and_then(|mut b| b.drain(..).next()).ok_or(MediaError::NotFound)?
    } else {
        mpris_bus_name(trimmed)
    };

    let ok = match action {
        MediaAction::Play => gdbus_player_call(&target_bus, "Play", &[]),
        MediaAction::Pause => gdbus_player_call(&target_bus, "Pause", &[]),
        MediaAction::Next => gdbus_player_call(&target_bus, "Next", &[]),
        MediaAction::Previous => gdbus_player_call(&target_bus, "Previous", &[]),
        MediaAction::Seek => {
            let target_us = i64::try_from(position.unwrap_or(0)).unwrap_or(0).saturating_mul(1000);
            // `Seek` is relative: without the current position it would jump to
            // the wrong place, so it doesn't jump at all.
            gdbus_position_us(&target_bus).is_some_and(|current_us| {
                let offset_str = compute_seek_offset_us(target_us, current_us).to_string();
                gdbus_player_call(&target_bus, "Seek", &[&offset_str])
            })
        }
        MediaAction::Shuffle | MediaAction::Loop => return Err(MediaError::Unsupported),
    };
    if ok {
        Ok(())
    } else {
        Err(MediaError::Failed(format!("MPRIS command {action:?} failed for {target_bus}")))
    }
}
