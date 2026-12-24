// SPDX-License-Identifier: MPL-2.0
//! Screen mirroring (docs/protocol/mirror.md).

use serde::{Deserialize, Serialize};

use super::media::media_limits;
use super::sound_stats;
use super::{agent, types};

// ---- Screen mirroring (docs/protocol/mirror.md) ----

pub mod mirror {
    /// Offered by phones that share their screen (with the user's consent).
    pub const CAPTURE: &str = "mirror.capture";
    /// Offered by PCs that show a phone's screen.
    pub const VIEW: &str = "mirror.view";
    pub const SERVICE: &str = "mirror";
    pub const OP_VIDEO: &str = "video";
    pub const VERSION: u32 = 1;
    /// Stream reset code: mirroring stopped.
    pub const STOPPED: u32 = 11;
    /// Offered by phones that take input from the PC while mirrored.
    pub const INPUT: &str = "mirror.input";
    /// Typed text in one message: at most this many bytes.
    pub const MAX_TEXT_BYTES: usize = 4096;
    pub const H264: &str = "h264";
    pub const H265: &str = "h265";
    pub const AV1: &str = "av1";
    /// Offered by a device that can decode HEVC video streams.
    pub const HEVC: &str = "mirror.decode.hevc";
    /// Offered by phones that stream all their sound while mirrored.
    pub const AUDIO: &str = "mirror.audio";
    /// Offered by phones that stream the sound of apps that allow it.
    pub const AUDIO_PLAYBACK: &str = "mirror.audio.playback";
    /// Offered by PCs that play a mirrored phone's sound.
    pub const LISTEN: &str = "mirror.listen";
    /// Offered by devices that report each video packet as it arrives, and
    /// use those reports to keep what they send from getting ahead of the link.
    pub const PACE: &str = "mirror.pace";
    /// Offered by phones that share their sound on its own, without the
    /// screen (`MirrorStart::sound_only`).
    pub const SOUND: &str = "mirror.sound";
    pub use super::sound_stats::{
        MAX_SOUND_PACKET, SOUND_STATS, VIA_HELPER_ALL, VIA_HELPER_APPS, VIA_PLAYBACK, VIA_UNKNOWN,
    };
    pub const OP_AUDIO: &str = "audio";
    /// 16-bit little-endian PCM, channels interleaved.
    pub const PCM: &str = "pcm_s16le";
    /// Offered by phones that run an app on a display of its own, shown in
    /// a window of its own (Elevated).
    pub const VIRTUAL_DISPLAY: &str = "mirror.virtual_display";
    /// The session of the phone's own screen; app windows have others.
    pub const SCREEN: u32 = 0;
    /// Apps in a `mirror.apps` answer, at most.
    pub const MAX_APPS: usize = 500;
    /// An app's icon (PNG), at most.
    pub const MAX_ICON_BYTES: usize = 8 * 1024;
    /// A picture in a `mirror.act` answer, at most: it fits one frame.
    pub const MAX_PICTURE_BYTES: usize = 900 * 1024;
    /// An app's name or package in a `mirror.act`, in bytes.
    pub const MAX_APP_NAME: usize = 800;
    /// Names in a `mirror.act` answer, at most.
    pub const MAX_APP_NAMES: usize = 30;
    /// What's on the picture of a `mirror.act` answer, at most, and each
    /// one's text: with the picture they fit one frame.
    pub const MAX_ELEMENTS: usize = 120;
    pub const MAX_ELEMENT_TEXT: usize = 120;
    /// An app's own log in a `mirror.act` answer: its newest lines.
    pub const MAX_LOG_BYTES: usize = 64 * 1024;
    /// `mirror.notice`: the phone refuses the PC's taps and keys (on Xiaomi,
    /// until USB debugging (Security settings) is on).
    pub const NOTICE_INPUT_BLOCKED: &str = "input_blocked";
    /// `mirror.notice`, and the message of a `DENIED` answer to `mirror.start`:
    /// the phone is locked, so it takes no taps or keys and opens no app
    /// windows until it's unlocked.
    pub const NOTICE_LOCKED: &str = "locked";
    /// `mirror.notice`, before an app window an agent uses closes: the phone's
    /// user pressed Stop, so the agent must ask again.
    pub const NOTICE_STOPPED: &str = "stopped";
    /// An agent's name, as [`super::MirrorAgent`] gives it, in characters.
    pub const MAX_AGENT_NAME: usize = 40;
    /// `mirror.notice` (PC → phone, `session` 0): the PC asks someone at it
    /// to choose the screen to share (GNOME's dialog); the picture comes once
    /// they do.
    pub const NOTICE_PROMPT: &str = "prompt";
    /// `mirror.notice` (PC → phone, `session` 0): Play on phone ended because
    /// the player's window is gone.
    pub const NOTICE_NO_WINDOW: &str = "no_window";
}

