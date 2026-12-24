// SPDX-License-Identifier: GPL-3.0-or-later
//! The players as `playerctl` and `gdbus` tell of them, when the session bus can't be
//! asked here.

use std::process::Command;
use std::time::Instant;

use super::{RawMprisPlayer, is_excluded_player, readable_player_app};

const PLAYERCTL_FORMAT: &str = "{{playerName}}\t{{status}}\t{{mpris:trackid}}\t{{xesam:title}}\t{{xesam:artist}}\t{{xesam:album}}\t{{mpris:length}}\t{{position}}\t{{mpris:artUrl}}";

pub(super) fn query_via_playerctl() -> Option<Vec<RawMprisPlayer>> {
    let output = Command::new("playerctl")
        .args(["--all-players", "metadata", "--format", PLAYERCTL_FORMAT])
        .output()
        .ok()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("No players found") || output.stdout.is_empty() {
            return Some(Vec::new());
        }
        return None;
    }
    let read_at = Instant::now();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let sampled = |player: RawMprisPlayer| RawMprisPlayer { sampled_at: Some(read_at), ..player };
    Some(stdout.lines().filter_map(parse_playerctl_line).map(sampled).collect())
}

/// Parses one line of `playerctl --all-players metadata --format ...` output.
pub(crate) fn parse_playerctl_line(line: &str) -> Option<RawMprisPlayer> {
    if line.trim().is_empty() {
        return None;
    }
    let fields: Vec<&str> = line.split('\t').collect();
    if fields.len() < 4 {
        return None;
    }
    let player_name = fields.first().copied().unwrap_or("").trim();
    if is_excluded_player(player_name) {
        return None;
    }
    let status = fields.get(1).copied().unwrap_or("").trim();
    let _track_id = fields.get(2).copied().unwrap_or("").trim();
    let raw_title = fields.get(3).copied().unwrap_or("").trim();
    if raw_title.is_empty() {
        return None;
    }
    let artist = fields.get(4).map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned);
    let album = fields.get(5).map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned);
    let duration_us = fields.get(6).and_then(|s| s.trim().parse::<i64>().ok()).filter(|&v| v > 0);
    let position_us = fields.get(7).and_then(|s| s.trim().parse::<i64>().ok()).filter(|&v| v >= 0);
    let art_url = fields.get(8).map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned);

    let duration = duration_us.map(|us| (us as u64) / 1000).filter(|&ms| ms > 0);
    let position = position_us.map(|us| {
        let ms = (us as u64) / 1000;
        duration.map_or(ms, |d| ms.min(d))
    });

    let mut app = readable_player_app(player_name);
    let mut title = raw_title.to_owned();
    if matches!(app.as_str(), "Firefox" | "Chrome" | "Chromium" | "Brave" | "Edge")
        && let Some((clean, site)) = title.rsplit_once(" on ")
    {
        let site = site.trim();
        let clean = clean.trim();
        if !site.is_empty() && !clean.is_empty() && site.len() <= 28 {
            app = site.to_owned();
            title = clean.to_owned();
        }
    }

    let playing = status.eq_ignore_ascii_case("Playing");
    let mut actions = vec!["play".to_owned(), "pause".to_owned(), "next".to_owned(), "previous".to_owned()];
    if duration.is_some() {
        actions.push("seek".to_owned());
    }

    Some(RawMprisPlayer {
        id: player_name.to_owned(),
        app,
        title,
        artist,
        album,
        playing,
        duration,
        position,
        actions,
        art_url,
        rate_milli: None,
        shuffle: None,
        repeat: None,
        desktop_entry: None,
        sampled_at: None,
    })
}

/// Extracts `org.mpris.MediaPlayer2.*` bus names from `gdbus ListNames` output,
/// excluding `org.mpris.MediaPlayer2.g7link` and `playerctld`.
pub(crate) fn parse_mpris_bus_names(gdbus_output: &str) -> Vec<String> {
    let mut names = Vec::new();
    for token in gdbus_output.split(|c: char| {
        c == '\'' || c == '"' || c == ',' || c == '[' || c == ']' || c == '(' || c == ')' || c.is_whitespace()
    }) {
        let trimmed = token.trim();
        if let Some(suffix) = trimmed.strip_prefix("org.mpris.MediaPlayer2.")
            && !is_excluded_player(suffix)
            && !names.iter().any(|existing| existing == trimmed)
        {
            names.push(trimmed.to_owned());
        }
    }
    names
}

fn extract_gvariant_string(text: &str, key: &str) -> Option<String> {
    let pattern = format!("'{key}':");
    let start = text.find(&pattern)? + pattern.len();
    let rest = text[start..].trim_start();
    // Look for `<'value'>` or `<['value']>`
    let open_angle = rest.find('<')?;
    let inside = rest[open_angle + 1..].trim_start();
    let inside = inside.strip_prefix('[').map_or(inside, str::trim_start);
    let quote = inside.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let after_quote = &inside[quote.len_utf8()..];
    let end_quote = after_quote.find(quote)?;
    let val = after_quote[..end_quote].trim();
    if val.is_empty() { None } else { Some(val.to_owned()) }
}

