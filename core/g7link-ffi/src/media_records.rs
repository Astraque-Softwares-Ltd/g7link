// SPDX-License-Identifier: MPL-2.0
//! Records of media players.

use g7link_core as core;

use crate::notification_records::Notification;

/// Something playing (or paused) on a device (docs/protocol/media.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaPlayer {
    /// Stable while the player exists (Android: the app's package name).
    pub id: String,
    /// User-visible app name.
    pub app: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub playing: bool,
    /// Milliseconds.
    pub duration: Option<u64>,
    /// Milliseconds, now; it moves on in real time while `playing`.
    pub position: Option<u64>,
    pub actions: Vec<MediaAction>,
    /// Identifies the artwork: the same key, the same picture.
    pub art_key: Option<String>,
    /// JPEG or PNG. Pass it every time; the core sends it once per device
    /// and connection. Arrives the same way: keep it by `art_key`.
    pub art: Option<Vec<u8>>,
    /// Playback rate in thousandths (250 to 4000); null means 1000. The
    /// fields from here on are last, with defaults, so positional callers
    /// keep working (0.1.14 contract §A6.3).
    #[uniffi(default = None)]
    pub rate_milli: Option<u32>,
    /// Milliseconds between sampling `position` and sending this state: the
    /// position now is `position + (age_ms + time since it arrived) × rate`
    /// while `playing`, capped at `duration`.
    #[uniffi(default = None)]
    pub age_ms: Option<u64>,
    /// Key of a larger picture, fetched with `media_art`.
    #[uniffi(default = None)]
    pub art_full: Option<String>,
    /// Key of the app's icon, fetched with `media_icon`.
    #[uniffi(default = None)]
    pub icon: Option<String>,
    #[uniffi(default = None)]
    pub shuffle: Option<bool>,
    #[uniffi(default = None)]
    pub repeat: Option<MediaRepeat>,
}

/// A player's repeat mode (the wire's `loop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MediaRepeat {
    None,
    Track,
    Playlist,
}

impl MediaRepeat {
    pub(crate) fn wire(self) -> &'static str {
        use core::media_loop;
        match self {
            MediaRepeat::None => media_loop::NONE,
            MediaRepeat::Track => media_loop::TRACK,
            MediaRepeat::Playlist => media_loop::PLAYLIST,
        }
    }

    pub(crate) fn from_wire(repeat: &str) -> Option<Self> {
        use core::media_loop;
        match repeat {
            media_loop::NONE => Some(MediaRepeat::None),
            media_loop::TRACK => Some(MediaRepeat::Track),
            media_loop::PLAYLIST => Some(MediaRepeat::Playlist),
            _ => None,
        }
    }
}

/// Never prints what's playing (protocol v1 §11).
impl std::fmt::Debug for MediaPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaPlayer").field("id", &self.id).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MediaAction {
    Play,
    Pause,
    Next,
    Previous,
    Seek,
    /// With `media_command_value`: `on` or `off`.
    Shuffle,
    /// With `media_command_value`: `none`, `track` or `playlist` (the wire's `loop`).
    Repeat,
}

impl From<MediaAction> for core::MediaAction {
    fn from(a: MediaAction) -> Self {
        match a {
            MediaAction::Play => core::MediaAction::Play,
            MediaAction::Pause => core::MediaAction::Pause,
            MediaAction::Next => core::MediaAction::Next,
            MediaAction::Previous => core::MediaAction::Previous,
            MediaAction::Seek => core::MediaAction::Seek,
            MediaAction::Shuffle => core::MediaAction::Shuffle,
            MediaAction::Repeat => core::MediaAction::Loop,
        }
    }
}

impl From<core::MediaAction> for MediaAction {
    fn from(a: core::MediaAction) -> Self {
        match a {
            core::MediaAction::Play => MediaAction::Play,
            core::MediaAction::Pause => MediaAction::Pause,
            core::MediaAction::Next => MediaAction::Next,
            core::MediaAction::Previous => MediaAction::Previous,
            core::MediaAction::Seek => MediaAction::Seek,
            core::MediaAction::Shuffle => MediaAction::Shuffle,
            core::MediaAction::Loop => MediaAction::Repeat,
        }
    }
}

impl From<MediaPlayer> for core::MediaPlayer {
    fn from(p: MediaPlayer) -> Self {
        core::MediaPlayer {
            id: p.id,
            app: p.app,
            title: p.title,
            artist: p.artist,
            album: p.album,
            playing: p.playing,
            duration: p.duration,
            position: p.position,
            actions: p.actions.into_iter().map(|a| core::MediaAction::from(a).as_str().to_owned()).collect(),
            art_key: p.art_key,
            art: p.art,
            rate_milli: p.rate_milli,
            age: p.age_ms,
            art_full: p.art_full,
            icon: p.icon,
            shuffle: p.shuffle,
            repeat: p.repeat.map(|r| r.wire().to_owned()),
        }
    }
}

impl From<core::MediaPlayer> for MediaPlayer {
    fn from(p: core::MediaPlayer) -> Self {
        MediaPlayer {
            id: p.id,
            app: p.app,
            title: p.title,
            artist: p.artist,
            album: p.album,
            playing: p.playing,
            duration: p.duration,
            position: p.position,
            actions: p.actions.iter().filter_map(|a| core::MediaAction::parse(a)).map(Into::into).collect(),
            art_key: p.art_key,
            art: p.art,
            rate_milli: p.rate_milli,
            age_ms: p.age,
            art_full: p.art_full,
            icon: p.icon,
            shuffle: p.shuffle,
            repeat: p.repeat.as_deref().and_then(MediaRepeat::from_wire),
        }
    }
}

/// Never prints content (protocol v1 §11).
impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification").field("app", &self.app).finish_non_exhaustive()
    }
}