/// Body of a `mirror.clock` answer (PC → phone): the PC's monotonic clock
/// (`CLOCK_MONOTONIC` on Linux) in microseconds when it answered: the clock
/// its video packets' `time` is on. The request has an empty body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorClock {
    pub now_us: u64,
}

/// Whether `name` looks like an Android package name.
pub fn is_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.split('.').count() >= 2
        && name.split('.').all(|part| {
            part.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// Body of `mirror.start`: show me your screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorStart {
    /// The longer side, in pixels, at most (the phone scales down).
    pub max_size: u32,
    /// Frames per second, at most.
    pub fps: u32,
    /// Bits per second to aim for.
    pub bitrate: u32,
    /// Also stream the phone's sound, when it can.
    #[serde(default)]
    pub audio: bool,
    /// The PC's number for this mirroring: [`mirror::SCREEN`] for the
    /// phone's screen, any other for an app window.
    #[serde(default)]
    pub session: u32,
    /// An app (package name) to run on a display of its own and show,
    /// instead of the phone's screen (with a session other than SCREEN).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// Keep the phone awake while mirroring its screen (`session == SCREEN`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stay_awake: bool,
    /// Turn the phone's physical screen off while mirroring (`session == SCREEN`, Elevated).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen_off: bool,
    /// Play on phone: show what this PC player (its ID, as in `media.state`)
    /// plays instead of the PC's screen (`session == SCREEN`, sent to a PC
    /// that offered it with `media.watch`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<String>,
    /// Only the phone's sound, no picture (`session == SCREEN`, sent to a
    /// phone that offers [`mirror::SOUND`]). The PC plays it without a window.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sound_only: bool,
    /// With `sound_only`: only the sound of the apps in windows on the PC,
    /// and the rest keeps playing on the phone. A phone before 0.1.37
    /// doesn't know it and sends everything.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apps_only: bool,
    /// An agent on the PC uses this app window ([`MirrorAct`]): the phone
    /// opens it only for an app its user is building, and says who uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<MirrorAgent>,
}

/// The agent an app window is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorAgent {
    /// "Claude".
    pub name: String,
    /// Its thread on the PC, which the phone's notification opens.
    pub thread: String,
}

impl MirrorAgent {
    pub fn is_valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.chars().count() <= mirror::MAX_AGENT_NAME
            && !self.name.chars().any(char::is_control)
            && (1..=agent::MAX_ID_BYTES).contains(&self.thread.len())
            && self.thread.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }
}

impl MirrorStart {
    /// The screen without an app, or an app with a session of its own.
    pub fn is_valid(&self) -> bool {
        if self.sound_only {
            // The phone's own sound: no app, no player, nothing about the screen.
            return self.session == mirror::SCREEN
                && self.audio
                && self.app.is_none()
                && self.watch.is_none()
                && !self.stay_awake
                && !self.screen_off
                && self.agent.is_none();
        }
        if self.apps_only {
            return false;
        }
        if self.agent.as_ref().is_some_and(|a| self.app.is_none() || !a.is_valid()) {
            return false;
        }
        let watch_ok = self
            .watch
            .as_ref()
            .is_none_or(|p| self.app.is_none() && (1..=media_limits::ID_BYTES).contains(&p.len()));
        watch_ok
            && match &self.app {
                None => self.session == mirror::SCREEN,
                Some(app) => {
                    self.session != mirror::SCREEN
                        && is_package_name(app)
                        && !self.stay_awake
                        && !self.screen_off
                }
            }
    }
}

/// Body of `mirror.power`: change `stay_awake` or `screen_off` while mirroring
/// the phone's screen (`session == SCREEN`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorPower {
    #[serde(default)]
    pub stay_awake: bool,
    #[serde(default)]
    pub screen_off: bool,
}

/// Body of `mirror.sound`: send the phone's sound to the PC, or leave it on the
/// phone, while mirroring its screen. Phones from before this ignore it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorSound {
    pub on: bool,
}

