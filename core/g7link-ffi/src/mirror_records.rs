// SPDX-License-Identifier: MPL-2.0
//! Records and objects of screen mirroring and the webcam.

use g7link_core as core;

use crate::Result;

/// How a request to see a PC's screen (`start_pc_mirror`) went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PcMirrorStart {
    /// The PC agreed: the picture follows (after GNOME's dialog, if it asks:
    /// `PcMirrorNotice` `Prompt`).
    Started,
    /// The PC doesn't share its screen with this phone (its "See this screen"
    /// is off for it), or this phone may not see it.
    Denied,
    /// The PC can't share its screen (no way to capture or encode it).
    Unsupported,
}

/// How `mirror.start` went, for `start_pc_mirror`: a refusal is an answer,
/// not an error.
pub(crate) fn pc_mirror_start(result: core::Result<()>) -> Result<PcMirrorStart> {
    match result {
        Ok(()) => Ok(PcMirrorStart::Started),
        Err(core::Error::Denied | core::Error::Declined) => Ok(PcMirrorStart::Denied),
        Err(core::Error::Unsupported) => Ok(PcMirrorStart::Unsupported),
        Err(e) => Err(e.into()),
    }
}

/// What a PC says about sharing its screen with this phone (`mirror.notice`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PcMirrorNoticeKind {
    /// GNOME asks someone at the PC to choose the screen to share; the
    /// picture comes once they do.
    Prompt,
    /// Play on phone ended: the player's window is gone.
    NoWindow,
}

impl PcMirrorNoticeKind {
    /// The notice `code` a PC sent about mirroring `session`, if it's one for
    /// a phone (about the PC's screen).
    pub(crate) fn from_code(session: u32, code: &str) -> Option<Self> {
        // docs/protocol/mirror.md §2 (`mirror::NOTICE_PROMPT`, `NOTICE_NO_WINDOW`).
        match (session, code) {
            (core::MIRROR_SCREEN, "prompt") => Some(Self::Prompt),
            (core::MIRROR_SCREEN, "no_window") => Some(Self::NoWindow),
            _ => None,
        }
    }
}

/// A PC's clock against this phone's, for the time its screen's pictures
/// take to arrive (`pc_mirror_clock`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PcMirrorClock {
    /// The PC's monotonic clock minus this phone's `CLOCK_MONOTONIC`
    /// (`System.nanoTime() / 1000`), in microseconds: a frame's `time_us`
    /// less this is when it reached the PC's app, on the phone's clock.
    pub offset_us: i64,
    /// The round trip the estimate was timed over, in microseconds: its
    /// error is at most half of it.
    pub rtt_us: u32,
}

/// The newest clock estimate of each PC whose screen this phone shows.
#[derive(Debug, Default)]
pub(crate) struct PcMirrorClocks(std::sync::Mutex<std::collections::HashMap<String, PcMirrorClock>>);

impl PcMirrorClocks {
    pub(crate) fn get(&self, id: &str) -> Option<PcMirrorClock> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied()
    }

    pub(crate) fn set(&self, id: &str, clock: Option<PcMirrorClock>) {
        let mut clocks = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match clock {
            Some(clock) => clocks.insert(id.to_owned(), clock),
            None => clocks.remove(id),
        };
    }
}

/// What a mirroring video packet holds (docs/protocol/mirror.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum VideoPacketKind {
    /// The stream's format, from `mirror_config`.
    Config,
    Frame,
    Keyframe,
}

/// The PC's mouse, keyboard, or gamepad on the mirrored screen. Positions are
/// fractions of the screen (0 to 1).
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum MirrorInputEvent {
    Touch {
        action: TouchPhase,
        x: f32,
        y: f32,
    },
    /// The mouse wheel, in notches (positive: down / right).
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    /// "back", "home", "recents", "enter", "backspace", "delete", "left",
    /// "right", "up", "down", "tab" or "notifications".
    Key {
        key: String,
    },
    Text {
        text: String,
    },
    /// Gamepad controller state (XInput-style buttons bitmask, stick axes, and triggers).
    Gamepad {
        buttons: u16,
        lx: i16,
        ly: i16,
        rx: i16,
        ry: i16,
        lt: u8,
        rt: u8,
    },
}

pub type MirrorInput = MirrorInputEvent;

/// Never prints typed text (protocol v1 §11).
impl std::fmt::Debug for MirrorInputEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MirrorInputEvent::Text { text } => write!(f, "Text({} bytes)", text.len()),
            MirrorInputEvent::Touch { action, .. } => write!(f, "Touch({action:?})"),
            MirrorInputEvent::Scroll { .. } => f.write_str("Scroll"),
            MirrorInputEvent::Key { key } => write!(f, "Key({key})"),
            MirrorInputEvent::Gamepad { buttons, .. } => write!(f, "Gamepad({buttons:#06x})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
}

