// SPDX-License-Identifier: MPL-2.0
//! Media (docs/protocol/media.md).

use serde::{Deserialize, Serialize};

use super::file_transfer::is_valid_file_name;
use super::notifications::{clean_text, truncate_chars};

// ---- Media (docs/protocol/media.md) ----

/// Limits from docs/protocol/media.md.
pub mod media_limits {
    pub const PLAYERS: usize = 8;
    pub const ID_BYTES: usize = 256;
    pub const TEXT_CHARS: usize = 256;
    pub const ART_KEY_BYTES: usize = 64;
    pub const ART_BYTES: usize = 256 * 1024;
    /// A large picture fetched with `media.art` (§2.3).
    pub const ART_FULL_BYTES: usize = 2 * 1024 * 1024;
    /// An app icon fetched with `media.icon` (§2.2).
    pub const ICON_BYTES: usize = 16 * 1024;
    /// An icon key: this many lowercase hex digits.
    pub const ICON_KEY_BYTES: usize = 16;
    /// The playback rate, in thousandths: 0.25 to 4.
    pub const RATE_MILLI_MIN: u32 = 250;
    pub const RATE_MILLI_MAX: u32 = 4000;
}

/// What a player can be asked to do (`MediaPlayer::actions`,
/// `MediaCommand::action`).
pub mod media_actions {
    pub const PLAY: &str = "play";
    pub const PAUSE: &str = "pause";
    pub const NEXT: &str = "next";
    pub const PREVIOUS: &str = "previous";
    pub const SEEK: &str = "seek";
    /// With a `value` from [`media_shuffle`](super::media_shuffle).
    pub const SHUFFLE: &str = "shuffle";
    /// With a `value` from [`media_loop`](super::media_loop).
    pub const LOOP: &str = "loop";
    pub const ALL: &[&str] = &[PLAY, PAUSE, NEXT, PREVIOUS, SEEK, SHUFFLE, LOOP];
}

/// A player's `loop`, and the `value` of a `loop` command.
pub mod media_loop {
    pub const NONE: &str = "none";
    pub const TRACK: &str = "track";
    pub const PLAYLIST: &str = "playlist";
    pub const ALL: &[&str] = &[NONE, TRACK, PLAYLIST];
}

/// The `value` of a `shuffle` command.
pub mod media_shuffle {
    pub const ON: &str = "on";
    pub const OFF: &str = "off";
    pub const ALL: &[&str] = &[ON, OFF];
}

/// The `media/art` stream: one large picture per stream (`docs/protocol/media.md` §2.3).
pub mod media_art {
    pub const SERVICE: &str = "media";
    pub const OP: &str = "art";
    pub const VERSION: u32 = 1;
    pub const JPEG: &str = "jpeg";
    pub const PNG: &str = "png";
    pub const FORMATS: &[&str] = &[JPEG, PNG];
}