/// Which mirroring a `mirror.stop`, `mirror.keyframe` or `mirror.input` is
/// about (its body, or part of it; missing means the screen).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorSession {
    #[serde(default)]
    pub session: u32,
}

/// Body of `mirror.notice`: something the other side should tell its user
/// about a mirroring, by a code it knows (`mirror::NOTICE_*`). Phones tell
/// PCs `input_blocked` and `locked`; PCs tell phones `prompt` and `no_window`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorNotice {
    #[serde(default)]
    pub session: u32,
    pub code: String,
}

impl MirrorNotice {
    pub fn is_valid(&self) -> bool {
        (1..=32).contains(&self.code.len()) && self.code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    }
}

/// Body of `mirror.resize`: resize an app window's display (`session != 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorResize {
    pub session: u32,
    pub width: u32,
    pub height: u32,
}

impl MirrorResize {
    pub fn is_valid(&self) -> bool {
        self.session != mirror::SCREEN
            && (64..=4096).contains(&self.width)
            && (64..=4096).contains(&self.height)
    }
}

/// An app a PC can open in a window (in a `mirror.apps` answer).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneApp {
    /// Package name.
    pub pkg: String,
    pub label: String,
    /// A small icon (PNG), at most [`mirror::MAX_ICON_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub icon: Option<Vec<u8>>,
}

impl std::fmt::Debug for PhoneApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhoneApp")
            .field("pkg", &self.pkg)
            .field("icon", &self.icon.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

/// Body of a `mirror.apps` answer: the phone's apps, by name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhoneApps {
    pub apps: Vec<PhoneApp>,
}

/// Body of `mirror.input`: the PC's mouse, keyboard, and gamepad on the mirrored
/// screen. Positions are fractions of the screen (0 at the left or top, 1
/// at the right or bottom), so they hold at any size.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum MirrorInput {
    /// A finger: down, moved, up (the phone turns these into taps, long
    /// presses and swipes).
    Touch { action: TouchAction, x: f32, y: f32 },
    /// The mouse wheel at a point, in notches (positive: down / right).
    Scroll { x: f32, y: f32, dx: f32, dy: f32 },
    /// A key with no text: one of [`mirror_keys`].
    Key { key: String },
    /// Typed text, into what has the focus.
    Text { text: String },
    /// Gamepad controller state (XInput-style buttons bitmask, stick axes, and triggers).
    Gamepad { buttons: u16, lx: i16, ly: i16, rx: i16, ry: i16, lt: u8, rt: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TouchAction {
    Down,
    Move,
    Up,
}

/// Body of `mirror.act`: an agent on the PC finds an app its user is
/// building, or uses the one open in its window (`session`, started with
/// [`MirrorStart::agent`]). Answered with [`MirrorActed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MirrorAct {
    /// The window; [`mirror::SCREEN`] for [`AppAct::Find`] and
    /// [`AppAct::Log`], which need none.
    #[serde(default)]
    pub session: u32,
    pub act: AppAct,
}

/// What the agent does. Places are fractions of the window, as in
/// [`MirrorInput`].
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum AppAct {
    Find {
        app: String,
    },
    Look,
    Tap {
        x: f32,
        y: f32,
        long: bool,
    },
    Type {
        text: String,
    },
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    Back,
    /// What the app with this package logged itself, open or not.
    Log {
        app: String,
    },
}

/// Never prints typed text (protocol v1 §11).
impl std::fmt::Debug for AppAct {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AppAct::Find { .. } => "Find",
            AppAct::Look => "Look",
            AppAct::Tap { .. } => "Tap",
            AppAct::Type { .. } => "Type",
            AppAct::Scroll { .. } => "Scroll",
            AppAct::Back => "Back",
            AppAct::Log { .. } => "Log",
        })
    }
}

impl MirrorAct {
    pub fn is_valid(&self) -> bool {
        let on_screen = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        let notches = |v: f32| v.is_finite() && v.abs() <= 100.0;
        let window = self.session != mirror::SCREEN;
        match &self.act {
            AppAct::Find { app } => !window && (1..=mirror::MAX_APP_NAME).contains(&app.len()),
            AppAct::Log { app } => !window && is_package_name(app),
            AppAct::Look | AppAct::Back => window,
            AppAct::Tap { x, y, .. } => window && on_screen(*x) && on_screen(*y),
            AppAct::Type { text } => window && (1..=mirror::MAX_TEXT_BYTES).contains(&text.len()),
            AppAct::Scroll { x, y, dx, dy } => {
                window && on_screen(*x) && on_screen(*y) && notches(*dx) && notches(*dy)
            }
        }
    }
}

