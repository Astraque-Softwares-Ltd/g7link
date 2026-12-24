// SPDX-License-Identifier: GPL-3.0-or-later
//! The players on the session bus: found by name, their properties read, and watched for
//! changes.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use zbus::zvariant::{ObjectPath, OwnedValue};

use super::commands::loop_from_mpris;
use super::{RawMprisPlayer, is_excluded_player, protocol_rate, readable_player_app, says_video};

pub(super) const SIGNAL_COALESCE_WINDOW: Duration = Duration::from_millis(60);

pub(super) fn spawn_dbus_signal_watchers(wake_tx: mpsc::Sender<()>) {
    let tx_props = wake_tx.clone();
    let _ = std::thread::Builder::new().name("mpris-props-watch".into()).spawn(move || {
        loop {
            let Ok(conn) = zbus::blocking::Connection::session() else {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            };
            let Ok(rule) = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .path("/org/mpris/MediaPlayer2")
                .map(|b| b.build())
            else {
                return;
            };
            let Ok(iter) = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None) else {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            };
            for msg in iter {
                let Ok(msg) = msg else { break };
                let hdr = msg.header();
                let member = hdr.member().map(|m| m.as_str()).unwrap_or("");
                if matches!(member, "PropertiesChanged" | "Seeked") && tx_props.send(()).is_err() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });

    let _ = std::thread::Builder::new().name("mpris-owner-watch".into()).spawn(move || {
        loop {
            let Ok(conn) = zbus::blocking::Connection::session() else {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            };
            // If the bus refuses the rule for players' names, every name comes and is sorted out below.
            let Some(iter) = [true, false].into_iter().find_map(|players_only| {
                let rule = owner_rule(players_only).ok()?;
                zbus::blocking::MessageIterator::for_match_rule(rule, &conn, None).ok()
            }) else {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            };
            for msg in iter {
                let Ok(msg) = msg else { break };
                if let Ok((name, _old_owner, _new_owner)) =
                    msg.body().deserialize::<(String, String, String)>()
                    && let Some(suffix) = name.strip_prefix("org.mpris.MediaPlayer2.")
                    && !is_excluded_player(suffix)
                    && wake_tx.send(()).is_err()
                {
                    return;
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// Names that come and go on the session bus: players' only, or everyone's.
pub(super) fn owner_rule(players_only: bool) -> zbus::Result<zbus::MatchRule<'static>> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?;
    let rule = if players_only { rule.arg0ns("org.mpris.MediaPlayer2")? } else { rule };
    Ok(rule.build())
}

fn deserialize_string_list(msg: &zbus::message::Message) -> Option<Vec<String>> {
    let body = msg.body();
    body.deserialize::<Vec<String>>().ok().or_else(|| body.deserialize::<(Vec<String>,)>().ok().map(|(v,)| v))
}

fn deserialize_properties_map(msg: &zbus::message::Message) -> Option<HashMap<String, OwnedValue>> {
    let body = msg.body();
    body.deserialize::<HashMap<String, OwnedValue>>()
        .ok()
        .or_else(|| body.deserialize::<(HashMap<String, OwnedValue>,)>().ok().map(|(m,)| m))
}

pub(super) fn deserialize_property_value(msg: &zbus::message::Message) -> Option<OwnedValue> {
    let body = msg.body();
    body.deserialize::<OwnedValue>().ok().or_else(|| body.deserialize::<(OwnedValue,)>().ok().map(|(v,)| v))
}

pub(super) fn val_as_str(v: &OwnedValue) -> Option<String> {
    if let Ok(s) = <&str>::try_from(v) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if let Ok(op) = <ObjectPath<'_>>::try_from(&**v) {
        let s = op.as_str().trim();
        if !s.is_empty() {
            return Some(s.to_owned());
        }
    }
    None
}

fn val_as_artist(v: &OwnedValue) -> Option<String> {
    if let Some(s) = val_as_str(v) {
        return Some(s);
    }
    if let Ok(cloned) = v.try_clone()
        && let Ok(list) = Vec::<String>::try_from(cloned)
    {
        let joined: Vec<&str> =
            list.iter().map(String::as_str).map(str::trim).filter(|s| !s.is_empty()).collect();
        if !joined.is_empty() {
            return Some(joined.join(", "));
        }
    }
    None
}

pub(super) fn val_as_i64(v: &OwnedValue) -> Option<i64> {
    i64::try_from(v)
        .ok()
        .or_else(|| u64::try_from(v).ok().and_then(|u| i64::try_from(u).ok()))
        .or_else(|| i32::try_from(v).ok().map(i64::from))
        .or_else(|| u32::try_from(v).ok().map(i64::from))
        .or_else(|| f64::try_from(v).ok().filter(|f| f.is_finite()).map(|f| f as i64))
}

fn val_as_bool(v: &OwnedValue) -> Option<bool> {
    bool::try_from(v).ok()
}

fn val_as_f64(v: &OwnedValue) -> Option<f64> {
    f64::try_from(v).ok().filter(|f| f.is_finite())
}

pub(super) fn val_as_dict(v: &OwnedValue) -> Option<HashMap<String, OwnedValue>> {
    let cloned = v.try_clone().ok()?;
    HashMap::<String, OwnedValue>::try_from(cloned).ok()
}

pub(crate) fn parse_zbus_player_properties(
    bus_name: &str,
    root_props: Option<&HashMap<String, OwnedValue>>,
    player_props: &HashMap<String, OwnedValue>,
) -> Option<RawMprisPlayer> {
    let short_id = bus_name.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(bus_name);
    if is_excluded_player(short_id) {
        return None;
    }

    let metadata = player_props.get("Metadata").and_then(val_as_dict)?;
    let raw_title = metadata.get("xesam:title").and_then(val_as_str)?;
    let status = player_props.get("PlaybackStatus").and_then(val_as_str).unwrap_or_default();
    let artist = metadata.get("xesam:artist").and_then(val_as_artist);
    let album = metadata.get("xesam:album").and_then(val_as_str);
    let art_url = metadata.get("mpris:artUrl").and_then(val_as_str);
    let duration_us = metadata.get("mpris:length").and_then(val_as_i64).filter(|&v| v > 0);
    let position_us = player_props.get("Position").and_then(val_as_i64).filter(|&v| v >= 0);

    let duration = duration_us.map(|us| (us as u64) / 1000).filter(|&ms| ms > 0);
    let position = position_us.map(|us| {
        let ms = (us as u64) / 1000;
        duration.map_or(ms, |d| ms.min(d))
    });

    let desktop_entry = root_props.and_then(|r| r.get("DesktopEntry")).and_then(val_as_str);
    let identity = root_props.and_then(|r| r.get("Identity")).and_then(val_as_str).or(desktop_entry.clone());
    let mut app = identity.unwrap_or_else(|| readable_player_app(short_id));
    let mut title = raw_title;
    if (says_video(short_id) || says_video(&app))
        && let Some((clean, site)) = title.rsplit_once(" on ")
    {
        let site = site.trim();
        let clean = clean.trim();
        if !site.is_empty() && !clean.is_empty() && site.len() <= 28 {
            app = site.to_owned();
            title = clean.to_owned();
        }
    }

    let mut actions = Vec::new();
    if player_props.get("CanPlay").and_then(val_as_bool).unwrap_or(true) {
        actions.push("play".to_owned());
    }
    if player_props.get("CanPause").and_then(val_as_bool).unwrap_or(true) {
        actions.push("pause".to_owned());
    }
    if player_props.get("CanGoNext").and_then(val_as_bool).unwrap_or(true) {
        actions.push("next".to_owned());
    }
    if player_props.get("CanGoPrevious").and_then(val_as_bool).unwrap_or(true) {
        actions.push("previous".to_owned());
    }
    if player_props.get("CanSeek").and_then(val_as_bool).unwrap_or(duration.is_some()) {
        actions.push("seek".to_owned());
    }
    let rate_milli = player_props.get("Rate").and_then(val_as_f64).and_then(protocol_rate);
    let shuffle = player_props.get("Shuffle").and_then(val_as_bool);
    let repeat = player_props.get("LoopStatus").and_then(val_as_str).as_deref().and_then(loop_from_mpris);
    // Read-only without `CanControl`.
    let can_control = player_props.get("CanControl").and_then(val_as_bool) != Some(false);
    if can_control && shuffle.is_some() {
        actions.push("shuffle".to_owned());
    }
    if can_control && repeat.is_some() {
        actions.push("loop".to_owned());
    }

    Some(RawMprisPlayer {
        id: short_id.to_owned(),
        app,
        title,
        artist,
        album,
        playing: status.eq_ignore_ascii_case("Playing"),
        duration,
        position,
        actions,
        art_url,
        rate_milli,
        shuffle,
        repeat,
        desktop_entry,
        sampled_at: None,
    })
}

pub(super) fn list_zbus_mpris_buses(conn: &zbus::blocking::Connection) -> Option<Vec<String>> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )
        .ok()?;
    let all_names = deserialize_string_list(&reply)?;
    let mut buses = Vec::new();
    for name in all_names {
        let trimmed = name.trim();
        if let Some(suffix) = trimmed.strip_prefix("org.mpris.MediaPlayer2.")
            && !is_excluded_player(suffix)
            && !buses.iter().any(|existing| existing == trimmed)
        {
            buses.push(trimmed.to_owned());
        }
    }
    Some(buses)
}

pub(super) fn query_via_zbus() -> Option<Vec<RawMprisPlayer>> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let buses = list_zbus_mpris_buses(&conn)?;
    let mut players = Vec::new();
    for bus in buses {
        let root_props = conn
            .call_method(
                Some(bus.as_str()),
                "/org/mpris/MediaPlayer2",
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &("org.mpris.MediaPlayer2",),
            )
            .ok()
            .and_then(|msg| deserialize_properties_map(&msg));
        let Ok(player_msg) = conn.call_method(
            Some(bus.as_str()),
            "/org/mpris/MediaPlayer2",
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &("org.mpris.MediaPlayer2.Player",),
        ) else {
            continue;
        };
        let read_at = Instant::now();
        let Some(player_props) = deserialize_properties_map(&player_msg) else {
            continue;
        };
        if let Some(mut player) = parse_zbus_player_properties(&bus, root_props.as_ref(), &player_props) {
            player.sampled_at = Some(read_at);
            players.push(player);
        }
    }
    Some(players)
}
