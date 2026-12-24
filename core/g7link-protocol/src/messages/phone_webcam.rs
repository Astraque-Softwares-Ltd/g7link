// SPDX-License-Identifier: MPL-2.0
//! Phone as webcam (docs/protocol/webcam.md).

use serde::{Deserialize, Serialize};

// ---- Phone as webcam (docs/protocol/webcam.md) ----

/// Phone as microphone (`docs/protocol/mic.md`).
/// Elevated over USB (`docs/protocol/elevated-usb.md`): a phone without
/// wireless debugging asks the PC it's plugged into to start its Elevated
/// helper over USB debugging.
pub mod elevated {
    /// Offered by PCs that can start a USB-connected phone's helper.
    pub const USB: &str = "elevated.usb";
    /// The only package the PC runs anything for.
    pub const PACKAGE: &str = "app.g7link";
    /// The helper the PC starts, with `app_process`.
    pub const HELPER_CLASS: &str = "app.g7link.android.elevated.InputServer";
    /// Grants a request may carry, at most.
    pub const MAX_GRANTS: usize = 8;
}

/// Body of `elevated.usb.start`: start the helper from `apk` with `token`,
/// after running `grants` (each one of the phone's own, see [`is_valid_grant`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevatedUsbStart {
    pub apk: String,
    pub token: String,
    #[serde(default)]
    pub grants: Vec<String>,
    /// The port the phone's Wireless debugging listens on, when it's on: a
    /// PC the phone isn't plugged into connects its adb there (the port
    /// changes each time Wireless debugging turns on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_port: Option<u16>,
}

impl ElevatedUsbStart {
    pub fn is_valid(&self) -> bool {
        is_valid_app_apk(&self.apk)
            && (32..=64).contains(&self.token.len())
            && self.token.bytes().all(|b| b.is_ascii_hexdigit())
            && self.grants.len() <= elevated::MAX_GRANTS
            && self.grants.iter().all(|g| is_valid_grant(g))
            && self.adb_port != Some(0)
    }
}

/// The answer to `elevated.usb.start`: the helper listens on this loopback port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevatedUsbReady {
    pub port: u16,
}

/// Characters a path or command the PC passes to the phone's shell may use:
/// nothing the shell would read as more than a word.
fn is_shell_word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/=~+-:".contains(&b))
}

/// The app's own installed APK (`pm path` gives `/data/app/<...>/base.apk`).
pub fn is_valid_app_apk(apk: &str) -> bool {
    apk.len() <= 512
        && apk.starts_with("/data/app/")
        && apk.ends_with("/base.apk")
        && !apk.contains("..")
        && apk.contains(elevated::PACKAGE)
        && is_shell_word(apk)
}

/// G7 Link's package. Debug builds of the PC app also accept its local
/// test build (`app.g7link.dev`, the `applicationIdSuffix` of a
/// side-by-side build); release builds accept no other package.
pub fn is_own_package(p: &str) -> bool {
    p == elevated::PACKAGE || (cfg!(debug_assertions) && p.strip_prefix(elevated::PACKAGE) == Some(".dev"))
}

/// A grant the phone may ask for itself, and nothing else: a permission or
/// app op for G7 Link's own package, or its own notification listener.
pub fn is_valid_grant(grant: &str) -> bool {
    let words: Vec<&str> = grant.split(' ').collect();
    if !words.iter().all(|w| is_shell_word(w)) {
        return false;
    }
    match words.as_slice() {
        ["pm", "grant", p, perm] => is_own_package(p) && perm.starts_with("android.permission."),
        ["appops", "set", p, op, "allow"] => {
            is_own_package(p) && op.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
        }
        ["cmd", "notification", "allow_dnd", p] => is_own_package(p),
        ["cmd", "notification", "allow_listener", component] => {
            component.split_once('/').is_some_and(|(p, rest)| is_own_package(p) && !rest.is_empty())
        }
        _ => false,
    }
}

pub mod mic {
    /// Offered by phones that stream their microphone.
    pub const STREAM: &str = "mic.stream";
    /// Offered by PCs that take a phone's microphone.
    pub const LISTEN: &str = "mic.listen";
    pub const SERVICE: &str = "mic";
    pub const OP_PCM: &str = "pcm";
    pub const VERSION: u32 = 1;
    /// Stream reset code: the microphone stopped.
    pub const STOPPED: u32 = 13;
}