impl From<core::MirrorInput> for MirrorInputEvent {
    fn from(input: core::MirrorInput) -> Self {
        match input {
            core::MirrorInput::Touch { action, x, y } => MirrorInputEvent::Touch {
                action: match action {
                    core::TouchAction::Down => TouchPhase::Down,
                    core::TouchAction::Move => TouchPhase::Move,
                    core::TouchAction::Up => TouchPhase::Up,
                },
                x,
                y,
            },
            core::MirrorInput::Scroll { x, y, dx, dy } => MirrorInputEvent::Scroll { x, y, dx, dy },
            core::MirrorInput::Key { key } => MirrorInputEvent::Key { key },
            core::MirrorInput::Text { text } => MirrorInputEvent::Text { text },
            core::MirrorInput::Gamepad { buttons, lx, ly, rx, ry, lt, rt } => {
                MirrorInputEvent::Gamepad { buttons, lx, ly, rx, ry, lt, rt }
            }
        }
    }
}

impl From<MirrorInputEvent> for core::MirrorInput {
    fn from(input: MirrorInputEvent) -> Self {
        match input {
            MirrorInputEvent::Touch { action, x, y } => core::MirrorInput::Touch {
                action: match action {
                    TouchPhase::Down => core::TouchAction::Down,
                    TouchPhase::Move => core::TouchAction::Move,
                    TouchPhase::Up => core::TouchAction::Up,
                },
                x,
                y,
            },
            MirrorInputEvent::Scroll { x, y, dx, dy } => core::MirrorInput::Scroll { x, y, dx, dy },
            MirrorInputEvent::Key { key } => core::MirrorInput::Key { key },
            MirrorInputEvent::Text { text } => core::MirrorInput::Text { text },
            MirrorInputEvent::Gamepad { buttons, lx, ly, rx, ry, lt, rt } => {
                core::MirrorInput::Gamepad { buttons, lx, ly, rx, ry, lt, rt }
            }
        }
    }
}

/// What became of a video (or sound) packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MirrorSendResult {
    Queued,
    /// Sound dropped: the network is behind (the next packet may go).
    Dropped,
    /// The network is behind: request a keyframe from the encoder (frames
    /// are dropped until one comes).
    NeedKeyframe,
    /// The PC stopped watching: stop sharing the screen.
    Closed,
}

/// This phone's screen (or its sound) going to one PC.
#[derive(Debug, uniffi::Object)]
pub struct MirrorStream(pub(crate) core::MirrorStream);

#[uniffi::export]
impl MirrorStream {
    /// Hands over a packet without waiting (a config packet waits for room).
    pub fn send(&self, kind: VideoPacketKind, time_us: u64, data: Vec<u8>) -> MirrorSendResult {
        let kind = match kind {
            VideoPacketKind::Config => core::PacketKind::Config,
            VideoPacketKind::Frame => core::PacketKind::Frame,
            VideoPacketKind::Keyframe => core::PacketKind::Keyframe,
        };
        match self.0.send(kind, time_us, data) {
            core::MirrorSend::Queued => MirrorSendResult::Queued,
            core::MirrorSend::Dropped => MirrorSendResult::Dropped,
            core::MirrorSend::NeedKeyframe => MirrorSendResult::NeedKeyframe,
            core::MirrorSend::Closed => MirrorSendResult::Closed,
        }
    }

    /// Ends the stream (`close` frees the object, as for every object).
    pub fn end(&self) {
        self.0.close();
    }
}

/// The bytes of a config packet for an H.264 stream of this size, for the
/// screen (session 0) or an app window.
#[uniffi::export]
pub fn mirror_config(width: u32, height: u32, session: u32) -> Vec<u8> {
    core::MirrorConfig { codec: "h264".into(), width, height, session }.to_cbor()
}

/// The bytes of a config packet for a stream of `codec` (`"h264"`, `"h265"`, or `"av1"`).
#[uniffi::export]
pub fn mirror_config_codec(codec: String, width: u32, height: u32, session: u32) -> Vec<u8> {
    core::MirrorConfig { codec, width, height, session }.to_cbor()
}

/// What a PC asked to mirror, and how (docs/protocol/mirror.md).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MirrorOptions {
    /// The longer side, in pixels, at most.
    pub max_size: u32,
    pub fps: u32,
    pub bitrate: u32,
    /// The sound too (the screen only).
    pub audio: bool,
    /// 0 for the screen; another for an app window.
    pub session: u32,
    /// The app (package name) to show in a window of its own.
    pub app: Option<String>,
    /// Keep the phone awake while mirroring (`session == 0`).
    pub stay_awake: bool,
    /// Turn the phone's physical screen off while mirroring (`session == 0`, Elevated).
    pub screen_off: bool,
    /// Only the sound, no picture: the PC plays it without a window.
    pub sound_only: bool,
    /// With `sound_only`: only what the apps in windows on that PC play.
    pub apps_only: bool,
    /// The agent on the PC that uses the app: only one this phone's user is
    /// building.
    pub agent: Option<MirrorAgent>,
}

