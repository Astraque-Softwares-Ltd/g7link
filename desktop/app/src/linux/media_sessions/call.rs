// SPDX-License-Identifier: GPL-3.0-or-later
//! Pausing what plays while a call is on, and resuming it after.

use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::command_line::{gdbus_player_call, mpris_bus_name, query_via_gdbus};
use super::is_excluded_player;
use super::session_bus::{deserialize_property_value, list_zbus_mpris_buses, val_as_str};

pub(super) const CALL_PAUSE_TTL: Duration = Duration::from_secs(60 * 30);
pub(super) static PAUSED_FOR_CALL: Mutex<Option<PausedForCall>> = Mutex::new(None);
static CALL_MEDIA: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub(super) struct PausedForCall {
    pub(super) players: Vec<String>,
    pub(super) paused_at: Instant,
}

impl PausedForCall {
    pub(super) fn take_valid(&mut self, now: Instant) -> Vec<String> {
        let taken = std::mem::take(&mut self.players);
        if now.saturating_duration_since(self.paused_at) <= CALL_PAUSE_TTL { taken } else { Vec::new() }
    }

    pub(super) fn observe_playing(&mut self, id: &str, now: Instant) {
        if now.saturating_duration_since(self.paused_at) >= Duration::from_millis(600) {
            self.players.retain(|p| p != id);
        }
    }
}

pub fn pause_for_call() {
    let _ = std::thread::Builder::new().name("call-media-pause".into()).spawn(pause_for_call_blocking);
}

fn pause_for_call_blocking() {
    let _serial = CALL_MEDIA.lock().unwrap_or_else(|e| e.into_inner());
    let mut paused = Vec::new();

    if let Ok(conn) = zbus::blocking::Connection::session()
        && let Some(buses) = list_zbus_mpris_buses(&conn)
    {
        for bus in buses {
            let is_playing = conn
                .call_method(
                    Some(bus.as_str()),
                    "/org/mpris/MediaPlayer2",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.mpris.MediaPlayer2.Player", "PlaybackStatus"),
                )
                .ok()
                .and_then(|msg| deserialize_property_value(&msg))
                .and_then(|v| val_as_str(&v))
                .is_some_and(|s| s.eq_ignore_ascii_case("Playing"));
            if is_playing
                && conn
                    .call_method(
                        Some(bus.as_str()),
                        "/org/mpris/MediaPlayer2",
                        Some("org.mpris.MediaPlayer2.Player"),
                        "Pause",
                        &(),
                    )
                    .is_ok()
            {
                let short_id = bus.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(&bus).to_owned();
                paused.push(short_id);
            }
        }
    } else if let Ok(out) = Command::new("playerctl")
        .args(["--all-players", "status", "--format", "{{playerName}}\t{{status}}"])
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            if let Some((name, status)) = line.split_once('\t') {
                let name = name.trim();
                if !is_excluded_player(name) && status.trim().eq_ignore_ascii_case("Playing") {
                    let _ = Command::new("playerctl").args(["--player", name, "pause"]).status();
                    paused.push(name.to_owned());
                }
            }
        }
    } else if let Some(players) = query_via_gdbus() {
        for p in players {
            if p.playing {
                let bus = mpris_bus_name(&p.id);
                if gdbus_player_call(&bus, "Pause", &[]) {
                    paused.push(p.id);
                }
            }
        }
    }

    if !paused.is_empty()
        && let Ok(mut guard) = PAUSED_FOR_CALL.lock()
    {
        *guard = Some(PausedForCall { players: paused, paused_at: Instant::now() });
    }
}

pub fn resume_after_call() {
    let _ = std::thread::Builder::new().name("call-media-resume".into()).spawn(resume_after_call_blocking);
}

fn resume_after_call_blocking() {
    let _serial = CALL_MEDIA.lock().unwrap_or_else(|e| e.into_inner());
    let players = PAUSED_FOR_CALL
        .lock()
        .ok()
        .and_then(|mut g| g.as_mut().map(|p| p.take_valid(Instant::now())))
        .unwrap_or_default();
    if players.is_empty() {
        return;
    }
    let conn = zbus::blocking::Connection::session().ok();
    for player in players {
        let bus = mpris_bus_name(&player);
        let resumed_via_zbus = conn.as_ref().is_some_and(|c| {
            c.call_method(
                Some(bus.as_str()),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2.Player"),
                "Play",
                &(),
            )
            .is_ok()
        });
        if !resumed_via_zbus {
            let ok = Command::new("playerctl")
                .args(["--player", &player, "play"])
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                let _ = gdbus_player_call(&bus, "Play", &[]);
            }
        }
    }
}