/// Something on a window's picture that can be tapped or read, as Android
/// describes it to accessibility services. Places are fractions of it.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppElement {
    /// "button", "field", "text"…
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// "checked", "focused", "disabled"…, separated by ", ".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Never prints what the app shows.
impl std::fmt::Debug for AppElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppElement")
    }
}

/// Body of the answer to `mirror.act`: `error`, or the app found, or its
/// log, or the window's picture after the act.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MirrorActed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<PhoneApp>,
    /// A PNG or a JPEG, at most [`mirror::MAX_PICTURE_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub picture: Option<Vec<u8>>,
    /// With `picture`: what's on it, in the app's own order. Empty when Android
    /// doesn't say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<AppElement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<AppActError>,
    /// With [`AppActError::NoApp`]: the apps it could be, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
}

impl std::fmt::Debug for MirrorActed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MirrorActed")
            .field("app", &self.app)
            .field("picture", &self.picture.as_ref().map(Vec::len))
            .field("elements", &self.elements.len())
            .field("log", &self.log.as_ref().map(String::len))
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl MirrorActed {
    pub fn failed(error: AppActError) -> Self {
        Self { error: Some(error), ..Self::default() }
    }

    /// Within the limits, whatever the phone sent.
    pub fn bounded(mut self) -> Self {
        let cut = |s: &str| -> String { s.chars().take(100).collect() };
        self.app = self.app.filter(|a| is_package_name(&a.pkg)).map(|a| PhoneApp {
            label: cut(&a.label),
            icon: None,
            pkg: a.pkg,
        });
        self.picture = self.picture.filter(|p| (1..=mirror::MAX_PICTURE_BYTES).contains(&p.len()));
        self.apps.truncate(mirror::MAX_APP_NAMES);
        self.apps = self.apps.iter().map(|a| cut(a)).collect();
        self.elements.truncate(mirror::MAX_ELEMENTS);
        let place = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        for e in &mut self.elements {
            e.role = e.role.chars().take(20).collect();
            e.text = e.text.chars().take(mirror::MAX_ELEMENT_TEXT).collect();
            e.state = e.state.chars().take(60).collect();
            (e.x, e.y, e.w, e.h) = (place(e.x), place(e.y), place(e.w), place(e.h));
        }
        self.log = self.log.map(|log| {
            // The end of it: the newest lines.
            let mut from = log.len().saturating_sub(mirror::MAX_LOG_BYTES);
            while !log.is_char_boundary(from) {
                from += 1;
            }
            log[from..].to_owned()
        });
        self
    }
}

/// Why a `mirror.act` did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppActError {
    /// Elevated isn't running.
    NotElevated,
    Locked,
    /// No such app, or not one its user is building.
    NoApp,
    /// Something else is in front of the app: its user's to deal with.
    OtherApp,
    /// The window isn't open any more.
    Closed,
    /// Anything else, and a word from a newer phone.
    #[serde(other)]
    Failed,
}

/// Keys `mirror.input` can send.
pub mod mirror_keys {
    pub const BACK: &str = "back";
    pub const HOME: &str = "home";
    pub const RECENTS: &str = "recents";
    pub const ENTER: &str = "enter";
    pub const BACKSPACE: &str = "backspace";
    pub const DELETE: &str = "delete";
    pub const LEFT: &str = "left";
    pub const RIGHT: &str = "right";
    pub const UP: &str = "up";
    pub const DOWN: &str = "down";
    pub const TAB: &str = "tab";
    pub const NOTIFICATIONS: &str = "notifications";
    pub const KEYBOARD_ON: &str = "keyboard_on";
    pub const KEYBOARD_OFF: &str = "keyboard_off";
    /// Copy, cut and select all in the focused text field (the PC's Ctrl+C,
    /// Ctrl+X and Ctrl+A). Phones from before these drop them.
    pub const COPY: &str = "copy";
    pub const CUT: &str = "cut";
    pub const SELECT_ALL: &str = "select_all";
    /// Locks the phone. Phones from before this drop it.
    pub const LOCK: &str = "lock";
    pub const ALL: &[&str] = &[
        BACK,
        HOME,
        RECENTS,
        ENTER,
        BACKSPACE,
        DELETE,
        LEFT,
        RIGHT,
        UP,
        DOWN,
        TAB,
        NOTIFICATIONS,
        KEYBOARD_ON,
        KEYBOARD_OFF,
        COPY,
        CUT,
        SELECT_ALL,
        LOCK,
    ];
}