pub mod webcam {
    /// Offered by phones that stream their camera as a webcam.
    pub const STREAM: &str = "webcam.stream";
    /// Offered by PCs that receive and decode a phone's webcam stream.
    pub const VIEW: &str = "webcam.view";
    /// Receiver can decode HEVC webcam streams. Absence means H.264 only.
    pub const HEVC: &str = "webcam.view.hevc";
    /// Offered by PCs whose virtual camera device (`v4l2loopback`) is available.
    pub const ADDON: &str = "webcam.addon";
    pub const SERVICE: &str = "webcam";
    pub const OP_VIDEO: &str = "video";
    pub const VERSION: u32 = 1;
    /// Stream reset code: webcam stopped.
    pub const STOPPED: u32 = 12;
    pub const H264: &str = "h264";
    pub const H265: &str = "h265";
    pub const CAMERA_BACK: &str = "back";
    pub const CAMERA_FRONT: &str = "front";
}

fn default_webcam_camera() -> String {
    webcam::CAMERA_BACK.to_owned()
}

fn default_webcam_fps() -> u32 {
    30
}

fn default_webcam_bitrate() -> u32 {
    6_000_000
}

/// Body of `webcam.start`: ask a paired phone to stream its camera (or update
/// camera/resolution while already streaming).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebcamStart {
    /// `"back"` or `"front"`.
    #[serde(default = "default_webcam_camera")]
    pub camera: String,
    /// Requested frame width in pixels (e.g. 1280, 1920, 3840).
    pub width: u32,
    /// Requested frame height in pixels (e.g. 720, 1080, 2160).
    pub height: u32,
    /// Target frames per second (`1..=60`).
    #[serde(default = "default_webcam_fps")]
    pub fps: u32,
    /// Target bitrate in bits per second (`100_000..=50_000_000`).
    #[serde(default = "default_webcam_bitrate")]
    pub bitrate: u32,
}

impl Default for WebcamStart {
    fn default() -> Self {
        Self {
            camera: default_webcam_camera(),
            width: 1280,
            height: 720,
            fps: default_webcam_fps(),
            bitrate: default_webcam_bitrate(),
        }
    }
}

impl WebcamStart {
    pub fn is_valid(&self) -> bool {
        (self.camera == webcam::CAMERA_BACK || self.camera == webcam::CAMERA_FRONT)
            && (320..=3840).contains(&self.width)
            && (240..=2160).contains(&self.height)
            && (1..=60).contains(&self.fps)
            && (100_000..=50_000_000).contains(&self.bitrate)
    }
}

/// The format of a webcam stream (a `PacketKind::Config` packet's payload, in CBOR).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebcamConfig {
    /// `"h264"` or `"h265"` (only when the receiver advertises webcam::HEVC).
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// `"back"` or `"front"`.
    #[serde(default = "default_webcam_camera")]
    pub camera: String,
    /// Frames per second.
    #[serde(default = "default_webcam_fps")]
    pub fps: u32,
    /// The highest resolution the camera in use can stream, by its short
    /// side: 2160 when it can do 4K, else 1080. Phones before 0.1.5 don't
    /// say, and fall back to 1080p themselves when asked for 4K it can't do.
    #[serde(default = "default_webcam_max_height")]
    pub max_height: u32,
}

fn default_webcam_max_height() -> u32 {
    2160
}

impl WebcamConfig {
    pub fn to_cbor(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let _ = ciborium::into_writer(self, &mut out);
        out
    }

    pub fn from_cbor(bytes: &[u8]) -> Result<WebcamConfig, crate::ProtocolError> {
        ciborium::from_reader(bytes).map_err(|e| crate::ProtocolError::BadMessage(e.to_string()))
    }

    pub fn is_valid(&self) -> bool {
        matches!(self.codec.as_str(), webcam::H264 | webcam::H265)
            && (1..=8192).contains(&self.width)
            && (1..=8192).contains(&self.height)
            && (self.camera == webcam::CAMERA_BACK || self.camera == webcam::CAMERA_FRONT)
            && (1..=120).contains(&self.fps)
    }
}
