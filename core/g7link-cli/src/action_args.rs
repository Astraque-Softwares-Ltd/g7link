// SPDX-License-Identifier: GPL-3.0-or-later
//! The actions and values that commands take.

use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};
use g7link_core::MediaAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum PowerArg {
    Lock,
    Sleep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum MediaCommandArg {
    Play,
    Pause,
    Next,
    Previous,
    Seek,
}

impl From<MediaCommandArg> for MediaAction {
    fn from(a: MediaCommandArg) -> Self {
        match a {
            MediaCommandArg::Play => MediaAction::Play,
            MediaCommandArg::Pause => MediaAction::Pause,
            MediaCommandArg::Next => MediaAction::Next,
            MediaCommandArg::Previous => MediaAction::Previous,
            MediaCommandArg::Seek => MediaAction::Seek,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(super) enum InputArg {
    Tap { x: f32, y: f32 },
    Swipe { x1: f32, y1: f32, x2: f32, y2: f32 },
    Scroll { x: f32, y: f32, notches: f32 },
    Key { key: String },
    Type { text: String },
}

#[derive(Debug, Subcommand)]
pub(super) enum RemoteArg {
    /// Move the PC's mouse cursor by (dx, dy) pixels.
    Move {
        #[arg(allow_hyphen_values = true)]
        dx: f32,
        #[arg(allow_hyphen_values = true)]
        dy: f32,
    },
    /// Click, press (--down) or release (--up) a mouse button.
    Click {
        #[arg(value_enum, default_value_t = MouseButtonArg::Left)]
        button: MouseButtonArg,
        /// Press and hold the button down.
        #[arg(long, conflicts_with = "up")]
        down: bool,
        /// Release the button.
        #[arg(long, conflicts_with = "down")]
        up: bool,
    },
    /// Scroll the mouse wheel by (dx, dy) notches (positive dy scrolls down).
    Scroll {
        #[arg(allow_hyphen_values = true)]
        dx: f32,
        #[arg(allow_hyphen_values = true)]
        dy: f32,
    },
    /// Type Unicode text on the PC.
    Type { text: String },
    /// Press a named key or shortcut (enter, backspace, tab, escape, space,
    /// up, down, left, right, copy, paste, undo, ...) with optional modifiers.
    Key {
        key: String,
        #[arg(long)]
        ctrl: bool,
        #[arg(long)]
        alt: bool,
        #[arg(long)]
        shift: bool,
        #[arg(long)]
        win: bool,
    },
    /// Control a presentation on the PC (next, previous, start, stop, black).
    Slide {
        #[arg(value_enum)]
        action: SlideArg,
    },
    /// Show the laser pointer at normalized (x, y) in 0..=1, or hide it with --off.
    Laser {
        #[arg(required_unless_present = "off")]
        x: Option<f32>,
        #[arg(required_unless_present = "off")]
        y: Option<f32>,
        /// Hide the laser pointer overlay.
        #[arg(long)]
        off: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum MouseButtonArg {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum SlideArg {
    Next,
    #[value(alias = "prev")]
    Previous,
    Start,
    Stop,
    Black,
}

#[derive(Debug, Subcommand)]
pub(super) enum SmsArg {
    /// The latest conversations.
    Threads {
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// A conversation's latest messages.
    Show {
        thread: String,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Send a text or MMS (with --image).
    Send {
        to: String,
        #[arg(default_value = "")]
        body: String,
        /// JPEG or PNG image attachment to send as MMS (repeatable, up to 3).
        #[arg(long = "image", value_name = "PATH")]
        images: Vec<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub(super) enum PhotosArg {
    /// List photo and video albums on the phone.
    Albums,
    /// List photos and videos on the phone (newest first).
    List {
        /// Only items in this album ID.
        #[arg(long, allow_hyphen_values = true)]
        album: Option<String>,
        /// Only items after this one (the previous page's last), given as
        /// `<date ms>:<id>`, or `<date ms>` for items older than that.
        #[arg(long, value_parser = parse_photo_cursor)]
        before: Option<(i64, String)>,
        /// Maximum number of items to list.
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// Fetch thumbnails for one or more item IDs.
    Thumbs {
        #[arg(required = true)]
        ids: Vec<String>,
        /// Directory to save `<id>.jpg` files into (default: current directory).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Download one or more full-size photos or videos into Downloads\G7Link.
    Get {
        #[arg(required = true)]
        ids: Vec<String>,
    },
}

/// `--before <date ms>[:<id>]` for `photos list`.
fn parse_photo_cursor(s: &str) -> std::result::Result<(i64, String), String> {
    let (date, id) = s.split_once(':').unwrap_or((s, ""));
    let date = date.parse().map_err(|_| format!("not a date in ms: {date}"))?;
    Ok((date, id.to_owned()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(super) enum CallArg {
    Answer,
    Decline,
    Silence,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum OnOff {
    On,
    Off,
}

#[derive(Debug, Subcommand)]
pub(super) enum TogglesArg {
    /// Change one of the phone's quick settings (`dnd`, `ringer`, `flashlight`,
    /// `volume`, `brightness`, `wifi`, `bluetooth`).
    Set { id: String, value: String },
}

#[derive(Debug, Subcommand)]
pub(super) enum DeckArg {
    /// Press a tile on the PC's deck by its ID.
    Press { tile: String },
    /// Set the PC's master speaker volume (`0..=100`).
    Volume { level: u8 },
    /// Mute (`on`) or unmute (`off`) the PC's speakers.
    Mute { state: OnOff },
}

#[derive(Debug, Subcommand)]
pub(super) enum StorageArg {
    /// List a folder on the phone's shared storage (omit `path` for the root).
    Ls {
        #[arg(default_value = "")]
        path: String,
    },
    /// Download a file (or a byte range of a file) from the phone's storage.
    Get {
        /// Relative path on the phone (e.g. `Documents/notes.txt`).
        remote: String,
        /// Local file to write (defaults to the file's name in the current directory).
        local: Option<PathBuf>,
        /// Start byte offset (0-based).
        #[arg(long, default_value_t = 0)]
        offset: u64,
        /// Number of bytes to read (omit for until end of file).
        #[arg(long)]
        length: Option<u64>,
    },
    /// Upload a local file into the phone's shared storage.
    Put {
        /// Local file to upload.
        local: PathBuf,
        /// Destination relative path on the phone (e.g. `Download/hello.txt`).
        remote: String,
    },
    /// Create a folder (and any missing parents) on the phone's storage.
    Mkdir {
        /// Relative folder path to create.
        path: String,
    },
    /// Delete a file or folder on the phone's storage.
    Rm {
        /// Relative path to delete.
        path: String,
        /// Ask the phone to use its trash without PC confirmation (fails with
        /// `confirm_required` for non-trashed items).
        #[arg(long)]
        unconfirmed: bool,
    },
    /// Rename or move a file or folder on the phone's storage.
    #[command(visible_alias = "rename")]
    Mv {
        /// Existing relative path on the phone.
        from: String,
        /// New relative path on the phone.
        to: String,
    },
}