/// `mirror.input`: the input's fields, and the session when it isn't the
/// screen (phones that predate sessions ignore it).
pub fn mirror_input_envelope(
    input: &MirrorInput,
    session: u32,
) -> Result<crate::Envelope, crate::ProtocolError> {
    let mut env = crate::Envelope::new(types::MIRROR_INPUT, input)?;
    if session != mirror::SCREEN
        && let Some(ciborium::Value::Map(fields)) = env.b.as_mut()
    {
        fields.push((ciborium::Value::Text("session".into()), ciborium::Value::Integer(session.into())));
    }
    Ok(env)
}

/// Never prints typed text (protocol v1 §11).
impl std::fmt::Debug for MirrorInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MirrorInput::Touch { action, .. } => write!(f, "Touch({action:?})"),
            MirrorInput::Scroll { .. } => f.write_str("Scroll"),
            MirrorInput::Key { key } => write!(f, "Key({key})"),
            MirrorInput::Text { text } => write!(f, "Text({} bytes)", text.len()),
            MirrorInput::Gamepad { buttons, .. } => write!(f, "Gamepad({buttons:#06x})"),
        }
    }
}

impl MirrorInput {
    pub fn is_valid(&self) -> bool {
        let on_screen = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        match self {
            MirrorInput::Touch { x, y, .. } => on_screen(*x) && on_screen(*y),
            MirrorInput::Scroll { x, y, dx, dy } => {
                on_screen(*x)
                    && on_screen(*y)
                    && dx.is_finite()
                    && dy.is_finite()
                    && dx.abs() <= 100.0
                    && dy.abs() <= 100.0
            }
            MirrorInput::Key { key } => mirror_keys::ALL.contains(&key.as_str()),
            MirrorInput::Text { text } => !text.is_empty() && text.len() <= mirror::MAX_TEXT_BYTES,
            MirrorInput::Gamepad { .. } => true,
        }
    }
}

/// The format of a mirroring stream (a config packet's data, in CBOR).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorConfig {
    /// `h264`, `h265`, or `av1`.
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// Which mirroring this stream is (see [`MirrorStart::session`]).
    #[serde(default)]
    pub session: u32,
}

impl MirrorConfig {
    pub fn to_cbor(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let _ = ciborium::into_writer(self, &mut out);
        out
    }

    pub fn from_cbor(bytes: &[u8]) -> Result<MirrorConfig, crate::ProtocolError> {
        ciborium::from_reader(bytes).map_err(|e| crate::ProtocolError::BadMessage(e.to_string()))
    }

    /// A format this version can show: H.264, H.265, or AV1, 1-8192 pixels a side.
    pub fn is_valid(&self) -> bool {
        matches!(self.codec.as_str(), mirror::H264 | mirror::H265 | mirror::AV1)
            && (1..=8192).contains(&self.width)
            && (1..=8192).contains(&self.height)
    }
}

/// The format of a mirrored phone's sound (an audio stream's config
/// packet, in CBOR).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorAudioConfig {
    /// `pcm_s16le`.
    pub codec: String,
    /// Samples per second.
    pub rate: u32,
    pub channels: u8,
}

impl MirrorAudioConfig {
    pub fn to_cbor(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let _ = ciborium::into_writer(self, &mut out);
        out
    }

    pub fn from_cbor(bytes: &[u8]) -> Result<MirrorAudioConfig, crate::ProtocolError> {
        ciborium::from_reader(bytes).map_err(|e| crate::ProtocolError::BadMessage(e.to_string()))
    }

    /// A format this version can play: PCM, 8-96 kHz, mono or stereo.
    pub fn is_valid(&self) -> bool {
        self.codec == mirror::PCM && (8_000..=96_000).contains(&self.rate) && (1..=2).contains(&self.channels)
    }

    /// Bytes in one sample frame (a sample for each channel).
    pub fn frame_bytes(&self) -> usize {
        2 * usize::from(self.channels)
    }
}
