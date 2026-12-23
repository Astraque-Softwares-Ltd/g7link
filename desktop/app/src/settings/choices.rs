// SPDX-License-Identifier: GPL-3.0-or-later
//! The choices a setting can hold: the theme, light or dark, the format of
//! recordings.

use serde::{Deserialize, Serialize};

/// The app's colors. Colors only: every theme keeps the same layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// G7's own colors.
    #[default]
    Quiet,
    /// The G7 Linux launcher's current theme, followed live.
    MatchLauncher,
    // Palettes from G7 Linux's themes (qml/Palettes.qml).
    Catppuccin,
    Gruvbox,
    RosePine,
    Solarized,
    Nord,
    TokyoNight,
    Kanagawa,
    Dracula,
    Ayu,
}

impl Theme {
    pub(super) const ALL: [Theme; 11] = [
        Theme::Quiet,
        Theme::MatchLauncher,
        Theme::Catppuccin,
        Theme::Gruvbox,
        Theme::RosePine,
        Theme::Solarized,
        Theme::Nord,
        Theme::TokyoNight,
        Theme::Kanagawa,
        Theme::Dracula,
        Theme::Ayu,
    ];

    /// The stored name, also the one QML uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Quiet => "quiet",
            Theme::MatchLauncher => "g7linux",
            Theme::Catppuccin => "catppuccin",
            Theme::Gruvbox => "gruvbox",
            Theme::RosePine => "rose-pine",
            Theme::Solarized => "solarized",
            Theme::Nord => "nord",
            Theme::TokyoNight => "tokyo-night",
            Theme::Kanagawa => "kanagawa",
            Theme::Dracula => "dracula",
            Theme::Ayu => "ayu",
        }
    }

    /// Unknown names, and the themes from before colors only (Hive, Bloom,
    /// Glass and Graphite), are G7's colors.
    pub fn from_str_lossy(s: &str) -> Theme {
        let s = s.trim().to_ascii_lowercase();
        Theme::ALL.into_iter().find(|theme| theme.as_str() == s).unwrap_or_default()
    }
}

impl Serialize for Theme {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Theme {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(Theme::from_str_lossy(&s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ColorMode {
    System,
    Light,
    #[default]
    Dark,
}

impl<'de> Deserialize<'de> for ColorMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "light" => ColorMode::Light,
            "dark" => ColorMode::Dark,
            _ => ColorMode::System,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordingFormat {
    #[default]
    M4a,
    Mp3,
    Wav,
    Flac,
}

impl<'de> Deserialize<'de> for RecordingFormat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(RecordingFormat::from_str_lossy(&s))
    }
}

impl RecordingFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            RecordingFormat::M4a => "m4a",
            RecordingFormat::Mp3 => "mp3",
            RecordingFormat::Wav => "wav",
            RecordingFormat::Flac => "flac",
        }
    }

    pub fn from_str_lossy(s: &str) -> RecordingFormat {
        match s.trim().to_ascii_lowercase().as_str() {
            "mp3" => RecordingFormat::Mp3,
            "wav" => RecordingFormat::Wav,
            "flac" => RecordingFormat::Flac,
            _ => RecordingFormat::M4a,
        }
    }
}
