// SPDX-License-Identifier: GPL-3.0-or-later
//! What plays on this PC, for paired phones (`docs/protocol/media.md`): active
//! MPRIS2 media sessions on Linux via native in-process `zbus` D-Bus queries
//! and signal subscriptions (`PropertiesChanged`, `Seeked`, `NameOwnerChanged`),
//! artwork resolution/caching, and remote transport commands.
//!
//! Artwork comes from `file://` URLs and, bounded, from `https://` ones. Each
//! player gets a small picture sent inline and, when the cover is bigger, a
//! large one (`art_full`) a phone fetches on its own stream; the player's app
//! icon is fetched the same way.
//!
//! G7 Link's own MPRIS session (`org.mpris.MediaPlayer2.g7link`) is
//! excluded so a phone never gets its own music echoed back.

use std::sync::{Mutex, MutexGuard, OnceLock, mpsc};
use std::time::{Duration, Instant};

use g7link_core::MediaPlayer;

mod artwork;
mod call;
mod command_line;
mod commands;
mod icons;
mod session_bus;
#[cfg(test)]
mod tests;

pub use artwork::full_art;
use artwork::{ArtCache, FULL_ART, fetch_https_art};
use call::PAUSED_FOR_CALL;
pub use call::{pause_for_call, resume_after_call};
use command_line::{query_via_gdbus, query_via_playerctl};
pub use commands::{command, command_value};
pub use icons::app_icon;
use icons::{ICONS, IconCache};
use session_bus::{SIGNAL_COALESCE_WINDOW, query_via_zbus, spawn_dbus_signal_watchers};

const ACTIVE_REFRESH_INTERVAL: Duration = Duration::from_secs(3);
const IDLE_REFRESH_INTERVAL: Duration = Duration::from_secs(10);

type OnChange = Box<dyn Fn(Vec<LocalPlayer>) + Send + Sync>;

static STARTED: OnceLock<()> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the MPRIS session for `id` corresponds to a video player or browser.
pub fn says_video(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    for needle in [
        "vlc",
        "mpv",
        "totem",
        "celluloid",
        "haruna",
        "dragon",
        "smplayer",
        "kodi",
        "chrome",
        "chromium",
        "firefox",
        "brave",
        "vivaldi",
        "opera",
        "msedge",
        "zen",
    ] {
        if lower.contains(needle) {
            return true;
        }
    }
    false
}

/// Raw MPRIS player record before artwork bytes are loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawMprisPlayer {
    pub id: String,
    pub app: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub playing: bool,
    pub duration: Option<u64>,
    pub position: Option<u64>,
    pub actions: Vec<String>,
    pub art_url: Option<String>,
    /// Playback rate in thousandths, when it isn't 1 (MPRIS `Rate`).
    pub rate_milli: Option<u32>,
    pub shuffle: Option<bool>,
    /// The protocol's `loop`, from MPRIS `LoopStatus`.
    pub repeat: Option<&'static str>,
    /// The player's desktop entry id (MPRIS `DesktopEntry`).
    pub desktop_entry: Option<String>,
    /// When `position` was read.
    pub sampled_at: Option<Instant>,
}

/// One of this PC's players, as it goes to the phones. Its `art_full` is
/// served by [`full_art`] and its `icon` by [`app_icon`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPlayer {
    pub player: MediaPlayer,
    /// When `player.position` was read; the state's `age` counts from it.
    pub sampled_at: Option<Instant>,
}

/// A rate as the protocol carries it: thousandths from 250 to 4000, and
/// `None` for 1, for none at all (0) and for anything a receiver would drop.
fn protocol_rate(rate: f64) -> Option<u32> {
    if !rate.is_finite() {
        return None;
    }
    let milli = (rate * 1000.0).round();
    if !(250.0..=4000.0).contains(&milli) || milli == 1000.0 {
        return None;
    }
    Some(milli as u32)
}

/// Watches this PC's active MPRIS2 media sessions on a background thread;
/// `on_change` is invoked whenever the player list or playback state meaningfully changes.
pub fn start<F>(on_change: F)
where
    F: Fn(Vec<LocalPlayer>) + Send + Sync + 'static,
{
    if STARTED.set(()).is_err() {
        return;
    }
    let on_change: OnChange = Box::new(on_change);
    let spawned = std::thread::Builder::new().name("media-sessions".into()).spawn(move || run(&on_change));
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "can't spawn Linux media-sessions watcher");
    }
}

fn run(on_change: &OnChange) {
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    spawn_dbus_signal_watchers(wake_tx);

    let mut art_cache = ArtCache::new(&FULL_ART, fetch_https_art);
    let mut icons = IconCache::new(&ICONS, super::app_entry::icon_for_desktop_entry);
    let mut last: Option<(Vec<LocalPlayer>, Instant)> = None;
    loop {
        let players = snapshot(&mut art_cache, &mut icons);
        let any_playing = players.iter().any(|p| p.player.playing);
        let should_emit = match &last {
            None => true,
            Some((prev, prev_at)) => players_meaningfully_changed(prev, &players, prev_at.elapsed()),
        };
        if should_emit {
            on_change(players.clone());
            last = Some((players, Instant::now()));
        }
        let wait_timeout = if any_playing { ACTIVE_REFRESH_INTERVAL } else { IDLE_REFRESH_INTERVAL };
        if wake_rx.recv_timeout(wait_timeout).is_ok() {
            while wake_rx.recv_timeout(SIGNAL_COALESCE_WINDOW).is_ok() {}
        }
    }
}