/// Whether `key` is an icon key: 16 lowercase hex digits.
pub fn is_media_icon_key(key: &str) -> bool {
    key.len() == media_limits::ICON_KEY_BYTES
        && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `key` is an artwork key: 1 to 64 bytes without control characters.
pub fn is_media_art_key(key: &str) -> bool {
    (1..=media_limits::ART_KEY_BYTES).contains(&key.len()) && !key.chars().any(char::is_control)
}

/// `rate` on the wire is a float; inside it's kept in thousandths so
/// [`MediaPlayer`] stays `Eq`. A rate that isn't a finite number from 0.25 to
/// 4 reads as none (1).
mod rate_milli {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(milli: &Option<u32>, s: S) -> Result<S::Ok, S::Error> {
        match milli {
            Some(milli) => s.serialize_f64(f64::from(*milli) / 1000.0),
            None => s.serialize_none(),
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Rate {
        Number(f64),
        Other(serde::de::IgnoredAny),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
        Ok(match Rate::deserialize(d)? {
            Rate::Number(rate) => from_rate(rate),
            Rate::Other(_) => None,
        })
    }

    /// `rate` in thousandths, if it's a rate a player can have.
    pub fn from_rate(rate: f64) -> Option<u32> {
        let milli = (rate * 1000.0).round();
        let range =
            f64::from(super::media_limits::RATE_MILLI_MIN)..=f64::from(super::media_limits::RATE_MILLI_MAX);
        // In range, so the cast is exact.
        (rate.is_finite() && range.contains(&milli)).then_some(milli as u32)
    }
}

/// Something playing (or paused) on a device.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaPlayer {
    /// The device's ID for the player, stable while it exists (e.g. the
    /// app's package name).
    pub id: String,
    /// User-visible app name.
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default)]
    pub playing: bool,
    /// Length, milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u64>,
    /// Position when this was sent, milliseconds; it moves on in real time
    /// while `playing`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u64>,
    /// Commands it takes, from [`media_actions`].
    #[serde(default)]
    pub actions: Vec<String>,
    /// Identifies the artwork; the same key means the same picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_key: Option<String>,
    /// The artwork (JPEG or PNG), sent once per key and session.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub art: Option<Vec<u8>>,
    /// Playback rate in thousandths (250 to 4000; none means 1000). The
    /// wire's `rate` is a float.
    #[serde(rename = "rate", default, skip_serializing_if = "Option::is_none", with = "rate_milli")]
    pub rate_milli: Option<u32>,
    /// Milliseconds between sampling `position` and sending this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<u64>,
    /// Key of a larger picture, fetched with `media.art`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_full: Option<String>,
    /// Key of the app's icon (16 lowercase hex), fetched with `media.icon`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle: Option<bool>,
    /// One of [`media_loop`] (the wire's `loop`).
    #[serde(rename = "loop", default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
}

/// Never prints what's playing (protocol v1 §11).
impl std::fmt::Debug for MediaPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaPlayer")
            .field("id", &self.id)
            .field("playing", &self.playing)
            .field("actions", &self.actions)
            .finish_non_exhaustive()
    }
}

impl MediaPlayer {
    /// Applies the spec's limits. `None` if it can't be shown (no ID, or
    /// nothing to show it by).
    pub fn sanitized(mut self) -> Option<MediaPlayer> {
        use media_limits::*;
        if self.id.is_empty() || self.id.len() > ID_BYTES {
            return None;
        }
        truncate_chars(&mut self.app, TEXT_CHARS);
        self.title = clean_text(self.title, TEXT_CHARS);
        self.artist = clean_text(self.artist, TEXT_CHARS);
        self.album = clean_text(self.album, TEXT_CHARS);
        if self.title.is_none() && self.app.trim().is_empty() {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        self.actions.retain(|a| media_actions::ALL.contains(&a.as_str()) && seen.insert(a.clone()));
        if let (Some(position), Some(duration)) = (self.position, self.duration) {
            self.position = Some(position.min(duration));
        }
        if self.art_key.as_ref().is_some_and(|k| k.is_empty() || k.len() > ART_KEY_BYTES) {
            self.art_key = None;
        }
        if self.art_key.is_none() || self.art.as_ref().is_some_and(|a| a.is_empty() || a.len() > ART_BYTES) {
            self.art = None;
        }
        if !self.rate_milli.is_some_and(|r| (RATE_MILLI_MIN..=RATE_MILLI_MAX).contains(&r)) {
            self.rate_milli = None;
        }
        if !self.art_full.as_deref().is_some_and(is_media_art_key) {
            self.art_full = None;
        }
        if !self.icon.as_deref().is_some_and(is_media_icon_key) {
            self.icon = None;
        }
        if !self.repeat.as_deref().is_some_and(|r| media_loop::ALL.contains(&r)) {
            self.repeat = None;
        }
        Some(self)
    }

    /// The position `since_ms` after this state arrived: `position` moved on
    /// by `age` and `since_ms` at `rate` while `playing`, capped at
    /// `duration` (`docs/protocol/media.md` §2.1).
    pub fn position_at(&self, since_ms: u64) -> Option<u64> {
        let position = self.position?;
        let now = if self.playing {
            let elapsed = u128::from(self.age.unwrap_or(0)) + u128::from(since_ms);
            let moved = elapsed * u128::from(self.rate_milli.unwrap_or(1000)) / 1000;
            u64::try_from(u128::from(position) + moved).unwrap_or(u64::MAX)
        } else {
            position
        };
        Some(self.duration.map_or(now, |duration| now.min(duration)))
    }
}

/// Body of `media.state`: every player, most relevant first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaState {
    pub players: Vec<MediaPlayer>,
}