fn extract_gvariant_i64(text: &str, key: &str) -> Option<i64> {
    let pattern = format!("'{key}':");
    let start = text.find(&pattern)? + pattern.len();
    let rest = text[start..].trim_start();
    let open = rest.find('<')?;
    let close = rest[open + 1..].find('>')?;
    let inner = rest[open + 1..open + 1 + close].trim();
    let num_str = inner.split_whitespace().next_back()?;
    num_str.parse::<i64>().ok()
}

fn extract_gvariant_bool(text: &str, key: &str) -> Option<bool> {
    let pattern = format!("'{key}':");
    let start = text.find(&pattern)? + pattern.len();
    let rest = text[start..].trim_start();
    let open = rest.find('<')?;
    let close = rest[open + 1..].find('>')?;
    match rest[open + 1..open + 1 + close].trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

pub(crate) fn parse_gdbus_player_properties(bus_name: &str, gdbus_output: &str) -> Option<RawMprisPlayer> {
    let short_id = bus_name.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(bus_name);
    if is_excluded_player(short_id) {
        return None;
    }
    let title = extract_gvariant_string(gdbus_output, "xesam:title")?;
    let status = extract_gvariant_string(gdbus_output, "PlaybackStatus").unwrap_or_default();
    let artist = extract_gvariant_string(gdbus_output, "xesam:artist");
    let album = extract_gvariant_string(gdbus_output, "xesam:album");
    let art_url = extract_gvariant_string(gdbus_output, "mpris:artUrl");
    let duration_us = extract_gvariant_i64(gdbus_output, "mpris:length").filter(|&v| v > 0);
    let position_us = extract_gvariant_i64(gdbus_output, "Position").filter(|&v| v >= 0);

    let duration = duration_us.map(|us| (us as u64) / 1000).filter(|&ms| ms > 0);
    let position = position_us.map(|us| {
        let ms = (us as u64) / 1000;
        duration.map_or(ms, |d| ms.min(d))
    });

    let mut actions = Vec::new();
    if extract_gvariant_bool(gdbus_output, "CanPlay").unwrap_or(true) {
        actions.push("play".to_owned());
    }
    if extract_gvariant_bool(gdbus_output, "CanPause").unwrap_or(true) {
        actions.push("pause".to_owned());
    }
    if extract_gvariant_bool(gdbus_output, "CanGoNext").unwrap_or(true) {
        actions.push("next".to_owned());
    }
    if extract_gvariant_bool(gdbus_output, "CanGoPrevious").unwrap_or(true) {
        actions.push("previous".to_owned());
    }
    if extract_gvariant_bool(gdbus_output, "CanSeek").unwrap_or(duration.is_some()) {
        actions.push("seek".to_owned());
    }

    Some(RawMprisPlayer {
        id: short_id.to_owned(),
        app: readable_player_app(short_id),
        title,
        artist,
        album,
        playing: status.eq_ignore_ascii_case("Playing"),
        duration,
        position,
        actions,
        art_url,
        rate_milli: None,
        shuffle: None,
        repeat: None,
        desktop_entry: None,
        sampled_at: None,
    })
}

pub(super) fn list_gdbus_mpris_buses() -> Option<Vec<String>> {
    let out = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.ListNames",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_mpris_bus_names(&String::from_utf8_lossy(&out.stdout)))
}

pub(super) fn query_via_gdbus() -> Option<Vec<RawMprisPlayer>> {
    let buses = list_gdbus_mpris_buses()?;
    let mut players = Vec::new();
    for bus in buses {
        if let Ok(out) = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                &bus,
                "--object-path",
                "/org/mpris/MediaPlayer2",
                "--method",
                "org.freedesktop.DBus.Properties.GetAll",
                "org.mpris.MediaPlayer2.Player",
            ])
            .output()
            && out.status.success()
        {
            let read_at = Instant::now();
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(player) = parse_gdbus_player_properties(&bus, &text) {
                players.push(RawMprisPlayer { sampled_at: Some(read_at), ..player });
            }
        }
    }
    Some(players)
}

pub(super) fn mpris_bus_name(player: &str) -> String {
    let trimmed = player.trim();
    if trimmed.starts_with("org.mpris.MediaPlayer2.") {
        trimmed.to_owned()
    } else {
        format!("org.mpris.MediaPlayer2.{trimmed}")
    }
}

pub(super) fn gdbus_player_call(bus_name: &str, method: &str, extra_args: &[&str]) -> bool {
    let method_full = format!("org.mpris.MediaPlayer2.Player.{method}");
    let mut cmd = Command::new("gdbus");
    cmd.args([
        "call",
        "--session",
        "--dest",
        bus_name,
        "--object-path",
        "/org/mpris/MediaPlayer2",
        "--method",
        &method_full,
    ]);
    cmd.args(extra_args);
    cmd.output().is_ok_and(|o| o.status.success())
}

pub(super) fn gdbus_position_us(bus_name: &str) -> Option<i64> {
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            bus_name,
            "--object-path",
            "/org/mpris/MediaPlayer2",
            "--method",
            "org.freedesktop.DBus.Properties.Get",
            "org.mpris.MediaPlayer2.Player",
            "Position",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    parse_gdbus_position(&String::from_utf8_lossy(&output.stdout))
}

/// Reads a position from `gdbus`'s `(<int64 1500000>,)`.
pub(super) fn parse_gdbus_position(output: &str) -> Option<i64> {
    let (_, rest) = output.split_once("int64 ")?;
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap_or(rest.len());
    rest[..end].parse().ok()
}