/// The agent an app window is for.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MirrorAgent {
    /// "Claude".
    pub name: String,
    /// Its thread on the PC.
    pub thread: String,
}

/// What an agent on a PC does with an app this phone's user is building
/// (docs/protocol/mirror.md). Places are fractions of its window.
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum AppAct {
    /// Finds an app by its name or package; opens nothing.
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

impl std::fmt::Debug for AppAct {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppAct")
    }
}

impl From<core::AppAct> for AppAct {
    fn from(act: core::AppAct) -> Self {
        match act {
            core::AppAct::Find { app } => Self::Find { app },
            core::AppAct::Look => Self::Look,
            core::AppAct::Tap { x, y, long } => Self::Tap { x, y, long },
            core::AppAct::Type { text } => Self::Type { text },
            core::AppAct::Scroll { x, y, dx, dy } => Self::Scroll { x, y, dx, dy },
            core::AppAct::Back => Self::Back,
            core::AppAct::Log { app } => Self::Log { app },
        }
    }
}

/// Something on the app's picture, as Android describes it to accessibility
/// services. Places are fractions of the picture.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AppElement {
    /// "button", "field", "text"…
    pub role: String,
    pub text: String,
    /// "checked", "focused", "disabled"…, separated by ", ".
    pub state: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// How it went.
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum AppActed {
    Found {
        pkg: String,
        label: String,
    },
    /// The app's picture afterwards (a PNG or a JPEG, at most 900 KiB), and
    /// what's on it, if Android says.
    Picture {
        data: Vec<u8>,
        elements: Vec<AppElement>,
    },
    /// The newest lines of the app's own log.
    Log {
        text: String,
    },
    /// No such app, or not one this phone's user is building; the ones there
    /// are, by name.
    NoApp {
        apps: Vec<String>,
    },
    /// Something else is in front of the app.
    OtherApp,
    /// The app isn't open any more.
    Closed,
    Failed,
}

impl std::fmt::Debug for AppActed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppActed")
    }
}

impl From<AppActed> for core::MirrorActed {
    fn from(acted: AppActed) -> Self {
        use core::AppActError as E;
        match acted {
            AppActed::Found { pkg, label } => {
                Self { app: Some(core::PhoneApp { pkg, label, icon: None }), ..Self::default() }
            }
            AppActed::Picture { data, elements } => Self {
                picture: Some(data),
                elements: elements
                    .into_iter()
                    .map(|e| core::AppElement {
                        role: e.role,
                        text: e.text,
                        state: e.state,
                        x: e.x,
                        y: e.y,
                        w: e.w,
                        h: e.h,
                    })
                    .collect(),
                ..Self::default()
            },
            AppActed::Log { text } => Self { log: Some(text), ..Self::default() },
            AppActed::NoApp { apps } => Self { apps, ..Self::failed(E::NoApp) },
            AppActed::OtherApp => Self::failed(E::OtherApp),
            AppActed::Closed => Self::failed(E::Closed),
            AppActed::Failed => Self::failed(E::Failed),
        }
    }
}

/// An app a PC can open in a window (docs/protocol/mirror.md).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhoneApp {
    /// Package name.
    pub pkg: String,
    pub label: String,
    /// A small PNG icon (at most 8 KiB).
    pub icon: Option<Vec<u8>>,
}

impl std::fmt::Debug for PhoneApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhoneApp").field("pkg", &self.pkg).finish_non_exhaustive()
    }
}

/// The bytes of a config packet for 16-bit PCM sound.
#[uniffi::export]
pub fn mirror_audio_config(rate: u32, channels: u8) -> Vec<u8> {
    core::MirrorAudioConfig { codec: core::MIRROR_PCM.into(), rate, channels }.to_cbor()
}

/// The bytes of a config packet for an H.264 webcam stream
/// (`docs/protocol/webcam.md`); `max_height` is 2160 when the camera in use
/// can stream 4K, else 1080.
#[uniffi::export]
pub fn webcam_config(width: u32, height: u32, camera: String, fps: u32, max_height: u32) -> Vec<u8> {
    core::WebcamConfig { codec: core::WEBCAM_H264.into(), width, height, camera, fps, max_height }.to_cbor()
}

/// A webcam config for a negotiated codec; retain webcam_config for older callers.
#[uniffi::export]
pub fn webcam_config_codec(
    codec: String,
    width: u32,
    height: u32,
    camera: String,
    fps: u32,
    max_height: u32,
) -> Vec<u8> {
    core::WebcamConfig { codec, width, height, camera, fps, max_height }.to_cbor()
}

/// What a PC asked the phone's camera to stream (`docs/protocol/webcam.md`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WebcamOptions {
    /// `"back"` or `"front"`.
    pub camera: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
}