/// Body of `media.command`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCommand {
    pub player: String,
    pub action: String,
    /// For `seek`: where to, milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u64>,
    /// For `shuffle` (one of [`media_shuffle`]) and `loop` (one of [`media_loop`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl MediaCommand {
    /// Whether `value` is one the action takes: required for `shuffle` and
    /// `loop`, ignored for the rest.
    pub fn value_fits(&self) -> bool {
        let value = self.value.as_deref();
        match self.action.as_str() {
            media_actions::SHUFFLE => value.is_some_and(|v| media_shuffle::ALL.contains(&v)),
            media_actions::LOOP => value.is_some_and(|v| media_loop::ALL.contains(&v)),
            _ => true,
        }
    }
}

/// Body of `media.icon` (the request) and of `media.art` (on its stream):
/// which picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaKey {
    pub key: String,
}

/// Body of `media.icon` (the reply): the app's icon.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaIcon {
    /// PNG, at most [`media_limits::ICON_BYTES`].
    #[serde(with = "serde_bytes")]
    pub png: Vec<u8>,
}

impl std::fmt::Debug for MediaIcon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaIcon").field("bytes", &self.png.len()).finish()
    }
}

/// Body of `media.art.meta`: how many bytes of which format follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaArtMeta {
    pub length: u64,
    /// One of [`media_art::FORMATS`].
    pub format: String,
}

impl MediaArtMeta {
    pub fn is_valid(&self) -> bool {
        self.length > 0
            && self.length <= media_limits::ART_FULL_BYTES as u64
            && media_art::FORMATS.contains(&self.format.as_str())
    }
}

/// Play on phone (`docs/protocol/media.md` §4).
pub mod media_watch {
    /// Offered by phones that show a PC's playback streamed to them.
    pub const WATCH: &str = "media.watch";
    /// Offered by PCs that stream a player's picture and sound on request.
    pub const STREAM: &str = "media.stream";
    /// Stream service and operation for reading an offered file.
    pub const SERVICE: &str = "media";
    pub const OP_FILE: &str = "file";
    pub const VERSION: u32 = 1;
    /// The most one `media.file` read returns.
    pub const MAX_READ: u64 = 4 * 1024 * 1024;
}

/// PC sound (`docs/protocol/media.md` §6): [`crate::SoundDatagram`]s, or this
/// stream when datagrams can't carry them. Each frame on the stream is a
/// sound datagram without its tag byte.
pub mod media_sound {
    /// Offered by PCs that send their sound to a phone that plays it.
    pub const CAP: &str = "media.sound";
    pub const SERVICE: &str = "media";
    pub const OP: &str = "sound";
    pub const VERSION: u32 = 1;
}

/// A video file a PC player plays, offered with `media.watch` for the phone
/// to play itself (`docs/protocol/media.md` §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFile {
    /// Its file name, for the phone's player to tell the format by.
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// Where the PC had got to, milliseconds.
    #[serde(default)]
    pub position: u64,
}

impl WatchFile {
    pub fn is_valid(&self) -> bool {
        (1..=media_limits::TEXT_CHARS).contains(&self.name.chars().count())
            && is_valid_file_name(&self.name)
            && self.size > 0
    }
}

/// Body of `media.file` on a `media/file` stream: read `length` bytes of
/// the offered file from `offset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFileRead {
    pub offset: u64,
    pub length: u64,
}

/// Body of `media.file.meta`: the file's size and how many bytes follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFileMeta {
    pub size: u64,
    pub length: u64,
}

/// Body of `media.watch`: a PC offers to stream what a player of its own
/// plays to the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaWatch {
    /// The PC's ID for the player, as in `media.state`.
    pub player: String,
    /// What it plays, to show with the offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A video file the phone plays itself, read from the PC, instead of
    /// watching the PC's stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<WatchFile>,
}

impl MediaWatch {
    pub fn is_valid(&self) -> bool {
        (1..=media_limits::ID_BYTES).contains(&self.player.len())
            && self.title.as_ref().is_none_or(|t| t.chars().count() <= media_limits::TEXT_CHARS)
            && self.file.as_ref().is_none_or(WatchFile::is_valid)
    }
}