/// Compares two snapshots of players while ignoring normal playback progress
/// (at the player's rate) so periodic polling does not trigger spurious
/// UI/network updates. `elapsed` is the time between them, for players
/// whose positions weren't timed.
pub(crate) fn players_meaningfully_changed(
    old: &[LocalPlayer],
    new: &[LocalPlayer],
    elapsed: Duration,
) -> bool {
    if old.len() != new.len() {
        return true;
    }
    for (old, new) in old.iter().zip(new.iter()) {
        let (a, b) = (&old.player, &new.player);
        if a.id != b.id
            || a.app != b.app
            || a.title != b.title
            || a.artist != b.artist
            || a.album != b.album
            || a.playing != b.playing
            || a.duration != b.duration
            || a.actions != b.actions
            || a.art_key != b.art_key
            || a.art.is_some() != b.art.is_some()
            || a.rate_milli != b.rate_milli
            || a.shuffle != b.shuffle
            || a.repeat != b.repeat
            || a.art_full != b.art_full
            || a.icon != b.icon
        {
            return true;
        }
        match (a.position, b.position) {
            (None, None) => {}
            (Some(_), None) | (None, Some(_)) => return true,
            (Some(old_pos), Some(new_pos)) => {
                let between = match (old.sampled_at, new.sampled_at) {
                    (Some(then), Some(now)) => now.saturating_duration_since(then),
                    _ => elapsed,
                };
                let expected = if a.playing {
                    let rate = u128::from(a.rate_milli.unwrap_or(1000));
                    let moved = u64::try_from(between.as_millis() * rate / 1000).unwrap_or(u64::MAX);
                    old_pos.saturating_add(moved).min(a.duration.unwrap_or(u64::MAX))
                } else {
                    old_pos
                };
                if new_pos.abs_diff(expected) > 1500 {
                    return true;
                }
            }
        }
    }
    false
}

fn snapshot(art_cache: &mut ArtCache, icons: &mut IconCache) -> Vec<LocalPlayer> {
    let raw_players = query_raw_players();
    let now = Instant::now();
    let mut players = Vec::with_capacity(raw_players.len());
    for raw in raw_players {
        if raw.playing
            && let Ok(mut guard) = PAUSED_FOR_CALL.lock()
            && let Some(state) = guard.as_mut()
        {
            state.observe_playing(&raw.id, now);
        }
        let art = art_cache.resolve(raw.art_url.as_deref(), Instant::now());
        let icon = raw.desktop_entry.as_deref().and_then(|entry| icons.key_for(entry));
        let (art_key, art_bytes) = art.small.unzip();
        players.push(LocalPlayer {
            player: MediaPlayer {
                app: raw.app,
                id: raw.id,
                title: Some(raw.title),
                artist: raw.artist,
                album: raw.album,
                playing: raw.playing,
                duration: raw.duration,
                position: raw.position,
                actions: raw.actions,
                art_key,
                art: art_bytes,
                rate_milli: raw.rate_milli,
                age: None,
                art_full: art.full,
                icon,
                shuffle: raw.shuffle,
                repeat: raw.repeat.map(str::to_owned),
            },
            sampled_at: raw.sampled_at,
        });
    }
    art_cache.end_state();
    players.sort_by_key(|p| !p.player.playing);
    players
}

fn query_raw_players() -> Vec<RawMprisPlayer> {
    if let Some(players) = query_via_zbus() {
        return players;
    }
    if let Some(players) = query_via_playerctl() {
        return players;
    }
    query_via_gdbus().unwrap_or_default()
}

fn is_excluded_player(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower == "g7link"
        || lower == "g7 link"
        || lower == "playerctld"
        || lower.starts_with("g7link.")
        || lower.ends_with(".g7link")
        || lower.ends_with(".playerctld")
}

fn readable_player_app(id: &str) -> String {
    let stripped = id.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(id);
    let base = stripped.split('.').next().unwrap_or(stripped).trim();
    match base.to_ascii_lowercase().as_str() {
        "" => "Media".to_owned(),
        "spotify" | "spotifymusic" => "Spotify".to_owned(),
        "vlc" => "VLC".to_owned(),
        "firefox" => "Firefox".to_owned(),
        "chromium" => "Chromium".to_owned(),
        "chrome" | "google-chrome" => "Chrome".to_owned(),
        "brave" => "Brave".to_owned(),
        "msedge" | "edge" => "Edge".to_owned(),
        "mpv" => "mpv".to_owned(),
        "rhythmbox" => "Rhythmbox".to_owned(),
        "amberol" => "Amberol".to_owned(),
        "elisa" => "Elisa".to_owned(),
        "audacious" => "Audacious".to_owned(),
        "clementine" => "Clementine".to_owned(),
        "strawberry" => "Strawberry".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Media".to_owned(),
            }
        }
    }
}
