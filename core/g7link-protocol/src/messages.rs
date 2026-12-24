// SPDX-License-Identifier: MPL-2.0
//! Message bodies for protocol v1 (`docs/protocol/v1.md` and the service specs).

use serde::{Deserialize, Serialize};

use crate::{DeviceId, ErrorCode};

/// Message type names (the envelope's `t` field). Every one travels on
/// exactly one lane, which [`crate::lanes::lane_of`] gives
/// (`docs/protocol/v1.md` §9).
///
/// An RPC request's `t` is `<svc>.<op>` of its stream header. Its answer is
/// `part` frames and one `ok` or `error`; there are no typed reply names.
pub mod types {
    // ---- Control ----
    pub const HELLO: &str = "hello";
    pub const HELLO_UPDATE: &str = "hello.update";
    pub const PING: &str = "ping";
    pub const PONG: &str = "pong";
    pub const DEVICE_BATTERY: &str = "device.battery";
    pub const DEVICE_INFO: &str = "device.info";
    pub const DEVICE_UPDATE: &str = "device.update";
    pub const DEVICE_RING: &str = "device.ring";
    pub const DEVICE_RING_STOPPED: &str = "device.ring_stopped";
    /// One way, both directions: how the sender can be reached away from home.
    pub const DEVICE_REACH: &str = "device.reach";
    /// One way, once per session: what the sender knows of the gap before it.
    pub const LINK_REPORT: &str = "link.report";
    /// The sender is about to go away for a reason it knows.
    pub const LINK_BYE: &str = "link.bye";
    pub const PAIR_REVOKE: &str = "pair.revoke";
    pub const BLE_KEY: &str = "ble.key";
    /// Phone to PC: keep a Bluetooth link with me while I renew this.
    pub const BLE_USE: &str = "ble.use";

    // ---- Replies, on the stream of their request, and the stream header ----
    pub const OK: &str = "ok";
    pub const ERROR: &str = "error";
    /// One page of a paged RPC answer; the last page comes as the `ok`.
    pub const PART: &str = "part";
    pub const STREAM: &str = "stream";

    // ---- The pairing ceremony (`g7link-pair/0`), never in a session ----
    pub const PAIR_REQUEST: &str = "pair.request";
    pub const PAIR_ACCEPT: &str = "pair.accept";
    pub const PAIR_COMMIT: &str = "pair.commit";
    pub const PAIR_NONCE: &str = "pair.nonce";
    pub const PAIR_REVEAL: &str = "pair.reveal";
    pub const PAIR_CONFIRM: &str = "pair.confirm";
    pub const PAIR_DONE: &str = "pair.done";

    // ---- The Bluetooth channel only ----
    pub const BLE_OTP: &str = "ble.otp";

    // ---- notify ----
    pub const NOTIFY_SNAPSHOT: &str = "notify.snapshot";
    pub const NOTIFY_POSTED: &str = "notify.posted";
    pub const NOTIFY_REMOVED: &str = "notify.removed";
    pub const NOTIFY_SYNC: &str = "notify.sync";
    /// PC to phone: send nothing until told otherwise, or carry on.
    pub const NOTIFY_HOLD: &str = "notify.hold";
    pub const NOTIFY_DISMISS: &str = "notify.dismiss";
    pub const NOTIFY_ACTION: &str = "notify.action";

    // ---- clip ----
    pub const CLIP_SET: &str = "clip.set";
    /// PC to phone: its clipboard got something new.
    pub const CLIP_CHANGED: &str = "clip.changed";

    // ---- media ----
    pub const MEDIA_STATE: &str = "media.state";
    pub const MEDIA_SYNC: &str = "media.sync";
    pub const MEDIA_COMMAND: &str = "media.command";
    pub const MEDIA_WATCH: &str = "media.watch";
    /// Whether a phone may play its media on a PC over Bluetooth.
    pub const MEDIA_BT: &str = "media.bt";
    pub const MEDIA_ICON: &str = "media.icon";
    pub const MEDIA_FILE: &str = "media.file";
    pub const MEDIA_FILE_META: &str = "media.file.meta";
    pub const MEDIA_ART: &str = "media.art";
    pub const MEDIA_ART_META: &str = "media.art.meta";

    // ---- call ----
    pub const CALL_STATE: &str = "call.state";
    pub const CALL_ACTION: &str = "call.action";
    pub const CALL_LOG: &str = "call.log";
    pub const CALL_LOG_CHANGED: &str = "call.log.changed";
    pub const CALL_DIAL: &str = "call.dial";
    pub const CALL_SIMS: &str = "call.sims";

    // ---- contacts ----
    pub const CONTACTS_LIST: &str = "contacts.list";
    pub const CONTACTS_CHANGED: &str = "contacts.changed";

    // ---- sms ----
    pub const SMS_THREADS: &str = "sms.threads";
    pub const SMS_MESSAGES: &str = "sms.messages";
    pub const SMS_SEND: &str = "sms.send";
    pub const SMS_PART: &str = "sms.part";
    pub const SMS_CHANGED: &str = "sms.changed";

    // ---- photos ----
    pub const PHOTOS_NEW: &str = "photos.new";
    pub const PHOTOS_ALBUMS: &str = "photos.albums";
    pub const PHOTOS_LIST: &str = "photos.list";
    pub const PHOTOS_THUMBS: &str = "photos.thumbs";
    pub const PHOTOS_GET: &str = "photos.get";
    pub const PHOTOS_CHANGED: &str = "photos.changed";
    pub const PHOTOS_DELETE: &str = "photos.delete";

    // ---- storage ----
    pub const STORAGE_LIST: &str = "storage.list";
    pub const STORAGE_READ: &str = "storage.read";
    pub const STORAGE_READ_META: &str = "storage.read.meta";
    pub const STORAGE_WRITE: &str = "storage.write";
    pub const STORAGE_WRITE_ACCEPT: &str = "storage.write.accept";
    pub const STORAGE_WRITE_DONE: &str = "storage.write.done";
    pub const STORAGE_MKDIR: &str = "storage.mkdir";
    pub const STORAGE_RENAME: &str = "storage.rename";
    pub const STORAGE_DELETE: &str = "storage.delete";
    pub const STORAGE_CHANGED: &str = "storage.changed";

    // ---- files ----
    pub const FILES_RESUME: &str = "files.resume";
    pub const FILES_CANCEL: &str = "files.cancel";

    // ---- pc ----
    pub const PC_POWER: &str = "pc.power";
    pub const PC_WAKE_INFO: &str = "pc.wake.info";
    pub const PC_WAKE_RELAY: &str = "pc.wake.relay";
    pub const PC_CAPTURE_SHOT: &str = "pc.capture.shot";
    pub const PC_CAPTURE_RECORD_START: &str = "pc.capture.record.start";
    pub const PC_CAPTURE_RECORD_STOP: &str = "pc.capture.record.stop";
    pub const PC_CAPTURE_PROMPT: &str = "pc.capture.prompt";
    pub const PC_CAPTURE_RECORD_ENDED: &str = "pc.capture.record.ended";

    // ---- link, task ----
    pub const LINK_OPEN: &str = "link.open";
    pub const TASK_NOTIFY: &str = "task.notify";

    // ---- toggles ----
    pub const TOGGLES_STATE: &str = "toggles.state";
    pub const TOGGLES_SET: &str = "toggles.set";

    // ---- deck ----
    pub const DECK_LAYOUT: &str = "deck.layout";
    pub const DECK_STATE: &str = "deck.state";
    pub const DECK_PRESS: &str = "deck.press";
    pub const DECK_AUDIO_SET: &str = "deck.audio.set";

    // ---- input ----
    pub const INPUT_EVENT: &str = "input.event";
    pub const INPUT_CHECK: &str = "input.check";
    pub const INPUT_TEXT_FOCUS: &str = "input.text_focus";
    pub const INPUT_TEXT_WATCH: &str = "input.text_watch";
    pub const INPUT_TEXT_STATE: &str = "input.text_state";
    pub const INPUT_APP_ICON: &str = "input.app_icon";

    // ---- mirror ----
    pub const MIRROR_START: &str = "mirror.start";
    pub const MIRROR_STOP: &str = "mirror.stop";
    pub const MIRROR_POWER: &str = "mirror.power";
    pub const MIRROR_SOUND: &str = "mirror.sound";
    /// Phone to PC: numbers about the sound it sends.
    pub const MIRROR_SOUND_STATS: &str = "mirror.sound_stats";
    pub const MIRROR_KEYFRAME: &str = "mirror.keyframe";
    pub const MIRROR_RESIZE: &str = "mirror.resize";
    pub const MIRROR_INPUT: &str = "mirror.input";
    pub const MIRROR_APPS: &str = "mirror.apps";
    pub const MIRROR_ACT: &str = "mirror.act";
    pub const MIRROR_NOTICE: &str = "mirror.notice";
    pub const MIRROR_CLOCK: &str = "mirror.clock";

    // ---- webcam, mic ----
    pub const WEBCAM_START: &str = "webcam.start";
    pub const WEBCAM_STOP: &str = "webcam.stop";
    pub const WEBCAM_KEYFRAME: &str = "webcam.keyframe";
    pub const MIC_START: &str = "mic.start";
    pub const MIC_STOP: &str = "mic.stop";

    // ---- camera (Continuity Camera) ----
    pub const CAMERA_CAPTURE_REQUEST: &str = "camera.capture.request";
    pub const CAMERA_CAPTURE_CANCEL: &str = "camera.capture.cancel";

    // ---- elevated ----
    pub const ELEVATED_USB_START: &str = "elevated.usb.start";
    /// PC → phone, no reply: the PC is ready to try `elevated.usb.start` again.
    pub const ELEVATED_USB_RETRY: &str = "elevated.usb.retry";

    // ---- agent ----
    pub const AGENT_CATALOG: &str = "agent.catalog";
    pub const AGENT_THREADS: &str = "agent.threads";
    pub const AGENT_START: &str = "agent.start";
    pub const AGENT_THREAD: &str = "agent.thread";
    pub const AGENT_SEND: &str = "agent.send";
    pub const AGENT_CANCEL: &str = "agent.cancel";
    pub const AGENT_READ: &str = "agent.read";
    pub const AGENT_WATCH: &str = "agent.watch";
    pub const AGENT_ANSWER: &str = "agent.answer";
    pub const AGENT_EVENT: &str = "agent.event";
    pub const AGENT_ASK: &str = "agent.ask";
    pub const AGENT_ASKED: &str = "agent.asked";
    pub const AGENT_SESSIONS: &str = "agent.sessions";
    pub const AGENT_SESSION: &str = "agent.session";
    pub const AGENT_SESSION_READ: &str = "agent.session.read";
    pub const AGENT_SESSION_WATCH: &str = "agent.session.watch";
    pub const AGENT_SESSION_ITEM: &str = "agent.session.item";
    pub const AGENT_SESSION_CONTINUE: &str = "agent.session.continue";
    pub const AGENT_EXPORT: &str = "agent.export";
    pub const AGENT_EXPORT_META: &str = "agent.export.meta";
    pub const AGENT_CONFIGURE: &str = "agent.configure";
    pub const AGENT_QUEUE: &str = "agent.queue";
    pub const AGENT_QUESTION: &str = "agent.question";
    pub const AGENT_QUESTIONED: &str = "agent.questioned";
    pub const AGENT_REPLY: &str = "agent.reply";
    pub const AGENT_IMPLEMENT: &str = "agent.implement";
    pub const AGENT_FILES: &str = "agent.files";
    pub const AGENT_COMMANDS: &str = "agent.commands";
    pub const AGENT_DRAFT_GET: &str = "agent.draft.get";
    pub const AGENT_DRAFT_SET: &str = "agent.draft.set";
    pub const AGENT_DRAFT: &str = "agent.draft";
    pub const AGENT_IMAGE_META: &str = "agent.image.meta";
    pub const AGENT_IMAGE: &str = "agent.image";
    pub const AGENT_IMAGE_THUMB: &str = "agent.image.thumb";
    pub const AGENT_IMAGE_THUMB_META: &str = "agent.image.thumb.meta";
    // ---- agent: history and undo (docs/protocol/agents.md §6) ----
    pub const AGENT_TURNS: &str = "agent.turns";
    pub const AGENT_DIFF_FILES: &str = "agent.diff.files";
    pub const AGENT_DIFF_PATCH: &str = "agent.diff.patch";
    pub const AGENT_SEARCH: &str = "agent.search";
    pub const AGENT_MARK: &str = "agent.mark";
    pub const AGENT_RENAME: &str = "agent.rename";
    pub const AGENT_FORK: &str = "agent.fork";
    pub const AGENT_REWIND_PREVIEW: &str = "agent.rewind.preview";
    pub const AGENT_REWIND_APPLY: &str = "agent.rewind.apply";
    pub const AGENT_REWIND_UNDO: &str = "agent.rewind.undo";
    pub const AGENT_FOUND: &str = "agent.found";
    pub const AGENT_FOUND_PREVIEW: &str = "agent.found.preview";
    pub const AGENT_IMPORT: &str = "agent.import";
    pub const AGENT_TURN: &str = "agent.turn";
    pub const AGENT_CUT: &str = "agent.cut";
    pub const AGENT_IMPORT_PROGRESS: &str = "agent.import.progress";
    // ---- agent: presence (docs/protocol/agents.md §7) ----
    pub const AGENT_PRESENCE: &str = "agent.presence";
    pub const AGENT_VIEWING: &str = "agent.viewing";
    // ---- agent: source control (docs/protocol/agents.md §8) ----
    pub const AGENT_GIT_STATUS: &str = "agent.git.status";
    pub const AGENT_GIT_PATCH: &str = "agent.git.patch";
    pub const AGENT_GIT_REVIEW: &str = "agent.git.review";
    pub const AGENT_GIT_COMMIT: &str = "agent.git.commit";
    pub const AGENT_GIT_PUSH: &str = "agent.git.push";
    pub const AGENT_GIT_FETCH: &str = "agent.git.fetch";
    pub const AGENT_GIT_BRANCHES: &str = "agent.git.branches";
    pub const AGENT_GIT_SWITCH: &str = "agent.git.switch";
    pub const AGENT_GIT_JOB: &str = "agent.git.job";
    pub const AGENT_PR_VIEW: &str = "agent.pr.view";
    pub const AGENT_PR_CREATE: &str = "agent.pr.create";
    pub const AGENT_PR_LIST: &str = "agent.pr.list";
    pub const AGENT_WRITE: &str = "agent.write";
    pub const AGENT_GIT: &str = "agent.git";
    pub const AGENT_GIT_PROGRESS: &str = "agent.git.progress";
    // ---- agent: reply on the PC (docs/protocol/agents.md §9) ----
    pub const AGENT_SESSION_REPLY: &str = "agent.session.reply";
    // ---- agent: move to G7 (docs/protocol/agents.md §9.1) ----
    pub const AGENT_SESSION_MOVE: &str = "agent.session.move";
    /// New thread in any folder (`docs/protocol/agents.md` §15).
    pub const AGENT_PLACES: &str = "agent.places";
    pub const AGENT_FOLDER_ADD: &str = "agent.folder.add";
    pub const AGENT_FOLDER_PROMPT: &str = "agent.folder.prompt";
    // ---- agent: hand-off (docs/protocol/agents.md §10) ----
    pub const AGENT_HANDOFF: &str = "agent.handoff";
    pub const AGENT_HANDOFF_OPEN: &str = "agent.handoff.open";
    // ---- agent: the phone beside the PC (docs/protocol/agents.md §11) ----
    pub const AGENT_BESIDE: &str = "agent.beside";
    // ---- agent: project scripts (docs/protocol/agents.md §12) ----
    pub const AGENT_SCRIPT_RUN: &str = "agent.script.run";
    pub const AGENT_SCRIPT_STOP: &str = "agent.script.stop";
    pub const AGENT_SCRIPT_RUNS: &str = "agent.script.runs";
    pub const AGENT_SCRIPT_OUTPUT: &str = "agent.script.output";
    pub const AGENT_SCRIPT: &str = "agent.script";
    // ---- agent: pull request detail (docs/protocol/agents.md §13) ----
    pub const AGENT_PR_DETAIL: &str = "agent.pr.detail";
    pub const AGENT_PR_DIFF: &str = "agent.pr.diff";
}

/// What kind of device this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Phone,
    Tablet,
    Desktop,
    Laptop,
    #[serde(other)]
    Unknown,
}

/// A device's power level (see PLAN.md §4.6). Desktops report `NotApplicable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerLevel {
    Basic,
    Assist,
    Elevated,
    #[serde(rename = "n/a")]
    NotApplicable,
    /// Unknown values (e.g. from a newer peer) are treated as Basic.
    #[serde(other)]
    Unknown,
}

impl PowerLevel {
    /// The level to use for capability decisions.
    pub fn effective(self) -> PowerLevel {
        match self {
            PowerLevel::Unknown => PowerLevel::Basic,
            other => other,
        }
    }
}

/// Limits for measured display geometry (`DeviceInfo.screen`, protocol §5.1).
pub mod screen_limits {
    pub const VERSION: u32 = 1;
    pub const MIN_ASPECT: f32 = 0.2;
    pub const MAX_ASPECT: f32 = 5.0;
    pub const MAX_CORNER_RADIUS: f32 = 0.5;
    pub const MAX_CUTOUTS: usize = 8;
    pub const MAX_CUTOUT_PATH_BYTES: usize = 4096;
}

fn approx_eq_f32(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a - b).abs() <= 1e-5
}

fn round_norm(v: f32) -> f32 {
    (v * 10000.0).round() / 10000.0
}

/// Normalized `[0.0, 1.0]` bounding rectangle on the upright portrait display.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PartialEq for ScreenRect {
    fn eq(&self, other: &Self) -> bool {
        approx_eq_f32(self.x, other.x)
            && approx_eq_f32(self.y, other.y)
            && approx_eq_f32(self.w, other.w)
            && approx_eq_f32(self.h, other.h)
    }
}
impl Eq for ScreenRect {}

impl ScreenRect {
    pub fn sanitized(self) -> Option<Self> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.w.is_finite()
            || !self.h.is_finite()
            || self.w <= 0.0
            || self.h <= 0.0
        {
            return None;
        }
        let x = round_norm(self.x.clamp(0.0, 1.0));
        let y = round_norm(self.y.clamp(0.0, 1.0));
        let w = round_norm(self.w.clamp(0.0, (1.0 - x).max(0.0)));
        let h = round_norm(self.h.clamp(0.0, (1.0 - y).max(0.0)));
        (w > 0.0 && h > 0.0).then_some(Self { x, y, w, h })
    }
}

/// Normalized rounded-corner radii `[tl, tr, br, bl]` as fractions of upright screen width (`0.0..=0.5`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ScreenCorners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl PartialEq for ScreenCorners {
    fn eq(&self, other: &Self) -> bool {
        approx_eq_f32(self.tl, other.tl)
            && approx_eq_f32(self.tr, other.tr)
            && approx_eq_f32(self.br, other.br)
            && approx_eq_f32(self.bl, other.bl)
    }
}
impl Eq for ScreenCorners {}

impl ScreenCorners {
    pub fn sanitized(self) -> Option<Self> {
        if !self.tl.is_finite() || !self.tr.is_finite() || !self.br.is_finite() || !self.bl.is_finite() {
            return None;
        }
        Some(Self {
            tl: round_norm(self.tl.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
            tr: round_norm(self.tr.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
            br: round_norm(self.br.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
            bl: round_norm(self.bl.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
        })
    }
}

/// Measured front-display geometry of a phone or tablet (`DeviceInfo.screen`, protocol §5.1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenShape {
    /// Schema version (currently `1`).
    pub v: u32,
    /// Upright display aspect ratio (`width / height`, e.g. `0.45` for 9:20).
    pub aspect: f32,
    /// Measured corner radii as fractions of screen width (`Display.getRoundedCorner()` on API 31+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<ScreenCorners>,
    /// Measured cutout bounding boxes (`DisplayCutout.getBoundingRects()`, normalized `0.0..=1.0`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutouts: Vec<ScreenRect>,
    /// Measured cutout vector path (`DisplayCutout.getCutoutPath()` on API 31+, normalized SVG path in `0.0..=1.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout_path: Option<String>,
}

impl PartialEq for ScreenShape {
    fn eq(&self, other: &Self) -> bool {
        self.v == other.v
            && approx_eq_f32(self.aspect, other.aspect)
            && self.corners == other.corners
            && self.cutouts == other.cutouts
            && self.cutout_path == other.cutout_path
    }
}
impl Eq for ScreenShape {}

impl ScreenShape {
    pub fn sanitized(self) -> Option<Self> {
        if self.v != screen_limits::VERSION
            || !self.aspect.is_finite()
            || !(screen_limits::MIN_ASPECT..=screen_limits::MAX_ASPECT).contains(&self.aspect)
        {
            return None;
        }
        let cutout_path = self.cutout_path.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.len() > screen_limits::MAX_CUTOUT_PATH_BYTES {
                return None;
            }
            let valid_chars = trimmed.chars().all(|c| {
                c.is_ascii_digit()
                    || c.is_ascii_whitespace()
                    || matches!(
                        c,
                        'M' | 'L'
                            | 'H'
                            | 'V'
                            | 'C'
                            | 'S'
                            | 'Q'
                            | 'T'
                            | 'A'
                            | 'Z'
                            | 'm'
                            | 'l'
                            | 'h'
                            | 'v'
                            | 'c'
                            | 's'
                            | 'q'
                            | 't'
                            | 'a'
                            | 'z'
                            | '.'
                            | '-'
                            | '+'
                            | ','
                    )
            });
            valid_chars.then(|| trimmed.to_owned())
        });
        let cutouts = self
            .cutouts
            .into_iter()
            .filter_map(ScreenRect::sanitized)
            .take(screen_limits::MAX_CUTOUTS)
            .collect();
        Some(Self {
            v: screen_limits::VERSION,
            aspect: round_norm(self.aspect),
            corners: self.corners.and_then(ScreenCorners::sanitized),
            cutouts,
            cutout_path,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub kind: DeviceKind,
    pub os: String,
    pub os_ver: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Optional ARGB seed color for Material You sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
    /// Optional measured front-display geometry for phones/tablets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenShape>,
    /// Identifies the physical device across app reinstalls (a new identity key each
    /// time), so a re-paired device replaces its old entry instead of appearing twice.
    /// A salted hash, never the raw platform ID; see `install_id_from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_id: Option<String>,
    /// A phone's or tablet's maker, a token from a closed list
    /// ([`crate::marks::maker_token`]), so the PC can show the maker's logo.
    /// A receiver keeps only a listed token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// A Linux PC's distribution, a token from a closed list
    /// ([`crate::marks::distro_token`]), so the phone can show its logo. A
    /// receiver keeps only a listed token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distro: Option<String>,
}

/// A device's name or model, at most, in characters.
pub const MAX_DEVICE_NAME_CHARS: usize = 64;
/// A device's OS name or version, at most, in characters.
pub const MAX_DEVICE_OS_CHARS: usize = 32;

/// `text` without control characters or the invisible marks that reorder
/// text (a name could otherwise show reversed or disguised), cut to
/// `max_chars` and trimmed.
fn clean_device_text(text: &str, max_chars: usize) -> String {
    let is_direction_mark = |c: char| matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let clean: String =
        text.chars().filter(|c| !c.is_control() && !is_direction_mark(*c)).take(max_chars).collect();
    clean.trim().to_owned()
}

impl DeviceInfo {
    /// What another device says about itself, made safe to store and show.
    pub fn sanitized(mut self) -> Self {
        self.name = clean_device_text(&self.name, MAX_DEVICE_NAME_CHARS);
        self.os = clean_device_text(&self.os, MAX_DEVICE_OS_CHARS);
        self.os_ver = clean_device_text(&self.os_ver, MAX_DEVICE_OS_CHARS);
        self.model =
            self.model.map(|m| clean_device_text(&m, MAX_DEVICE_NAME_CHARS)).filter(|m| !m.is_empty());
        self.screen = self.screen.and_then(ScreenShape::sanitized);
        self.install_id = self.install_id.filter(|id| is_valid_install_id(id));
        // Never a name to build a path or a resource name from: a listed token or nothing.
        self.maker = self.maker.filter(|token| crate::marks::is_maker(token));
        self.distro = self.distro.filter(|token| crate::marks::is_distro(token));
        self
    }
}

/// Length of an install ID in hex characters (128 bits).
pub const INSTALL_ID_LEN: usize = 32;

/// Whether `id` is a well-formed install ID: lowercase hex, [`INSTALL_ID_LEN`] long.
pub fn is_valid_install_id(id: &str) -> bool {
    id.len() == INSTALL_ID_LEN && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Body of `hello` (`docs/protocol/v1.md` §6). `proto` must equal
/// [`crate::PROTOCOL_VERSION`]: there is no negotiation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub proto: u32,
    pub app: String,
    pub device: DeviceInfo,
    #[serde(default)]
    pub caps: Vec<String>,
    pub power: PowerLevel,
    /// The sender's LocalSend certificate fingerprint, when it answers
    /// LocalSend, so the receiver can leave it out of its LocalSend nearby
    /// list: it's reached as a paired device already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub localsend: Option<String>,
}

impl Hello {
    /// [`Hello::localsend`] when it looks like a certificate fingerprint
    /// (hex, as LocalSend writes a SHA-256), else nothing.
    pub fn localsend_fingerprint(&self) -> Option<&str> {
        self.localsend
            .as_deref()
            .filter(|f| (16..=128).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_hexdigit()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<PowerLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    /// Sender's monotonic clock in milliseconds.
    pub ts: u64,
}

/// Echoes the `ts` of the matching ping.
pub type Pong = Ping;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battery {
    pub level: u8,
    pub charging: bool,
    /// "ac", "usb" or "wireless".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugged: Option<String>,
    /// Estimated minutes until full when charging (`BatteryManager.computeChargeTimeRemaining()`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_in: Option<u16>,
    /// Cellular signal strength in bars (`0..=4`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_bars: Option<u8>,
    /// Cellular network generation/type (`"5G"`, `"LTE"`, `"4G"`, `"3G"`, `"2G"`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_type: Option<String>,
    /// Wi-Fi signal strength in bars (`0..=4`), if connected to Wi-Fi and known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_bars: Option<u8>,
}

impl Battery {
    pub fn sanitized(mut self) -> Self {
        self.level = self.level.min(100);
        if !self.charging {
            self.full_in = None;
        } else if let Some(mins) = self.full_in
            && (mins == 0 || mins > 24 * 60)
        {
            self.full_in = None;
        }
        self.cell_bars = self.cell_bars.map(|b| b.min(4));
        self.cell_type =
            clean_text(self.cell_type.map(|s| s.chars().filter(|c| !c.is_control()).collect()), 8);
        self.wifi_bars = self.wifi_bars.map(|b| b.min(4));
        self.plugged = self.plugged.filter(|p| matches!(p.as_str(), "ac" | "usb" | "wireless"));
        self
    }
}

/// Limits for `device.reach`.
pub mod reach {
    /// Tailnet socket addresses in one message at most.
    pub const MAX_ADDRS: usize = 4;
}

/// Body of `device.reach`: how the sender can be reached away from its home
/// network.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceReach {
    /// The sender's own tailnet socket addresses (`"100.78.127.19:7718"`,
    /// `"[fd7a:115c:a1e0::1]:7718"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tailnet: Vec<String>,
    /// Whether the sender connects through relays (its Away mode is on).
    #[serde(default)]
    pub away: bool,
}

/// Never prints addresses in logs (protocol v1 §11).
impl std::fmt::Debug for DeviceReach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceReach").field("tailnet", &self.tailnet.len()).field("away", &self.away).finish()
    }
}

impl DeviceReach {
    /// At most [`reach::MAX_ADDRS`] addresses, each a socket address with a
    /// port.
    pub fn is_valid(&self) -> bool {
        self.tailnet.len() <= reach::MAX_ADDRS && self.tailnet.iter().all(|a| parse_reach_addr(a).is_some())
    }

    /// The addresses that parse, deduplicated, at most [`reach::MAX_ADDRS`].
    pub fn addrs(&self) -> Vec<std::net::SocketAddr> {
        let mut addrs = Vec::new();
        for addr in self.tailnet.iter().filter_map(|a| parse_reach_addr(a)) {
            if !addrs.contains(&addr) {
                addrs.push(addr);
                if addrs.len() >= reach::MAX_ADDRS {
                    break;
                }
            }
        }
        addrs
    }
}

fn parse_reach_addr(s: &str) -> Option<std::net::SocketAddr> {
    s.parse::<std::net::SocketAddr>().ok().filter(|a| a.port() != 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ring {
    pub on: bool,
    /// Identifies a request across reconnects. Older peers only read `on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingStopped {
    pub token: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: ErrorCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<String>,
}

/// First frame of every non-control stream (`t = "stream"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHeader {
    pub svc: String,
    pub op: String,
    pub v: u32,
}

impl StreamHeader {
    /// The header of `svc`'s lane.
    pub fn lane(svc: &str) -> Self {
        StreamHeader { svc: svc.to_owned(), op: crate::lanes::OP_LANE.to_owned(), v: crate::lanes::VERSION }
    }

    /// The header of an RPC stream for `svc/op`.
    pub fn rpc(svc: &str, op: &str) -> Self {
        StreamHeader { svc: svc.to_owned(), op: op.to_owned(), v: crate::lanes::VERSION }
    }
}

/// An empty body (`{}`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {}

// ---- Pairing (protocol §9) ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    pub device: DeviceInfo,
    #[serde(with = "serde_bytes")]
    pub proof: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairAccept {
    pub device: DeviceInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairCommit {
    pub device: DeviceInfo,
    #[serde(with = "serde_bytes")]
    pub c: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairNonce {
    pub device: DeviceInfo,
    #[serde(rename = "nB", with = "serde_bytes")]
    pub n_b: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairReveal {
    #[serde(rename = "nA", with = "serde_bytes")]
    pub n_a: Vec<u8>,
}

// ---- Notifications (docs/protocol/notifications.md) ----

/// Size limits from the notifications spec (§2); senders and receivers both
/// enforce them with [`Notification::sanitized`].
pub mod notify_limits {
    pub const KEY_BYTES: usize = 256;
    pub const ACTION_ID_BYTES: usize = 64;
    pub const TITLE_CHARS: usize = 256;
    pub const TEXT_CHARS: usize = 4096;
    pub const ACTION_TITLE_CHARS: usize = 64;
    pub const ACTIONS: usize = 5;
    pub const ICON_BYTES: usize = 64 * 1024;
    pub const IMAGE_BYTES: usize = 160 * 1024;
    pub const SNAPSHOT_ITEMS: usize = 100;
    pub const LIVE_VERSION: u32 = 1;
    pub const CHIP_CHARS: usize = 32;
    pub const SEGMENTS: usize = 16;
    pub const POINTS: usize = 16;
    pub const CONVERSATION_VERSION: u32 = 1;
    pub const CONVERSATION_MESSAGES: usize = 25;
    pub const SENDER_CHARS: usize = 128;
    pub const AVATAR_BYTES: usize = 16 * 1024;
    /// A conversation's ID: 1 to this many bytes of `[A-Za-z0-9_-]`.
    pub const CONVERSATION_ID_BYTES: usize = 64;
}

fn default_live_v() -> u32 {
    notify_limits::LIVE_VERSION
}

fn default_conversation_v() -> u32 {
    notify_limits::CONVERSATION_VERSION
}

/// One segment of a segmented progress bar (`Notification.ProgressStyle.Segment` on Android 16+).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSegment {
    /// Relative length of this segment (`> 0`).
    pub length: u32,
    /// Optional RGB/ARGB color; `None` when using the default theme color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

/// One milestone point along a progress bar (`Notification.ProgressStyle.Point` on Android 16+).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivePoint {
    /// Position along `0..=max`.
    pub position: u32,
    /// Optional RGB/ARGB color; `None` when using the default theme color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

/// Live Update metadata on a mirrored notification (`docs/protocol/notifications.md` §2.2).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationLive {
    /// Schema version (currently `1`).
    #[serde(default = "default_live_v")]
    pub v: u32,
    /// Current progress (`0..=max`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u32>,
    /// Maximum progress (`> 0` when determinate progress is present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
    /// True when progress is indeterminate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub indeterminate: bool,
    /// Short critical status pill text (`Notification.getShortCriticalText()`, e.g. `"5 min"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chip: Option<String>,
    /// Optional segments of an Android 16 `ProgressStyle` bar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<LiveSegment>,
    /// Optional milestone points along an Android 16 `ProgressStyle` bar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<LivePoint>,
    /// True when the notification shows a live elapsed/countdown timer (`EXTRA_SHOW_CHRONOMETER`)
    /// relative to `Notification.when` (Unix milliseconds).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chronometer: bool,
    /// True when the chronometer counts down toward `Notification.when` (`EXTRA_CHRONOMETER_COUNT_DOWN`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub countdown: bool,
}

impl Default for NotificationLive {
    fn default() -> Self {
        Self {
            v: notify_limits::LIVE_VERSION,
            progress: None,
            max: None,
            indeterminate: false,
            chip: None,
            segments: Vec::new(),
            points: Vec::new(),
            chronometer: false,
            countdown: false,
        }
    }
}

/// Never prints `chip` text in logs (protocol v1 §11).
impl std::fmt::Debug for NotificationLive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationLive")
            .field("v", &self.v)
            .field("has_chip", &self.chip.is_some())
            .field("progress", &self.progress)
            .field("max", &self.max)
            .field("indeterminate", &self.indeterminate)
            .field("segments", &self.segments.len())
            .field("points", &self.points.len())
            .field("chronometer", &self.chronometer)
            .field("countdown", &self.countdown)
            .finish()
    }
}

impl NotificationLive {
    /// Applies limits and drops unknown schema versions (`v != 1`) or empty metadata.
    pub fn sanitized(mut self) -> Option<Self> {
        use notify_limits::*;
        if self.v != LIVE_VERSION {
            return None;
        }
        self.chip =
            clean_text(self.chip.map(|s| s.chars().filter(|c| !c.is_control()).collect()), CHIP_CHARS);
        self.segments.retain(|s| s.length > 0);
        self.segments.truncate(SEGMENTS);
        self.points.truncate(POINTS);
        if self.indeterminate {
            self.progress = None;
            self.max = None;
            self.segments.clear();
            self.points.clear();
        } else {
            if !self.segments.is_empty() && self.max.unwrap_or(0) == 0 {
                let sum = self.segments.iter().map(|s| s.length).fold(0u32, u32::saturating_add);
                if sum > 0 {
                    self.max = Some(sum);
                }
            }
            if self.max == Some(0) {
                self.max = None;
                self.progress = None;
            }
            if let Some(max) = self.max {
                self.progress = Some(self.progress.unwrap_or(0).min(max));
                self.points.retain(|p| p.position <= max);
            } else {
                self.progress = None;
                self.points.clear();
            }
        }
        if !self.chronometer {
            self.countdown = false;
        }
        if self.progress.is_none()
            && self.max.is_none()
            && !self.indeterminate
            && self.chip.is_none()
            && self.segments.is_empty()
            && self.points.is_empty()
            && !self.chronometer
        {
            return None;
        }
        Some(self)
    }
}

/// One message in a `Notification.MessagingStyle` conversation (`docs/protocol/notifications.md` §2.3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationChatMessage {
    /// Sender display name (`None` when sent by the phone's user).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// Message text.
    pub text: String,
    /// Message timestamp, Unix milliseconds.
    pub time: i64,
    /// True when sent by the phone's user (`MessagingStyle.user` or `Person == null`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub self_sent: bool,
    /// Optional sender avatar (JPEG/PNG, at most [`notify_limits::AVATAR_BYTES`]).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub avatar: Option<Vec<u8>>,
}

/// Never prints sender names or message text (protocol v1 §11).
impl std::fmt::Debug for NotificationChatMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationChatMessage")
            .field("time", &self.time)
            .field("self_sent", &self.self_sent)
            .field("has_avatar", &self.avatar.is_some())
            .finish_non_exhaustive()
    }
}

/// `Notification.MessagingStyle` conversation metadata on a mirrored notification (`docs/protocol/notifications.md` §2.3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationConversation {
    /// Schema version (currently `1`).
    #[serde(default = "default_conversation_v")]
    pub v: u32,
    /// The phone's ID for the conversation, when the app gave it one: 1 to
    /// [`notify_limits::CONVERSATION_ID_BYTES`] bytes of `[A-Za-z0-9_-]`. It
    /// names the conversation over its title (see [`crate::chat_identity`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Conversation title (group name or 1:1 contact name), without a message
    /// count once sanitized.
    pub title: String,
    /// True when `MessagingStyle.isGroupConversation` is true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
    /// Conversation or contact avatar (JPEG/PNG, at most [`notify_limits::AVATAR_BYTES`]).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub avatar: Option<Vec<u8>>,
    /// Messages in chronological order (oldest first, at most [`notify_limits::CONVERSATION_MESSAGES`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<NotificationChatMessage>,
}

/// Never prints conversation title, ID or messages (protocol v1 §11).
impl std::fmt::Debug for NotificationConversation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationConversation")
            .field("v", &self.v)
            .field("has_id", &self.id.is_some())
            .field("group", &self.group)
            .field("messages", &self.messages.len())
            .field("has_avatar", &self.avatar.is_some())
            .finish_non_exhaustive()
    }
}

impl NotificationConversation {
    /// Applies limits, drops a malformed `id` and the count in the title
    /// ([`crate::chat_identity::strip_count`]), and drops unknown schema
    /// versions (`v != 1`) or empty conversations.
    pub fn sanitized(mut self) -> Option<Self> {
        use notify_limits::*;
        if self.v != CONVERSATION_VERSION {
            return None;
        }
        self.id = self.id.filter(|id| crate::chat_identity::is_conversation_id(id));
        let title = crate::chat_identity::strip_count(&self.title).to_owned();
        self.title = clean_text(Some(title), TITLE_CHARS)?;
        if self.avatar.as_ref().is_some_and(|a| a.is_empty() || a.len() > AVATAR_BYTES) {
            self.avatar = None;
        }
        let mut cleaned = Vec::with_capacity(self.messages.len().min(CONVERSATION_MESSAGES));
        let skip = self.messages.len().saturating_sub(CONVERSATION_MESSAGES);
        for mut m in self.messages.into_iter().skip(skip) {
            let Some(text) = clean_text(Some(m.text), TEXT_CHARS) else {
                continue;
            };
            m.text = text;
            m.sender = if m.self_sent { None } else { clean_text(m.sender, SENDER_CHARS) };
            if m.avatar.as_ref().is_some_and(|a| a.is_empty() || a.len() > AVATAR_BYTES) {
                m.avatar = None;
            }
            cleaned.push(m);
        }
        if cleaned.is_empty() {
            return None;
        }
        self.messages = cleaned;
        Some(self)
    }
}

/// A button on a notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationAction {
    /// Opaque to the PC.
    pub id: String,
    pub title: String,
    /// Takes text: shown as an inline reply field.
    #[serde(default)]
    pub reply: bool,
}

/// A phone notification, as mirrored to a PC.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    /// The phone's ID for it.
    pub key: String,
    /// Package name, e.g. "com.whatsapp".
    pub app: String,
    /// User-visible app name.
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Secondary line, e.g. a conversation or account name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// When it was posted, Unix milliseconds.
    pub when: i64,
    #[serde(default)]
    pub actions: Vec<NotificationAction>,
    /// Arrived without sound or pop-up on the phone.
    #[serde(default)]
    pub silent: bool,
    /// The phone won't let it be dismissed (ongoing, or marked no-clear):
    /// Clear all leaves it, and it has no dismiss of its own. Phones before
    /// this field say nothing, which reads as dismissable.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ongoing: bool,
    /// The app's icon (PNG), sent with an app's first notification per
    /// session.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub icon: Option<Vec<u8>>,
    /// A picture it shows (a photo in a message, a big picture), JPEG.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub image: Option<Vec<u8>>,
    /// Live Update metadata (ongoing progress, timer, or Android 16 Live Update).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<NotificationLive>,
    /// `Notification.MessagingStyle` conversation metadata (RCS, WhatsApp, Telegram, Signal, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<NotificationConversation>,
}

/// Never prints content: notification text must not reach logs (protocol
/// v1 §11).
impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification")
            .field("app", &self.app)
            .field("actions", &self.actions.len())
            .field("silent", &self.silent)
            .field("live", &self.live.is_some())
            .field("conversation", &self.conversation.is_some())
            .finish_non_exhaustive()
    }
}

fn truncate_chars(s: &mut String, max: usize) {
    if let Some((cut, _)) = s.char_indices().nth(max) {
        s.truncate(cut);
    }
}

fn clean_text(s: Option<String>, max: usize) -> Option<String> {
    let mut s = s?.trim().to_owned();
    truncate_chars(&mut s, max);
    (!s.is_empty()).then_some(s)
}

impl Notification {
    /// Applies the spec's limits: truncates text, drops extra actions,
    /// oversized icons and malformed actions. `None` if the notification
    /// can't be shown at all (no key, or neither a title nor a text).
    pub fn sanitized(mut self) -> Option<Notification> {
        use notify_limits::*;
        if self.key.is_empty() || self.key.len() > KEY_BYTES {
            return None;
        }
        self.title = clean_text(self.title, TITLE_CHARS);
        self.text = clean_text(self.text, TEXT_CHARS);
        self.sub = clean_text(self.sub, TITLE_CHARS);
        self.live = self.live.and_then(NotificationLive::sanitized);
        self.conversation = self.conversation.and_then(NotificationConversation::sanitized);
        if self.title.is_none() && self.text.is_none() && self.conversation.is_none() {
            return None;
        }
        if self.title.is_none()
            && let Some(conv) = &self.conversation
        {
            self.title = Some(conv.title.clone());
        }
        if self.text.is_none()
            && let Some(conv) = &self.conversation
            && let Some(last) = conv.messages.last()
        {
            self.text = Some(last.text.clone());
        }
        truncate_chars(&mut self.app, TITLE_CHARS);
        truncate_chars(&mut self.app_name, TITLE_CHARS);
        self.actions.retain_mut(|a| {
            truncate_chars(&mut a.title, ACTION_TITLE_CHARS);
            !a.id.is_empty() && a.id.len() <= ACTION_ID_BYTES && !a.title.trim().is_empty()
        });
        self.actions.truncate(ACTIONS);
        if self.icon.as_ref().is_some_and(|i| i.is_empty() || i.len() > ICON_BYTES) {
            self.icon = None;
        }
        if self.image.as_ref().is_some_and(|i| i.is_empty() || i.len() > IMAGE_BYTES) {
            self.image = None;
        }
        Some(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifySnapshot {
    pub items: Vec<Notification>,
    /// The phone holds more notifications than `items` carries (the item cap
    /// or the size budget cut it), so what's missing may still be showing.
    pub truncated: bool,
}

/// Body of `notify.hold`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyHold {
    pub held: bool,
}

/// Body of `notify.removed` and `notify.dismiss`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyKey {
    pub key: String,
}

/// Body of `notify.action`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyAction {
    pub key: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

impl std::fmt::Debug for NotifyAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifyAction").field("action", &self.action).finish_non_exhaustive()
    }
}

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

// ---- Actions (docs/protocol/actions.md) ----

/// Body of `pc.power`: `lock` or `sleep`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcPower {
    pub action: String,
}

/// The longest link sent, in bytes.
pub const LINK_MAX_BYTES: usize = 4096;

/// Constants and limits for Wake-on-LAN (`docs/protocol/actions.md` §2.3).
pub mod wake {
    /// Offered by PCs that share their adapter addresses (`pc.wake.info`).
    pub const CAP: &str = "pc.wake";
    /// Maximum hardware addresses in a `pc.wake.info` message.
    pub const MAX_ADAPTERS: usize = 8;
    /// Maximum directed subnet broadcast addresses in a `pc.wake.info` message.
    pub const MAX_BROADCASTS: usize = 16;
    /// Size of a standard Wake-on-LAN magic packet (`6 + 16 * 6`).
    pub const MAGIC_PACKET_BYTES: usize = 102;
    /// Standard UDP ports for Wake-on-LAN magic packets.
    pub const DEFAULT_PORTS: &[u16] = &[9, 7];
}

/// Parses a 6-byte hardware (MAC) address written as `"aa:bb:cc:dd:ee:ff"` or
/// `"AA-BB-CC-DD-EE-FF"`. Rejects all-zero (`00:00:00:00:00:00`) and broadcast
/// (`ff:ff:ff:ff:ff:ff`) addresses.
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let s = s.trim();
    let sep = if s.contains(':') { ':' } else { '-' };
    let mut bytes = [0u8; 6];
    let mut parts = s.split(sep);
    for slot in &mut bytes {
        let part = parts.next()?;
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *slot = u8::from_str_radix(part, 16).ok()?;
    }
    // A multicast address (first octet's low bit set) is no adapter's own.
    if parts.next().is_some() || bytes == [0; 6] || bytes[0] & 1 == 1 {
        return None;
    }
    Some(bytes)
}

/// Formats a 6-byte hardware (MAC) address as lowercase `"aa:bb:cc:dd:ee:ff"`.
pub fn format_mac(mac: &[u8; 6]) -> String {
    format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5])
}

/// Builds the standard 102-byte Wake-on-LAN magic packet: 6 bytes of `0xFF`
/// followed by `mac` repeated 16 times.
pub fn magic_packet(mac: &[u8; 6]) -> [u8; wake::MAGIC_PACKET_BYTES] {
    let mut pkt = [0xffu8; wake::MAGIC_PACKET_BYTES];
    for i in 0..16 {
        let start = 6 + i * 6;
        pkt[start..start + 6].copy_from_slice(mac);
    }
    pkt
}

/// Computes the directed IPv4 subnet broadcast address (`ip | !mask`) from an
/// adapter's IPv4 address and on-link prefix length (`1..=30`). Rejects
/// unspecified, loopback, link-local (`169.254.0.0/16`), multicast and
/// broadcast addresses.
pub fn ipv4_broadcast(ip: std::net::Ipv4Addr, prefix_len: u8) -> Option<std::net::Ipv4Addr> {
    if !(1..=30).contains(&prefix_len)
        || ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
    {
        return None;
    }
    let mask = u32::MAX << (32 - u32::from(prefix_len));
    let bcast = std::net::Ipv4Addr::from(u32::from(ip) | !mask);
    (!bcast.is_unspecified() && !bcast.is_loopback() && !bcast.is_multicast()).then_some(bcast)
}

fn parse_wake_broadcast(s: &str) -> Option<std::net::Ipv4Addr> {
    let ip: std::net::Ipv4Addr = s.trim().parse().ok()?;
    if ip.is_unspecified() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() {
        return None;
    }
    Some(ip)
}

/// Body of `pc.wake.info` (`docs/protocol/actions.md` §2.3): the PC's
/// wake-capable adapter MAC addresses and directed subnet broadcast addresses.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcWakeInfo {
    /// Hardware addresses (`"aa:bb:cc:dd:ee:ff"`), preferred adapter first.
    /// Empty when the user turned `pc_actions` off for this phone.
    #[serde(default)]
    pub macs: Vec<String>,
    /// Directed IPv4 subnet broadcast addresses (e.g. `"192.168.1.255"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broadcasts: Vec<String>,
}

/// Never prints hardware or IP addresses in logs (protocol v1 §11).
impl std::fmt::Debug for PcWakeInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcWakeInfo")
            .field("macs", &self.macs.len())
            .field("broadcasts", &self.broadcasts.len())
            .finish()
    }
}

impl PcWakeInfo {
    pub fn is_valid(&self) -> bool {
        self.macs.len() <= wake::MAX_ADAPTERS
            && self.broadcasts.len() <= wake::MAX_BROADCASTS
            && self.macs.iter().all(|m| parse_mac(m).is_some())
            && self.broadcasts.iter().all(|b| parse_wake_broadcast(b).is_some())
    }

    /// Normalizes MAC addresses to lowercase `"aa:bb:cc:dd:ee:ff"`, filters out
    /// invalid entries, deduplicates preserving order, and enforces protocol
    /// bounds.
    pub fn sanitized(self) -> Self {
        let mut macs = Vec::new();
        for m in self.macs {
            if let Some(bytes) = parse_mac(&m) {
                let norm = format_mac(&bytes);
                if !macs.contains(&norm) {
                    macs.push(norm);
                    if macs.len() >= wake::MAX_ADAPTERS {
                        break;
                    }
                }
            }
        }
        if macs.is_empty() {
            return Self::default();
        }
        let mut broadcasts = Vec::new();
        for b in self.broadcasts {
            if let Some(ip) = parse_wake_broadcast(&b) {
                let norm = ip.to_string();
                if !broadcasts.contains(&norm) {
                    broadcasts.push(norm);
                    if broadcasts.len() >= wake::MAX_BROADCASTS {
                        break;
                    }
                }
            }
        }
        Self { macs, broadcasts }
    }

    /// Encodes as `"mac1,mac2|bcast1,bcast2"` for the `peers.wake_info` column.
    pub fn to_storage_string(&self) -> String {
        let clean = self.clone().sanitized();
        if clean.macs.is_empty() {
            String::new()
        } else {
            format!("{}|{}", clean.macs.join(","), clean.broadcasts.join(","))
        }
    }

    /// Decodes from the `peers.wake_info` column (`None` when empty or invalid).
    pub fn from_storage_str(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let (macs_part, bcasts_part) = s.split_once('|').unwrap_or((s, ""));
        let info = Self {
            macs: macs_part.split(',').filter(|p| !p.is_empty()).map(str::to_owned).collect(),
            broadcasts: bcasts_part.split(',').filter(|p| !p.is_empty()).map(str::to_owned).collect(),
        }
        .sanitized();
        (!info.macs.is_empty()).then_some(info)
    }
}

/// Relayed Wake-on-LAN request (`pc.wake.relay`): sent to an online paired peer on
/// the target LAN asking it to broadcast a UDP magic packet for `mac`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeRelay {
    pub mac: [u8; 6],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<String>,
}

/// Whether a phone may play its media on a PC over Bluetooth
/// (`media.bt`, docs/protocol/media.md §5): the sender's `bt_media`
/// toggle for the receiver, which keeps the same unless its own changed at
/// the same time or later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioBtMedia {
    pub on_pc: bool,
    /// When the toggle was changed, in Unix ms by the sender's clock. Absent
    /// (older versions): it counts as changed when it arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_ms: Option<u64>,
}

/// The secret a PC shares with a paired phone for Bluetooth (`ble.key`,
/// docs/protocol/bluetooth.md): the phone recognises the PC's beacon by it.
/// Sent by the PC on every session, so a phone that lost it gets it again.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleKey {
    #[serde(with = "serde_bytes")]
    pub secret: Vec<u8>,
    /// The PC's Bluetooth address, `AA:BB:CC:DD:EE:FF`, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bt_addr: Option<String>,
}

impl std::fmt::Debug for BleKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BleKey").field("bt_addr", &self.bt_addr).finish_non_exhaustive()
    }
}

impl BleKey {
    /// The secret, when it's the right size.
    pub fn secret(&self) -> Option<[u8; crate::ble::LINK_SECRET_LEN]> {
        self.secret.as_slice().try_into().ok()
    }

    /// The address, when it's well formed.
    pub fn bt_addr(&self) -> Option<&str> {
        self.bt_addr.as_deref().filter(|a| is_bt_addr(a))
    }
}

/// A one-time code a phone saw in a notification, sent to a PC over the
/// Bluetooth link (`ble.otp`) when they share no network; the notification
/// itself isn't sent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleOtp {
    pub code: String,
    /// The app or sender it came from, for the PC's toast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl std::fmt::Debug for BleOtp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BleOtp").field("source", &self.source).finish_non_exhaustive()
    }
}

impl BleOtp {
    /// 4 to 12 letters, digits or dashes, from a source of at most 64 bytes.
    pub fn is_valid(&self) -> bool {
        (4..=12).contains(&self.code.len())
            && self.code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && self.source.as_ref().is_none_or(|s| s.len() <= 64)
    }
}

/// Whether `addr` is a Bluetooth address: six hex pairs joined by colons.
pub fn is_bt_addr(addr: &str) -> bool {
    addr.len() == 17
        && addr.bytes().enumerate().all(|(i, b)| if i % 3 == 2 { b == b':' } else { b.is_ascii_hexdigit() })
}

/// Body of `ble.use` (phone → PC, over the session or the Bluetooth link,
/// docs/protocol/bluetooth.md §4.5): keep a Bluetooth link with this phone
/// while it renews this (`on`), or stop. `ask` lets the PC ask its user when
/// its `ble_link` toggle is off for the phone. `wait`: the phone isn't looking
/// for the PC now (its network does, or it looked lately), so the PC opens no
/// connect window. A PC before 0.1.36 doesn't know it and may open one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleUse {
    pub on: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wait: bool,
}

/// Where a phone's `ble.use` stands on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BleUseState {
    /// The link with this phone is up and held.
    Linked,
    /// Held: the PC can be connected to now.
    Open,
    /// The PC's user is being asked.
    Asking,
    /// The PC can't serve a link (no adapter that serves GATT, Bluetooth
    /// off), or the phone can't use one.
    Unavailable,
    /// Another phone holds the PC's one link.
    Busy,
    /// Not held: the PC's user said no, the toggle is off, or the phone
    /// asked to stop. Unknown values (from a newer PC) read as this.
    #[serde(other)]
    Off,
}

/// Reply to `ble.use`: where it stands and, while held, for how many
/// seconds the hold lasts unless renewed. With `open`, a PC from 0.1.14 also
/// says for how many seconds its connect window for the phone stays open
/// (`window`; 0: there's none now) and, with none, in how many seconds a
/// renewal can open one again (`retry`, left out when the phone said `wait`).
/// An older PC sends neither, and a phone then looks for the window as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleUseReply {
    pub state: BleUseState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<u32>,
}

impl BleUseReply {
    /// A reply that says only `state`.
    pub fn new(state: BleUseState) -> Self {
        Self { state, lease: None, window: None, retry: None }
    }

    /// Whether the PC has a connect window open for the phone now: `None`
    /// when it doesn't say (an older PC, or a state other than `open`).
    pub fn window_open(&self) -> Option<bool> {
        self.window.map(|secs| secs > 0)
    }
}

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

mod sound_stats;
pub use sound_stats::MirrorSoundStats;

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

// ---- Screenshots and recordings of a PC (docs/protocol/pc-capture.md) ----

pub mod pc_capture {
    /// Offered by PCs that take screenshots and record their screen for a paired phone.
    pub const CAP: &str = "pc.capture";
    /// `msg` of a `denied` answer: the PC's `pc_mirror` toggle for the phone is off.
    pub const OFF: &str = "off";
    /// `msg` of a `denied` answer: the PC's session is locked.
    pub const LOCKED: &str = "locked";
    /// `msg` of a `denied` answer: the person at the PC dismissed its screen-sharing dialog.
    pub const DECLINED: &str = "declined";
    /// `msg` of a `denied` answer: the PC's `files` toggle for the phone is off, so the
    /// file can't go to it.
    pub const FILES_OFF: &str = "files_off";
    /// The longest recording, in seconds: the PC stops one there.
    pub const MAX_RECORD_SECS: u64 = 30 * 60;
}

/// The answer to `pc.capture.shot` and `pc.capture.record.stop`,
/// and the file in `pc.capture.record.ended`. The file itself comes as an ordinary
/// transfer (`docs/protocol/files.md`) with this ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcCaptureResult {
    /// The transfer's ID.
    pub transfer: String,
    /// The file's name.
    pub name: String,
}

impl PcCaptureResult {
    pub fn is_valid(&self) -> bool {
        is_valid_transfer_id(&self.transfer) && is_valid_file_name(&self.name)
    }
}

/// `pc.capture.record.ended`: the PC stopped a recording the phone started, on its
/// own (its user, a lock, the length limit). `file` is the recording on its way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcCaptureRecordEnded {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PcCaptureResult>,
}

// ---- Continuity Camera (docs/protocol/v1.md §14) ----

pub mod continuity_camera {
    /// Offered by phones that can capture a still photo or scan a document on request.
    pub const CAPTURE: &str = "camera.capture";
    /// Offered by PCs that can request and receive Continuity Camera captures.
    pub const RECEIVE: &str = "camera.continuity";

    /// The `stream` header's `svc` for a Continuity Camera result upload.
    pub const SERVICE: &str = "camera";
    /// The `stream` header's `op` for sending a captured photo or scanned document.
    pub const OP_RESULT: &str = "result";
    pub const VERSION: u32 = 1;

    /// Stream frame type sent before the raw image bytes on a `camera` / `result` stream.
    pub const RESULT_META: &str = "camera.capture.meta";

    /// Capture mode string values.
    pub const MODE_PHOTO: &str = "photo";
    pub const MODE_SCAN: &str = "scan";

    /// Maximum image payload size for a Continuity Camera capture (32 MiB).
    pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
    /// Maximum length of a request ID in bytes.
    pub const MAX_ID_BYTES: usize = 64;
    /// Maximum length of a file name in bytes.
    pub const MAX_NAME_BYTES: usize = 255;
}

/// Mode requested for a Continuity Camera capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CameraCaptureMode {
    /// Capture a single high-resolution photo.
    Photo,
    /// Capture and perspective-crop / contrast-enhance a document scan.
    Scan,
}

impl CameraCaptureMode {
    /// Wire/display string (`"photo"` or `"scan"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Photo => continuity_camera::MODE_PHOTO,
            Self::Scan => continuity_camera::MODE_SCAN,
        }
    }

    /// Parses `"photo"` or `"scan"` (case-insensitive).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            continuity_camera::MODE_PHOTO => Some(Self::Photo),
            continuity_camera::MODE_SCAN => Some(Self::Scan),
            _ => None,
        }
    }
}

/// `camera.capture.request`: PC asks a paired phone to open its camera UI and capture a photo or scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraCaptureRequest {
    pub request_id: String,
    pub mode: CameraCaptureMode,
}

/// The answer to `camera.capture.request`: the phone launched the capture UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraCaptureOk {
    pub request_id: String,
}

/// `camera.capture.cancel`: Either side cancels an in-flight capture request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraCaptureCancel {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `camera.capture.meta`: Header frame sent on a `camera` / `result` stream before the raw image bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraCaptureResultMeta {
    pub request_id: String,
    pub mode: CameraCaptureMode,
    pub file_name: String,
    /// `"image/jpeg"` or `"image/png"`.
    pub mime: String,
    pub size: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

// ---- Messages (docs/protocol/sms.md) ----

pub mod sms {
    /// Offered by phones that share their text messages.
    pub const READ: &str = "sms.read";
    /// Offered by phones that send texts when a PC asks.
    pub const SEND: &str = "sms.send";
    /// Offered by PCs that show text messages.
    pub const SHOW: &str = "sms.show";
    /// Most conversations or messages in one answer.
    pub const MAX_PAGE: u32 = 100;
    /// A text sent from a PC: at most this many bytes.
    pub const MAX_SEND_BYTES: usize = 8 * 1024;
    /// At most this many recipients.
    pub const MAX_RECIPIENTS: usize = 20;
    /// A picture in a message, fetched with `sms.part`: at most this many bytes.
    pub const MAX_PART_BYTES: usize = 900 * 1024;
    /// Most image attachments in one `sms.send` message.
    pub const MAX_ATTACHMENTS: usize = 1;
    /// An image sent with `sms.send` (MMS): at most this many bytes.
    pub const MAX_ATTACHMENT_BYTES: usize = MAX_PART_BYTES;
    /// A contact's photo with a conversation: a JPEG of at most this many bytes.
    pub const MAX_PHOTO_BYTES: usize = 16 * 1024;

    /// Whether a text can be sent to an address.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ReplyKind {
        /// A phone number (or an email address, for MMS).
        Phone,
        /// A short code ("22141"): texts reach it, and may be charged.
        ShortCode,
        /// A sender name ("M-PESA") or anything else no text can reach.
        NoReply,
    }

    /// What `address` is, for sending it a text: names never take replies,
    /// 3 to 6 digits are a short code, 7 digits or more a phone number.
    pub fn reply_kind(address: &str) -> ReplyKind {
        if address.contains('@') {
            return ReplyKind::Phone;
        }
        let plain: String =
            address.chars().filter(|&c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')' | '.')).collect();
        if plain.chars().any(char::is_alphabetic) {
            return ReplyKind::NoReply;
        }
        let (plus, number) = match plain.strip_prefix('+') {
            Some(rest) => (true, rest),
            None => (false, plain.as_str()),
        };
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return ReplyKind::NoReply;
        }
        match number.len() {
            7.. => ReplyKind::Phone,
            3..=6 if !plus => ReplyKind::ShortCode,
            _ => ReplyKind::NoReply,
        }
    }
}

/// A conversation, as `sms.threads` lists it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThread {
    pub id: String,
    /// The other people's numbers (more than one: a group).
    pub addresses: Vec<String>,
    /// Their contact names, in the same order (empty when not a contact).
    #[serde(default)]
    pub names: Vec<String>,
    /// The latest message's text (or a description, like "Photo").
    #[serde(default)]
    pub snippet: String,
    /// The latest message, in Unix milliseconds.
    pub date: i64,
    /// Unread messages.
    #[serde(default)]
    pub unread: u32,
    /// The contact's photo (one-person conversations), a JPEG.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
}

/// Never prints numbers, names or text (protocol v1 §11).
impl std::fmt::Debug for SmsThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsThread")
            .field("id", &self.id)
            .field("people", &self.addresses.len())
            .field("unread", &self.unread)
            .finish_non_exhaustive()
    }
}

/// A picture (or other attachment) in a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsPart {
    /// Fetched with `sms.part`.
    pub id: String,
    pub mime: String,
    #[serde(default)]
    pub size: u64,
}

/// A message in a conversation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessage {
    pub id: String,
    pub thread: String,
    /// Who sent it (incoming), or the recipient (sent).
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub body: String,
    /// Unix milliseconds.
    pub date: i64,
    /// Sent from this phone (false: received).
    #[serde(default)]
    pub outgoing: bool,
    /// For sent messages: `sent`, `pending` or `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<SmsPart>,
}

/// Never prints numbers or text (protocol v1 §11).
impl std::fmt::Debug for SmsMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsMessage")
            .field("id", &self.id)
            .field("thread", &self.thread)
            .field("outgoing", &self.outgoing)
            .field("parts", &self.parts.len())
            .finish_non_exhaustive()
    }
}

/// Body of `sms.threads`: the latest conversations, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThreadsGet {
    pub limit: u32,
}

/// Answer to `sms.threads`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThreads {
    pub threads: Vec<SmsThread>,
    /// The phone's default SMS app (package name), so a PC can show its icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// Body of `sms.messages`: a conversation's messages before `before`
/// (Unix milliseconds; the latest when missing), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessagesGet {
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    pub limit: u32,
}

/// Answer to `sms.messages`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessages {
    pub messages: Vec<SmsMessage>,
}

/// An image attachment sent with `sms.send` (MMS).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsAttachment {
    /// `"image/jpeg"` or `"image/png"`.
    pub mime: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

impl std::fmt::Debug for SmsAttachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsAttachment").field("mime", &self.mime).field("bytes", &self.data.len()).finish()
    }
}

impl SmsAttachment {
    pub fn is_valid(&self) -> bool {
        matches!(
            self.mime.as_str(),
            "image/jpeg"
                | "image/png"
                | "image/gif"
                | "image/webp"
                | "audio/mp4"
                | "audio/m4a"
                | "audio/aac"
                | "audio/mpeg"
                | "audio/ogg"
                | "audio/wav"
                | "audio/amr"
                | "audio/3gpp"
        ) && !self.data.is_empty()
            && self.data.len() <= sms::MAX_ATTACHMENT_BYTES
    }
}

/// Body of `sms.send`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsSend {
    pub to: Vec<String>,
    #[serde(default)]
    pub body: String,
    /// Optional image attachment(s) to send as MMS.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<SmsAttachment>,
}

/// Never prints numbers or text (protocol v1 §11).
impl std::fmt::Debug for SmsSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsSend")
            .field("to", &self.to.len())
            .field("bytes", &self.body.len())
            .field("attachments", &self.attachments.len())
            .finish()
    }
}

impl SmsSend {
    pub fn is_valid(&self) -> bool {
        (1..=sms::MAX_RECIPIENTS).contains(&self.to.len())
            && self.to.iter().all(|a| (1..=64).contains(&a.trim().len()))
            && self.to.iter().all(|a| sms::reply_kind(a) != sms::ReplyKind::NoReply)
            && (!self.body.trim().is_empty() || !self.attachments.is_empty())
            && self.body.len() <= sms::MAX_SEND_BYTES
            && self.attachments.len() <= sms::MAX_ATTACHMENTS
            && self.attachments.iter().all(SmsAttachment::is_valid)
    }
}

/// Body of `sms.part`: send this attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsPartGet {
    pub id: String,
}

/// Answer to `sms.part`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsPartData {
    pub mime: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

impl std::fmt::Debug for SmsPartData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmsPartData").field("mime", &self.mime).field("bytes", &self.data.len()).finish()
    }
}

/// Body of `sms.changed`: messages changed in this conversation (or in
/// any, when missing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsChanged {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

// ---- Calls (docs/protocol/calls.md) ----

pub mod calls {
    /// Offered by phones that report their calls.
    pub const STATE: &str = "call.state";
    /// Offered by phones that answer and decline calls when a PC asks.
    pub const CONTROL: &str = "call.control";
    /// Offered by PCs that show calls.
    pub const SHOW: &str = "call.show";
    /// Offered by phones that control a call in progress (mute, speaker,
    /// hold, keypad) when a PC asks.
    pub const IN_CALL: &str = "call.incall";
    /// Offered by phones that list recent calls from the call log.
    pub const LOG: &str = "call.log";
    /// Offered by phones that place calls (or open the dialer) when a PC asks.
    pub const DIAL: &str = "call.dial";
    /// Offered by phones that list their SIMs (`call.sims`) and dial on the
    /// one a PC picks (`call.dial`'s `sim`).
    pub const SIMS: &str = "call.sims";
    /// Most SIMs (phone accounts that place calls) in one answer.
    pub const MAX_SIMS: usize = 8;
    /// A caller's photo: a JPEG of at most this many bytes.
    pub const MAX_PHOTO_BYTES: usize = 64 * 1024;
    /// A contact's photo on a call log entry: a JPEG of at most this many bytes.
    pub const MAX_LOG_PHOTO_BYTES: usize = 16 * 1024;
    /// Most call log entries in one answer.
    pub const MAX_LOG_PAGE: u32 = 100;
    pub const MAX_ID_BYTES: usize = 64;
    pub const MAX_TEXT_BYTES: usize = 256;

    pub const RINGING: &str = "ringing";
    pub const ACTIVE: &str = "active";
    pub const ENDED: &str = "ended";

    pub const DIR_INCOMING: &str = "incoming";
    pub const DIR_OUTGOING: &str = "outgoing";
    pub const DIR_MISSED: &str = "missed";
    pub const DIR_REJECTED: &str = "rejected";

    pub const ANSWER: &str = "answer";
    pub const DECLINE: &str = "decline";
    pub const SILENCE: &str = "silence";
    pub const MUTE: &str = "mute";
    pub const UNMUTE: &str = "unmute";
    pub const SPEAKER: &str = "speaker";
    pub const EARPIECE: &str = "earpiece";
    pub const HOLD: &str = "hold";
    pub const UNHOLD: &str = "unhold";
    /// A keypad tone: `digit` is one of `0`-`9`, `*`, `#`.
    pub const DTMF: &str = "dtmf";
    pub const VOLUME_UP: &str = "volume_up";
    pub const VOLUME_DOWN: &str = "volume_down";
}

/// A call in progress, as the phone controls it (with `call.incall`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallControls {
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub speaker: bool,
    #[serde(default)]
    pub held: bool,
    /// The call can be put on hold.
    #[serde(default)]
    pub can_hold: bool,
}

/// Body of `call.state`: a call on the phone started ringing, was
/// answered, or ended.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallState {
    /// The phone's ID for this call, the same in each of its messages.
    pub id: String,
    /// `ringing`, `active` or `ended`.
    pub state: String,
    /// Incoming (false: the phone's user made the call).
    #[serde(default = "yes")]
    pub incoming: bool,
    /// The caller's number, when the phone knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// The contact's name, when the number is a contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The contact's photo (JPEG), with `ringing` only.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
    /// With `ended`: it rang and nobody answered.
    #[serde(default)]
    pub missed: bool,
    /// With `active`: when it was answered, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// With `active`, when the phone controls the call: its mute, speaker
    /// and hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<CallControls>,
}

fn yes() -> bool {
    true
}

/// Never prints the number, name or photo (protocol v1 §11).
impl std::fmt::Debug for CallState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallState")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("incoming", &self.incoming)
            .field("missed", &self.missed)
            .finish_non_exhaustive()
    }
}

impl CallState {
    pub fn is_valid(&self) -> bool {
        let text_ok = |t: &Option<String>| t.as_ref().is_none_or(|t| t.len() <= calls::MAX_TEXT_BYTES);
        (1..=calls::MAX_ID_BYTES).contains(&self.id.len())
            && [calls::RINGING, calls::ACTIVE, calls::ENDED].contains(&self.state.as_str())
            && text_ok(&self.number)
            && text_ok(&self.name)
            && self.photo.as_ref().is_none_or(|p| p.len() <= calls::MAX_PHOTO_BYTES)
    }
}

/// Body of `call.action`: answer, decline or silence a ringing call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallAction {
    pub id: String,
    pub action: String,
    /// With `dtmf`: the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digit: Option<String>,
}

/// Whether `digit` is a keypad key (`0`-`9`, `*`, `#`).
pub fn is_dtmf_digit(digit: &str) -> bool {
    digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit() || c == '*' || c == '#')
}

/// One call in the phone's call history (`call.log`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogEntry {
    pub id: String,
    /// Who called, or who was called (empty when withheld).
    #[serde(default)]
    pub number: String,
    /// The contact's name, when the number is a contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `incoming`, `outgoing`, `missed` or `rejected`.
    pub direction: String,
    /// When the call started, in Unix milliseconds.
    pub date: i64,
    /// Seconds on the call (`0` when missed or not answered).
    #[serde(default)]
    pub duration: u32,
    /// The contact's photo (JPEG, at most 16 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
}

/// Never prints the number, name or photo (protocol v1 §11).
impl std::fmt::Debug for CallLogEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallLogEntry")
            .field("id", &self.id)
            .field("direction", &self.direction)
            .field("duration", &self.duration)
            .finish_non_exhaustive()
    }
}

/// Body of `call.log`: recent calls before `before` (Unix milliseconds; the
/// latest when missing), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogGet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    pub limit: u32,
}

/// Answer to `call.log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLog {
    pub entries: Vec<CallLogEntry>,
}

/// Body of `call.log.changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogChanged {}

/// Body of `call.dial`: ask the phone to call `number`, on the SIM `sim`
/// (an `id` from `call.sims`) when given. Phones from before `sim` ignore it
/// and use their own default.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallDial {
    pub number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim: Option<String>,
}

/// Never prints the number (protocol v1 §11).
impl std::fmt::Debug for CallDial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallDial").field("bytes", &self.number.len()).field("sim", &self.sim).finish()
    }
}

impl CallDial {
    pub fn is_valid(&self) -> bool {
        !self.number.trim().is_empty()
            && self.number.len() <= calls::MAX_TEXT_BYTES
            && !self.number.chars().any(char::is_control)
            && self.sim.as_deref().is_none_or(is_valid_sim_id)
    }
}

fn is_valid_sim_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= calls::MAX_ID_BYTES && !id.chars().any(char::is_control)
}

/// One way the phone places calls (`call.sims`): a SIM, or a calling app
/// such as a SIP account. `label` is what Android shows ("SIM 1 · Airtel").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSim {
    pub id: String,
    pub label: String,
}

/// Answer to `call.sims` (an empty body asks): the phone's SIMs, and the
/// one it uses without asking, if it has one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSims {
    pub sims: Vec<CallSim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

impl CallSims {
    pub fn is_valid(&self) -> bool {
        self.sims.len() <= calls::MAX_SIMS
            && self.sims.iter().all(|s| {
                is_valid_sim_id(&s.id)
                    && s.label.len() <= calls::MAX_TEXT_BYTES
                    && !s.label.chars().any(char::is_control)
            })
            && self.default.as_deref().is_none_or(|d| self.sims.iter().any(|s| s.id == d))
    }
}

// ---- Contacts (docs/protocol/contacts.md) ----

pub mod contacts {
    /// Offered by phones that share their contacts.
    pub const READ: &str = "contacts.read";
    /// Offered by PCs that show contacts.
    pub const SHOW: &str = "contacts.show";
    /// Most contacts in one answer.
    pub const MAX_PAGE: u32 = 200;
    /// A search query: at most this many bytes.
    pub const MAX_QUERY_BYTES: usize = 256;
    /// Most phone numbers on one contact.
    pub const MAX_NUMBERS: usize = 16;
    /// A contact's photo: a JPEG of at most this many bytes.
    pub const MAX_PHOTO_BYTES: usize = 16 * 1024;
}

/// One phone number on a contact.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactNumber {
    pub number: String,
    /// Optional type/label, e.g. `"mobile"`, `"home"`, `"work"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Never prints the number or label (protocol v1 §11).
impl std::fmt::Debug for ContactNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContactNumber").finish_non_exhaustive()
    }
}

/// A contact on the phone (`contacts.list`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub numbers: Vec<ContactNumber>,
    /// Favorite / starred on the phone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starred: bool,
    /// Small JPEG thumbnail (at most 16 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
}

/// Never prints the name, numbers or photo (protocol v1 §11).
impl std::fmt::Debug for Contact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contact")
            .field("id", &self.id)
            .field("numbers", &self.numbers.len())
            .field("starred", &self.starred)
            .finish_non_exhaustive()
    }
}

/// Body of `contacts.list` request.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsListGet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: u32,
    pub limit: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Never prints the search query (protocol v1 §11).
impl std::fmt::Debug for ContactsListGet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContactsListGet")
            .field("has_query", &self.query.is_some())
            .field("offset", &self.offset)
            .field("limit", &self.limit)
            .finish()
    }
}

/// Answer to `contacts.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsList {
    pub contacts: Vec<Contact>,
}

/// Body of `contacts.changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsChanged {}

// ---- Photos (docs/protocol/photos.md) ----

pub mod photos {
    /// Offered by phones that announce new photos (and can read them).
    pub const READ: &str = "photos.read";
    /// Offered by PCs that show announced photos and the phone's gallery.
    pub const SHOW: &str = "photos.show";
    /// A photo's ID: at most this many bytes.
    pub const MAX_ID_BYTES: usize = 64;
    /// A preview or thumbnail: a JPEG of at most this many bytes.
    pub const MAX_THUMB_BYTES: usize = 96 * 1024;
    /// Most items in one `photos.list` answer.
    pub const MAX_PAGE: u32 = 200;
    /// Most thumbnails requested in one `photos.thumbs` batch.
    pub const MAX_THUMB_BATCH: usize = 24;
    /// Most full items requested in one `photos.get` transfer.
    pub const MAX_GET_ITEMS: usize = 200;
}

/// Body of `photos.new`: a photo or screenshot just appeared on the phone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoNew {
    /// The phone's ID for it; asks for the photo with `photos.get`.
    pub id: String,
    pub name: String,
    pub size: u64,
    /// When it was taken, in Unix seconds.
    pub taken: i64,
    /// A screenshot rather than a photo.
    #[serde(default)]
    pub screenshot: bool,
    /// A small JPEG preview.
    #[serde(with = "serde_bytes")]
    pub thumb: Vec<u8>,
}

/// Never prints the name or picture (protocol v1 §11).
impl std::fmt::Debug for PhotoNew {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoNew")
            .field("id", &self.id)
            .field("size", &self.size)
            .field("screenshot", &self.screenshot)
            .field("thumb", &self.thumb.len())
            .finish_non_exhaustive()
    }
}

impl PhotoNew {
    pub fn is_valid(&self) -> bool {
        is_valid_photo_id(&self.id)
            && is_valid_file_name(&self.name)
            && self.thumb.len() <= photos::MAX_THUMB_BYTES
    }
}

/// Whether a photo ID is 1-64 printable ASCII characters without path separators or `..`.
pub fn is_valid_photo_id(id: &str) -> bool {
    (1..=photos::MAX_ID_BYTES).contains(&id.len())
        && !id.contains("..")
        && id.bytes().all(|b| b.is_ascii_graphic() && b != b'/' && b != b'\\')
}

/// One album on the phone (in the `photos.albums` answer).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoAlbum {
    /// Album bucket identifier on the phone.
    pub id: String,
    /// Display name, e.g. `"Camera"`, `"Screenshots"`.
    pub name: String,
    /// Number of photos and videos in the album.
    pub count: u32,
    /// Newest item's ID, for its cover thumbnail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

/// Never prints the album's name (protocol v1 §11).
impl std::fmt::Debug for PhotoAlbum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoAlbum").field("id", &self.id).field("count", &self.count).finish_non_exhaustive()
    }
}

/// Body of `photos.albums` request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoAlbumsGet {}

/// Answer to `photos.albums` (paged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoAlbumsList {
    #[serde(default)]
    pub albums: Vec<PhotoAlbum>,
}

/// Body of `photos.list`: photos and videos on the phone (or in `album`),
/// newest first, after the item at (`before`, `before_id`) when given (the
/// last item of the previous page), else from the latest.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoListGet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The previous page's last `date` (Unix milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    /// The previous page's last `id`, so items sharing its date aren't
    /// skipped or repeated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_id: Option<String>,
    pub limit: u32,
}

impl std::fmt::Debug for PhotoListGet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoListGet")
            .field("has_album", &self.album.is_some())
            .field("before", &self.before)
            .field("before_id", &self.before_id)
            .field("limit", &self.limit)
            .finish()
    }
}

/// One photo or video in the `photos.list` answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoItem {
    pub id: String,
    pub name: String,
    /// When it was taken (Unix milliseconds), or else when it was saved.
    pub date: i64,
    pub size: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Video duration in milliseconds (`None` for photos).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    /// Album bucket identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
}

/// Never prints the file name (protocol v1 §11).
impl std::fmt::Debug for PhotoItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoItem")
            .field("id", &self.id)
            .field("date", &self.date)
            .field("size", &self.size)
            .field("video", &self.duration.is_some())
            .finish_non_exhaustive()
    }
}

/// Answer to `photos.list` (paged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoItems {
    #[serde(default)]
    pub items: Vec<PhotoItem>,
}

/// Body of `photos.thumbs`: ask for small JPEG thumbnails for these IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoThumbsGet {
    pub ids: Vec<String>,
}

/// Body of `photos.delete`: move these to the phone's trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoDelete {
    pub ids: Vec<String>,
}

/// The answer to `photos.delete`: how many of them went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosDeleted {
    pub count: u32,
}

/// One thumbnail in the `photos.thumbs` answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoThumb {
    pub id: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

/// Never prints thumbnail bytes (protocol v1 §11).
impl std::fmt::Debug for PhotoThumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoThumb").field("id", &self.id).field("bytes", &self.data.len()).finish()
    }
}

/// Answer to `photos.thumbs` (paged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoThumbsList {
    #[serde(default)]
    pub thumbs: Vec<PhotoThumb>,
}

/// Body of `photos.get`: send one (`id`) or several (`ids`) photos or videos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoGet {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
}

impl PhotoGet {
    /// Requested item IDs in order: `id` (when set), then `ids`, each once.
    pub fn requested_ids(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::with_capacity(self.ids.len() + 1);
        let mut out = Vec::with_capacity(self.ids.len() + 1);
        for id in std::iter::once(&self.id).chain(&self.ids) {
            if !id.is_empty() && seen.insert(id.as_str()) {
                out.push(id.clone());
            }
        }
        out
    }
}

/// The answer to `photos.get`: the files
/// transfer that brings it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoSending {
    pub transfer: String,
}

/// Body of `photos.changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotosChanged {}

/// Capability: tells and hears of new G7 Link builds (`device.update`).
pub const UPDATE_HINT: &str = "update.hint";

/// Body of `device.update`: a new build of G7 Link is out on `channel`.
/// A device that checks for updates (usually the PC, which is plugged in)
/// tells its peers, so a phone needn't check on its own. Only a hint: the
/// receiver checks the channel's feed itself before installing anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateHint {
    /// `stable` or `nightly`.
    pub channel: String,
    pub version: String,
}

impl UpdateHint {
    /// The hint if it's well formed: a known channel, and a short version
    /// of digits, letters, dots and dashes.
    pub fn sanitized(self) -> Option<Self> {
        let channel_ok = matches!(self.channel.as_str(), "stable" | "nightly");
        let version_ok = !self.version.is_empty()
            && self.version.len() <= 64
            && self.version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
        (channel_ok && version_ok).then_some(self)
    }
}

/// Why a paired device was away: `link.report` and `link.bye`.
pub mod link_why {
    /// Capability: sends and takes `link.report` and `link.bye`.
    pub const CAPABILITY: &str = "link.why";
    pub const MAX_CAUSE_BYTES: usize = 32;
    /// `link.bye`: the sender is going to sleep.
    pub const BYE_SLEEP: &str = "sleep";
}

/// Body of `link.report`: the sender's side of the gap between its last
/// session with the receiver and this one. All times are Unix seconds on the
/// sender's clock; the receiver corrects them by `now`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkReport {
    pub now: i64,
    /// When the sender's last session with the receiver ended; absent if it
    /// knows of none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down: Option<i64>,
    /// The sender's cause for the gap, as a code about the sender itself; empty
    /// if it has none.
    #[serde(default)]
    pub cause: String,
    /// When this run of the sender's app started.
    #[serde(default)]
    pub run_started: i64,
}

impl LinkReport {
    /// A cause of at most [`link_why::MAX_CAUSE_BYTES`] lowercase ASCII letters
    /// and underscores (or none), and every time given after 1970. A
    /// `run_started` left out reads as 0, so it isn't valid.
    pub fn is_valid(&self) -> bool {
        self.cause.len() <= link_why::MAX_CAUSE_BYTES
            && self.cause.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            && self.now > 0
            && self.down.is_none_or(|down| down > 0)
            && self.run_started > 0
    }
}

/// Body of `link.bye`, answered with `ok`: the sender is about to go away.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkBye {
    /// [`link_why::BYE_SLEEP`]; the receiver ignores anything else.
    #[serde(default)]
    pub why: String,
}

/// Body of `link.open`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOpen {
    pub url: String,
    /// Optional human-readable title (e.g. the active video's title from the sender's media player).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The user shared this link from the sender's share sheet themselves,
    /// so the receiver may open it without asking. Absent means ask.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_shared: bool,
}

/// Never prints the link or title (protocol v1 §11).
impl std::fmt::Debug for LinkOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkOpen")
            .field("bytes", &self.url.len())
            .field("has_title", &self.title.is_some())
            .field("user_shared", &self.user_shared)
            .finish()
    }
}

/// Limits for `task.notify` (`docs/protocol/actions.md`).
pub mod task_notify {
    /// Maximum UTF-8 bytes in a task identifier.
    pub const MAX_ID_BYTES: usize = 64;
    /// Maximum Unicode scalar values in a task title.
    pub const MAX_TITLE_CHARS: usize = 120;
    /// Maximum concurrent active tasks tracked per Node.
    pub const MAX_ACTIVE: usize = 32;
}

/// Body of `task.notify`: live or completed PC task status sent to the phone.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskNotify {
    /// Stable identifier for this watched task on the sender.
    pub id: String,
    /// Human-readable task name (e.g. `"cargo build --release"`).
    pub title: String,
    /// `true` while the task is running; `false` when it has finished or been dismissed.
    pub active: bool,
    /// Elapsed wall-clock time in milliseconds since the task started.
    #[serde(default)]
    pub elapsed_ms: u64,
    /// Process exit code when the task has finished (`active == false`).
    /// When `active == false` and `exit_code == None`, the ongoing notification is dismissed silently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

/// Never prints the task title in logs (protocol v1 §11).
impl std::fmt::Debug for TaskNotify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskNotify")
            .field("id", &self.id)
            .field("active", &self.active)
            .field("elapsed_ms", &self.elapsed_ms)
            .field("exit_code", &self.exit_code)
            .finish_non_exhaustive()
    }
}

impl TaskNotify {
    /// Whether `id` and `title` satisfy protocol bounds.
    pub fn is_valid(&self) -> bool {
        let id_ok = (1..=task_notify::MAX_ID_BYTES).contains(&self.id.len())
            && self.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'));
        let title_trimmed = self.title.trim();
        let title_ok = !title_trimmed.is_empty()
            && self.title.chars().count() <= task_notify::MAX_TITLE_CHARS
            && !self.title.chars().any(char::is_control);
        id_ok && title_ok && (!self.active || self.exit_code.is_none())
    }

    /// Clamps and sanitizes a [`TaskNotify`] within protocol bounds, or returns `None` if invalid.
    pub fn sanitized(mut self) -> Option<Self> {
        let id: String = self
            .id
            .bytes()
            .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
            .take(task_notify::MAX_ID_BYTES)
            .map(char::from)
            .collect();
        if id.is_empty() {
            return None;
        }
        let filtered_title: String = self.title.chars().filter(|c| !c.is_control()).collect();
        let mut title = filtered_title.trim().to_owned();
        truncate_chars(&mut title, task_notify::MAX_TITLE_CHARS);
        if title.is_empty() {
            return None;
        }
        self.id = id;
        self.title = title;
        if self.active {
            self.exit_code = None;
        }
        Some(self)
    }

    /// Formats `elapsed_ms` as `"Took 38s"`, `"Took 4m 12s"`, or `"Took 1h 04m"`.
    pub fn format_took(elapsed_ms: u64) -> String {
        let total_secs = elapsed_ms / 1000;
        let hours = total_secs / 3600;
        let mins = (total_secs % 3600) / 60;
        let secs = total_secs % 60;
        if hours > 0 {
            format!("Took {hours}h {mins:02}m")
        } else if mins > 0 {
            format!("Took {mins}m {secs:02}s")
        } else {
            format!("Took {secs}s")
        }
    }
}

// ---- Files (docs/protocol/files.md) ----

/// The files service and its one operation, for stream headers.
pub mod files {
    pub const SERVICE: &str = "files";
    pub const OP_SEND: &str = "send";
    pub const VERSION: u32 = 1;
    pub const OFFER: &str = "files.offer";
    pub const ACCEPT: &str = "files.accept";
    pub const DONE: &str = "files.done";
    pub const RESUME: &str = "files.resume";
    pub const CANCEL: &str = "files.cancel";
    /// Stream reset code for a cancelled transfer.
    pub const CANCELLED: u32 = 10;
    /// Stream reset code for a manually paused transfer (receiver keeps `.part` files).
    pub const PAUSED: u32 = 11;
    pub const MAX_FILES: usize = 5000;
    pub const MAX_NAME_BYTES: usize = 255;
    /// A file's folder: at most this many bytes and this many levels.
    pub const MAX_FOLDER_BYTES: usize = 1024;
    pub const MAX_FOLDER_DEPTH: usize = 32;
    /// Offered by PCs that save and convert voice recordings (`docs/protocol/recorder.md`).
    pub const RECORDER: &str = "recorder";
    /// Most markers on one voice recording.
    pub const MAX_MARKERS: usize = 256;
    /// Most UTF-8 bytes in a marker's label.
    pub const MAX_MARKER_LABEL_BYTES: usize = 256;
}

/// A timestamped marker placed during a voice recording (`docs/protocol/recorder.md`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingMarker {
    /// Elapsed milliseconds from the start of the recording (excluding pauses).
    pub at_ms: u64,
    /// Optional user label for the marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Never prints the marker's label (protocol v1 §11).
impl std::fmt::Debug for RecordingMarker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingMarker")
            .field("at_ms", &self.at_ms)
            .field("has_label", &self.label.is_some())
            .finish()
    }
}

impl RecordingMarker {
    pub fn is_valid(&self) -> bool {
        self.label.as_ref().is_none_or(|l| {
            !l.trim().is_empty()
                && l.len() <= files::MAX_MARKER_LABEL_BYTES
                && !l.chars().any(char::is_control)
        })
    }
}

/// One file of an offer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    /// The folder the file is in when a folder is sent: `/`-separated
    /// names, starting with the sent folder's own (`Trip/Day 1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Optional lowercase 64-character hex BLAKE3 digest of the file's full bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blake3: Option<String>,
}

/// Never prints the name (protocol v1 §11).
impl std::fmt::Debug for FileEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileEntry").field("size", &self.size).finish_non_exhaustive()
    }
}

impl FileEntry {
    pub fn is_valid(&self) -> bool {
        is_valid_file_name(&self.name)
            && self.folder.as_deref().is_none_or(is_valid_folder)
            && self.blake3.as_deref().is_none_or(is_valid_blake3_hex)
    }
}

/// Body of `files.offer`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesOffer {
    pub id: String,
    pub files: Vec<FileEntry>,
    /// True when this transfer is a voice recording (`docs/protocol/recorder.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recording: bool,
    /// Timestamped markers placed during the recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<RecordingMarker>,
    /// True when the sender asked the receiver to open this single safe document
    /// with the OS default application once it finishes arriving (Rich Handoff).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open_on_arrival: bool,
}

/// Never prints file names (protocol v1 §11).
impl std::fmt::Debug for FilesOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilesOffer")
            .field("id", &self.id)
            .field("files", &self.files.len())
            .field("recording", &self.recording)
            .field("markers", &self.markers.len())
            .field("open_on_arrival", &self.open_on_arrival)
            .finish()
    }
}

/// Body of `files.accept`: bytes already received, per file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesAccept {
    pub have: Vec<u64>,
}

/// Body of `files.resume` and `files.cancel` control messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesControl {
    pub id: String,
}

impl FilesControl {
    pub fn is_valid(&self) -> bool {
        is_valid_transfer_id(&self.id)
    }
}

/// Whether a name is a plain file name the spec allows (no path, no
/// control characters, not `.` or `..`).
pub fn is_valid_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= files::MAX_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Whether a folder is 1-32 valid names joined by `/`, in at most
/// [`files::MAX_FOLDER_BYTES`].
pub fn is_valid_folder(folder: &str) -> bool {
    folder.len() <= files::MAX_FOLDER_BYTES
        && folder.split('/').count() <= files::MAX_FOLDER_DEPTH
        && folder.split('/').all(is_valid_file_name)
}

/// Whether a string is a 64-character ASCII hexadecimal BLAKE3 digest.
pub fn is_valid_blake3_hex(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a transfer ID is 16-64 of `[A-Za-z0-9_-]`.
pub fn is_valid_transfer_id(id: &str) -> bool {
    (16..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl FilesOffer {
    pub fn is_valid(&self) -> bool {
        let files_ok = if self.recording {
            self.files.len() == 1
                && self.files[0].folder.is_none()
                && self.markers.len() <= files::MAX_MARKERS
                && self.markers.iter().all(RecordingMarker::is_valid)
        } else {
            (1..=files::MAX_FILES).contains(&self.files.len()) && self.markers.is_empty()
        };
        is_valid_transfer_id(&self.id) && files_ok && self.files.iter().all(FileEntry::is_valid)
    }

    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).fold(0, u64::saturating_add)
    }
}

// ---- Clipboard (docs/protocol/clipboard.md) ----

/// Largest clipboard text sent or accepted, in UTF-8 bytes.
pub const CLIP_MAX_BYTES: usize = 512 * 1024;

/// Body of `clip.set`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipSet {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtf: Option<String>,
    /// A password or the like: the receiver marks it private on its clipboard and
    /// keeps no record of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sensitive: bool,
}

impl ClipSet {
    /// Whether the text and optional rich-text fields are within the spec's limits.
    pub fn is_valid(&self) -> bool {
        if self.text.is_empty() {
            return false;
        }
        let html_len = self.html.as_ref().map_or(0, String::len);
        let rtf_len = self.rtf.as_ref().map_or(0, String::len);
        self.text.len().saturating_add(html_len).saturating_add(rtf_len) <= CLIP_MAX_BYTES
    }
}

/// Never prints content (protocol v1 §11).
impl std::fmt::Debug for ClipSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipSet")
            .field("bytes", &self.text.len())
            .field("has_html", &self.html.is_some())
            .field("has_rtf", &self.rtf.is_some())
            .finish()
    }
}

/// What a PC's clipboard got (`clip.changed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PcClipKind {
    Text,
    Image,
    /// Marked private by its app (a password manager): nothing of it is told.
    Private,
}

/// The longest `clip.changed` preview, in characters.
pub const CLIP_PREVIEW_MAX_CHARS: usize = 80;

/// Body of `clip.changed` (PC → phone, one way): the PC's clipboard got
/// something new, so the phone can offer to paste it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipChanged {
    pub kind: PcClipKind,
    /// The text's first line, only for text the PC sends that phone anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

impl ClipChanged {
    /// Whether a preview, if any, is one line of text within the limit.
    pub fn is_valid(&self) -> bool {
        self.preview.as_deref().is_none_or(|p| {
            self.kind == PcClipKind::Text
                && !p.trim().is_empty()
                && p.chars().count() <= CLIP_PREVIEW_MAX_CHARS
                && !p.chars().any(char::is_control)
        })
    }
}

/// Never prints content (protocol v1 §11).
impl std::fmt::Debug for ClipChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipChanged")
            .field("kind", &self.kind)
            .field("has_preview", &self.preview.is_some())
            .finish()
    }
}

/// The preview `clip.changed` carries for `text`: its first line that isn't
/// blank, cut to [`CLIP_PREVIEW_MAX_CHARS`] with an ellipsis.
pub fn clip_preview(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(|line| line.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>())
        .find(|line| !line.trim().is_empty())?;
    let line = line.trim();
    if line.chars().count() <= CLIP_PREVIEW_MAX_CHARS {
        return Some(line.to_owned());
    }
    let mut cut: String = line.chars().take(CLIP_PREVIEW_MAX_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    Some(cut)
}

/// Clipboard images, which travel on their own stream.
pub mod clip {
    pub const SERVICE: &str = "clip";
    pub const OP_IMAGE: &str = "image";
    pub const VERSION: u32 = 1;
    pub const IMAGE: &str = "clip.image";
    /// The largest image sent or accepted.
    pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
    /// Image types a receiver accepts.
    pub const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg"];
}

/// Body of `clip.image`: what follows on the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipImage {
    /// `image/png` or `image/jpeg`.
    pub mime: String,
    pub size: u64,
}

impl ClipImage {
    /// Whether the type and size are within the spec's limits.
    pub fn is_valid(&self) -> bool {
        clip::IMAGE_TYPES.contains(&self.mime.as_str()) && (1..=clip::MAX_IMAGE_BYTES).contains(&self.size)
    }
}

/// A paired device identity as stored in trust stores and exchanged in tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerIdentity {
    pub id: DeviceId,
    pub device: DeviceInfo,
}

/// Limits and wire constants of the `input` service (`input.*`,
/// `docs/protocol/remote.md`).
pub mod input {
    /// Largest datagram body accepted after the tag [`crate::DATAGRAM_INPUT`].
    pub const MAX_DATAGRAM_BYTES: usize = 256;
    /// Largest relative pointer step (`dx` or `dy`), in logical pixels.
    pub const MAX_MOVE_DELTA: f32 = 4000.0;
    /// Largest scroll step (`dx` or `dy`), in wheel notches.
    pub const MAX_SCROLL_DELTA: f32 = 200.0;
    /// Most UTF-8 bytes in one `Text` event.
    pub const MAX_TEXT_BYTES: usize = 256;
    /// Most UTF-8 bytes typed by one `Edit`.
    pub const MAX_EDIT_TEXT_BYTES: usize = 1024;
    /// Most characters one `Edit` deletes, or moves the caret by.
    pub const MAX_EDIT_STEPS: u16 = 512;
    /// Most characters one mirrored `Edit` replaces.
    pub const MAX_EDIT_RANGE: u32 = 65_536;
    /// Most UTF-8 bytes of a mirrored field sent before and after its caret.
    pub const MAX_STATE_BEFORE: usize = 4096;
    pub const MAX_STATE_AFTER: usize = 1024;
    /// The same over the Bluetooth link, whose messages are smaller
    /// (docs/protocol/bluetooth.md §4.4); the `SMALL` ones when its ATT MTU is
    /// under [`SMALL_ATT_MTU`].
    pub const MAX_BLE_STATE_BEFORE: usize = 2048;
    pub const MAX_BLE_STATE_AFTER: usize = 512;
    pub const MAX_BLE_STATE_SMALL_BEFORE: usize = 512;
    pub const MAX_BLE_STATE_SMALL_AFTER: usize = 128;
    pub const SMALL_ATT_MTU: u16 = 185;
    /// Most UTF-8 bytes of the app name, and of the field's label, in a text state.
    pub const MAX_STATE_APP: usize = 64;
    pub const MAX_STATE_LABEL: usize = 64;
    /// An app icon's key in a text state: hex digits of a hash of its PNG.
    pub const ICON_KEY_LEN: usize = 16;
    /// Most bytes of an app icon's PNG, and its largest edge in pixels.
    pub const MAX_ICON_BYTES: usize = 16 * 1024;
    pub const MAX_ICON_EDGE: u32 = 256;
    /// What a PC answers an `Edit` or `Caret` meant for a field that no
    /// longer has the focus.
    pub const STALE_FOCUS: &str = "stale focus";
    /// What a PC answers when it couldn't type or press what it was sent.
    pub const NOT_INJECTED: &str = "input not delivered";
    /// Most modifiers on a key press.
    pub const MAX_MODS: usize = 4;
    /// The service, and the operation of the stream that carries pointer
    /// motion when datagrams can't.
    pub const SERVICE: &str = "input";
    pub const OP_MOTION: &str = "motion";
    pub const VERSION: u32 = 1;
}

/// A mouse button on the PC (`docs/protocol/remote.md` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// What to do with a [`MouseButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonAction {
    Down,
    Up,
    Click,
}

/// A modifier held during a [`RemoteInput::Key`] press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMod {
    Ctrl,
    Alt,
    Shift,
    /// The Super (logo) key; `"win"` on the wire.
    Win,
}

/// A presentation remote action (`docs/protocol/remote.md` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideAction {
    Next,
    Previous,
    Start,
    Stop,
    Black,
}

/// Keys and shortcuts accepted by [`RemoteInput::Key`].
pub mod remote_keys {
    use super::KeyMod;

    pub const ENTER: &str = "enter";
    pub const BACKSPACE: &str = "backspace";
    pub const TAB: &str = "tab";
    pub const ESCAPE: &str = "escape";
    pub const SPACE: &str = "space";
    pub const LEFT: &str = "left";
    pub const RIGHT: &str = "right";
    pub const UP: &str = "up";
    pub const DOWN: &str = "down";
    pub const HOME: &str = "home";
    pub const END: &str = "end";
    pub const PAGE_UP: &str = "page_up";
    pub const PAGE_DOWN: &str = "page_down";
    pub const DELETE: &str = "delete";
    pub const F1: &str = "f1";
    pub const F2: &str = "f2";
    pub const F3: &str = "f3";
    pub const F4: &str = "f4";
    pub const F5: &str = "f5";
    pub const F6: &str = "f6";
    pub const F7: &str = "f7";
    pub const F8: &str = "f8";
    pub const F9: &str = "f9";
    pub const F10: &str = "f10";
    pub const F11: &str = "f11";
    pub const F12: &str = "f12";
    pub const WIN: &str = "win";

    pub const NAMED: &[&str] = &[
        ENTER, BACKSPACE, TAB, ESCAPE, SPACE, LEFT, RIGHT, UP, DOWN, HOME, END, PAGE_UP, PAGE_DOWN, DELETE,
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, WIN,
    ];

    /// Common shortcut aliases (`mods` must be empty when using an alias).
    pub const COPY: &str = "copy";
    pub const PASTE: &str = "paste";
    pub const CUT: &str = "cut";
    pub const UNDO: &str = "undo";
    pub const SELECT_ALL: &str = "select_all";
    pub const TASK_VIEW: &str = "task_view";
    pub const LOCK: &str = "lock";

    pub const SHORTCUTS: &[&str] = &[COPY, PASTE, CUT, UNDO, SELECT_ALL, TASK_VIEW, LOCK];

    /// Whether `key` and `mods` form a valid [`super::RemoteInput::Key`].
    pub fn is_valid(key: &str, mods: &[KeyMod]) -> bool {
        if mods.len() > super::input::MAX_MODS {
            return false;
        }
        // Reject duplicate modifiers.
        for (i, m) in mods.iter().enumerate() {
            if mods[i + 1..].contains(m) {
                return false;
            }
        }
        if NAMED.contains(&key) {
            return true;
        }
        if SHORTCUTS.contains(&key) {
            return mods.is_empty();
        }
        // Single ASCII lowercase letter or digit is valid when combined with at
        // least one modifier (e.g. Ctrl+C, Super+L, Alt+1).
        if let [b] = key.as_bytes() {
            return !mods.is_empty() && (b.is_ascii_lowercase() || b.is_ascii_digit());
        }
        false
    }
}

/// Body of `input.text_focus` (PC → phone): whether what has the keyboard
/// focus on the PC takes text, so the phone can open its keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTextFocus {
    pub editable: bool,
}

/// Body of `input.text_watch` (phone → PC, one way): the phone's typing field
/// is open (`on`) or closed. A PC sends `input.text_state` only to phones
/// that watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTextWatch {
    pub on: bool,
}

/// What has the keyboard focus on a PC, for a phone's typing field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextFieldKind {
    /// A text field whose text and caret the PC can read: the phone mirrors it.
    Mirror,
    /// Takes text, but its app doesn't share it (or it's a terminal): the
    /// phone keeps only what it typed since the last change on the PC.
    Opaque,
    /// A password field: nothing is read or sent.
    Secret,
    /// Nothing that takes text has the focus.
    None,
}

/// Body of `input.text_state` (PC → phone, one way): the field that has the
/// focus on the PC, sent to phones that watch (`input.text_watch`) when it
/// changes. Character offsets count Unicode scalar values.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTextState {
    /// Changes each time the focus moves to another object.
    pub focus: u32,
    /// Which field this is: the same each time the focus comes back to it,
    /// 0 when the PC can't tell. Means nothing off the PC.
    #[serde(default)]
    pub field: u64,
    /// Changes when the PC has reason to think a phone's own record of what
    /// it typed into this field is wrong (someone typed or clicked on the PC).
    #[serde(default)]
    pub epoch: u32,
    /// Counts states sent for one focus.
    pub rev: u32,
    /// The last `Edit` or `Caret` `seq` from this phone that ran before the
    /// text was read (0 for none).
    pub applied: u32,
    pub kind: TextFieldKind,
    /// The focused app's name, for the phone's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The field's own name ("Search"), or the window's title when `window`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The PC knows only the window that has the focus, not the field in it.
    #[serde(default)]
    pub window: bool,
    /// The field takes more than one line.
    #[serde(default)]
    pub multiline: bool,
    /// Only for [`TextFieldKind::Mirror`]: the offset of `before`'s first
    /// character in the field, the text before and after the caret (cut to
    /// [`input::MAX_STATE_BEFORE`] and [`input::MAX_STATE_AFTER`] bytes),
    /// and where the selection starts when there is one (the caret is its
    /// other end).
    #[serde(default)]
    pub start: u32,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<u32>,
    /// The field has more text before `before` or after `after`.
    #[serde(default)]
    pub more_before: bool,
    #[serde(default)]
    pub more_after: bool,
    /// The focused app's icon, to fetch with `input.app_icon` (PCs that
    /// offer `input.app_icon`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Never prints the field's text (protocol v1 §11).
impl std::fmt::Debug for RemoteTextState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteTextState")
            .field("focus", &self.focus)
            .field("field", &self.field)
            .field("epoch", &self.epoch)
            .field("rev", &self.rev)
            .field("applied", &self.applied)
            .field("kind", &self.kind)
            .field("before_bytes", &self.before.len())
            .field("after_bytes", &self.after.len())
            .finish_non_exhaustive()
    }
}

impl RemoteTextState {
    /// The caret's offset in the field.
    pub fn caret(&self) -> u32 {
        let before = u32::try_from(self.before.chars().count()).unwrap_or(u32::MAX);
        self.start.saturating_add(before)
    }

    pub fn is_valid(&self) -> bool {
        let mirrored = self.kind == TextFieldKind::Mirror;
        self.before.len() <= input::MAX_STATE_BEFORE
            && self.after.len() <= input::MAX_STATE_AFTER
            && self.app.as_ref().is_none_or(|app| app.len() <= input::MAX_STATE_APP)
            && self.label.as_ref().is_none_or(|label| label.len() <= input::MAX_STATE_LABEL)
            && (!self.window || matches!(self.kind, TextFieldKind::Opaque | TextFieldKind::None))
            && (mirrored || (self.before.is_empty() && self.after.is_empty() && self.anchor.is_none()))
            && !self.before.contains('\0')
            && !self.after.contains('\0')
            && self.icon.as_deref().is_none_or(is_icon_key)
    }

    /// This state with at most `max_before` bytes of `before` (its end) and
    /// `max_after` of `after` (its start), cut on character boundaries:
    /// `start` moves by the characters dropped, and `more_before` and
    /// `more_after` say what was. The caret and `anchor` stay where they are.
    pub fn trimmed(&self, max_before: usize, max_after: usize) -> Self {
        let mut state = self.clone();
        if state.before.len() > max_before {
            let (before, dropped) = cut_text_front(&state.before, max_before);
            state.before = before.to_owned();
            state.start = state.start.saturating_add(dropped);
            state.more_before = true;
        }
        if state.after.len() > max_after {
            state.after = cut_text(&state.after, max_after).to_owned();
            state.more_after = true;
        }
        state
    }
}

/// `text` cut to at most `max` bytes, on a character boundary.
pub fn cut_text(text: &str, max: usize) -> &str {
    let end = (0..=max.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    &text[..end]
}

/// `text` cut to its last `max` bytes, on a character boundary, and how many
/// characters were dropped from the front.
pub fn cut_text_front(text: &str, max: usize) -> (&str, u32) {
    if text.len() <= max {
        return (text, 0);
    }
    let start = (text.len() - max..=text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(text.len());
    let dropped = u32::try_from(text[..start].chars().count()).unwrap_or(u32::MAX);
    (&text[start..], dropped)
}

/// Whether `key` looks like an app icon's key in a text state.
pub fn is_icon_key(key: &str) -> bool {
    key.len() == input::ICON_KEY_LEN && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Body of `input.app_icon` (phone → PC): the icon a text state named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAppIcon {
    pub key: String,
}

/// Reply to `input.app_icon`: the icon as a PNG.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAppIconData {
    #[serde(with = "serde_bytes")]
    pub png: Vec<u8>,
}

impl std::fmt::Debug for RemoteAppIconData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteAppIconData").field("png_bytes", &self.png.len()).finish()
    }
}

impl RemoteAppIconData {
    pub fn is_valid(&self) -> bool {
        self.png.len() <= input::MAX_ICON_BYTES && self.png.starts_with(b"\x89PNG\r\n\x1a\n")
    }
}

/// An input event sent from a phone to a PC (`docs/protocol/remote.md`).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum RemoteInput {
    /// Relative pointer motion in logical pixels (`dx` right, `dy` down).
    /// Travels in QUIC datagrams (or the `input/motion` stream), never in an
    /// `input.event` request.
    Move { dx: f32, dy: f32 },
    /// Mouse button press, release or click.
    Button { button: MouseButton, action: ButtonAction },
    /// Smooth or stepped scroll in wheel notches (`dx` right, `dy` vertical).
    Scroll { dx: f32, dy: f32 },
    /// Typed Unicode text.
    Text { text: String },
    /// A named key, modified key, or shortcut.
    Key {
        key: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mods: Vec<KeyMod>,
    },
    /// A presentation remote action.
    Slide { action: SlideAction },
    /// Laser pointer position on the PC's primary screen (`0.0..=1.0`).
    Laser {
        on: bool,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    /// One change to the PC's focused text, to a PC that offers
    /// `input.text_mirror`. Either `range` replaces those characters of a
    /// mirrored field with `text`, or the caret moves `moves` characters
    /// (negative: left), `backspaces` characters before it are deleted, and
    /// `text` is typed. A new line in `text` is Shift+Enter, as in a chat box.
    /// Turned away with [`input::STALE_FOCUS`] when `focus` isn't the PC's
    /// focus any more (0 matches any).
    Edit {
        focus: u32,
        seq: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<(u32, u32)>,
        #[serde(default, skip_serializing_if = "is_zero_i32")]
        moves: i32,
        #[serde(default, skip_serializing_if = "is_zero_u16")]
        backspaces: u16,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    /// Places the caret of a mirrored field at `caret`, selecting from
    /// `anchor` (equal to `caret` for no selection).
    Caret { focus: u32, seq: u32, caret: u32, anchor: u32 },
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

fn is_zero_u16(value: &u16) -> bool {
    *value == 0
}

/// Never prints typed text (protocol v1 §11).
impl std::fmt::Debug for RemoteInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoteInput::Move { dx, dy } => write!(f, "Move({dx}, {dy})"),
            RemoteInput::Button { button, action } => write!(f, "Button({button:?}, {action:?})"),
            RemoteInput::Scroll { dx, dy } => write!(f, "Scroll({dx}, {dy})"),
            RemoteInput::Text { text } => write!(f, "Text({} bytes)", text.len()),
            RemoteInput::Key { key, mods } if mods.is_empty() => write!(f, "Key({key})"),
            RemoteInput::Key { key, mods } => write!(f, "Key({mods:?}+{key})"),
            RemoteInput::Slide { action } => write!(f, "Slide({action:?})"),
            RemoteInput::Laser { on: false, .. } => f.write_str("Laser(off)"),
            RemoteInput::Laser { on: true, x, y } => write!(f, "Laser({x}, {y})"),
            RemoteInput::Edit { focus, seq, range, moves, backspaces, text } => write!(
                f,
                "Edit(focus {focus}, seq {seq}, range {range:?}, moves {moves}, backspaces {backspaces}, {} bytes)",
                text.len()
            ),
            RemoteInput::Caret { focus, seq, caret, anchor } => {
                write!(f, "Caret(focus {focus}, seq {seq}, {anchor}..{caret})")
            }
        }
    }
}

impl RemoteInput {
    pub fn is_valid(&self) -> bool {
        match self {
            RemoteInput::Move { dx, dy } => {
                dx.is_finite()
                    && dy.is_finite()
                    && dx.abs() <= input::MAX_MOVE_DELTA
                    && dy.abs() <= input::MAX_MOVE_DELTA
            }
            RemoteInput::Button { .. } => true,
            RemoteInput::Scroll { dx, dy } => {
                dx.is_finite()
                    && dy.is_finite()
                    && dx.abs() <= input::MAX_SCROLL_DELTA
                    && dy.abs() <= input::MAX_SCROLL_DELTA
            }
            RemoteInput::Text { text } => {
                !text.is_empty() && text.len() <= input::MAX_TEXT_BYTES && !text.chars().any(char::is_control)
            }
            RemoteInput::Key { key, mods } => remote_keys::is_valid(key, mods),
            RemoteInput::Slide { .. } => true,
            RemoteInput::Laser { on, x, y } => {
                x.is_finite()
                    && y.is_finite()
                    && (!*on || ((0.0..=1.0).contains(x) && (0.0..=1.0).contains(y)))
            }
            RemoteInput::Edit { range, moves, backspaces, text, .. } => {
                let steps = i32::from(input::MAX_EDIT_STEPS);
                let text_ok = text.len() <= input::MAX_EDIT_TEXT_BYTES
                    && !text.chars().any(|c| c.is_control() && c != '\n' && c != '\t');
                let change_ok = match range {
                    Some((start, end)) => {
                        start <= end
                            && end - start <= input::MAX_EDIT_RANGE
                            && *moves == 0
                            && *backspaces == 0
                    }
                    None => {
                        (-steps..=steps).contains(moves)
                            && *backspaces <= input::MAX_EDIT_STEPS
                            && (*moves != 0 || *backspaces != 0 || !text.is_empty())
                    }
                };
                text_ok && change_ok
            }
            RemoteInput::Caret { .. } => true,
        }
    }

    /// Whether this event may travel in a lossy QUIC datagram.
    pub fn is_datagram_allowed(&self) -> bool {
        matches!(self, RemoteInput::Move { .. } | RemoteInput::Scroll { .. } | RemoteInput::Laser { .. })
    }

    /// Whether this event may travel in an `input.event` request on the
    /// input lane. Pointer motion (`Move`) never does.
    pub fn is_lane_allowed(&self) -> bool {
        !matches!(self, RemoteInput::Move { .. })
    }

    /// Encodes a datagram prefixed with [`crate::DATAGRAM_INPUT`].
    pub fn to_datagram(&self) -> Vec<u8> {
        let mut out = vec![crate::DATAGRAM_INPUT];
        let _ = ciborium::into_writer(self, &mut out);
        out
    }

    /// Decodes and validates a datagram prefixed with [`crate::DATAGRAM_INPUT`].
    pub fn from_datagram(bytes: &[u8]) -> Result<Self, crate::ProtocolError> {
        if bytes.first().copied() != Some(crate::DATAGRAM_INPUT) {
            return Err(crate::ProtocolError::BadMessage("unknown datagram channel tag".into()));
        }
        let body = &bytes[1..];
        if body.is_empty() || body.len() > input::MAX_DATAGRAM_BYTES {
            return Err(crate::ProtocolError::FrameTooLarge(body.len()));
        }
        let input: Self =
            ciborium::from_reader(body).map_err(|e| crate::ProtocolError::BadMessage(e.to_string()))?;
        if !input.is_valid() || !input.is_datagram_allowed() {
            return Err(crate::ProtocolError::BadMessage("invalid remote input datagram".into()));
        }
        Ok(input)
    }
}

// ---- Phone toggles (docs/protocol/toggles.md) ----

/// Capability IDs of the `toggles` service (`toggles.state`, `toggles.set`).
pub mod toggles {
    pub const READ: &str = "toggles.read";
    pub const RINGER: &str = "toggles.ringer";
    pub const VOLUME: &str = "toggles.volume";
    pub const FLASHLIGHT: &str = "toggles.flashlight";
    pub const DND: &str = "toggles.dnd";
    pub const BRIGHTNESS: &str = "toggles.brightness";
    pub const WIFI: &str = "toggles.wifi";
    pub const BLUETOOTH: &str = "toggles.bluetooth";
    pub const SHOW: &str = "toggles.show";
}

/// Toggle IDs in `toggles.set`.
pub mod toggle_ids {
    pub const DND: &str = "dnd";
    pub const RINGER: &str = "ringer";
    pub const FLASHLIGHT: &str = "flashlight";
    pub const VOLUME: &str = "volume";
    pub const BRIGHTNESS: &str = "brightness";
    pub const WIFI: &str = "wifi";
    pub const BLUETOOTH: &str = "bluetooth";
    pub const HOTSPOT: &str = "hotspot";
    pub const PC_ACTIVE: &str = "pc_active";
    pub const ALL: &[&str] =
        &[DND, RINGER, FLASHLIGHT, VOLUME, BRIGHTNESS, WIFI, BLUETOOTH, HOTSPOT, PC_ACTIVE];
}

/// Ringer modes for [`PhoneToggles::ringer`] and `toggles.set` (`id = "ringer"`).
pub mod ringer_modes {
    pub const RING: &str = "ring";
    pub const VIBRATE: &str = "vibrate";
    pub const SILENT: &str = "silent";
}

/// Body of `toggles.state` (`docs/protocol/toggles.md` §2.1): a phone's
/// current quick settings state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneToggles {
    pub dnd: bool,
    /// `"ring"`, `"vibrate"` or `"silent"`.
    pub ringer: String,
    /// `None` when the phone has no flash unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flashlight: Option<bool>,
    /// Media volume, `0..=100`.
    pub volume: u8,
    /// Screen brightness, `0..=100`.
    pub brightness: u8,
    pub wifi: bool,
    pub bluetooth: bool,
    /// Whether the Wi-Fi hotspot is on; `None` from a phone that doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotspot: Option<bool>,
}

impl PhoneToggles {
    pub fn is_valid(&self) -> bool {
        matches!(self.ringer.as_str(), ringer_modes::RING | ringer_modes::VIBRATE | ringer_modes::SILENT)
            && self.volume <= 100
            && self.brightness <= 100
    }

    /// Validates `ringer` and clamps `volume` and `brightness` to `0..=100`.
    pub fn sanitized(mut self) -> Option<Self> {
        if !matches!(self.ringer.as_str(), ringer_modes::RING | ringer_modes::VIBRATE | ringer_modes::SILENT)
        {
            return None;
        }
        self.volume = self.volume.min(100);
        self.brightness = self.brightness.min(100);
        Some(self)
    }
}

/// A toggle value in [`PhoneToggleSet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PhoneToggleValue {
    Bool(bool),
    Level(u8),
    Mode(String),
}

/// Body of `toggles.set` (`docs/protocol/toggles.md` §2.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneToggleSet {
    pub id: String,
    pub value: PhoneToggleValue,
}

impl PhoneToggleSet {
    /// Checks that `id` is a known toggle and `value` has the type and range
    /// that toggle accepts.
    pub fn is_valid(&self) -> bool {
        match (self.id.as_str(), &self.value) {
            (
                toggle_ids::DND
                | toggle_ids::FLASHLIGHT
                | toggle_ids::WIFI
                | toggle_ids::BLUETOOTH
                | toggle_ids::HOTSPOT
                | toggle_ids::PC_ACTIVE,
                PhoneToggleValue::Bool(_),
            ) => true,
            (toggle_ids::VOLUME | toggle_ids::BRIGHTNESS, PhoneToggleValue::Level(n)) => *n <= 100,
            (toggle_ids::RINGER, PhoneToggleValue::Mode(m)) => {
                matches!(m.as_str(), ringer_modes::RING | ringer_modes::VIBRATE | ringer_modes::SILENT)
            }
            _ => false,
        }
    }
}

// ---- Deck (docs/protocol/deck.md) ----

pub mod deck {
    /// Offered by PCs that share their Deck layout and live state and run Deck actions.
    pub const ACTIONS: &str = "deck.actions";
    /// Offered by PCs that share their active audio output devices and accept `deck.audio.set`.
    pub const AUDIO: &str = "deck.audio";
    /// Maximum pages in a `DeckLayout`.
    pub const MAX_PAGES: usize = 8;
    /// Maximum tiles on a single `DeckPage`.
    pub const MAX_TILES_PER_PAGE: usize = 24;
    /// Maximum bytes in a page or tile ID.
    pub const MAX_ID_BYTES: usize = 64;
    /// Maximum UTF-8 bytes in a page name or tile label.
    pub const MAX_LABEL_BYTES: usize = 64;
    /// Maximum active audio output devices in a `DeckState`.
    pub const MAX_OUTPUT_DEVICES: usize = 32;
    /// Maximum bytes in an audio endpoint ID.
    pub const MAX_DEVICE_ID_BYTES: usize = 256;
    /// Maximum UTF-8 bytes in an audio endpoint friendly name.
    pub const MAX_DEVICE_NAME_BYTES: usize = 128;
}

/// Action kinds for [`DeckTile::kind`] (`docs/protocol/deck.md` §2.4).
pub mod deck_kinds {
    pub const MEDIA_PLAY_PAUSE: &str = "media_play_pause";
    pub const MEDIA_NEXT: &str = "media_next";
    pub const MEDIA_PREVIOUS: &str = "media_previous";
    pub const VOLUME_UP: &str = "volume_up";
    pub const VOLUME_DOWN: &str = "volume_down";
    pub const VOLUME_MUTE: &str = "volume_mute";
    pub const MIC_MUTE: &str = "mic_mute";
    pub const LOCK_PC: &str = "lock_pc";
    pub const SHOW_DESKTOP: &str = "show_desktop";
    pub const SWITCH_WINDOW: &str = "switch_window";
    pub const SCREENSHOT: &str = "screenshot";
    pub const SHORTCUT: &str = "shortcut";
    pub const OPEN_URL: &str = "open_url";
    pub const TYPE_TEXT: &str = "type_text";
    pub const LAUNCH_APP: &str = "launch_app";
    pub const RUN_COMMAND: &str = "run_command";

    pub const ALL: &[&str] = &[
        MEDIA_PLAY_PAUSE,
        MEDIA_NEXT,
        MEDIA_PREVIOUS,
        VOLUME_UP,
        VOLUME_DOWN,
        VOLUME_MUTE,
        MIC_MUTE,
        LOCK_PC,
        SHOW_DESKTOP,
        SWITCH_WINDOW,
        SCREENSHOT,
        SHORTCUT,
        OPEN_URL,
        TYPE_TEXT,
        LAUNCH_APP,
        RUN_COMMAND,
    ];

    /// Default icon for an action kind.
    pub fn default_icon(kind: &str) -> &'static str {
        use super::deck_icons::*;
        match kind {
            MEDIA_PLAY_PAUSE => PLAY,
            MEDIA_NEXT => SKIP_NEXT,
            MEDIA_PREVIOUS => SKIP_PREVIOUS,
            VOLUME_UP => VOLUME_UP,
            VOLUME_DOWN => VOLUME_DOWN,
            VOLUME_MUTE => VOLUME_OFF,
            MIC_MUTE => MIC,
            LOCK_PC => LOCK,
            SHOW_DESKTOP => DESKTOP,
            SWITCH_WINDOW => SWITCH_WINDOW,
            SCREENSHOT => SCREENSHOT,
            SHORTCUT => SHORTCUT,
            OPEN_URL => GLOBE,
            TYPE_TEXT => TEXT,
            LAUNCH_APP => APP,
            RUN_COMMAND => TERMINAL,
            _ => SPARKLE,
        }
    }

    /// Default color for an action kind.
    pub fn default_color(kind: &str) -> &'static str {
        use super::deck_colors::*;
        match kind {
            MEDIA_PLAY_PAUSE => AMBER,
            MEDIA_NEXT | MEDIA_PREVIOUS => SLATE,
            VOLUME_UP | VOLUME_DOWN | VOLUME_MUTE => TEAL,
            MIC_MUTE => CORAL,
            LOCK_PC => RED,
            SHOW_DESKTOP | SWITCH_WINDOW => BLUE,
            SCREENSHOT => VIOLET,
            SHORTCUT => AMBER,
            OPEN_URL => BLUE,
            TYPE_TEXT => GREEN,
            LAUNCH_APP => TEAL,
            RUN_COMMAND => CORAL,
            _ => AMBER,
        }
    }

    /// Default label for an action kind.
    pub fn default_label(kind: &str) -> &'static str {
        match kind {
            MEDIA_PLAY_PAUSE => "Play / pause",
            MEDIA_NEXT => "Next",
            MEDIA_PREVIOUS => "Previous",
            VOLUME_UP => "Volume up",
            VOLUME_DOWN => "Volume down",
            VOLUME_MUTE => "Mute audio",
            MIC_MUTE => "Mic mute",
            LOCK_PC => "Lock PC",
            SHOW_DESKTOP => "Show desktop",
            SWITCH_WINDOW => "Switch window",
            SCREENSHOT => "Screenshot",
            SHORTCUT => "Shortcut",
            OPEN_URL => "Open website",
            TYPE_TEXT => "Type text",
            LAUNCH_APP => "Launch app",
            RUN_COMMAND => "Run command",
            _ => "Action",
        }
    }
}

/// Fixed icon identifiers for [`DeckTile::icon`] (`docs/protocol/deck.md` §2.4).
pub mod deck_icons {
    pub const PLAY: &str = "play";
    pub const PAUSE: &str = "pause";
    pub const SKIP_NEXT: &str = "skip_next";
    pub const SKIP_PREVIOUS: &str = "skip_previous";
    pub const VOLUME_UP: &str = "volume_up";
    pub const VOLUME_DOWN: &str = "volume_down";
    pub const VOLUME_OFF: &str = "volume_off";
    pub const MIC: &str = "mic";
    pub const MIC_OFF: &str = "mic_off";
    pub const LOCK: &str = "lock";
    pub const DESKTOP: &str = "desktop";
    pub const SWITCH_WINDOW: &str = "switch_window";
    pub const SCREENSHOT: &str = "screenshot";
    pub const SHORTCUT: &str = "shortcut";
    pub const GLOBE: &str = "globe";
    pub const TEXT: &str = "text";
    pub const APP: &str = "app";
    pub const TERMINAL: &str = "terminal";
    pub const SPARKLE: &str = "sparkle";
    pub const STAR: &str = "star";

    pub const ALL: &[&str] = &[
        PLAY,
        PAUSE,
        SKIP_NEXT,
        SKIP_PREVIOUS,
        VOLUME_UP,
        VOLUME_DOWN,
        VOLUME_OFF,
        MIC,
        MIC_OFF,
        LOCK,
        DESKTOP,
        SWITCH_WINDOW,
        SCREENSHOT,
        SHORTCUT,
        GLOBE,
        TEXT,
        APP,
        TERMINAL,
        SPARKLE,
        STAR,
    ];
}

/// Fixed color identifiers for [`DeckTile::color`] (`docs/protocol/deck.md` §2.4).
pub mod deck_colors {
    pub const AMBER: &str = "amber";
    pub const CORAL: &str = "coral";
    pub const RED: &str = "red";
    pub const TEAL: &str = "teal";
    pub const GREEN: &str = "green";
    pub const BLUE: &str = "blue";
    pub const VIOLET: &str = "violet";
    pub const SLATE: &str = "slate";

    pub const ALL: &[&str] = &[AMBER, CORAL, RED, TEAL, GREEN, BLUE, VIOLET, SLATE];
}

/// Whether a Deck page or tile ID is 1..=64 ASCII alphanumeric, `_`, `-`, or `.` characters.
pub fn is_valid_deck_id(id: &str) -> bool {
    (1..=deck::MAX_ID_BYTES).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn is_valid_deck_label(s: &str) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty() && s.len() <= deck::MAX_LABEL_BYTES && !s.chars().any(char::is_control)
}

fn sanitize_deck_label(s: &str) -> Option<String> {
    let filtered: String = s.chars().filter(|c| !c.is_control()).collect();
    let trimmed = filtered.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut end = trimmed.len().min(deck::MAX_LABEL_BYTES);
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let out = trimmed[..end].trim().to_owned();
    (!out.is_empty()).then_some(out)
}

/// One tile in a [`DeckPage`] (`docs/protocol/deck.md` §2.1).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckTile {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub color: String,
    pub kind: String,
}

/// Never prints the user label (protocol v1 §11).
impl std::fmt::Debug for DeckTile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeckTile")
            .field("id", &self.id)
            .field("icon", &self.icon)
            .field("color", &self.color)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl DeckTile {
    pub fn is_valid(&self) -> bool {
        is_valid_deck_id(&self.id)
            && is_valid_deck_label(&self.label)
            && deck_icons::ALL.contains(&self.icon.as_str())
            && deck_colors::ALL.contains(&self.color.as_str())
            && deck_kinds::ALL.contains(&self.kind.as_str())
    }

    pub fn sanitized(self) -> Option<Self> {
        if !is_valid_deck_id(&self.id) || !deck_kinds::ALL.contains(&self.kind.as_str()) {
            return None;
        }
        let raw_label = sanitize_deck_label(&self.label)?;
        let label = match (self.kind.as_str(), raw_label.as_str()) {
            (deck_kinds::MEDIA_PLAY_PAUSE, "Play / Pause") => "Play / pause".into(),
            (deck_kinds::VOLUME_UP, "Volume Up") => "Volume up".into(),
            (deck_kinds::VOLUME_DOWN, "Volume Down") => "Volume down".into(),
            (deck_kinds::VOLUME_MUTE, "Mute Audio") => "Mute audio".into(),
            (deck_kinds::MIC_MUTE, "Mic Mute") => "Mic mute".into(),
            (deck_kinds::SHOW_DESKTOP, "Show Desktop") => "Show desktop".into(),
            (deck_kinds::SWITCH_WINDOW, "Switch Window") => "Switch window".into(),
            (deck_kinds::OPEN_URL, "Open Website") => "Open website".into(),
            (deck_kinds::TYPE_TEXT, "Type Text") => "Type text".into(),
            (deck_kinds::LAUNCH_APP, "Launch App") => "Launch app".into(),
            (deck_kinds::RUN_COMMAND, "Run Command") => "Run command".into(),
            _ => raw_label,
        };
        let icon = if deck_icons::ALL.contains(&self.icon.as_str()) {
            self.icon
        } else {
            deck_kinds::default_icon(&self.kind).into()
        };
        let color = if deck_colors::ALL.contains(&self.color.as_str()) {
            self.color
        } else {
            deck_kinds::default_color(&self.kind).into()
        };
        Some(DeckTile { id: self.id, label, icon, color, kind: self.kind })
    }
}

/// One page of tiles in [`DeckLayout`] (`docs/protocol/deck.md` §2.1).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckPage {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tiles: Vec<DeckTile>,
}

/// Never prints the page name (protocol v1 §11).
impl std::fmt::Debug for DeckPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeckPage")
            .field("id", &self.id)
            .field("tiles", &self.tiles.len())
            .finish_non_exhaustive()
    }
}

/// Body of `deck.layout`: pages and tiles configured on the PC (`docs/protocol/deck.md` §2.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckLayout {
    pub pages: Vec<DeckPage>,
}

impl DeckLayout {
    pub fn is_valid(&self) -> bool {
        if !(1..=deck::MAX_PAGES).contains(&self.pages.len()) {
            return false;
        }
        let mut page_ids = std::collections::BTreeSet::new();
        let mut tile_ids = std::collections::BTreeSet::new();
        for page in &self.pages {
            if !is_valid_deck_id(&page.id)
                || !is_valid_deck_label(&page.name)
                || page.tiles.len() > deck::MAX_TILES_PER_PAGE
                || !page_ids.insert(page.id.as_str())
            {
                return false;
            }
            for tile in &page.tiles {
                if !tile.is_valid() || !tile_ids.insert(tile.id.as_str()) {
                    return false;
                }
            }
        }
        true
    }

    pub fn sanitized(self) -> Option<Self> {
        let mut page_ids = std::collections::BTreeSet::new();
        let mut tile_ids = std::collections::BTreeSet::new();
        let mut pages = Vec::new();
        for page in self.pages {
            if pages.len() >= deck::MAX_PAGES {
                break;
            }
            if !is_valid_deck_id(&page.id) || !page_ids.insert(page.id.clone()) {
                continue;
            }
            let Some(name) = sanitize_deck_label(&page.name) else {
                continue;
            };
            let mut tiles = Vec::new();
            for tile in page.tiles {
                if tiles.len() >= deck::MAX_TILES_PER_PAGE {
                    break;
                }
                if let Some(clean) = tile.sanitized()
                    && tile_ids.insert(clean.id.clone())
                {
                    tiles.push(clean);
                }
            }
            pages.push(DeckPage { id: page.id, name, tiles });
        }
        (!pages.is_empty()).then_some(DeckLayout { pages })
    }

    /// Finds a tile by ID across all pages.
    pub fn tile(&self, id: &str) -> Option<&DeckTile> {
        self.pages.iter().flat_map(|p| p.tiles.iter()).find(|t| t.id == id)
    }

    /// The default single-page Deck layout (`docs/protocol/deck.md`).
    pub fn default_layout() -> Self {
        let tile = |id: &str, kind: &str| DeckTile {
            id: id.into(),
            label: deck_kinds::default_label(kind).into(),
            icon: deck_kinds::default_icon(kind).into(),
            color: deck_kinds::default_color(kind).into(),
            kind: kind.into(),
        };
        DeckLayout {
            pages: vec![DeckPage {
                id: "main".into(),
                name: "Main".into(),
                tiles: vec![
                    tile("play_pause", deck_kinds::MEDIA_PLAY_PAUSE),
                    tile("prev_track", deck_kinds::MEDIA_PREVIOUS),
                    tile("next_track", deck_kinds::MEDIA_NEXT),
                    tile("vol_down", deck_kinds::VOLUME_DOWN),
                    tile("vol_up", deck_kinds::VOLUME_UP),
                    tile("vol_mute", deck_kinds::VOLUME_MUTE),
                    tile("mic_mute", deck_kinds::MIC_MUTE),
                    tile("show_desktop", deck_kinds::SHOW_DESKTOP),
                    tile("switch_window", deck_kinds::SWITCH_WINDOW),
                    tile("screenshot", deck_kinds::SCREENSHOT),
                    tile("lock_pc", deck_kinds::LOCK_PC),
                ],
            }],
        }
    }
}

impl Default for DeckLayout {
    fn default() -> Self {
        Self::default_layout()
    }
}

/// One active audio output endpoint on the PC (`docs/protocol/deck.md` §2.2).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
}

/// Never prints the user's audio device name or system ID in logs (protocol v1 §11).
impl std::fmt::Debug for AudioOutputDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioOutputDevice").field("is_default", &self.is_default).finish_non_exhaustive()
    }
}

impl AudioOutputDevice {
    pub fn is_valid(&self) -> bool {
        let id = self.id.trim();
        let name = self.name.trim();
        !id.is_empty()
            && self.id.len() <= deck::MAX_DEVICE_ID_BYTES
            && !self.id.chars().any(char::is_control)
            && !name.is_empty()
            && self.name.len() <= deck::MAX_DEVICE_NAME_BYTES
            && !self.name.chars().any(char::is_control)
    }

    pub fn sanitized(self) -> Option<Self> {
        let id: String = self.id.chars().filter(|c| !c.is_control()).collect();
        let id = id.trim();
        if id.is_empty() || id.len() > deck::MAX_DEVICE_ID_BYTES {
            return None;
        }
        let name: String = self.name.chars().filter(|c| !c.is_control()).collect();
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let mut end = name.len().min(deck::MAX_DEVICE_NAME_BYTES);
        while end > 0 && !name.is_char_boundary(end) {
            end -= 1;
        }
        let name = name[..end].trim().to_owned();
        if name.is_empty() {
            return None;
        }
        Some(AudioOutputDevice { id: id.to_owned(), name, is_default: self.is_default })
    }
}

/// Body of `deck.state`: live PC state reflected on Deck tiles (`docs/protocol/deck.md` §2.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckState {
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub volume: u8,
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_devices: Vec<AudioOutputDevice>,
}

impl DeckState {
    pub fn is_valid(&self) -> bool {
        self.volume <= 100
            && self.output_devices.len() <= deck::MAX_OUTPUT_DEVICES
            && self.output_devices.iter().all(AudioOutputDevice::is_valid)
    }

    pub fn sanitized(mut self) -> Option<Self> {
        self.volume = self.volume.min(100);
        self.output_devices = self
            .output_devices
            .into_iter()
            .filter_map(AudioOutputDevice::sanitized)
            .take(deck::MAX_OUTPUT_DEVICES)
            .collect();
        Some(self)
    }

    /// Friendly name of the default audio output device, if reported.
    pub fn default_output_name(&self) -> Option<&str> {
        self.output_devices
            .iter()
            .find(|d| d.is_default)
            .or_else(|| self.output_devices.first())
            .map(|d| d.name.as_str())
    }

    /// Short live status text for a tile of `kind`, if `kind` is a live tile.
    pub fn tile_status(&self, kind: &str) -> Option<String> {
        match kind {
            deck_kinds::MEDIA_PLAY_PAUSE => {
                Some(if self.playing { "Playing".into() } else { "Paused".into() })
            }
            deck_kinds::VOLUME_UP | deck_kinds::VOLUME_DOWN => Some(if self.muted {
                format!("Muted · {}%", self.volume)
            } else {
                format!("{}%", self.volume)
            }),
            deck_kinds::VOLUME_MUTE => {
                Some(if self.muted { "Muted".into() } else { format!("{}%", self.volume) })
            }
            deck_kinds::MIC_MUTE => match self.mic_muted {
                Some(true) => Some("Muted".into()),
                Some(false) => Some("Live".into()),
                None => Some("No mic".into()),
            },
            _ => None,
        }
    }
}

/// Body of `deck.press`: asks the PC to run a tile's action (`docs/protocol/deck.md` §2.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckPress {
    pub tile: String,
}

impl DeckPress {
    pub fn is_valid(&self) -> bool {
        is_valid_deck_id(&self.tile)
    }
}

/// Body of `deck.audio.set`: asks the PC to change its master speaker volume
/// (`0..=100`), mute state, and/or default output device
/// (`docs/protocol/deck.md` §2.4).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcAudioSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// The `id` of one of the PC's `output_devices` to make its default output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// Never prints the output device's system ID in logs (protocol v1 §11).
impl std::fmt::Debug for PcAudioSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcAudioSet")
            .field("volume", &self.volume)
            .field("muted", &self.muted)
            .field("output", &self.output.as_ref().map(|_| "…"))
            .finish()
    }
}

impl PcAudioSet {
    pub fn is_valid(&self) -> bool {
        let vol_ok = self.volume.is_none_or(|v| v <= 100 || v == 200 || v == 201);
        let output_ok = self.output.as_deref().is_none_or(|id| {
            !id.trim().is_empty()
                && id.len() <= deck::MAX_DEVICE_ID_BYTES
                && !id.chars().any(char::is_control)
        });
        (self.volume.is_some() || self.muted.is_some() || self.output.is_some()) && vol_ok && output_ok
    }
}

// ---- Storage (docs/protocol/storage.md) ----

pub mod storage {
    /// Offered by phones that list folders and read files in shared storage.
    pub const READ: &str = "storage.read";
    /// Offered by phones that create folders, write/upload files, rename and delete entries.
    pub const WRITE: &str = "storage.write";
    /// Offered by PCs that mount phone storage in their file manager.
    pub const MOUNT: &str = "storage.mount";
    pub const SERVICE: &str = "storage";
    pub const OP_READ: &str = "read";
    pub const OP_WRITE: &str = "write";
    pub const VERSION: u32 = 1;
    /// Maximum UTF-8 bytes in a relative storage path.
    pub const MAX_PATH_BYTES: usize = 1024;
    /// Maximum `/`-separated path segments.
    pub const MAX_SEGMENTS: usize = 32;
    /// Maximum UTF-8 bytes in a single entry name.
    pub const MAX_NAME_BYTES: usize = 255;
    /// Maximum bytes in a write upload ID.
    pub const MAX_ID_BYTES: usize = 64;
}

/// Whether `name` is a valid single storage entry name (`1..=255` UTF-8 bytes,
/// not `"."` or `".."`, no `/`, `\`, NUL, or control characters).
pub fn is_valid_storage_name(name: &str) -> bool {
    (1..=storage::MAX_NAME_BYTES).contains(&name.len())
        && name != "."
        && name != ".."
        && !name.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Whether `path` is a valid non-empty relative storage path (`"DCIM/Camera"`,
/// `"report.pdf"`): `1..=32` `/`-separated segments, at most 1 024 bytes, no
/// leading or trailing `/`, no `.` or `..` segments, no `\` or control chars.
pub fn is_valid_storage_path(path: &str) -> bool {
    if path.is_empty() || path.len() > storage::MAX_PATH_BYTES || path.starts_with('/') || path.ends_with('/')
    {
        return false;
    }
    let mut count = 0usize;
    for seg in path.split('/') {
        count += 1;
        if count > storage::MAX_SEGMENTS || !is_valid_storage_name(seg) {
            return false;
        }
    }
    count >= 1
}

/// Whether `path` is a valid storage directory path (`""` for the shared root,
/// or a valid relative path).
pub fn is_valid_storage_dir_path(path: &str) -> bool {
    path.is_empty() || is_valid_storage_path(path)
}

/// Whether `id` is a valid upload ID (`1..=64` printable ASCII characters
/// without `/` or `\`).
pub fn is_valid_storage_id(id: &str) -> bool {
    (1..=storage::MAX_ID_BYTES).contains(&id.len())
        && id.bytes().all(|b| (0x21..=0x7e).contains(&b) && b != b'/' && b != b'\\')
}

/// Body of `storage.list` (`docs/protocol/storage.md` §3.1).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageList {
    pub path: String,
    /// Entries to skip, for the next page of a folder whose entries don't
    /// fit one answer. Absent (0) from devices before paging, which then get
    /// the first page only, as before.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub offset: u64,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

impl std::fmt::Debug for StorageList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageList").finish_non_exhaustive()
    }
}

impl StorageList {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_dir_path(&self.path)
    }
}

/// One directory entry in the `storage.list` answer (`docs/protocol/storage.md` §3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageEntry {
    pub name: String,
    pub size: u64,
    /// Last-modified time in Unix milliseconds.
    pub modified: i64,
    pub is_dir: bool,
}

/// Never prints entry names in logs (protocol v1 §11).
impl std::fmt::Debug for StorageEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageEntry")
            .field("size", &self.size)
            .field("modified", &self.modified)
            .field("is_dir", &self.is_dir)
            .finish_non_exhaustive()
    }
}

impl StorageEntry {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_name(&self.name) && self.modified >= 0
    }

    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_storage_name(&self.name) {
            return None;
        }
        self.modified = self.modified.max(0);
        if self.is_dir {
            self.size = 0;
        }
        Some(self)
    }
}

/// The answer to `storage.list` (paged): immediate children of a listed folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageEntries {
    #[serde(default)]
    pub entries: Vec<StorageEntry>,
    /// More entries follow: ask again with `offset` past these.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
    /// Something in the folder couldn't be read and isn't in the list. It may
    /// still be there: what's missing here isn't known to be deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
}

/// Body of `storage.read` on a `storage/read` stream (`docs/protocol/storage.md` §4.1).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageRead {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
}

impl std::fmt::Debug for StorageRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageRead")
            .field("offset", &self.offset)
            .field("length", &self.length)
            .finish_non_exhaustive()
    }
}

impl StorageRead {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_path(&self.path)
    }
}

/// Body of `storage.read.meta`: precedes the raw file bytes on a `storage/read` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageReadMeta {
    pub size: u64,
    pub modified: i64,
    pub length: u64,
}

/// Body of `storage.write` on a `storage/write` stream (`docs/protocol/storage.md` §4.2).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageWriteOffer {
    pub id: String,
    pub path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blake3: Option<String>,
    /// Write only if this is what's at `path` once everything arrived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<StorageExpect>,
}

impl std::fmt::Debug for StorageWriteOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageWriteOffer")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl StorageWriteOffer {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_id(&self.id)
            && is_valid_storage_path(&self.path)
            && self.modified.is_none_or(|m| m >= 0)
            && self.blake3.as_deref().is_none_or(is_valid_blake3_hex)
            && self.expect.is_none_or(|expect| expect.is_valid())
    }
}

/// Body of `storage.write.accept`: how many bytes the phone already has for this upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageWriteAccept {
    pub have: u64,
}

/// Body of `storage.write.done`: sent by the phone after committing the uploaded file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageWriteDone {
    pub size: u64,
    pub modified: i64,
}

/// Body of `storage.mkdir` (`docs/protocol/storage.md` §3.2).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageMkdir {
    pub path: String,
}

impl std::fmt::Debug for StorageMkdir {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageMkdir").finish_non_exhaustive()
    }
}

impl StorageMkdir {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_path(&self.path)
    }
}

/// Body of `storage.rename` (`docs/protocol/storage.md` §3.3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageRename {
    pub from: String,
    pub to: String,
}

impl std::fmt::Debug for StorageRename {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageRename").finish_non_exhaustive()
    }
}

impl StorageRename {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_path(&self.from) && is_valid_storage_path(&self.to) && self.from != self.to
    }
}

/// Body of `storage.delete` (`docs/protocol/storage.md` §3.4).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageDelete {
    pub path: String,
    #[serde(default)]
    pub confirmed: bool,
    /// Delete only if this is what's at `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<StorageExpect>,
}

impl std::fmt::Debug for StorageDelete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageDelete").field("confirmed", &self.confirmed).finish_non_exhaustive()
    }
}

impl StorageDelete {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_path(&self.path) && self.expect.is_none_or(|expect| expect.is_valid())
    }
}

/// Body of `storage.changed` (`docs/protocol/storage.md` §3.5).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageChanged {
    pub path: String,
}

impl std::fmt::Debug for StorageChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageChanged").finish_non_exhaustive()
    }
}

impl StorageChanged {
    pub fn is_valid(&self) -> bool {
        is_valid_storage_dir_path(&self.path)
    }
}

mod storage_expect;
pub use storage_expect::*;

// ---- Agents (docs/protocol/agents.md) ----

/// Capabilities, limits and wire strings of the agents service (`docs/protocol/agents.md`).
pub mod agent {
    /// Desktop: the agent host is installed on this PC.
    pub const HOST: &str = "agent.host";
    /// Phone: shows a PC's agent threads and answers their requests.
    pub const REMOTE: &str = "agent.remote";
    /// The per-device toggle on the PC that governs the whole service (off by default).
    pub const TOGGLE: &str = "agents";
    /// Desktop: this PC lists sessions started on it outside G7 Link (§3).
    pub const SESSIONS: &str = "agent.sessions";
    /// Phone: shows a PC's sessions started outside G7 Link (§3).
    pub const FOLLOW: &str = "agent.follow";
    /// The per-device toggle on the PC for §3 (off by default; counts only
    /// while [`TOGGLE`] is on).
    pub const SESSIONS_TOGGLE: &str = "agent_sessions";
    /// Phone: understands item kind `reasoning` and the item fields added
    /// with it (§2.4). A phone without it gets a reasoning item as a tool
    /// step ([`AgentItem::for_legacy`](super::AgentItem::for_legacy)).
    pub const ITEMS2: &str = "agent.items2";
    /// Desktop: `agent.answer` may carry `message` ("deny and say why").
    pub const SAY_WHY: &str = "agent.say_why";
    /// Both: the control messages of §5 (models, plan mode, steering and
    /// the queue, questions, images, files, commands, drafts) and item kinds
    /// `plan` and `question`. A PC sends them only to a phone that offers it,
    /// and answers them only while both offer it.
    pub const CONTROL: &str = "agent.control";
    /// What the user said when denying (`agent.answer`'s and `agent.asked`'s `message`).
    pub const MAX_DENY_MESSAGE_BYTES: usize = 2000;
    /// A tool step's `path`.
    pub const MAX_TOOL_PATH_BYTES: usize = 512;
    /// A tool step's review's `rationale` (`AgentToolReview`).
    pub const MAX_REVIEW_RATIONALE_BYTES: usize = 600;
    /// The tool step a reasoning item becomes for a phone without [`ITEMS2`]: its name.
    pub const REASONING_TOOL_NAME: &str = "reasoning";
    /// The tool step a reasoning item becomes for a phone without [`ITEMS2`]: its title.
    pub const REASONING_TOOL_TITLE: &str = "Thinking";
    /// Sessions in `agent.sessions`.
    pub const MAX_SESSIONS: usize = 50;
    /// A thread's or session's `step`.
    pub const MAX_STEP_BYTES: usize = 120;
    /// A session's `waiting_for`.
    pub const MAX_WAITING_FOR_BYTES: usize = 80;
    /// Steps in a thread's `plan`.
    pub const MAX_PLAN_STEPS: usize = 20;
    /// A plan step's `text`.
    pub const MAX_PLAN_TEXT_BYTES: usize = 200;
    /// An `agent.export` text (§4).
    pub const MAX_EXPORT_BYTES: usize = 2 * 1024 * 1024;
    /// An `agent.export.meta`'s `file_name`.
    pub const MAX_EXPORT_NAME_BYTES: usize = 128;

    /// Bytes in an `agent`, `folder`, `thread` or `token` id (`[a-z0-9]`).
    pub const MAX_ID_BYTES: usize = 40;
    /// Bytes in an item's id.
    pub const MAX_ITEM_ID_BYTES: usize = 96;
    pub const MAX_PROMPT_BYTES: usize = 8192;
    /// `label`, `name`, a thread's `folder`, `login_hint`, a tool's `name`.
    pub const MAX_LABEL_BYTES: usize = 64;
    /// A thread's `title`, an ask's `thread_title`.
    pub const MAX_TITLE_BYTES: usize = 80;
    /// An ask's or a tool step's `title`.
    pub const MAX_ASK_TITLE_BYTES: usize = 200;
    pub const MAX_SUMMARY_BYTES: usize = 280;
    pub const MAX_ERROR_BYTES: usize = 200;
    /// A thread's `error_code`: `[a-z0-9_]`.
    pub const MAX_ERROR_CODE_BYTES: usize = 40;
    pub const MAX_REASON_BYTES: usize = 300;
    pub const MAX_ITEM_TEXT_BYTES: usize = 16384;
    pub const MAX_TOOL_DETAIL_BYTES: usize = 4096;
    pub const MAX_TOOL_OUTPUT_BYTES: usize = 2048;
    pub const MAX_COMMAND_BYTES: usize = 2048;
    pub const MAX_DIFF_BYTES: usize = 8192;
    pub const MAX_PATH_BYTES: usize = 512;
    pub const MAX_DELTA_BYTES: usize = 4096;
    /// `delta` events a second to one phone; later text is joined.
    pub const MAX_DELTAS_PER_SEC: u32 = 10;
    pub const MAX_AGENTS: usize = 8;
    pub const MAX_FOLDERS: usize = 64;
    pub const MAX_MODES: usize = 8;
    /// Bytes in a mode or another short wire word.
    pub const MAX_WORD_BYTES: usize = 32;
    /// Threads in the `agent.threads` answer.
    pub const MAX_THREADS: usize = 50;
    /// Items in an `agent.read` answer, and the default and most it asks for.
    /// A page larger than a frame comes in parts (`docs/protocol/v1.md` §4.4).
    pub const MAX_ITEMS: usize = 50;
    /// Asks in one `agent.read` answer.
    pub const MAX_ASKS: usize = 16;
    /// Questions in one `agent.read` answer (a thread has at most 2 waiting).
    pub const MAX_PAGE_QUESTIONS: usize = 4;

    // ---- §5, `agent.control` ----

    /// Models an agent lists in the catalog.
    pub const MAX_MODELS: usize = 40;
    /// A model's `id`, as the agent's CLI takes it.
    pub const MAX_MODEL_ID_BYTES: usize = 64;
    /// A model's `name`.
    pub const MAX_MODEL_NAME_BYTES: usize = 64;
    /// A model's `note` (its description).
    pub const MAX_MODEL_NOTE_BYTES: usize = 120;
    /// Effort levels a model lists.
    pub const MAX_EFFORTS: usize = 8;
    /// An effort level (`low`, `xhigh`, …): `[a-z0-9_]`.
    pub const MAX_EFFORT_BYTES: usize = 16;
    /// Words in an agent's `can`.
    pub const MAX_CAN: usize = 16;
    /// Usage windows an agent reports.
    pub const MAX_LIMITS: usize = 4;
    /// A usage window's name (`five_hour`, `300`).
    pub const MAX_LIMIT_WINDOW_BYTES: usize = 32;
    /// Messages waiting in a thread's queue.
    pub const MAX_QUEUED: usize = 5;
    /// A queued message's `text`, and an `agent.queue` edit.
    pub const MAX_QUEUED_TEXT_BYTES: usize = 16384;
    /// A queued message's id: 16 lowercase hex digits.
    pub const QUEUED_ID_BYTES: usize = 16;
    /// Images one message carries.
    pub const MAX_IMAGES: usize = 4;
    /// An image's id: 32 lowercase hex digits.
    pub const IMAGE_ID_BYTES: usize = 32;
    /// An image's `name`: a file name, never a path.
    pub const MAX_IMAGE_NAME_BYTES: usize = 128;
    /// The bytes of one image a phone sends (`agent.image.meta`'s `bytes`).
    pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
    /// A thumbnail (`agent.image.thumb`): a JPEG.
    pub const MAX_THUMB_BYTES: usize = 150 * 1024;
    /// A thumbnail's longest side when the phone doesn't say, and the range it may ask for.
    pub const THUMB_DEFAULT_PX: u32 = 512;
    pub const MIN_THUMB_PX: u32 = 64;
    pub const MAX_THUMB_PX: u32 = 1024;
    /// Asks in one question.
    pub const MAX_QUESTION_ASKS: usize = 4;
    /// An ask's `id`, and an answer's.
    pub const MAX_ASK_ID_BYTES: usize = 64;
    /// An ask's `header`.
    pub const MAX_ASK_HEADER_BYTES: usize = 40;
    /// An ask's `text`.
    pub const MAX_ASK_TEXT_BYTES: usize = 500;
    /// Options of one ask, and labels of one answer.
    pub const MAX_OPTIONS: usize = 6;
    /// An option's `label`, and each of an answer's `labels`.
    pub const MAX_OPTION_LABEL_BYTES: usize = 80;
    /// An option's `note`.
    pub const MAX_OPTION_NOTE_BYTES: usize = 200;
    /// An answer's `other`: the user's own words.
    pub const MAX_OTHER_BYTES: usize = 500;
    /// Slash commands in `agent.commands`.
    pub const MAX_COMMANDS: usize = 300;
    /// A slash command's `name`, without the `/`.
    pub const MAX_COMMAND_NAME_BYTES: usize = 64;
    /// A slash command's `note`.
    pub const MAX_COMMAND_NOTE_BYTES: usize = 200;
    /// A slash command's `hint` (its arguments).
    pub const MAX_COMMAND_HINT_BYTES: usize = 80;
    /// File hits in `agent.files`, and the default a request gets.
    pub const MAX_FILE_HITS: usize = 50;
    pub const DEFAULT_FILE_HITS: u32 = 20;
    /// An `agent.files` query.
    pub const MAX_FILE_QUERY_BYTES: usize = 128;
    /// A file hit's `path`, relative to the folder.
    pub const MAX_FILE_PATH_BYTES: usize = 512;
    /// A draft's `key`: a thread id, or `new:` and a folder id.
    pub const MAX_DRAFT_KEY_BYTES: usize = 64;
    /// A draft's `text`.
    pub const MAX_DRAFT_TEXT_BYTES: usize = 16384;
    /// The start of a draft key for a new thread in a folder.
    pub const DRAFT_NEW_PREFIX: &str = "new:";
    /// The tool step a `question` item becomes for a phone without
    /// [`CONTROL`]: its name and title.
    pub const QUESTION_TOOL_NAME: &str = "question";
    pub const QUESTION_TOOL_TITLE: &str = "Question";
    /// The tool step the plan file's edit becomes for any phone: its name
    /// and title (its path and content stay on the PC).
    pub const PLAN_TOOL_NAME: &str = "plan";
    pub const PLAN_TOOL_TITLE: &str = "Plan";

    /// What an agent can do (`can`). Receivers read a word they don't know as absent.
    pub mod can {
        pub const PLAN: &str = "plan";
        pub const QUESTIONS: &str = "questions";
        pub const STEER: &str = "steer";
        pub const IMAGES: &str = "images";
        pub const MCP_SWITCH: &str = "mcp_switch";
        pub const COMMANDS: &str = "commands";
        /// A fork from the latest message (§6).
        pub const FORK: &str = "fork";
        /// A fork, rewind or edit from an earlier message (§6).
        pub const FORK_AT: &str = "fork_at";
        pub const ALL: &[&str] = &[PLAN, QUESTIONS, STEER, IMAGES, MCP_SWITCH, COMMANDS, FORK, FORK_AT];
    }

    /// A usage window's `state`. Receivers read a word they don't know as [`OK`](limit_state::OK).
    pub mod limit_state {
        pub const OK: &str = "ok";
        pub const WARN: &str = "warn";
        pub const REACHED: &str = "reached";
        pub const ALL: &[&str] = &[OK, WARN, REACHED];
    }

    /// How a user message reached a running thread (`via`). Receivers read a
    /// word they don't know as absent: an ordinary message.
    pub mod via {
        /// Sent while it worked, and read at the agent's next step.
        pub const STEER: &str = "steer";
        /// Waited in the queue for the turn before it to end.
        pub const QUEUE: &str = "queue";
        pub const ALL: &[&str] = &[STEER, QUEUE];
    }

    /// A `plan` item's state. Receivers read a word they don't know as absent.
    pub mod plan_state {
        pub const PROPOSED: &str = "proposed";
        pub const IMPLEMENTED: &str = "implemented";
        pub const REPLACED: &str = "replaced";
        pub const ALL: &[&str] = &[PROPOSED, IMPLEMENTED, REPLACED];
    }

    /// `agent.send`'s `dispatch`: what a message sent while a turn runs does.
    pub mod dispatch {
        /// The PC's choice: it waits its turn.
        pub const AUTO: &str = "auto";
        /// Read by the agent at its next step (queued when it can't be steered).
        pub const STEER: &str = "steer";
        /// Waits for the running turn to end.
        pub const QUEUE: &str = "queue";
        pub const ALL: &[&str] = &[AUTO, STEER, QUEUE];
    }

    /// `agent.queue`'s `op`.
    pub mod queue_op {
        pub const EDIT: &str = "edit";
        pub const REMOVE: &str = "remove";
        pub const SEND_NOW: &str = "send_now";
        pub const ALL: &[&str] = &[EDIT, REMOVE, SEND_NOW];
    }

    /// How a question ended (`agent.questioned`).
    pub mod questioned {
        pub const ANSWERED: &str = "answered";
        pub const DISMISSED: &str = "dismissed";
        pub const EXPIRED: &str = "expired";
        pub const CANCELLED: &str = "cancelled";
        pub const ALL: &[&str] = &[ANSWERED, DISMISSED, EXPIRED, CANCELLED];
    }

    /// A slash command's `kind`. Receivers read a word they don't know as
    /// [`COMMAND`](command_kind::COMMAND).
    pub mod command_kind {
        pub const COMMAND: &str = "command";
        pub const SKILL: &str = "skill";
        pub const ALL: &[&str] = &[COMMAND, SKILL];
    }

    /// A thread's `state`.
    pub mod state {
        pub const WORKING: &str = "working";
        pub const WAITING: &str = "waiting";
        pub const DONE: &str = "done";
        pub const FAILED: &str = "failed";
        pub const INTERRUPTED: &str = "interrupted";
        pub const ALL: &[&str] = &[WORKING, WAITING, DONE, FAILED, INTERRUPTED];
    }

    /// A thread's `mode`, and each catalog agent's `modes`
    /// (`docs/protocol/agents.md` §5.1). Names and descriptions never cross:
    /// each client words them per agent; a word it doesn't know shows as is.
    pub mod mode {
        /// Asks before what the CLI asks about: Claude's "Manual", Codex's
        /// "Ask for approval".
        pub const ASK: &str = "ask";
        /// Edits without asking, still asks before commands: Claude's
        /// "Accept edits".
        pub const ACCEPT_EDITS: &str = "accept_edits";
        /// The CLI decides each action itself: Claude's "Auto", Codex's
        /// "Approve for me".
        pub const AUTO: &str = "auto";
        /// Changes nothing; writes a plan for the user to implement (§5).
        pub const PLAN: &str = "plan";
        /// Nothing is asked: Claude's "Bypass permissions", Codex's "Full access".
        pub const FULL: &str = "full";
        pub const ALL: &[&str] = &[ASK, ACCEPT_EDITS, AUTO, PLAN, FULL];
        /// The words before 0.1.31, for `ask` and `accept_edits`.
        pub const OLD_SUPERVISED: &str = "supervised";
        pub const OLD_AUTO_EDIT: &str = "auto_edit";
        /// The modes a phone without [`CONTROL`](super::CONTROL) knows: the old words.
        pub const LEGACY: &[&str] = &[OLD_SUPERVISED, OLD_AUTO_EDIT];

        /// `word` in today's words: an old word as its new one, any other as is.
        pub fn canonical(word: &str) -> &str {
            match word {
                OLD_SUPERVISED => ASK,
                OLD_AUTO_EDIT => ACCEPT_EDITS,
                other => other,
            }
        }

        /// `word` as a phone without [`CONTROL`](super::CONTROL) knows it:
        /// `accept_edits` as `auto_edit`, everything else as `supervised`,
        /// the one word every such phone knows.
        pub fn legacy(word: &str) -> &'static str {
            match canonical(word) {
                ACCEPT_EDITS => OLD_AUTO_EDIT,
                _ => OLD_SUPERVISED,
            }
        }
    }

    /// An item's `kind`.
    pub mod item {
        pub const USER: &str = "user";
        pub const ASSISTANT: &str = "assistant";
        pub const TOOL: &str = "tool";
        pub const NOTICE: &str = "notice";
        /// The agent thinking; sent only to phones that offer
        /// [`ITEMS2`](super::ITEMS2).
        pub const REASONING: &str = "reasoning";
        /// A plan the agent wrote in plan mode; sent only to phones that
        /// offer [`CONTROL`](super::CONTROL).
        pub const PLAN: &str = "plan";
        /// Questions the agent asked the user; sent only to phones that
        /// offer [`CONTROL`](super::CONTROL).
        pub const QUESTION: &str = "question";
        pub const ALL: &[&str] = &[USER, ASSISTANT, TOOL, NOTICE, REASONING, PLAN, QUESTION];
        /// The kinds a phone without [`ITEMS2`](super::ITEMS2) takes.
        pub const LEGACY: &[&str] = &[USER, ASSISTANT, TOOL, NOTICE];
        /// The kinds a phone without [`CONTROL`](super::CONTROL) takes.
        pub const ITEMS2: &[&str] = &[USER, ASSISTANT, TOOL, NOTICE, REASONING];
    }

    /// An assistant item's `phase`. Receivers read a word they don't know as absent.
    pub mod phase {
        /// Said on the way: more work follows in the turn.
        pub const INTERIM: &str = "interim";
        /// The turn's answer.
        pub const FINAL: &str = "final";
        pub const ALL: &[&str] = &[INTERIM, FINAL];
    }

    /// A tool step's `class`. Receivers read a word they don't know as absent.
    pub mod tool_class {
        pub const COMMAND: &str = "command";
        pub const EDIT: &str = "edit";
        pub const READ: &str = "read";
        pub const SEARCH: &str = "search";
        pub const WEB: &str = "web";
        pub const MCP: &str = "mcp";
        pub const AGENT: &str = "agent";
        pub const TASKS: &str = "tasks";
        pub const OTHER: &str = "other";
        /// The edit that wrote a plan-mode plan to its file outside the
        /// folder: a phone gets it as a bare step, never its path or content.
        pub const PLAN: &str = "plan";
        pub const ALL: &[&str] = &[COMMAND, EDIT, READ, SEARCH, WEB, MCP, AGENT, TASKS, OTHER, PLAN];
    }

    /// A tool step's `status`.
    pub mod tool {
        pub const RUNNING: &str = "running";
        pub const OK: &str = "ok";
        pub const ERROR: &str = "error";
        pub const DENIED: &str = "denied";
        pub const ALL: &[&str] = &[RUNNING, OK, ERROR, DENIED];
    }

    /// A tool step's review's `status` (`AgentToolReview`): what the
    /// agent's own reviewer decided.
    pub mod review {
        pub const APPROVED: &str = "approved";
        pub const DENIED: &str = "denied";
        pub const TIMED_OUT: &str = "timed_out";
        pub const ABORTED: &str = "aborted";
        pub const ALL: &[&str] = &[APPROVED, DENIED, TIMED_OUT, ABORTED];
    }

    /// An ask's `kind`.
    pub mod ask {
        pub const COMMAND: &str = "command";
        pub const EDIT: &str = "edit";
        pub const OTHER: &str = "other";
        pub const ALL: &[&str] = &[COMMAND, EDIT, OTHER];
    }

    /// An `agent.event`'s `kind`.
    pub mod event {
        pub const STATE: &str = "state";
        pub const DELTA: &str = "delta";
        pub const ITEM: &str = "item";
        pub const DONE: &str = "done";
        pub const REMOVED: &str = "removed";
        pub const ALL: &[&str] = &[STATE, DELTA, ITEM, DONE, REMOVED];
    }

    /// How a turn ended (`done` events).
    pub mod outcome {
        pub const DONE: &str = "done";
        pub const FAILED: &str = "failed";
        pub const INTERRUPTED: &str = "interrupted";
        pub const ALL: &[&str] = &[DONE, FAILED, INTERRUPTED];
    }

    /// How an ask ended (`agent.asked`).
    pub mod asked {
        pub const ALLOWED: &str = "allowed";
        pub const DENIED: &str = "denied";
        pub const EXPIRED: &str = "expired";
        pub const CANCELLED: &str = "cancelled";
        pub const ALL: &[&str] = &[ALLOWED, DENIED, EXPIRED, CANCELLED];
    }

    /// `agent.answer`'s `decision`.
    pub mod decision {
        pub const ALLOW: &str = "allow";
        pub const DENY: &str = "deny";
        pub const ALL: &[&str] = &[ALLOW, DENY];
    }

    /// `agent.answer`'s `scope`: only `once` is answered; `thread` is refused.
    pub mod scope {
        pub const ONCE: &str = "once";
        pub const THREAD: &str = "thread";
    }

    /// A plan step's `status`.
    pub mod plan_status {
        pub const PENDING: &str = "pending";
        pub const IN_PROGRESS: &str = "in_progress";
        pub const COMPLETED: &str = "completed";
        pub const ALL: &[&str] = &[PENDING, IN_PROGRESS, COMPLETED];
    }

    /// A session's `state` (§3).
    pub mod session_state {
        pub const WORKING: &str = "working";
        /// Waiting for an answer in the app it runs in, as the agent reported.
        pub const NEEDS_YOU: &str = "needs_you";
        /// It looks like it waits for an answer, inferred from its file: never
        /// counted with [`NEEDS_YOU`].
        pub const MAY_NEED_YOU: &str = "may_need_you";
        pub const IDLE: &str = "idle";
        /// No process has it open.
        pub const ENDED: &str = "ended";
        pub const ALL: &[&str] = &[WORKING, NEEDS_YOU, MAY_NEED_YOU, IDLE, ENDED];
    }

    /// Where a session runs (§3). Receivers read a word they don't know as
    /// [`OTHER`](session_source::OTHER).
    pub mod session_source {
        pub const TERMINAL: &str = "terminal";
        pub const DESKTOP_APP: &str = "desktop_app";
        pub const OTHER: &str = "other";
        pub const ALL: &[&str] = &[TERMINAL, DESKTOP_APP, OTHER];
    }

    /// Why a session can't be continued here (§3).
    pub mod session_blocked {
        /// Something still has it open.
        pub const OPEN: &str = "open";
        /// Its folder isn't one of the PC's agent folders.
        pub const FOLDER: &str = "folder";
        /// The agent can't run now (not installed or signed out).
        pub const AGENT: &str = "agent";
        pub const ALL: &[&str] = &[OPEN, FOLDER, AGENT];
    }
}

/// Whether `id` is an agent, folder, thread or token id: 1 to 40 of `[a-z0-9]`.
pub fn is_valid_agent_id(id: &str) -> bool {
    (1..=agent::MAX_ID_BYTES).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn is_agent_word(word: &str) -> bool {
    (1..=agent::MAX_WORD_BYTES).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_agent_code(code: &str) -> bool {
    (1..=agent::MAX_ERROR_CODE_BYTES).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_agent_item_id(id: &str) -> bool {
    (1..=agent::MAX_ITEM_ID_BYTES).contains(&id.len()) && !id.chars().any(char::is_control)
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `id` is an image's id: 32 lowercase hex digits.
pub fn is_agent_image_id(id: &str) -> bool {
    is_lower_hex(id, agent::IMAGE_ID_BYTES)
}

/// Whether `id` is a queued message's id: 16 lowercase hex digits.
pub fn is_agent_queued_id(id: &str) -> bool {
    is_lower_hex(id, agent::QUEUED_ID_BYTES)
}

/// Whether `id` can be a model id passed to an agent's CLI: 1 to 64 bytes,
/// no control characters or white space, not starting with `-` (contract
/// §Q7: it's one argument, never a flag).
pub fn is_model_id(id: &str) -> bool {
    (1..=agent::MAX_MODEL_ID_BYTES).contains(&id.len())
        && !id.starts_with('-')
        && !id.chars().any(|c| c.is_control() || c.is_whitespace() || is_bidi_control(c))
}

/// Whether `effort` is an effort level: 1 to 16 bytes of `[a-z0-9_]`.
pub fn is_effort(effort: &str) -> bool {
    effort.len() <= agent::MAX_EFFORT_BYTES && is_agent_word(effort)
}

/// Image ids a message carries: at most [`agent::MAX_IMAGES`], each an id, none twice.
fn is_valid_image_ids(ids: &[String]) -> bool {
    ids.len() <= agent::MAX_IMAGES
        && ids.iter().all(|id| is_agent_image_id(id))
        && ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id))
}

fn fits_opt(text: &Option<String>, max: usize) -> bool {
    text.as_ref().is_none_or(|t| t.len() <= max)
}

/// The bidirectional formatting controls agent text may not carry.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `text` without control characters (keeping `\n` and `\t` when
/// `multiline`) and bidi controls, cut to `max` bytes; and whether it was cut.
fn clean_agent_text(text: &str, multiline: bool, max: usize) -> (String, bool) {
    let mut out: String = text
        .chars()
        .filter(|&c| !is_bidi_control(c) && (!c.is_control() || (multiline && matches!(c, '\n' | '\t'))))
        .collect();
    let cut = out.len() > max;
    if cut {
        let end = cut_text(&out, max).len();
        out.truncate(end);
    }
    (out, cut)
}

fn clean_line(text: &mut String, max: usize) {
    *text = clean_agent_text(text, false, max).0;
}

fn clean_opt(text: &mut Option<String>, multiline: bool, max: usize) -> bool {
    match text.as_deref() {
        Some(t) => {
            let (clean, cut) = clean_agent_text(t, multiline, max);
            *text = Some(clean);
            cut
        }
        None => false,
    }
}

/// An item id that names another item (`group`, `deny_of`, an ask's
/// `item`): cleaned, and kept only while it's still a whole item id. A cut
/// id would name nothing.
fn clean_item_ref(id: &mut Option<String>) {
    if let Some(raw) = id.as_deref() {
        let clean = clean_agent_text(raw, false, raw.len()).0;
        *id = is_agent_item_id(&clean).then_some(clean);
    }
}

/// A word (`phase`, `class`) kept only when it's one of `known`: a later
/// word reads as absent rather than failing the message.
fn known_word(word: &mut Option<String>, known: &[&str]) {
    if !word.as_deref().is_some_and(|w| known.contains(&w)) {
        *word = None;
    }
}

/// Whether a wire word this build may not know is still a word: absent, or
/// at most [`agent::MAX_WORD_BYTES`].
fn fits_word(word: &Option<String>) -> bool {
    fits_opt(word, agent::MAX_WORD_BYTES)
}

/// A tool step's `path` as a phone may see it: one line, relative to the
/// thread's folder, or only the file's name when it looks absolute, was cut
/// from the left (`…/me/x.rs`, the agent host's form of a long absolute
/// path) or climbs out with `..`; at most [`agent::MAX_TOOL_PATH_BYTES`],
/// keeping its end. Whether it was cut.
fn clean_tool_path(path: &mut Option<String>) -> bool {
    let Some(raw) = path.as_deref() else { return false };
    let clean = clean_agent_text(raw, false, raw.len()).0;
    let bytes = clean.as_bytes();
    let outside = clean.starts_with(['/', '\\', '~', '…'])
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || clean.split(['/', '\\']).any(|part| part == "..");
    let mut clean = if outside { folder_name(&clean).to_owned() } else { clean };
    let cut = clean.len() > agent::MAX_TOOL_PATH_BYTES;
    if cut {
        let (tail, _) = cut_text_front(&clean, agent::MAX_TOOL_PATH_BYTES - '…'.len_utf8());
        clean = format!("…{tail}");
    }
    *path = (!clean.is_empty()).then_some(clean);
    cut
}

/// One agent in an [`AgentCatalog`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCatalogAgent {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub signed_in: bool,
    /// The command that signs it in, run on the PC (`claude auth login`).
    pub login_hint: String,
    /// How it's signed in: `subscription`, `api_key` or `other`. Nothing
    /// else about the account ever crosses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    /// The models its CLI reports on the PC, at most [`agent::MAX_MODELS`];
    /// empty until it has said (offer "Default" and a typed model then).
    /// [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<AgentModel>,
    /// What it can do: words of [`agent::can`]. [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub can: Vec<String>,
    /// Its usage windows as its CLI last reported them. [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<AgentLimit>,
    /// The modes a thread of it may use, words of [`agent::mode`] in its
    /// CLI's own order, at most [`agent::MAX_MODES`]; a phone may choose any
    /// of them. A word the phone doesn't know is shown as is. Empty: none
    /// may be chosen (the PC hasn't probed it). [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<String>,
}

impl std::fmt::Debug for AgentCatalogAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCatalogAgent")
            .field("id", &self.id)
            .field("installed", &self.installed)
            .field("signed_in", &self.signed_in)
            .field("models", &self.models.len())
            .field("can", &self.can)
            .field("limits", &self.limits)
            .field("modes", &self.modes)
            .finish_non_exhaustive()
    }
}

impl AgentCatalogAgent {
    fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && self.name.len() <= agent::MAX_LABEL_BYTES
            && self.login_hint.len() <= agent::MAX_LABEL_BYTES
            && self.auth.as_deref().is_none_or(is_agent_word)
            && self.models.len() <= agent::MAX_MODELS
            && self.models.iter().all(AgentModel::is_valid)
            && self.can.len() <= agent::MAX_CAN
            && self.can.iter().all(|c| c.len() <= agent::MAX_WORD_BYTES)
            && self.limits.len() <= agent::MAX_LIMITS
            && self.limits.iter().all(AgentLimit::is_valid)
            && self.modes.len() <= agent::MAX_MODES
            && self.modes.iter().all(|m| is_agent_word(m))
    }

    fn clean(&mut self) {
        clean_line(&mut self.name, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.login_hint, agent::MAX_LABEL_BYTES);
        if !self.auth.as_deref().is_none_or(is_agent_word) {
            self.auth = None;
        }
        self.models =
            std::mem::take(&mut self.models).into_iter().filter_map(AgentModel::sanitized).collect();
        self.models.truncate(agent::MAX_MODELS);
        let mut seen = Vec::new();
        self.can.retain(|c| {
            let keep = agent::can::ALL.contains(&c.as_str()) && !seen.contains(c);
            if keep {
                seen.push(c.clone());
            }
            keep
        });
        self.limits =
            std::mem::take(&mut self.limits).into_iter().filter_map(AgentLimit::sanitized).collect();
        self.limits.truncate(agent::MAX_LIMITS);
        let mut modes: Vec<String> = Vec::new();
        for word in std::mem::take(&mut self.modes) {
            let word = agent::mode::canonical(&word);
            if is_agent_word(word) && !modes.iter().any(|m| m == word) {
                modes.push(word.to_owned());
            }
        }
        modes.truncate(agent::MAX_MODES);
        self.modes = modes;
    }

    /// The agent as a phone without [`agent::CONTROL`] takes it: no models,
    /// `can`, limits or modes.
    pub fn for_legacy(mut self) -> Self {
        self.models = Vec::new();
        self.can = Vec::new();
        self.limits = Vec::new();
        self.modes = Vec::new();
        self
    }

    /// Whether it can do `what` (one of [`agent::can`]).
    pub fn can(&self, what: &str) -> bool {
        self.can.iter().any(|c| c == what)
    }

    /// Whether a thread of it may use `mode` (one of [`agent::mode`]).
    pub fn offers(&self, mode: &str) -> bool {
        self.modes.iter().any(|m| m == mode)
    }
}

/// One folder in an [`AgentCatalog`]: its id and label, never its path.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCatalogFolder {
    pub id: String,
    pub label: String,
    /// The PC keeps a restore point for each turn in it (§6); false from a
    /// PC that doesn't say.
    #[serde(default)]
    pub checkpoints: bool,
    /// The PC fetches its remote every few minutes while a thread of it is
    /// shown ("Keep in step with the remote", §8). Set on the PC only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_remote: bool,
    // ---- Project scripts (`docs/protocol/agents.md` §12) ----
    /// "Phones can run these": a phone may start and stop its scripts. Set
    /// on the PC only; off unless the PC says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone_scripts: bool,
    /// How many scripts the folder has, at most [`scripts::MAX_SCRIPTS`],
    /// whether or not they're listed.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub script_count: u8,
    /// Its scripts, in order: only with `phone_scripts`, empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<AgentScript>,
    // ---- New thread in any folder (`docs/protocol/agents.md` §15) ----
    /// When a thread there was last started or moved, else when it was
    /// added (Unix ms); 0 from a PC that doesn't say.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub used: u64,
    /// It holds a git repository of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repo: bool,
    /// What its newest thread ran with, its title and branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<AgentFolderLast>,
    // ---- Modes (`docs/protocol/agents.md` §5.1) ----
    /// The mode each agent last started or ran with here, at most one per
    /// agent and [`agent::MAX_AGENTS`], never `plan`: a new thread there
    /// starts in it while the agent still offers it, else in `ask`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<AgentFolderMode>,
}

/// A folder's remembered mode for one agent.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFolderMode {
    pub agent: String,
    /// A word of [`agent::mode`], never `plan`.
    pub mode: String,
}

impl AgentFolderMode {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent) && is_agent_word(&self.mode) && self.mode != agent::mode::PLAN
    }
}

/// A folder's modes within their limits: in today's words, bad ones and
/// `plan` left out, the first one for each agent kept.
fn clean_folder_modes(modes: &mut Vec<AgentFolderMode>) {
    let mut kept: Vec<AgentFolderMode> = Vec::new();
    for mut m in std::mem::take(modes) {
        m.mode = agent::mode::canonical(&m.mode).to_owned();
        if m.is_valid() && !kept.iter().any(|k| k.agent == m.agent) {
            kept.push(m);
        }
    }
    kept.truncate(agent::MAX_AGENTS);
    *modes = kept;
}

/// A folder's newest thread (§15): what it ran with, its title, the branch
/// it was on. The first quick pick for a new thread there, and the folder's
/// card. `model` absent: the agent's default; `effort` absent: the model's.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFolderLast {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Never prints the title.
impl std::fmt::Debug for AgentFolderLast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentFolderLast")
            .field("agent", &self.agent)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish_non_exhaustive()
    }
}

impl AgentFolderLast {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent)
            && self.model.as_deref().is_none_or(is_model_id)
            && self.effort.as_deref().is_none_or(is_effort)
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && self.branch.as_deref().is_none_or(is_branch_name)
    }

    /// Within its limits: the title cleaned and cut, a branch that isn't one
    /// dropped; `None` when the agent, model or effort isn't well formed.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.agent)
            || !self.model.as_deref().is_none_or(is_model_id)
            || !self.effort.as_deref().is_none_or(is_effort)
        {
            return None;
        }
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        if !self.branch.as_deref().is_none_or(is_branch_name) {
            self.branch = None;
        }
        Some(self)
    }
}

fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}

/// Never prints a script.
impl std::fmt::Debug for AgentCatalogFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCatalogFolder")
            .field("id", &self.id)
            .field("phone_scripts", &self.phone_scripts)
            .field("script_count", &self.script_count)
            .finish_non_exhaustive()
    }
}

/// Body of `agent.catalog`: what a phone may start on this PC. No agents
/// means the host isn't running.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentCatalog {
    #[serde(default)]
    pub agents: Vec<AgentCatalogAgent>,
    #[serde(default)]
    pub folders: Vec<AgentCatalogFolder>,
    /// This phone may push and open pull requests (§8): the PC's
    /// `agent_push` toggle for it. The PC's core sets it for each phone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub push: bool,
    /// This phone adds agent folders without the PC asking first (§15):
    /// the PC's `agent_folders` toggle for it. The PC's core sets it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub add_folders: bool,
}

impl std::fmt::Debug for AgentCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentCatalog")
            .field("agents", &self.agents)
            .field("folders", &self.folders.len())
            .field("push", &self.push)
            .field("add_folders", &self.add_folders)
            .finish()
    }
}

impl AgentCatalog {
    pub fn is_valid(&self) -> bool {
        self.agents.len() <= agent::MAX_AGENTS
            && self.agents.iter().all(AgentCatalogAgent::is_valid)
            && self.folders.len() <= agent::MAX_FOLDERS
            && self.folders.iter().all(|f| {
                is_valid_agent_id(&f.id)
                    && f.label.len() <= agent::MAX_LABEL_BYTES
                    && agent_scripts::is_valid_folder_scripts(f)
                    && f.modes.len() <= agent::MAX_AGENTS
                    && f.modes.iter().all(AgentFolderMode::is_valid)
            })
    }

    /// The catalog within its limits: bad entries and extra ones left out,
    /// text cleaned and cut.
    pub fn sanitized(mut self) -> Self {
        self.agents.retain(|a| is_valid_agent_id(&a.id));
        self.agents.truncate(agent::MAX_AGENTS);
        for a in &mut self.agents {
            a.clean();
        }
        self.folders.retain(|f| is_valid_agent_id(&f.id));
        self.folders.truncate(agent::MAX_FOLDERS);
        for f in &mut self.folders {
            clean_line(&mut f.label, agent::MAX_LABEL_BYTES);
            agent_scripts::clean_folder_scripts(f);
            // A bad `last` or mode is dropped, never the folder.
            f.last = f.last.take().and_then(AgentFolderLast::sanitized);
            clean_folder_modes(&mut f.modes);
        }
        self
    }

    /// The catalog as a phone without [`agent::CONTROL`] takes it: the
    /// agents and folders without what §5 added.
    pub fn for_legacy(mut self) -> Self {
        self.agents = self.agents.into_iter().map(AgentCatalogAgent::for_legacy).collect();
        for f in &mut self.folders {
            f.modes = Vec::new();
        }
        self
    }
}

/// A thread as a phone sees it (`AgentThread`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentThread {
    pub id: String,
    pub agent: String,
    /// The folder's label.
    pub folder: String,
    pub title: String,
    /// One of [`agent::state`].
    pub state: String,
    /// One of [`agent::mode`].
    pub mode: String,
    /// Started by the phone this is sent to.
    #[serde(default)]
    pub from_phone: bool,
    /// Unix milliseconds.
    pub updated: u64,
    /// Requests waiting for an answer.
    #[serde(default)]
    pub asks: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why it failed, as a word: `usage_limit` (`error` may end in
    /// `|resets_ms=<Unix ms>`), `login`, or the agent's own code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// What a running turn is doing now (the tool's own description, else
    /// its title, `Run command`); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// When `state` began, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// The agent's own plan for the turn, when it made one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Vec<AgentPlanStep>>,
    /// The model chosen for its next turn; absent: the CLI's default (§5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort chosen for its next turn; absent: the model's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The model the CLI says answered last, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_model: Option<String>,
    /// Messages waiting for the running turn to end, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<AgentQueued>,
    /// The queue waits for the user: the last turn didn't finish.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_held: bool,
    /// How full the context is, as the CLI last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<AgentContext>,
    /// The user's own MCP servers in this thread: counts, never names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<AgentMcp>,
    /// Questions waiting for an answer (not counted in `asks`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub asking: u32,
    // ---- History and undo (`docs/protocol/agents.md` §6) ----
    /// In the "Pinned" section.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// On the "Archived" shelf: out of the main list, still searchable.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// Marked unread, or something happened in it since anyone looked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// Out of the main list until then, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until_ms: Option<u64>,
    /// The newest turn's number; 0 when none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turns: u32,
    /// Made by a fork of that thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<AgentForkedFrom>,
    /// Brought in from a session found on the PC.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub found: bool,
    /// It can be read but not continued: one of [`history::readonly`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readonly: Option<String>,
    /// The last rewind can be undone until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<AgentUndo>,
    // ---- Source control (`docs/protocol/agents.md` §8) ----
    /// The branch its folder is on; absent: not a repository, or not read yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// It works in a worktree of its own: its label and branch, never its path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<AgentGitWorktree>,
    /// Files with changes not committed, as the PC last read them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u32>,
    /// What its agent wrote when asked for a commit message or a pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<AgentWrote>,
    // ---- The phone beside the PC (`docs/protocol/agents.md` §11) ----
    /// TCP ports its agent's processes listen on (dev servers), oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<AgentPort>,
    // ---- Project scripts (`docs/protocol/agents.md` §12) ----
    /// Its scripts' runs: running first, then ended ones the PC still keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<AgentRunBrief>,
}

/// One step of a thread's plan (`AgentThread.plan`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPlanStep {
    pub text: String,
    /// One of [`agent::plan_status`].
    pub status: String,
}

impl std::fmt::Debug for AgentPlanStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPlanStep").field("status", &self.status).finish_non_exhaustive()
    }
}

impl AgentPlanStep {
    fn is_valid(&self) -> bool {
        self.text.len() <= agent::MAX_PLAN_TEXT_BYTES
            && agent::plan_status::ALL.contains(&self.status.as_str())
    }
}

/// Whether `plan` is within its limits.
fn is_valid_plan(plan: &Option<Vec<AgentPlanStep>>) -> bool {
    plan.as_ref()
        .is_none_or(|steps| steps.len() <= agent::MAX_PLAN_STEPS && steps.iter().all(AgentPlanStep::is_valid))
}

/// `plan` within its limits: steps with an unknown status left out, the
/// rest cut to [`agent::MAX_PLAN_STEPS`], their text cleaned and cut.
fn clean_plan(plan: &mut Option<Vec<AgentPlanStep>>) {
    if let Some(steps) = plan {
        steps.retain(|step| agent::plan_status::ALL.contains(&step.status.as_str()));
        steps.truncate(agent::MAX_PLAN_STEPS);
        for step in steps.iter_mut() {
            clean_line(&mut step.text, agent::MAX_PLAN_TEXT_BYTES);
        }
    }
}

/// Never prints the title, summary or error (protocol v1 §11).
impl std::fmt::Debug for AgentThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentThread")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("state", &self.state)
            .field("mode", &self.mode)
            .field("from_phone", &self.from_phone)
            .field("asks", &self.asks)
            .field("queued", &self.queued.len())
            .field("asking", &self.asking)
            .finish_non_exhaustive()
    }
}

impl AgentThread {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && is_valid_agent_id(&self.agent)
            && self.folder.len() <= agent::MAX_LABEL_BYTES
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && agent::state::ALL.contains(&self.state.as_str())
            // The old words too: a phone without `agent.control` is sent them.
            && agent::mode::ALL.contains(&agent::mode::canonical(&self.mode))
            && fits_opt(&self.summary, agent::MAX_SUMMARY_BYTES)
            && fits_opt(&self.error, agent::MAX_ERROR_BYTES)
            && self.error_code.as_deref().is_none_or(is_agent_code)
            && fits_opt(&self.step, agent::MAX_STEP_BYTES)
            && is_valid_plan(&self.plan)
            && self.model.as_deref().is_none_or(is_model_id)
            && self.effort.as_deref().is_none_or(is_effort)
            && fits_opt(&self.answered_model, agent::MAX_MODEL_ID_BYTES)
            && self.queued.len() <= agent::MAX_QUEUED
            && self.queued.iter().all(AgentQueued::is_valid)
            && agent_history::is_valid_thread_history(self)
            && agent_git::is_valid_thread_git(self)
            && agent_beside::is_valid_thread_ports(self)
            && agent_scripts::is_valid_thread_runs(self)
    }

    /// The thread within its limits, or `None` when an id or a wire word is
    /// bad. An old mode word reads as today's.
    pub fn sanitized(mut self) -> Option<Self> {
        self.mode = agent::mode::canonical(&self.mode).to_owned();
        if !is_valid_agent_id(&self.id)
            || !is_valid_agent_id(&self.agent)
            || !agent::state::ALL.contains(&self.state.as_str())
            || !agent::mode::ALL.contains(&self.mode.as_str())
        {
            return None;
        }
        clean_line(&mut self.folder, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        clean_opt(&mut self.summary, false, agent::MAX_SUMMARY_BYTES);
        clean_opt(&mut self.error, false, agent::MAX_ERROR_BYTES);
        if !self.error_code.as_deref().is_none_or(is_agent_code) {
            self.error_code = None;
        }
        clean_opt(&mut self.step, false, agent::MAX_STEP_BYTES);
        clean_plan(&mut self.plan);
        if !self.model.as_deref().is_none_or(is_model_id) {
            self.model = None;
        }
        if !self.effort.as_deref().is_none_or(is_effort) {
            self.effort = None;
        }
        clean_opt(&mut self.answered_model, false, agent::MAX_MODEL_ID_BYTES);
        if self.answered_model.as_deref().is_some_and(str::is_empty) {
            self.answered_model = None;
        }
        self.queued =
            std::mem::take(&mut self.queued).into_iter().filter_map(AgentQueued::sanitized).collect();
        self.queued.truncate(agent::MAX_QUEUED);
        agent_history::clean_thread_history(&mut self);
        agent_git::clean_thread_git(&mut self);
        agent_beside::clean_thread_ports(&mut self);
        agent_scripts::clean_thread_runs(&mut self);
        Some(self)
    }

    /// The thread as a phone without [`agent::CONTROL`] takes it: its mode
    /// in the old words ([`agent::mode::legacy`]), and what §5 added left out.
    pub fn for_legacy(mut self) -> Self {
        self.mode = agent::mode::legacy(&self.mode).to_owned();
        self.model = None;
        self.effort = None;
        self.answered_model = None;
        self.queued = Vec::new();
        self.queue_held = false;
        self.context = None;
        self.mcp = None;
        self.asking = 0;
        self
    }

    /// Whether a turn is running (`working` or `waiting`).
    pub fn is_running(&self) -> bool {
        matches!(self.state.as_str(), agent::state::WORKING | agent::state::WAITING)
    }
}

/// A tool step in an [`AgentItem`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentTool {
    pub name: String,
    pub title: String,
    /// The command or a diff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// One of [`agent::tool`].
    pub status: String,
    /// The tail of what it printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// What kind of step it is: one of [`agent::tool_class`]. Absent from
    /// older PCs, and when the word isn't known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The file an edit or a read is about: relative to the thread's folder,
    /// or the file's name alone outside it. Never an absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The PC allowed it from the thread's "Always allow" rule, without
    /// asking anyone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_rule: bool,
    /// What the agent's own reviewer decided about it, without asking
    /// anyone (Codex's "Approve for me", Claude's Auto); absent when it
    /// didn't review it, and from older PCs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<AgentToolReview>,
}

/// Never prints the detail, output or path (protocol v1 §11).
impl std::fmt::Debug for AgentTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTool")
            .field("status", &self.status)
            .field("class", &self.class)
            .field("by_rule", &self.by_rule)
            .field("review", &self.review)
            .finish_non_exhaustive()
    }
}

/// A tool step's automatic review ([`AgentTool::review`], §2.4).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentToolReview {
    /// One of [`agent::review`].
    pub status: String,
    /// The reviewer's word for the risk (`low`, `medium`, `high`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    /// Why, in the reviewer's words: at most [`agent::MAX_REVIEW_RATIONALE_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

/// Never prints the rationale (protocol v1 §11).
impl std::fmt::Debug for AgentToolReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentToolReview").field("status", &self.status).finish_non_exhaustive()
    }
}

impl AgentToolReview {
    fn is_valid(&self) -> bool {
        agent::review::ALL.contains(&self.status.as_str())
            && fits_word(&self.risk)
            && fits_opt(&self.rationale, agent::MAX_REVIEW_RATIONALE_BYTES)
    }

    /// The review within its limits, or `None` for a status this build
    /// doesn't know. A risk that isn't a short word is left out.
    fn sanitized(mut self) -> Option<Self> {
        if !agent::review::ALL.contains(&self.status.as_str()) {
            return None;
        }
        if clean_opt(&mut self.risk, false, agent::MAX_WORD_BYTES)
            || self.risk.as_deref().is_some_and(str::is_empty)
        {
            self.risk = None;
        }
        clean_opt(&mut self.rationale, true, agent::MAX_REVIEW_RATIONALE_BYTES);
        Some(self)
    }
}

impl AgentTool {
    fn is_valid(&self) -> bool {
        self.name.len() <= agent::MAX_LABEL_BYTES
            && self.title.len() <= agent::MAX_ASK_TITLE_BYTES
            && fits_opt(&self.detail, agent::MAX_TOOL_DETAIL_BYTES)
            && agent::tool::ALL.contains(&self.status.as_str())
            && fits_opt(&self.output, agent::MAX_TOOL_OUTPUT_BYTES)
            && fits_word(&self.class)
            && fits_opt(&self.path, agent::MAX_TOOL_PATH_BYTES)
            && self.review.as_ref().is_none_or(AgentToolReview::is_valid)
    }

    /// Cleans and cuts the text; whether anything was cut. A review with a
    /// status this build doesn't know is left out.
    fn clean(&mut self) -> bool {
        clean_line(&mut self.name, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.title, agent::MAX_ASK_TITLE_BYTES);
        let detail = clean_opt(&mut self.detail, true, agent::MAX_TOOL_DETAIL_BYTES);
        let output = clean_opt(&mut self.output, true, agent::MAX_TOOL_OUTPUT_BYTES);
        known_word(&mut self.class, agent::tool_class::ALL);
        let path = clean_tool_path(&mut self.path);
        self.review = self.review.take().and_then(AgentToolReview::sanitized);
        detail || output || path
    }
}

/// One entry of a thread's transcript (`AgentItem`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentItem {
    /// 1-based, per thread, never reused.
    pub seq: u64,
    pub id: String,
    /// One of [`agent::item`].
    pub kind: String,
    /// Unix milliseconds.
    pub when: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<AgentTool>,
    /// The turn it belongs to, 1-based per thread; absent on items from
    /// before turns were kept, and from older PCs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// An assistant item's place in its turn: one of [`agent::phase`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// When it finished, Unix milliseconds: an answer done, a tool ended,
    /// thinking stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
    /// The id of the tool item it was produced inside (a sub-agent's work).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// A user item: the id of the tool step this message denied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny_of: Option<String>,
    /// A user item sent while a turn ran: one of [`agent::via`] (§5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// A user item's images, at most [`agent::MAX_IMAGES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<AgentImage>,
    /// A `plan` item's state: one of [`agent::plan_state`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_state: Option<String>,
    /// A `question` item: how many it asked, and how it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<AgentItemQuestion>,
    /// A `notice` item: which notice, for those a client acts on (§6): one
    /// of [`history::notice`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Never prints the text or the ids it names (protocol v1 §11).
impl std::fmt::Debug for AgentItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentItem")
            .field("seq", &self.seq)
            .field("kind", &self.kind)
            .field("bytes", &self.text.as_ref().map_or(0, String::len))
            .field("tool", &self.tool)
            .field("turn", &self.turn)
            .field("phase", &self.phase)
            .field("via", &self.via)
            .field("images", &self.images.len())
            .field("plan_state", &self.plan_state)
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

impl AgentItem {
    /// A thread's item: `seq` is 1-based.
    pub fn is_valid(&self) -> bool {
        self.seq >= 1 && self.is_valid_in_session()
    }

    /// A session's item (§3): its `seq` comes from the file and may be 0. A
    /// `phase` or a tool's `class` this build doesn't know is fine: it
    /// reads as absent.
    pub fn is_valid_in_session(&self) -> bool {
        is_agent_item_id(&self.id)
            && agent::item::ALL.contains(&self.kind.as_str())
            && fits_opt(&self.text, agent::MAX_ITEM_TEXT_BYTES)
            && self.tool.as_ref().is_none_or(AgentTool::is_valid)
            && fits_word(&self.phase)
            && self.group.as_deref().is_none_or(is_agent_item_id)
            && self.deny_of.as_deref().is_none_or(is_agent_item_id)
            && fits_word(&self.via)
            && self.images.len() <= agent::MAX_IMAGES
            && self.images.iter().all(AgentImage::is_valid)
            && fits_word(&self.plan_state)
            && self.question.as_ref().is_none_or(AgentItemQuestion::is_valid)
            && fits_word(&self.notice)
    }

    /// The item within its limits (text cut is flagged `truncated`), or
    /// `None` when its id, seq or kind is bad.
    pub fn sanitized(self) -> Option<Self> {
        if self.seq == 0 {
            return None;
        }
        self.sanitized_in_session()
    }

    /// [`sanitized`](Self::sanitized) for a session's item, whose `seq` may
    /// be 0. A `phase` other than an assistant's, a `deny_of` other than a
    /// user's, an unknown word, turn 0 and an id that isn't one are left out.
    pub fn sanitized_in_session(mut self) -> Option<Self> {
        if !is_agent_item_id(&self.id) || !agent::item::ALL.contains(&self.kind.as_str()) {
            return None;
        }
        let text_cut = clean_opt(&mut self.text, true, agent::MAX_ITEM_TEXT_BYTES);
        let mut tool_cut = false;
        if let Some(tool) = &mut self.tool {
            if !agent::tool::ALL.contains(&tool.status.as_str()) {
                return None;
            }
            tool_cut = tool.clean();
        }
        self.truncated |= text_cut || tool_cut;
        if self.turn == Some(0) {
            self.turn = None;
        }
        if self.kind == agent::item::ASSISTANT {
            known_word(&mut self.phase, agent::phase::ALL);
        } else {
            self.phase = None;
        }
        clean_item_ref(&mut self.group);
        if self.kind == agent::item::USER {
            clean_item_ref(&mut self.deny_of);
            known_word(&mut self.via, agent::via::ALL);
            self.images =
                std::mem::take(&mut self.images).into_iter().filter_map(AgentImage::sanitized).collect();
            self.images.truncate(agent::MAX_IMAGES);
        } else {
            self.deny_of = None;
            self.via = None;
            self.images = Vec::new();
        }
        if self.kind == agent::item::PLAN {
            known_word(&mut self.plan_state, agent::plan_state::ALL);
        } else {
            self.plan_state = None;
        }
        self.question = match self.question.take() {
            Some(question) if self.kind == agent::item::QUESTION => Some(question.sanitized()),
            _ => None,
        };
        if self.kind == agent::item::NOTICE {
            known_word(&mut self.notice, history::notice::ALL);
        } else {
            self.notice = None;
        }
        Some(self)
    }

    /// The item as a phone with these capabilities takes it: the plan
    /// file's edit as a bare step (never its path or content), then
    /// [`for_control_legacy`](Self::for_control_legacy) without
    /// [`agent::CONTROL`] and [`for_legacy`](Self::for_legacy) without
    /// [`agent::ITEMS2`]. Its `seq` always stays, so a phone sees no gap.
    pub fn for_phone(self, items2: bool, control: bool) -> Self {
        let item = self.without_plan_file(control);
        let item = if control { item } else { item.for_control_legacy() };
        if items2 { item } else { item.for_legacy() }
    }

    /// A tool step of class [`agent::tool_class::PLAN`] (Claude writing its
    /// plan to a file outside the folder) as a step named "plan", titled
    /// "Plan", with no detail, output, path or text. The class stays only
    /// for a phone with [`agent::CONTROL`] (it hides such steps).
    fn without_plan_file(mut self, control: bool) -> Self {
        let Some(tool) = &self.tool else { return self };
        if tool.class.as_deref() != Some(agent::tool_class::PLAN) {
            return self;
        }
        self.text = None;
        self.truncated = false;
        self.tool = Some(AgentTool {
            name: agent::PLAN_TOOL_NAME.to_owned(),
            title: agent::PLAN_TOOL_TITLE.to_owned(),
            status: tool.status.clone(),
            class: control.then(|| agent::tool_class::PLAN.to_owned()),
            by_rule: tool.by_rule,
            ..AgentTool::default()
        });
        self
    }

    /// The item as a phone without [`agent::CONTROL`] takes it (§5): a
    /// `plan` item is an `assistant` item with the plan's text; a `question`
    /// item is a tool step named `question`, titled "Question", running
    /// until it ends, with no text. The fields §5 added go.
    pub fn for_control_legacy(mut self) -> Self {
        match self.kind.as_str() {
            agent::item::PLAN => {
                self.kind = agent::item::ASSISTANT.to_owned();
            }
            agent::item::QUESTION => {
                let ended = self.end.is_some() || self.question.as_ref().is_some_and(|q| q.outcome.is_some());
                let status = if ended { agent::tool::OK } else { agent::tool::RUNNING };
                self.kind = agent::item::TOOL.to_owned();
                self.text = None;
                self.truncated = false;
                self.tool = Some(AgentTool {
                    name: agent::QUESTION_TOOL_NAME.to_owned(),
                    title: agent::QUESTION_TOOL_TITLE.to_owned(),
                    status: status.to_owned(),
                    ..AgentTool::default()
                });
            }
            _ => {}
        }
        if let Some(tool) = &mut self.tool
            && tool.class.as_deref() == Some(agent::tool_class::PLAN)
        {
            tool.class = None;
        }
        self.via = None;
        self.images = Vec::new();
        self.plan_state = None;
        self.question = None;
        self
    }

    /// The item as a phone without [`agent::ITEMS2`] takes it (§2.4): a
    /// `reasoning` item becomes a tool step named `reasoning`, titled
    /// "Thinking", running until it ends, with no text, so its `seq` still
    /// counts. Any other item is unchanged; such a phone ignores the fields
    /// it doesn't know.
    pub fn for_legacy(mut self) -> Self {
        if self.kind != agent::item::REASONING {
            return self;
        }
        let status = if self.end.is_some() { agent::tool::OK } else { agent::tool::RUNNING };
        self.kind = agent::item::TOOL.to_owned();
        self.text = None;
        self.truncated = false;
        self.phase = None;
        self.deny_of = None;
        self.tool = Some(AgentTool {
            name: agent::REASONING_TOOL_NAME.to_owned(),
            title: agent::REASONING_TOOL_TITLE.to_owned(),
            status: status.to_owned(),
            ..AgentTool::default()
        });
        self
    }

    /// Whether it's the agent thinking (`reasoning`).
    pub fn is_reasoning(&self) -> bool {
        self.kind == agent::item::REASONING
    }
}

/// A request waiting for an answer (`AgentAsk`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentAsk {
    /// Single use.
    pub token: String,
    pub thread: String,
    pub thread_title: String,
    pub agent: String,
    /// One of [`agent::ask`].
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The agent's own words about why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    /// Unix milliseconds.
    pub expires: u64,
    /// The id of the tool item the request belongs to; absent from older PCs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Denying it stops the agent's turn (Codex offered no way to refuse
    /// just this step): Deny says so. Absent from older PCs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deny_stops: bool,
}

/// Never prints the token, command, diff, path or reason (protocol v1 §11).
impl std::fmt::Debug for AgentAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAsk")
            .field("thread", &self.thread)
            .field("agent", &self.agent)
            .field("kind", &self.kind)
            .field("truncated", &self.truncated)
            .field("deny_stops", &self.deny_stops)
            .finish_non_exhaustive()
    }
}

impl AgentAsk {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && is_valid_agent_id(&self.thread)
            && is_valid_agent_id(&self.agent)
            && self.thread_title.len() <= agent::MAX_TITLE_BYTES
            && agent::ask::ALL.contains(&self.kind.as_str())
            && self.title.len() <= agent::MAX_ASK_TITLE_BYTES
            && fits_opt(&self.command, agent::MAX_COMMAND_BYTES)
            && fits_opt(&self.diff, agent::MAX_DIFF_BYTES)
            && fits_opt(&self.path, agent::MAX_PATH_BYTES)
            && fits_opt(&self.reason, agent::MAX_REASON_BYTES)
            && self.item.as_deref().is_none_or(is_agent_item_id)
    }

    /// The ask within its limits (a command or diff cut is flagged
    /// `truncated`), or `None` when an id or its kind is bad. An `item`
    /// that isn't an item id is left out; a `path` is never absolute (§2.4).
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token)
            || !is_valid_agent_id(&self.thread)
            || !is_valid_agent_id(&self.agent)
            || !agent::ask::ALL.contains(&self.kind.as_str())
        {
            return None;
        }
        clean_line(&mut self.thread_title, agent::MAX_TITLE_BYTES);
        clean_line(&mut self.title, agent::MAX_ASK_TITLE_BYTES);
        let command = clean_opt(&mut self.command, true, agent::MAX_COMMAND_BYTES);
        let diff = clean_opt(&mut self.diff, true, agent::MAX_DIFF_BYTES);
        let path = clean_tool_path(&mut self.path);
        clean_opt(&mut self.reason, true, agent::MAX_REASON_BYTES);
        clean_item_ref(&mut self.item);
        self.truncated |= command || diff || path;
        Some(self)
    }
}

/// What the user said when denying (`agent.answer`, `agent.asked`): one or
/// more lines without control characters other than newline and tab and
/// without bidi controls, at most [`agent::MAX_DENY_MESSAGE_BYTES`]; `None`
/// when nothing but space is left.
pub fn clean_deny_message(message: &str) -> Option<String> {
    let clean = clean_agent_text(message, true, agent::MAX_DENY_MESSAGE_BYTES).0;
    (!clean.trim().is_empty()).then_some(clean)
}

/// Sorts `items` by `seq` and keeps the newest [`agent::MAX_ITEMS`]; whether
/// any went. Their size is no limit: a page larger than a frame comes in
/// parts (`docs/protocol/v1.md` §4.4).
fn keep_newest_items(items: &mut Vec<AgentItem>) -> bool {
    items.sort_by_key(|i| i.seq);
    let drop = items.len().saturating_sub(agent::MAX_ITEMS);
    items.drain(..drop);
    drop > 0
}

/// The answer to `agent.read` (paged): a page of a thread's transcript and its asks.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentItems {
    pub thread: AgentThread,
    #[serde(default)]
    pub items: Vec<AgentItem>,
    #[serde(default)]
    pub more_before: bool,
    #[serde(default)]
    pub asks: Vec<AgentAsk>,
    /// Questions waiting in the thread (§5); a secret one without its asks.
    /// [`agent::CONTROL`] only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<AgentQuestion>,
}

impl std::fmt::Debug for AgentItems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentItems")
            .field("thread", &self.thread)
            .field("items", &self.items.len())
            .field("more_before", &self.more_before)
            .field("asks", &self.asks.len())
            .field("questions", &self.questions.len())
            .finish()
    }
}

impl AgentItems {
    pub fn is_valid(&self) -> bool {
        self.thread.is_valid()
            && self.items.len() <= agent::MAX_ITEMS
            && self.items.iter().all(AgentItem::is_valid)
            && self.asks.len() <= agent::MAX_ASKS
            && self.asks.iter().all(AgentAsk::is_valid)
            && self.questions.len() <= agent::MAX_PAGE_QUESTIONS
            && self.questions.iter().all(AgentQuestion::is_valid)
    }

    /// The page within its limits: bad items and asks left out, then the
    /// oldest items past [`agent::MAX_ITEMS`] (`more_before` is then set).
    /// `None` when the thread is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        self.thread = self.thread.sanitized()?;
        self.items = self.items.into_iter().filter_map(AgentItem::sanitized).collect();
        self.more_before |= keep_newest_items(&mut self.items);
        self.asks = self.asks.into_iter().filter_map(AgentAsk::sanitized).collect();
        self.asks.truncate(agent::MAX_ASKS);
        self.questions = self.questions.into_iter().filter_map(AgentQuestion::sanitized).collect();
        self.questions.truncate(agent::MAX_PAGE_QUESTIONS);
        Some(self)
    }

    /// The page as a phone with these capabilities takes it: each item as
    /// [`AgentItem::for_phone`] makes it; without [`agent::CONTROL`] the
    /// thread's legacy form and no questions; a secret question's asks never.
    pub fn for_phone(mut self, items2: bool, control: bool) -> Self {
        self.items = self.items.into_iter().map(|item| item.for_phone(items2, control)).collect();
        if control {
            self.questions = self.questions.into_iter().map(AgentQuestion::for_phone).collect();
        } else {
            self.thread = self.thread.for_legacy();
            self.questions = Vec::new();
        }
        self
    }
}

/// Body of an `agent.event` (`AgentEvent`, `docs/protocol/agents.md` §2).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentEvent {
    pub thread: String,
    /// One of [`agent::event`].
    pub kind: String,
    /// `state`, `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<AgentThread>,
    /// `delta`: the item's `seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// `delta`: the byte offset of `text` in the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `item`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<AgentItem>,
    /// `done`: one of [`agent::outcome`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Never prints text or the summary (protocol v1 §11).
impl std::fmt::Debug for AgentEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentEvent")
            .field("thread", &self.thread)
            .field("kind", &self.kind)
            .field("seq", &self.seq)
            .field("offset", &self.offset)
            .field("bytes", &self.text.as_ref().map_or(0, String::len))
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl AgentEvent {
    /// A thread changed (`state`).
    pub fn state(thread: AgentThread) -> Self {
        Self {
            thread: thread.id.clone(),
            kind: agent::event::STATE.into(),
            state: Some(thread),
            ..Self::default()
        }
    }

    /// Assistant text streamed into item `seq`/`item_id` at byte `offset` (`delta`).
    pub fn delta(thread: String, seq: u64, item_id: String, offset: u32, text: String) -> Self {
        Self {
            thread,
            kind: agent::event::DELTA.into(),
            seq: Some(seq),
            item_id: Some(item_id),
            offset: Some(offset),
            text: Some(text),
            ..Self::default()
        }
    }

    /// An item was added or updated (`item`).
    pub fn item(thread: String, item: AgentItem) -> Self {
        Self { thread, kind: agent::event::ITEM.into(), item: Some(item), ..Self::default() }
    }

    /// A turn ended (`done`).
    pub fn done(thread: AgentThread, outcome: &str, summary: String) -> Self {
        Self {
            thread: thread.id.clone(),
            kind: agent::event::DONE.into(),
            state: Some(thread),
            outcome: Some(outcome.into()),
            summary: Some(summary),
            ..Self::default()
        }
    }

    /// A thread was deleted (`removed`).
    pub fn removed(thread: String) -> Self {
        Self { thread, kind: agent::event::REMOVED.into(), ..Self::default() }
    }

    pub fn is_valid(&self) -> bool {
        if !is_valid_agent_id(&self.thread) {
            return false;
        }
        let state_ok =
            |s: &Option<AgentThread>| s.as_ref().is_some_and(|t| t.is_valid() && t.id == self.thread);
        match self.kind.as_str() {
            agent::event::STATE => state_ok(&self.state),
            agent::event::DELTA => {
                self.seq.is_some_and(|s| s >= 1)
                    && self.item_id.as_deref().is_some_and(is_agent_item_id)
                    && self.offset.is_some()
                    && self.text.as_ref().is_some_and(|t| t.len() <= agent::MAX_DELTA_BYTES)
            }
            agent::event::ITEM => self.item.as_ref().is_some_and(AgentItem::is_valid),
            agent::event::DONE => {
                state_ok(&self.state)
                    && self.outcome.as_deref().is_some_and(|o| agent::outcome::ALL.contains(&o))
                    && fits_opt(&self.summary, agent::MAX_SUMMARY_BYTES)
            }
            agent::event::REMOVED => true,
            _ => false,
        }
    }

    /// The event within its limits, or `None` when it can't be made valid.
    /// A delta's text is never cut (its offsets would be wrong): one over the
    /// limit is `None`.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.thread) {
            return None;
        }
        match self.kind.as_str() {
            agent::event::STATE | agent::event::DONE => {
                let state = self.state.take()?.sanitized()?;
                if state.id != self.thread {
                    return None;
                }
                self.state = Some(state);
                if self.kind == agent::event::DONE {
                    if !self.outcome.as_deref().is_some_and(|o| agent::outcome::ALL.contains(&o)) {
                        return None;
                    }
                    clean_opt(&mut self.summary, false, agent::MAX_SUMMARY_BYTES);
                }
            }
            agent::event::DELTA => {
                if !self.is_valid() {
                    return None;
                }
            }
            agent::event::ITEM => self.item = Some(self.item.take()?.sanitized()?),
            agent::event::REMOVED => {}
            _ => return None,
        }
        Some(self)
    }
}

/// Body of `agent.threads` (the reply): newest first, at most [`agent::MAX_THREADS`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentThreads {
    #[serde(default)]
    pub threads: Vec<AgentThread>,
}

impl std::fmt::Debug for AgentThreads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentThreads").field("threads", &self.threads.len()).finish()
    }
}

impl AgentThreads {
    pub fn is_valid(&self) -> bool {
        self.threads.len() <= agent::MAX_THREADS && self.threads.iter().all(AgentThread::is_valid)
    }

    /// The list within its limits: bad threads left out, then those past
    /// [`agent::MAX_THREADS`]. Queued messages stay whole: a list larger
    /// than a frame comes in parts (`docs/protocol/v1.md` §4.4).
    pub fn sanitized(mut self) -> Self {
        self.threads = self.threads.into_iter().filter_map(AgentThread::sanitized).collect();
        self.threads.truncate(agent::MAX_THREADS);
        self
    }
}

/// Body of `agent.start`: phone to PC.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentStart {
    pub agent: String,
    /// The folder's id.
    pub folder: String,
    pub prompt: String,
    pub mode: String,
    /// The model to start with; absent: the CLI's default (§5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort to start with; absent: the model's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Images the phone sent first (`agent.image.meta`), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// `model` was typed by the user rather than picked from the catalog.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom_model: bool,
    /// 16 lowercase hex digits: one the PC took in the last 24 h starts nothing (§6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Never prints the prompt (protocol v1 §11).
impl std::fmt::Debug for AgentStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentStart")
            .field("agent", &self.agent)
            .field("folder", &self.folder)
            .field("mode", &self.mode)
            .field("bytes", &self.prompt.len())
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("images", &self.images.len())
            .finish()
    }
}

impl AgentStart {
    /// Ids, a prompt of 1 to 8192 bytes, a well-formed mode, and §5's
    /// fields within their limits. Whether the mode may be used is the PC's
    /// call (`DENIED`), not a shape error.
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.agent)
            && is_valid_agent_id(&self.folder)
            && (1..=agent::MAX_PROMPT_BYTES).contains(&self.prompt.len())
            && is_agent_word(&self.mode)
            && self.model.as_deref().is_none_or(is_model_id)
            && self.effort.as_deref().is_none_or(is_effort)
            && is_valid_image_ids(&self.images)
            && (!self.custom_model || self.model.is_some())
            && self.key.as_deref().is_none_or(is_send_key)
    }

    /// Whether it uses anything of §5 (a PC answers it only with [`agent::CONTROL`]).
    pub fn uses_control(&self) -> bool {
        self.model.is_some()
            || self.effort.is_some()
            || !self.images.is_empty()
            || self.custom_model
            || agent::mode::canonical(&self.mode) != agent::mode::ASK
    }
}

/// Body of `agent.send`: phone to PC.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSend {
    pub thread: String,
    /// 1 to [`agent::MAX_PROMPT_BYTES`]; may be empty with `images`.
    pub text: String,
    /// One of [`agent::dispatch`]: what it does while a turn runs (§5).
    /// Absent: the turn must have ended (`BUSY` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<String>,
    /// Images the phone sent first (`agent.image.meta`), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// 16 lowercase hex digits: a message held on the phone carries one, and
    /// one the thread took in the last 24 h is answered `duplicate` and not
    /// sent again (§6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Never prints the text (protocol v1 §11).
impl std::fmt::Debug for AgentSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSend")
            .field("thread", &self.thread)
            .field("bytes", &self.text.len())
            .field("dispatch", &self.dispatch)
            .field("images", &self.images.len())
            .finish()
    }
}

impl AgentSend {
    pub fn is_valid(&self) -> bool {
        let least = usize::from(self.images.is_empty());
        is_valid_agent_id(&self.thread)
            && (least..=agent::MAX_PROMPT_BYTES).contains(&self.text.len())
            && self.dispatch.as_deref().is_none_or(|d| agent::dispatch::ALL.contains(&d))
            && is_valid_image_ids(&self.images)
            && self.key.as_deref().is_none_or(is_send_key)
    }

    /// Whether it uses anything of §5 (a PC answers it only with [`agent::CONTROL`]).
    pub fn uses_control(&self) -> bool {
        self.dispatch.is_some() || !self.images.is_empty()
    }
}

/// Body of `agent.cancel`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCancel {
    pub thread: String,
}

impl AgentCancel {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread)
    }
}

/// Body of `agent.read`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRead {
    pub thread: String,
    /// Items before this `seq`; the newest without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Default and most: [`agent::MAX_ITEMS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl AgentRead {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.thread) && self.limit != Some(0)
    }

    /// How many items to send: `limit`, at most [`agent::MAX_ITEMS`].
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(agent::MAX_ITEMS as u32).clamp(1, agent::MAX_ITEMS as u32)
    }
}

/// Body of `agent.watch`: the one thread whose text the phone shows; none without `thread`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentWatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

impl AgentWatch {
    pub fn is_valid(&self) -> bool {
        self.thread.as_deref().is_none_or(is_valid_agent_id)
    }
}

/// Body of `agent.answer`: phone to PC.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAnswer {
    pub token: String,
    /// One of [`agent::decision`].
    pub decision: String,
    /// Reserved: only [`agent::scope::ONCE`] is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// With `deny` only, to a PC that offers [`agent::SAY_WHY`]: what the
    /// user wants instead, 1 to [`agent::MAX_DENY_MESSAGE_BYTES`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Never prints the token or the message (protocol v1 §11).
impl std::fmt::Debug for AgentAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAnswer")
            .field("decision", &self.decision)
            .field("scope", &self.scope)
            .field("message_bytes", &self.message.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

impl AgentAnswer {
    /// A known decision, and a `message` only with `deny` and within its limit.
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && agent::decision::ALL.contains(&self.decision.as_str())
            && self.scope.as_deref().is_none_or(is_agent_word)
            && self.message.as_ref().is_none_or(|m| {
                self.decision == agent::decision::DENY
                    && (1..=agent::MAX_DENY_MESSAGE_BYTES).contains(&m.len())
            })
    }

    pub fn allow(&self) -> bool {
        self.decision == agent::decision::ALLOW
    }
}

/// Body of `agent.asked`: an ask ended (first answer from any device, expiry, or the turn ended).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentAsked {
    pub token: String,
    pub thread: String,
    /// One of [`agent::asked`].
    pub outcome: String,
    /// The name of the device that answered (`allowed`, `denied`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
    /// `denied`: what the user said when denying it, if they did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Never prints the token or the message (protocol v1 §11).
impl std::fmt::Debug for AgentAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentAsked")
            .field("thread", &self.thread)
            .field("outcome", &self.outcome)
            .field("message_bytes", &self.message.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

impl AgentAsked {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.token)
            && is_valid_agent_id(&self.thread)
            && agent::asked::ALL.contains(&self.outcome.as_str())
            && fits_opt(&self.by_name, agent::MAX_LABEL_BYTES)
            && fits_opt(&self.message, agent::MAX_DENY_MESSAGE_BYTES)
    }

    /// The resolution with its device name and message cleaned and cut, or
    /// `None` when it isn't valid otherwise. A message goes with `denied` only.
    pub fn sanitized(mut self) -> Option<Self> {
        if !is_valid_agent_id(&self.token)
            || !is_valid_agent_id(&self.thread)
            || !agent::asked::ALL.contains(&self.outcome.as_str())
        {
            return None;
        }
        clean_opt(&mut self.by_name, false, agent::MAX_LABEL_BYTES);
        if self.by_name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            self.by_name = None;
        }
        self.message = match self.message.as_deref() {
            Some(m) if self.outcome == agent::asked::DENIED => clean_deny_message(m),
            _ => None,
        };
        Some(self)
    }
}

// ---- Agents: sessions started on the PC (docs/protocol/agents.md §3) ----

/// A folder's name: the last component of `folder` if it looks like a path,
/// so a session never carries one.
fn folder_name(folder: &str) -> &str {
    folder.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("")
}

/// A session started on the PC outside G7 Link, as a phone sees it
/// (`AgentSession`, `docs/protocol/agents.md` §3). Its folder is a name,
/// never a path.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: String,
    /// The agent's id (`claude`, `codex`).
    pub agent: String,
    /// The folder's name.
    pub folder: String,
    pub title: String,
    /// One of [`agent::session_state`].
    pub state: String,
    /// The state is inferred from the session's file, not reported by the
    /// agent. A guessed `needs_you` is always sent as `may_need_you`.
    #[serde(default)]
    pub guess: bool,
    /// One of [`agent::session_source`].
    pub source: String,
    /// Unix milliseconds.
    pub updated: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// What it waits for (`permission prompt`), while `needs_you`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    #[serde(default)]
    pub can_continue: bool,
    /// Why it can't be continued: one of [`agent::session_blocked`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// When `state` began, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// It stopped at its agent's usage limit (and reads as `idle`). A
    /// receiver that doesn't know it shows the state alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<AgentSessionLimit>,
}

/// A session's stop at its agent's usage limit (`AgentSession.limit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessionLimit {
    /// When the limit resets, Unix milliseconds, when the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_ms: Option<u64>,
}

/// Never prints the title, folder, step or summary (protocol v1 §11).
impl std::fmt::Debug for AgentSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSession")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .field("state", &self.state)
            .field("guess", &self.guess)
            .field("source", &self.source)
            .field("can_continue", &self.can_continue)
            .field("blocked", &self.blocked)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl AgentSession {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.id)
            && is_valid_agent_id(&self.agent)
            && self.folder.len() <= agent::MAX_LABEL_BYTES
            && !self.folder.contains(['/', '\\'])
            && self.title.len() <= agent::MAX_TITLE_BYTES
            && agent::session_state::ALL.contains(&self.state.as_str())
            && is_agent_word(&self.source)
            && fits_opt(&self.step, agent::MAX_STEP_BYTES)
            && fits_opt(&self.summary, agent::MAX_SUMMARY_BYTES)
            && fits_opt(&self.waiting_for, agent::MAX_WAITING_FOR_BYTES)
            && self.blocked.as_deref().is_none_or(is_agent_word)
            && !(self.guess && self.state == agent::session_state::NEEDS_YOU)
    }

    /// The session within its limits: a folder path cut to its last
    /// component, a guessed `needs_you` made `may_need_you`, text cleaned and
    /// cut, an unknown `source` read as `other` and an unknown `blocked` left
    /// out. `None` when an id or the state is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        use agent::{session_blocked, session_source, session_state};
        if !is_valid_agent_id(&self.id)
            || !is_valid_agent_id(&self.agent)
            || !session_state::ALL.contains(&self.state.as_str())
        {
            return None;
        }
        if self.guess && self.state == session_state::NEEDS_YOU {
            self.state = session_state::MAY_NEED_YOU.to_owned();
        }
        if self.state == session_state::MAY_NEED_YOU {
            self.guess = true;
        }
        self.folder = folder_name(&self.folder).to_owned();
        clean_line(&mut self.folder, agent::MAX_LABEL_BYTES);
        clean_line(&mut self.title, agent::MAX_TITLE_BYTES);
        if !session_source::ALL.contains(&self.source.as_str()) {
            self.source = session_source::OTHER.to_owned();
        }
        clean_opt(&mut self.step, false, agent::MAX_STEP_BYTES);
        clean_opt(&mut self.summary, false, agent::MAX_SUMMARY_BYTES);
        clean_opt(&mut self.waiting_for, false, agent::MAX_WAITING_FOR_BYTES);
        if !self.blocked.as_deref().is_some_and(|b| session_blocked::ALL.contains(&b)) {
            self.blocked = None;
        }
        Some(self)
    }
}

/// Body of `agent.sessions` (the reply): at most [`agent::MAX_SESSIONS`].
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessions {
    #[serde(default)]
    pub sessions: Vec<AgentSession>,
}

impl std::fmt::Debug for AgentSessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSessions").field("sessions", &self.sessions.len()).finish()
    }
}

impl AgentSessions {
    pub fn is_valid(&self) -> bool {
        self.sessions.len() <= agent::MAX_SESSIONS && self.sessions.iter().all(AgentSession::is_valid)
    }

    pub fn sanitized(mut self) -> Self {
        self.sessions = self.sessions.into_iter().filter_map(AgentSession::sanitized).collect();
        self.sessions.truncate(agent::MAX_SESSIONS);
        self
    }
}

/// Body of `agent.session`: a session appeared or changed, or (`removed`)
/// left. Exactly one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessionEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSession>,
    /// The id of a session that left the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<String>,
}

impl AgentSessionEvent {
    pub fn is_valid(&self) -> bool {
        match (&self.session, &self.removed) {
            (Some(session), None) => session.is_valid(),
            (None, Some(removed)) => is_valid_agent_id(removed),
            _ => false,
        }
    }

    pub fn sanitized(self) -> Option<Self> {
        match (self.session, self.removed) {
            (Some(session), None) => Some(Self { session: Some(session.sanitized()?), removed: None }),
            (None, Some(removed)) if is_valid_agent_id(&removed) => {
                Some(Self { session: None, removed: Some(removed) })
            }
            _ => None,
        }
    }

    /// The session's id, changed or removed.
    pub fn id(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.id.as_str()).or(self.removed.as_deref())
    }
}

/// Body of `agent.session.read`: phone to PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionRead {
    pub session: String,
    /// Items before this `seq`; the newest without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Default and most: [`agent::MAX_ITEMS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl AgentSessionRead {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.session) && self.limit != Some(0)
    }

    /// How many items to send: `limit`, at most [`agent::MAX_ITEMS`].
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(agent::MAX_ITEMS as u32).clamp(1, agent::MAX_ITEMS as u32)
    }
}

/// The answer to `agent.session.read` (paged): a page of a session's
/// transcript. Its items' `seq`s grow but aren't consecutive.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionItems {
    pub session: AgentSession,
    #[serde(default)]
    pub items: Vec<AgentItem>,
    #[serde(default)]
    pub more_before: bool,
}

impl std::fmt::Debug for AgentSessionItems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSessionItems")
            .field("session", &self.session)
            .field("items", &self.items.len())
            .field("more_before", &self.more_before)
            .finish()
    }
}

impl AgentSessionItems {
    pub fn is_valid(&self) -> bool {
        self.session.is_valid()
            && self.items.len() <= agent::MAX_ITEMS
            && self.items.iter().all(AgentItem::is_valid_in_session)
    }

    /// The page within its limits: bad items left out, then the oldest past
    /// [`agent::MAX_ITEMS`] (`more_before` is then set). `None` when the
    /// session is bad.
    pub fn sanitized(mut self) -> Option<Self> {
        self.session = self.session.sanitized()?;
        self.items = self.items.into_iter().filter_map(AgentItem::sanitized_in_session).collect();
        self.more_before |= keep_newest_items(&mut self.items);
        Some(self)
    }
}

/// Body of `agent.session.watch`: the one session whose items the phone
/// shows; none without `session`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSessionWatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl AgentSessionWatch {
    pub fn is_valid(&self) -> bool {
        self.session.as_deref().is_none_or(is_valid_agent_id)
    }
}

/// Body of `agent.session.item`: an item of the watched session was added
/// or updated (PC to the watching phone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionItem {
    pub session: String,
    pub item: AgentItem,
}

impl AgentSessionItem {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.session) && self.item.is_valid_in_session()
    }

    pub fn sanitized(self) -> Option<Self> {
        if !is_valid_agent_id(&self.session) {
            return None;
        }
        Some(Self { session: self.session, item: self.item.sanitized_in_session()? })
    }
}

/// Body of `agent.session.continue`: make the session a thread started by
/// this phone (answered `agent.thread`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionContinue {
    pub session: String,
}

impl AgentSessionContinue {
    pub fn is_valid(&self) -> bool {
        is_valid_agent_id(&self.session)
    }
}

mod agent_control;
pub use agent_control::*;
mod agent_history;
pub use agent_history::*;
mod agent_presence;
pub use agent_presence::*;
mod agent_git;
pub use agent_git::*;
mod agent_reply;
pub use agent_reply::*;
mod agent_move;
pub use agent_move::*;
mod agent_handoff;
pub use agent_handoff::*;
mod agent_beside;
pub use agent_beside::*;
mod agent_scripts;
pub use agent_scripts::*;
mod agent_folders;
pub use agent_folders::*;

/// The `agent/export` stream: one thread or session as Markdown per stream
/// (`docs/protocol/agents.md` §4).
pub mod agent_export {
    pub const SERVICE: &str = "agent";
    pub const OP: &str = "export";
    pub const VERSION: u32 = 1;
}

/// Body of `agent.export`: the thread or the session to export, exactly one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentExportRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl AgentExportRequest {
    pub fn is_valid(&self) -> bool {
        match (&self.thread, &self.session) {
            (Some(id), None) | (None, Some(id)) => is_valid_agent_id(id),
            _ => false,
        }
    }

    /// It names a session (§3), which needs `agent_sessions` too.
    pub fn is_session(&self) -> bool {
        self.session.is_some()
    }
}

/// Body of `agent.export.meta`: how many bytes of Markdown follow on the
/// stream, whether items were left out to fit, and a name to save it as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentExportMeta {
    pub length: u64,
    #[serde(default)]
    pub truncated: bool,
    pub file_name: String,
}

impl AgentExportMeta {
    pub fn is_valid(&self) -> bool {
        self.length <= agent::MAX_EXPORT_BYTES as u64 && is_export_file_name(&self.file_name)
    }
}

/// Whether `name` can be an export's file name: 1 to 128 bytes of
/// `[A-Za-z0-9._-]`, not starting with a dot.
pub fn is_export_file_name(name: &str) -> bool {
    (1..=agent::MAX_EXPORT_NAME_BYTES).contains(&name.len())
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `name` made an export file name: other characters become `-`, leading
/// dots go, and it's cut to fit; `transcript.md` when nothing is left.
pub fn clean_export_file_name(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect();
    let mut name = mapped.trim_start_matches('.').to_owned();
    name.truncate(agent::MAX_EXPORT_NAME_BYTES);
    if name.is_empty() { "transcript.md".to_owned() } else { name }
}

/// An export's Markdown without control characters other than newline and
/// tab and without bidi controls, cut to [`agent::MAX_EXPORT_BYTES`]; and
/// whether it was cut.
pub fn clean_agent_export(text: String) -> (String, bool) {
    let clean = !text.chars().any(|c| is_bidi_control(c) || (c.is_control() && !matches!(c, '\n' | '\t')));
    if clean && text.len() <= agent::MAX_EXPORT_BYTES {
        return (text, false);
    }
    clean_agent_text(&text, true, agent::MAX_EXPORT_BYTES)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_ble_key_round_trips_and_never_shows_its_secret() {
        use super::{BleKey, is_bt_addr};
        let key = BleKey { secret: vec![0xAB; 32], bt_addr: Some("AA:BB:CC:DD:EE:0F".into()) };
        let mut bytes = Vec::new();
        ciborium::into_writer(&key, &mut bytes).unwrap();
        let back: BleKey = ciborium::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(back, key);
        assert_eq!(back.secret(), Some([0xAB; 32]));
        assert_eq!(back.bt_addr(), Some("AA:BB:CC:DD:EE:0F"));
        let shown = format!("{key:?}");
        assert!(!shown.contains("171") && !shown.to_lowercase().contains("ab, ab"), "{shown}");

        let short = BleKey { secret: vec![1; 31], bt_addr: Some("not an address".into()) };
        assert_eq!(short.secret(), None);
        assert_eq!(short.bt_addr(), None);
        assert!(!is_bt_addr("AA:BB:CC:DD:EE:F"));
        assert!(!is_bt_addr("AA-BB-CC-DD-EE-FF"));
        assert!(!is_bt_addr("GG:BB:CC:DD:EE:FF"));
    }

    #[test]
    fn update_hints_take_known_channels_and_plain_versions_only() {
        let hint = |channel: &str, version: &str| {
            UpdateHint { channel: channel.into(), version: version.into() }.sanitized()
        };
        assert!(hint("nightly", "0.1.5-nightly.7").is_some());
        assert!(hint("stable", "0.1.5").is_some());
        assert!(hint("beta", "0.1.5").is_none());
        assert!(hint("stable", "").is_none());
        assert!(hint("stable", "0.1.5; rm -rf /").is_none());
        assert!(hint("stable", &"9".repeat(65)).is_none());
    }

    #[test]
    fn sound_only_is_the_phones_sound_and_nothing_else() {
        let sound = MirrorStart {
            max_size: 0,
            fps: 0,
            bitrate: 0,
            audio: true,
            session: mirror::SCREEN,
            app: None,
            stay_awake: false,
            screen_off: false,
            watch: None,
            sound_only: true,
            apps_only: false,
            agent: None,
        };
        assert!(sound.is_valid());
        assert!(!MirrorStart { audio: false, ..sound.clone() }.is_valid(), "the sound is the point");
        assert!(!MirrorStart { session: 2, app: Some("com.example.app".into()), ..sound.clone() }.is_valid());
        assert!(!MirrorStart { watch: Some("Chrome".into()), ..sound.clone() }.is_valid());
        assert!(!MirrorStart { screen_off: true, ..sound.clone() }.is_valid(), "nothing about the screen");
        // It survives the trip, and a request without it is the screen, as before.
        let env = crate::Envelope::new(types::MIRROR_START, &sound).unwrap();
        assert!(env.body::<MirrorStart>().unwrap().sound_only);
        let screen =
            crate::Envelope::new(types::MIRROR_START, &MirrorStart { sound_only: false, ..sound.clone() })
                .unwrap();
        let screen = screen.body::<MirrorStart>().unwrap();
        assert!(!screen.sound_only && !screen.apps_only);
        // Only the app windows' sound: it's always said with `sound_only`.
        let apps = MirrorStart { apps_only: true, ..sound.clone() };
        assert!(apps.is_valid());
        let env = crate::Envelope::new(types::MIRROR_START, &apps).unwrap();
        assert!(env.body::<MirrorStart>().unwrap().apps_only);
        assert!(!MirrorStart { sound_only: false, ..apps }.is_valid());
    }

    #[test]
    fn audit_73_validation_rules() {
        // A photo request with both `id` and `ids` asks for all of them, once.
        let get = PhotoGet { id: "a".into(), ids: vec!["b".into(), "a".into(), "c".into()] };
        assert_eq!(get.requested_ids(), ["a", "b", "c"]);
        assert_eq!(PhotoGet { id: String::new(), ids: vec!["b".into()] }.requested_ids(), ["b"]);
        assert!(PhotoGet { id: String::new(), ids: Vec::new() }.requested_ids().is_empty());
        // A long list is gone through once, keeping the first of each in order.
        let ids: Vec<String> = (0..100_000).map(|i| format!("{:08}", i % 60_000)).collect();
        let many = PhotoGet { id: "00000007".into(), ids }.requested_ids();
        assert_eq!(many.len(), 60_000);
        assert_eq!(many[..3], ["00000007", "00000000", "00000001"]);
        assert_eq!(many[59_999], "00059999");

        // Dialled numbers: pauses and waits are fine, control characters aren't.
        assert!(CallDial { number: "+1 555 0100,,23#".into(), sim: None }.is_valid());
        assert!(CallDial { number: "555;1".into(), sim: None }.is_valid());
        assert!(!CallDial { number: "555\n0100".into(), sim: None }.is_valid());

        // `plugged` keeps only the documented values.
        let battery = |plugged: &str| Battery {
            level: 50,
            charging: true,
            plugged: Some(plugged.into()),
            full_in: None,
            cell_bars: None,
            cell_type: None,
            wifi_bars: None,
        };
        assert_eq!(battery("usb").sanitized().plugged.as_deref(), Some("usb"));
        assert_eq!(battery("<b>dock</b>").sanitized().plugged, None);

        // A wake target is a unicast adapter address.
        assert!(parse_mac("aa:bb:cc:dd:ee:ff").is_some());
        assert!(parse_mac("01:00:5e:00:00:01").is_none(), "multicast");
        assert!(parse_mac("ff:ff:ff:ff:ff:ff").is_none(), "broadcast");

        // An offered file's name is a plain file name.
        let file = |name: &str| WatchFile { name: name.into(), size: 1, position: 0 };
        assert!(file("Trip: day 1.mp4").is_valid());
        assert!(!file("..").is_valid());
        assert!(!file("a\u{7}b.mp4").is_valid());
    }

    use super::*;
    use crate::Envelope;

    fn info() -> DeviceInfo {
        DeviceInfo {
            name: "Pixel 9".into(),
            kind: DeviceKind::Phone,
            os: "android".into(),
            os_ver: "16".into(),
            model: Some("Google Pixel 9".into()),
            accent: None,
            screen: None,
            install_id: None,
            maker: None,
            distro: None,
        }
    }

    #[test]
    fn elevated_usb_only_runs_the_apps_own_helper_and_grants() {
        let apk = "/data/app/~~kG3x_Q==/app.g7link-Ab1-cD2==/base.apk";
        let start = ElevatedUsbStart {
            apk: apk.into(),
            token: "0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            grants: vec![
                "pm grant app.g7link android.permission.WRITE_SECURE_SETTINGS".into(),
                "appops set app.g7link RECEIVE_SENSITIVE_NOTIFICATIONS allow".into(),
                "cmd notification allow_dnd app.g7link".into(),
                "cmd notification allow_listener app.g7link/app.g7link.android.notifications.NotificationListener"
                    .into(),
            ],
            adb_port: None,
        };
        assert!(start.is_valid());
        // Without a cable the phone names its Wireless debugging port; a PC
        // or phone from before that neither sends nor needs it.
        let wireless = ElevatedUsbStart { adb_port: Some(37123), ..start.clone() };
        assert!(wireless.is_valid());
        assert!(!ElevatedUsbStart { adb_port: Some(0), ..start.clone() }.is_valid());
        let field = ciborium::Value::Text("adb_port".into());
        let names_port = |env: &crate::Envelope| match &env.b {
            Some(ciborium::Value::Map(fields)) => fields.iter().any(|(key, _)| *key == field),
            _ => false,
        };
        let sent = crate::Envelope::new(types::ELEVATED_USB_START, &start).unwrap();
        assert!(!names_port(&sent));
        assert_eq!(sent.body::<ElevatedUsbStart>().unwrap(), start);
        let sent = crate::Envelope::new(types::ELEVATED_USB_START, &wireless).unwrap();
        assert!(names_port(&sent));
        assert_eq!(sent.body::<ElevatedUsbStart>().unwrap(), wireless);

        for apk in [
            "/data/app/other.app-1/base.apk",
            "/sdcard/app.g7link/base.apk",
            "/data/app/app.g7link-1/../../evil/base.apk",
            "/data/app/app.g7link-1/base.apk; reboot",
            "/data/app/app.g7link-1/base.apk$(id)",
        ] {
            assert!(!ElevatedUsbStart { apk: apk.into(), ..start.clone() }.is_valid(), "{apk}");
        }
        for grant in [
            "pm grant com.other android.permission.WRITE_SECURE_SETTINGS",
            "pm grant app.g7link android.permission.X; rm -rf /sdcard",
            "pm grant app.g7link android.permission.X && reboot",
            "appops set app.g7link.evil SYSTEM_ALERT_WINDOW allow",
            "cmd notification allow_listener com.other/x.Listener",
            "cmd notification allow_dnd com.other",
            "settings put global adb_enabled 1",
            "reboot",
        ] {
            assert!(!ElevatedUsbStart { grants: vec![grant.into()], ..start.clone() }.is_valid(), "{grant}");
        }
        assert!(
            !ElevatedUsbStart { token: "not-hex-token-not-hex-token-not-hex".into(), ..start.clone() }
                .is_valid()
        );
        assert!(!ElevatedUsbStart { grants: vec![start.grants[0].clone(); 9], ..start.clone() }.is_valid());
        // The side-by-side test build grants itself, in debug builds only.
        let dev = ElevatedUsbStart {
            apk: "/data/app/~~kG3x_Q==/app.g7link.dev-Ab1-cD2==/base.apk".into(),
            grants: vec![
                "pm grant app.g7link.dev android.permission.WRITE_SECURE_SETTINGS".into(),
                "cmd notification allow_listener app.g7link.dev/app.g7link.android.notifications.NotificationListener".into(),
            ],
            ..start
        };
        assert_eq!(dev.is_valid(), cfg!(debug_assertions));
    }

    #[test]
    fn device_names_are_cleaned_and_capped() {
        assert_eq!(info().sanitized(), info(), "ordinary info is unchanged");

        let mut dev = info();
        // A right-to-left override would show "Pixel\u{202E}gnp.sh" as "Pixelhs.png".
        dev.name = " Pixel\u{202E}gnp.sh\u{0007}\n ".into();
        dev.os_ver = "1".repeat(100);
        dev.model = Some("\u{2066}\u{2069}".into());
        let clean = dev.sanitized();
        assert_eq!(clean.name, "Pixelgnp.sh");
        assert_eq!(clean.os_ver.chars().count(), MAX_DEVICE_OS_CHARS);
        assert_eq!(clean.model, None);

        let long = DeviceInfo { name: "é".repeat(200), ..info() }.sanitized();
        assert_eq!(long.name.chars().count(), MAX_DEVICE_NAME_CHARS);
    }

    #[test]
    fn only_a_listed_maker_or_distribution_is_kept() {
        let marked = DeviceInfo { maker: Some("google".into()), distro: Some("ubuntu".into()), ..info() };
        assert_eq!(marked.clone().sanitized(), marked);
        let long_maker = "google".repeat(5);
        let long_distro = "ubuntu".repeat(5);
        for (maker, distro) in [
            ("Google", "Ubuntu"),
            (" google", " ubuntu"),
            ("google ", "ubuntu\n"),
            ("../google", "../ubuntu"),
            ("google.svg", "ubuntu.svg"),
            ("transsion", "nosuchos"),
            ("nosuch", "tux"),
            ("", ""),
            (long_maker.as_str(), long_distro.as_str()),
        ] {
            let clean =
                DeviceInfo { maker: Some(maker.into()), distro: Some(distro.into()), ..info() }.sanitized();
            assert_eq!((clean.maker, clean.distro), (None, None), "{maker:?} / {distro:?}");
        }
        // Each field checks its own list.
        let swapped = DeviceInfo { maker: Some("ubuntu".into()), distro: Some("google".into()), ..info() };
        assert_eq!((swapped.clone().sanitized().maker, swapped.sanitized().distro), (None, None));
    }

    #[test]
    fn device_info_carries_its_marks_only_when_it_has_them() {
        // Without them (a device from before marks): no keys, and it decodes.
        let env = Envelope::new(types::DEVICE_INFO, &info()).unwrap();
        let Some(ciborium::Value::Map(fields)) = &env.b else { panic!("a map") };
        let keys: Vec<&str> = fields.iter().filter_map(|(k, _)| k.as_text()).collect();
        assert!(!keys.contains(&"maker") && !keys.contains(&"distro"), "{keys:?}");
        let back: DeviceInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, info());

        let pc = DeviceInfo {
            name: "Studio".into(),
            kind: DeviceKind::Laptop,
            os: "linux".into(),
            os_ver: "Ubuntu 26.04.1 LTS".into(),
            model: None,
            distro: Some("ubuntu".into()),
            ..info()
        };
        let phone = DeviceInfo { maker: Some("google".into()), ..info() };
        for dev in [pc, phone] {
            let env = Envelope::new(types::DEVICE_INFO, &dev).unwrap();
            let back: DeviceInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
            assert_eq!(back.clone().sanitized(), dev);
            assert_eq!(back, dev);
        }
    }

    #[test]
    fn screen_shape_and_battery_full_in_round_trip_and_sanitize() {
        let screen = ScreenShape {
            v: 1,
            aspect: 0.45,
            corners: Some(ScreenCorners { tl: 0.088, tr: 0.088, br: 0.088, bl: 0.088 }),
            cutouts: vec![ScreenRect { x: 0.46, y: 0.018, w: 0.08, h: 0.036 }],
            cutout_path: Some("M 0.5 0.018 L 0.54 0.036 L 0.5 0.054 L 0.46 0.036 Z".into()),
        };
        let mut dev = info();
        dev.screen = Some(screen.clone());
        let env = Envelope::new(types::DEVICE_INFO, &dev).unwrap();
        let back: DeviceInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.clone().sanitized(), dev);

        // Unknown schema version or out-of-range aspect drops screen cleanly.
        assert!(ScreenShape { v: 2, ..screen.clone() }.sanitized().is_none());
        assert!(ScreenShape { aspect: 0.05, ..screen.clone() }.sanitized().is_none());
        assert!(ScreenShape { aspect: f32::NAN, ..screen.clone() }.sanitized().is_none());

        // Malformed SVG path characters or oversized rect coordinates are sanitized.
        let dirty = ScreenShape {
            v: 1,
            aspect: 0.4495,
            corners: Some(ScreenCorners { tl: 0.9, tr: -0.1, br: 0.08, bl: 0.08 }),
            cutouts: vec![
                ScreenRect { x: -0.1, y: 0.02, w: 0.2, h: 0.04 },
                ScreenRect { x: 0.5, y: 0.5, w: 0.0, h: 0.1 },
            ],
            cutout_path: Some("<script>alert(1)</script>".into()),
        }
        .sanitized()
        .unwrap();
        assert_eq!(dirty.corners, Some(ScreenCorners { tl: 0.5, tr: 0.0, br: 0.08, bl: 0.08 }));
        assert_eq!(dirty.cutouts, vec![ScreenRect { x: 0.0, y: 0.02, w: 0.2, h: 0.04 }]);
        assert!(dirty.cutout_path.is_none());

        // Battery with full_in round-trips and sanitizes when not charging or out of range.
        let b = Battery {
            level: 68,
            charging: true,
            plugged: Some("usb".into()),
            full_in: Some(34),
            cell_bars: None,
            cell_type: None,
            wifi_bars: None,
        };
        let env = Envelope::new(types::DEVICE_BATTERY, &b).unwrap();
        let back: Battery = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.sanitized(), b);
        assert_eq!(
            Battery {
                level: 105,
                charging: false,
                plugged: None,
                full_in: Some(25),
                cell_bars: None,
                cell_type: None,
                wifi_bars: None,
            }
            .sanitized(),
            Battery {
                level: 100,
                charging: false,
                plugged: None,
                full_in: None,
                cell_bars: None,
                cell_type: None,
                wifi_bars: None,
            }
        );
    }

    #[test]
    fn battery_signal_strength_round_trips_sanitizes_and_is_backwards_compatible() {
        let valid = Battery {
            level: 85,
            charging: false,
            plugged: None,
            full_in: None,
            cell_bars: Some(4),
            cell_type: Some("5G".into()),
            wifi_bars: Some(3),
        };
        let env = Envelope::new(types::DEVICE_BATTERY, &valid).unwrap();
        let back: Battery = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.sanitized(), valid);

        // Clamping bars > 4 to 4, stripping control characters, trimming, truncating cell_type to 8 chars.
        let dirty = Battery {
            level: 50,
            charging: false,
            plugged: None,
            full_in: None,
            cell_bars: Some(9),
            cell_type: Some("  5G\n\tUltraWideband  ".into()),
            wifi_bars: Some(255),
        }
        .sanitized();
        assert_eq!(dirty.cell_bars, Some(4));
        assert_eq!(dirty.cell_type.as_deref(), Some("5GUltraW"));
        assert_eq!(dirty.wifi_bars, Some(4));

        // Blank or control-only cell_type becomes None.
        let empty_type = Battery {
            level: 50,
            charging: false,
            plugged: None,
            full_in: None,
            cell_bars: Some(0),
            cell_type: Some(" \n\0\t ".into()),
            wifi_bars: Some(0),
        }
        .sanitized();
        assert_eq!(empty_type.cell_bars, Some(0));
        assert_eq!(empty_type.cell_type, None);
        assert_eq!(empty_type.wifi_bars, Some(0));

        // Backwards-compatible decoding when signal fields are omitted on the wire.
        #[derive(Serialize)]
        struct LegacyBattery {
            level: u8,
            charging: bool,
        }
        let legacy_env =
            Envelope::new(types::DEVICE_BATTERY, &LegacyBattery { level: 77, charging: false }).unwrap();
        let decoded: Battery = Envelope::from_cbor(&legacy_env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(
            decoded,
            Battery {
                level: 77,
                charging: false,
                plugged: None,
                full_in: None,
                cell_bars: None,
                cell_type: None,
                wifi_bars: None,
            }
        );
        // None signal fields are omitted on the wire.
        let none_env = Envelope::new(types::DEVICE_BATTERY, &decoded).unwrap();
        let debug_b = format!("{:?}", none_env.b);
        assert!(
            !debug_b.contains("cell_bars")
                && !debug_b.contains("cell_type")
                && !debug_b.contains("wifi_bars")
        );
    }

    #[test]
    fn hello_round_trips() {
        let hello = Hello {
            proto: crate::PROTOCOL_VERSION,
            app: "0.0.1".into(),
            device: info(),
            caps: vec!["core.ping".into(), "device.battery".into()],
            power: PowerLevel::Elevated,
            localsend: Some("ab".repeat(32)),
        };
        let env = Envelope::new(types::HELLO, &hello).unwrap();
        let back: Hello = Envelope::from_cbor(&env.to_cbor()).unwrap().expect_body(types::HELLO).unwrap();
        assert_eq!(back, hello);
        assert_eq!(back.localsend_fingerprint(), Some("ab".repeat(32).as_str()));
    }

    #[test]
    fn hello_localsend_fingerprint_is_hex_or_nothing() {
        let with = |f: Option<&str>| Hello {
            proto: crate::PROTOCOL_VERSION,
            app: "0.0.1".into(),
            device: info(),
            caps: Vec::new(),
            power: PowerLevel::Basic,
            localsend: f.map(str::to_owned),
        };
        assert_eq!(
            with(Some("0123456789ABCDEFabcdef")).localsend_fingerprint(),
            Some("0123456789ABCDEFabcdef")
        );
        assert_eq!(with(Some("random")).localsend_fingerprint(), None);
        assert_eq!(with(Some(&"a".repeat(129))).localsend_fingerprint(), None);
        assert_eq!(with(None).localsend_fingerprint(), None);
        // An older device's hello, without the field, still reads.
        let old = Envelope::new(types::HELLO, &with(None)).unwrap();
        let back: Hello = Envelope::from_cbor(&old.to_cbor()).unwrap().expect_body(types::HELLO).unwrap();
        assert_eq!(back.localsend, None);
    }

    #[test]
    fn unknown_enum_values_are_tolerated() {
        #[derive(Serialize)]
        struct Raw<'a> {
            kind: &'a str,
            power: &'a str,
        }
        #[derive(Deserialize)]
        struct Parsed {
            kind: DeviceKind,
            power: PowerLevel,
        }
        let env = Envelope::new("x", &Raw { kind: "watch", power: "root" }).unwrap();
        let parsed: Parsed = env.body().unwrap();
        assert_eq!(parsed.kind, DeviceKind::Unknown);
        assert_eq!(parsed.power.effective(), PowerLevel::Basic);
    }

    fn notification() -> Notification {
        Notification {
            key: "0|com.example|1|null|10123".into(),
            app: "com.example".into(),
            app_name: "Example".into(),
            title: Some("Sam".into()),
            text: Some("Lunch?".into()),
            sub: None,
            when: 1_760_000_000_000,
            actions: vec![NotificationAction { id: "0".into(), title: "Reply".into(), reply: true }],
            silent: false,
            ongoing: false,
            icon: Some(vec![0x89, b'P', b'N', b'G']),
            image: None,
            live: None,
            conversation: None,
        }
    }

    #[test]
    fn ongoing_is_only_sent_when_set_and_older_phones_read_as_dismissable() {
        let has_field = |env: &Envelope| match &env.b {
            Some(ciborium::Value::Map(fields)) => fields.iter().any(|(k, _)| k.as_text() == Some("ongoing")),
            _ => false,
        };
        let plain = Envelope::new(types::NOTIFY_POSTED, &notification()).unwrap();
        assert!(!has_field(&plain));
        assert!(!plain.body::<Notification>().unwrap().ongoing);
        let sticky =
            Envelope::new(types::NOTIFY_POSTED, &Notification { ongoing: true, ..notification() }).unwrap();
        assert!(has_field(&sticky));
        assert!(sticky.body::<Notification>().unwrap().ongoing);
    }

    #[test]
    fn notifications_round_trip_with_binary_icons() {
        let n = notification();
        let env = Envelope::new(types::NOTIFY_POSTED, &n).unwrap();
        // The icon travels as a CBOR byte string, not an array of numbers.
        let icon = match &env.b {
            Some(ciborium::Value::Map(fields)) => fields.iter().find(|(k, _)| k.as_text() == Some("icon")),
            _ => None,
        };
        assert!(matches!(icon, Some((_, ciborium::Value::Bytes(_)))));
        let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, n);
    }

    #[test]
    fn sanitizing_enforces_the_limits() {
        let mut n = notification();
        n.title = Some("é".repeat(300));
        n.text = Some("  ".into());
        n.actions = (0..8)
            .map(|i| NotificationAction { id: i.to_string(), title: "Go".into(), reply: false })
            .collect();
        n.actions.push(NotificationAction { id: String::new(), title: "No id".into(), reply: false });
        n.icon = Some(vec![0; notify_limits::ICON_BYTES + 1]);
        n.image = Some(vec![0; notify_limits::IMAGE_BYTES + 1]);
        let n = n.sanitized().unwrap();
        assert_eq!(n.title.unwrap().chars().count(), notify_limits::TITLE_CHARS);
        assert_eq!(n.text, None, "blank text is dropped");
        assert_eq!(n.actions.len(), notify_limits::ACTIONS);
        assert_eq!(n.icon, None);
        assert_eq!(n.image, None);
    }

    #[test]
    fn conversation_notifications_are_sanitized_and_hide_content_in_debug() {
        let mut n = notification();
        n.conversation = Some(NotificationConversation {
            v: 1,
            id: Some("c0nv-ID_1".into()),
            title: "Design Team".into(),
            group: true,
            avatar: Some(vec![0xff, 0xd8]),
            messages: (0..30)
                .map(|i| NotificationChatMessage {
                    sender: Some(format!("Sender {i}")),
                    text: format!("Message {i}"),
                    time: 1_760_000_000_000 + i,
                    self_sent: i % 2 == 0,
                    avatar: Some(vec![0; if i == 29 { notify_limits::AVATAR_BYTES + 1 } else { 4 }]),
                })
                .collect(),
        });
        let shown = format!("{n:?} {:?}", n.conversation);
        assert!(
            !shown.contains("Design Team") && !shown.contains("Message 29") && !shown.contains("c0nv-ID_1"),
            "{shown}"
        );
        let clean = n.sanitized().unwrap();
        let conv = clean.conversation.unwrap();
        assert_eq!(conv.id.as_deref(), Some("c0nv-ID_1"));
        assert_eq!(conv.messages.len(), notify_limits::CONVERSATION_MESSAGES);
        assert_eq!(conv.messages[0].text, "Message 5", "keeps newest messages");
        assert_eq!(conv.messages[1].sender, None, "self-sent messages drop sender name");
        assert_eq!(conv.messages.last().unwrap().avatar, None, "oversized avatar is dropped");
    }

    fn chat(id: Option<&str>, title: &str) -> Notification {
        let mut n = notification();
        n.title = Some(title.into());
        n.conversation = Some(NotificationConversation {
            v: 1,
            id: id.map(Into::into),
            title: title.into(),
            group: true,
            avatar: None,
            messages: vec![NotificationChatMessage {
                sender: Some("Ana".into()),
                text: "Bring snacks".into(),
                time: 1_760_000_000_000,
                self_sent: false,
                avatar: None,
            }],
        });
        n
    }

    #[test]
    fn a_malformed_conversation_id_is_dropped_and_the_conversation_kept() {
        let too_long = "a".repeat(notify_limits::CONVERSATION_ID_BYTES + 1);
        for bad in ["", "has space", "slash/es", "colon:s", "é", too_long.as_str()] {
            let conv = chat(Some(bad), "Book Club").sanitized().unwrap().conversation.expect("kept");
            assert_eq!(conv.id, None, "{bad:?}");
            assert_eq!(conv.title, "Book Club");
            assert_eq!(conv.messages.len(), 1);
        }
        let longest = "Z".repeat(notify_limits::CONVERSATION_ID_BYTES);
        let conv = chat(Some(&longest), "Book Club").sanitized().unwrap().conversation.unwrap();
        assert_eq!(conv.id.as_deref(), Some(longest.as_str()));
        // Absent stays absent, on the wire too.
        let plain = chat(None, "Book Club");
        let env = Envelope::new(types::NOTIFY_POSTED, &plain).unwrap();
        let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.conversation.unwrap().id, None);
        let with_id = chat(Some("k3Y_-"), "Book Club");
        let env = Envelope::new(types::NOTIFY_POSTED, &with_id).unwrap();
        let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, with_id);
    }

    #[test]
    fn a_sanitized_conversation_title_has_no_count() {
        let n = chat(Some("k3Y"), "Book Club (5 messages)").sanitized().unwrap();
        assert_eq!(n.conversation.unwrap().title, "Book Club");
        assert_eq!(n.title.as_deref(), Some("Book Club (5 messages)"), "the notification's own title stays");
        let n = chat(None, "  (3) Book Club ").sanitized().unwrap();
        assert_eq!(n.conversation.unwrap().title, "Book Club");
        // Sanitizing twice (the phone, then the PC) gives the same title.
        let once = chat(None, "Book Club: 4 new messages").sanitized().unwrap();
        assert_eq!(once.clone().sanitized().unwrap(), once);
    }

    #[test]
    fn a_long_conversation_title_loses_its_count_before_it_is_cut() {
        let name = "B".repeat(notify_limits::TITLE_CHARS - 6);
        let titles: Vec<String> = ["(2 messages)", "(10 messages)", "(125 messages)"]
            .iter()
            .map(|count| {
                chat(None, &format!("{name} {count}")).sanitized().unwrap().conversation.unwrap().title
            })
            .collect();
        assert!(titles.iter().all(|t| *t == name), "every count leaves the same title: {titles:?}");
    }

    #[test]
    fn a_snapshot_says_when_it_is_truncated() {
        for truncated in [false, true] {
            let snapshot = NotifySnapshot { items: vec![chat(Some("k3Y"), "Book Club")], truncated };
            let env = Envelope::new(types::NOTIFY_SNAPSHOT, &snapshot).unwrap();
            let back: NotifySnapshot = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
            assert_eq!(back, snapshot);
        }
        // It's required: a snapshot that doesn't say can't be told from a complete one.
        let mut fields =
            match Envelope::new(types::NOTIFY_SNAPSHOT, &NotifySnapshot { items: vec![], truncated: false })
                .unwrap()
                .b
            {
                Some(ciborium::Value::Map(fields)) => fields,
                other => panic!("a map: {other:?}"),
            };
        fields.retain(|(k, _)| k.as_text() != Some("truncated"));
        let env =
            Envelope { b: Some(ciborium::Value::Map(fields)), ..Envelope::empty(types::NOTIFY_SNAPSHOT) };
        assert!(env.body::<NotifySnapshot>().is_err());
    }

    #[test]
    fn notifications_without_content_or_key_are_dropped() {
        let mut n = notification();
        n.title = None;
        n.text = Some(" ".into());
        assert_eq!(n.sanitized(), None);
        let mut n = notification();
        n.key = String::new();
        assert_eq!(n.sanitized(), None);
    }

    #[test]
    fn debug_output_hides_content() {
        let shown = format!("{:?}", notification());
        assert!(!shown.contains("Lunch") && !shown.contains("Sam"), "{shown}");
        let action = NotifyAction { key: "k".into(), action: "0".into(), reply: Some("secret".into()) };
        assert!(!format!("{action:?}").contains("secret"));
    }

    #[test]
    fn file_offers_are_validated() {
        let offer = |id: &str, names: &[&str]| FilesOffer {
            id: id.into(),
            files: names
                .iter()
                .map(|n| FileEntry { name: (*n).into(), size: 1, folder: None, blake3: None })
                .collect(),
            recording: false,
            markers: Vec::new(),
            open_on_arrival: false,
        };
        assert!(offer("abcdefghijklmnop", &["photo.jpg", "Résumé (final).pdf"]).is_valid());
        for bad in ["", ".", "..", "a/b", "a\\b", "x\u{0}y", "tab\there"] {
            assert!(!offer("abcdefghijklmnop", &[bad]).is_valid(), "{bad:?}");
        }
        assert!(!offer("short", &["a"]).is_valid(), "IDs are 16+ characters");
        assert!(!offer("abcdefghijklmnop!", &["a"]).is_valid());
        assert!(!offer("abcdefghijklmnop", &[]).is_valid(), "at least one file");
        assert!(!format!("{:?}", offer("abcdefghijklmnop", &["secret.pdf"])).contains("secret"));
    }

    #[test]
    fn file_blake3_and_control_are_validated() {
        let good_hex = "a".repeat(64);
        let offer_with_hash = |blake3: Option<String>| FilesOffer {
            id: "abcdefghijklmnop".into(),
            files: vec![FileEntry { name: "a.bin".into(), size: 10, folder: None, blake3 }],
            recording: false,
            markers: Vec::new(),
            open_on_arrival: false,
        };
        assert!(offer_with_hash(None).is_valid());
        assert!(offer_with_hash(Some(good_hex)).is_valid());
        assert!(offer_with_hash(Some("0123456789abcdefABCDEF".repeat(2) + &"0".repeat(20))).is_valid());
        for bad in ["", "abcd", &"a".repeat(63), &"a".repeat(65), &(String::from("g") + &"a".repeat(63))] {
            assert!(!offer_with_hash(Some(bad.into())).is_valid(), "{bad:?}");
        }
        assert!(FilesControl { id: "abcdefghijklmnop".into() }.is_valid());
        assert!(!FilesControl { id: "short".into() }.is_valid());
        assert!(!FilesControl { id: "abcdefghijklmnop!".into() }.is_valid());
    }

    #[test]
    fn folders_are_validated() {
        let offer = |folder: &str| FilesOffer {
            id: "abcdefghijklmnop".into(),
            files: vec![FileEntry {
                name: "a.jpg".into(),
                size: 1,
                folder: Some(folder.into()),
                blake3: None,
            }],
            recording: false,
            markers: Vec::new(),
            open_on_arrival: false,
        };
        for good in ["Trip", "Trip/Day 1", "Trip/Day 1/raw"] {
            assert!(offer(good).is_valid(), "{good:?}");
        }
        for bad in ["", "/Trip", "Trip/", "Trip//x", "Trip/..", "./x", "a\\b", "x\u{0}"] {
            assert!(!offer(bad).is_valid(), "{bad:?}");
        }
        assert!(!offer(&vec!["d"; files::MAX_FOLDER_DEPTH + 1].join("/")).is_valid());
        // Without a folder or blake3, the fields aren't sent at all.
        let plain = FileEntry { name: "a".into(), size: 1, folder: None, blake3: None };
        let env = Envelope::new("x", &plain).unwrap();
        assert!(!format!("{:?}", env.b).contains("folder"));
        assert!(!format!("{:?}", env.b).contains("blake3"));
        assert!(!format!("{:?}", offer("Secret")).contains("Secret"));
    }

    #[test]
    fn recording_offers_and_markers_are_validated() {
        let rec = FilesOffer {
            id: "abcdefghijklmnop".into(),
            files: vec![FileEntry { name: "Recording.m4a".into(), size: 4096, folder: None, blake3: None }],
            recording: true,
            markers: vec![
                RecordingMarker { at_ms: 1200, label: None },
                RecordingMarker { at_ms: 5400, label: Some("Action item".into()) },
            ],
            open_on_arrival: false,
        };
        assert!(rec.is_valid());
        assert!(!format!("{:?}", rec.markers[1]).contains("Action item"));
        let env = Envelope::new(files::OFFER, &rec).unwrap();
        let back: FilesOffer = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, rec);

        // Recordings must be a single file without a folder.
        assert!(
            !FilesOffer {
                files: vec![
                    FileEntry { name: "a.m4a".into(), size: 1, folder: None, blake3: None },
                    FileEntry { name: "b.m4a".into(), size: 1, folder: None, blake3: None },
                ],
                ..rec.clone()
            }
            .is_valid()
        );
        assert!(
            !FilesOffer {
                files: vec![FileEntry {
                    name: "a.m4a".into(),
                    size: 1,
                    folder: Some("dir".into()),
                    blake3: None,
                }],
                ..rec.clone()
            }
            .is_valid()
        );
        // Non-recordings cannot carry markers.
        assert!(!FilesOffer { recording: false, ..rec.clone() }.is_valid());
        // Blank or control-character marker labels are rejected.
        assert!(
            !FilesOffer {
                markers: vec![RecordingMarker { at_ms: 0, label: Some("   ".into()) }],
                ..rec.clone()
            }
            .is_valid()
        );
        assert!(
            !FilesOffer {
                markers: vec![RecordingMarker { at_ms: 0, label: Some("bad\nlabel".into()) }],
                ..rec
            }
            .is_valid()
        );
    }

    #[test]
    fn mirror_input_is_checked() {
        let touch = MirrorInput::Touch { action: TouchAction::Down, x: 0.5, y: 1.0 };
        assert!(touch.is_valid());
        let env = Envelope::new(types::MIRROR_INPUT, &touch).unwrap();
        assert_eq!(env.body::<MirrorInput>().unwrap(), touch);
        assert!(!MirrorInput::Touch { action: TouchAction::Up, x: 1.5, y: 0.0 }.is_valid());
        assert!(!MirrorInput::Touch { action: TouchAction::Up, x: f32::NAN, y: 0.0 }.is_valid());
        assert!(MirrorInput::Key { key: "back".into() }.is_valid());
        assert!(!MirrorInput::Key { key: "power".into() }.is_valid());
        for key in [mirror_keys::COPY, mirror_keys::CUT, mirror_keys::SELECT_ALL] {
            assert!(MirrorInput::Key { key: key.into() }.is_valid());
        }
        assert!(!MirrorInput::Text { text: String::new() }.is_valid());
        assert!(!format!("{:?}", MirrorInput::Text { text: "secret".into() }).contains("secret"));
    }

    #[test]
    fn only_numbers_take_replies() {
        use sms::{ReplyKind, reply_kind};
        for name in ["M-PESA", "MPESA", "Safaricom", "KCB", "Equity2"] {
            assert_eq!(reply_kind(name), ReplyKind::NoReply, "{name}");
        }
        for number in ["+254712345678", "0712 345 678", "0712-345-678", "(555) 010.0100"] {
            assert_eq!(reply_kind(number), ReplyKind::Phone, "{number}");
        }
        assert_eq!(reply_kind("user@example.com"), ReplyKind::Phone, "an email address, for MMS");
        for code in ["22141", "100", "40404"] {
            assert_eq!(reply_kind(code), ReplyKind::ShortCode, "{code}");
        }
        for nothing in ["", " ", "+", "12", "+123", "*144#"] {
            assert_eq!(reply_kind(nothing), ReplyKind::NoReply, "{nothing:?}");
        }
    }

    #[test]
    fn texts_to_send_are_checked() {
        let send =
            SmsSend { to: vec!["+15550100".into()], body: "On my way".into(), attachments: Vec::new() };
        assert!(send.is_valid());
        assert!(!format!("{send:?}").contains("way"));
        assert!(!SmsSend { to: vec![], ..send.clone() }.is_valid());
        assert!(!SmsSend { body: "  ".into(), ..send.clone() }.is_valid());
        assert!(!SmsSend { body: "x".repeat(sms::MAX_SEND_BYTES + 1), ..send.clone() }.is_valid());
        assert!(!SmsSend { to: vec!["1".into(); sms::MAX_RECIPIENTS + 1], ..send.clone() }.is_valid());
        assert!(!SmsSend { to: vec!["MPESA".into()], ..send.clone() }.is_valid(), "a sender name");
        assert!(SmsSend { to: vec!["22141".into()], ..send.clone() }.is_valid(), "a short code");
        let with_image = SmsSend {
            body: String::new(),
            attachments: vec![SmsAttachment { mime: "image/png".into(), data: vec![1, 2, 3] }],
            ..send.clone()
        };
        assert!(with_image.is_valid(), "an image attachment can be sent without body text");
        let bad_mime = SmsSend {
            attachments: vec![SmsAttachment { mime: "text/plain".into(), data: vec![1] }],
            ..send.clone()
        };
        assert!(!bad_mime.is_valid());
        let oversized = SmsSend {
            attachments: vec![SmsAttachment {
                mime: "image/jpeg".into(),
                data: vec![0; sms::MAX_ATTACHMENT_BYTES + 1],
            }],
            ..send
        };
        assert!(!oversized.is_valid());
    }

    #[test]
    fn calls_are_validated() {
        let call = CallState {
            id: "1".into(),
            state: calls::RINGING.into(),
            incoming: true,
            number: Some("+1 555 0100".into()),
            name: Some("Sam".into()),
            photo: Some(vec![0xff, 0xd8]),
            missed: false,
            since: None,
            controls: None,
        };
        assert!(call.is_valid());
        let shown = format!("{call:?}");
        assert!(!shown.contains("555") && !shown.contains("Sam"), "{shown}");
        assert!(!CallState { state: "on hold".into(), ..call.clone() }.is_valid());
        assert!(!CallState { id: String::new(), ..call.clone() }.is_valid());
        assert!(!CallState { photo: Some(vec![0; calls::MAX_PHOTO_BYTES + 1]), ..call.clone() }.is_valid());
        // Missing fields take their defaults: incoming, not missed.
        let env = Envelope::new("x", &CallState { number: None, name: None, photo: None, ..call }).unwrap();
        let back: CallState = env.body().unwrap();
        assert!(back.incoming && !back.missed && back.number.is_none());
    }

    #[test]
    fn photos_are_validated() {
        let photo = PhotoNew {
            id: "content:42".into(),
            name: "Screenshot_20261006.png".into(),
            size: 1000,
            taken: 1_790_000_000,
            screenshot: true,
            thumb: vec![0xff, 0xd8],
        };
        assert!(photo.is_valid());
        assert!(!format!("{photo:?}").contains("Screenshot_"));
        assert!(!PhotoNew { id: String::new(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { id: "a b".into(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { id: "../etc/passwd".into(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { id: "a/b".into(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { id: "a\\b".into(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { id: "..".into(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { name: "../x.png".into(), ..photo.clone() }.is_valid());
        assert!(!PhotoNew { thumb: vec![0; photos::MAX_THUMB_BYTES + 1], ..photo }.is_valid());
    }

    #[test]
    fn power_level_wire_names() {
        let env = Envelope::new("x", &PowerLevel::NotApplicable).unwrap();
        assert_eq!(env.b, Some(ciborium::Value::Text("n/a".into())));
    }

    #[test]
    fn call_log_dial_and_contacts_round_trip_and_hide_private_fields() {
        let dial = CallDial { number: "+1 555 0100".into(), sim: None };
        assert!(dial.is_valid());
        assert!(!format!("{dial:?}").contains("555"));
        assert!(!CallDial { number: "   ".into(), sim: None }.is_valid());
        assert!(!CallDial { number: "1".repeat(calls::MAX_TEXT_BYTES + 1), sim: None }.is_valid());
        // A SIM to dial on: checked, and absent from older phones' messages.
        assert!(CallDial { number: "555".into(), sim: Some("1".into()) }.is_valid());
        assert!(!CallDial { number: "555".into(), sim: Some(String::new()) }.is_valid());
        assert!(!CallDial { number: "555".into(), sim: Some("a\nb".into()) }.is_valid());
        let old = Envelope::new(types::CALL_DIAL, &CallDial { number: "555".into(), sim: None }).unwrap();
        assert_eq!(old.body::<CallDial>().unwrap().sim, None);
        let sims = CallSims {
            sims: vec![
                CallSim { id: "1".into(), label: "SIM 1 · Airtel".into() },
                CallSim { id: "2".into(), label: "SIM 2 · Jio".into() },
            ],
            default: Some("2".into()),
        };
        assert!(sims.is_valid());
        let env = Envelope::new(types::CALL_SIMS, &sims).unwrap();
        assert_eq!(env.body::<CallSims>().unwrap(), sims);
        assert!(!CallSims { default: Some("3".into()), ..sims.clone() }.is_valid());
        assert!(
            !CallSims { sims: vec![sims.sims[0].clone(); calls::MAX_SIMS + 1], default: None }.is_valid()
        );

        let entry = CallLogEntry {
            id: "10".into(),
            number: "+15550100".into(),
            name: Some("Ada Lovelace".into()),
            direction: calls::DIR_MISSED.into(),
            date: 1_760_000_000_000,
            duration: 0,
            photo: Some(vec![0xff, 0xd8]),
        };
        assert!(!format!("{entry:?}").contains("555") && !format!("{entry:?}").contains("Ada"));
        let env = Envelope::new(types::CALL_LOG, &CallLog { entries: vec![entry.clone()] }).unwrap();
        let back: CallLog = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.entries, vec![entry]);

        let contact = Contact {
            id: "42".into(),
            name: "Ada Lovelace".into(),
            numbers: vec![ContactNumber { number: "+15550100".into(), label: Some("mobile".into()) }],
            starred: true,
            photo: Some(vec![0xff, 0xd8]),
        };
        assert!(!format!("{contact:?}").contains("Ada") && !format!("{contact:?}").contains("555"));
        let get = ContactsListGet { query: Some("Ada".into()), offset: 0, limit: 50 };
        assert!(!format!("{get:?}").contains("Ada"));
        let env =
            Envelope::new(types::CONTACTS_LIST, &ContactsList { contacts: vec![contact.clone()] }).unwrap();
        let back: ContactsList = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.contacts, vec![contact]);
    }

    #[test]
    fn gallery_messages_round_trip_and_hide_private_fields() {
        let album = PhotoAlbum {
            id: "b1".into(),
            name: "Private Vacation".into(),
            count: 12,
            cover: Some("p1".into()),
        };
        assert!(!format!("{album:?}").contains("Vacation"));
        let env = Envelope::new(types::OK, &PhotoAlbumsList { albums: vec![album.clone()] }).unwrap();
        let back: PhotoAlbumsList = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.albums, vec![album]);

        let item = PhotoItem {
            id: "p1".into(),
            name: "secret_photo.jpg".into(),
            date: 1_790_000_000_000,
            size: 2048,
            width: 1920,
            height: 1080,
            duration: Some(5000),
            album: Some("b1".into()),
        };
        assert!(!format!("{item:?}").contains("secret_photo"));
        let env = Envelope::new(types::OK, &PhotoItems { items: vec![item.clone()] }).unwrap();
        let back: PhotoItems = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.items, vec![item]);

        let thumb = PhotoThumb { id: "p1".into(), data: vec![0xff, 0xd8, 0xff] };
        let env = Envelope::new(types::OK, &PhotoThumbsList { thumbs: vec![thumb.clone()] }).unwrap();
        let back: PhotoThumbsList = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.thumbs, vec![thumb]);

        let single = PhotoGet { id: "p1".into(), ids: Vec::new() };
        assert_eq!(single.requested_ids(), vec!["p1".to_owned()]);
        let multi = PhotoGet { id: String::new(), ids: vec!["p1".into(), "p2".into()] };
        assert_eq!(multi.requested_ids(), vec!["p1".to_owned(), "p2".to_owned()]);
    }

    #[test]
    fn remote_input_validates_and_round_trips() {
        // Datagram round-trip for move, scroll, and laser.
        let mv = RemoteInput::Move { dx: 12.5, dy: -8.0 };
        assert!(mv.is_valid() && mv.is_datagram_allowed() && !mv.is_lane_allowed());
        let dgram = mv.to_datagram();
        assert_eq!(dgram[0], crate::DATAGRAM_INPUT);
        assert_eq!(RemoteInput::from_datagram(&dgram).unwrap(), mv);

        let scroll = RemoteInput::Scroll { dx: -0.25, dy: 1.375 };
        assert!(scroll.is_valid() && scroll.is_datagram_allowed());
        assert_eq!(RemoteInput::from_datagram(&scroll.to_datagram()).unwrap(), scroll);

        let laser = RemoteInput::Laser { on: true, x: 0.25, y: 0.75 };
        assert_eq!(RemoteInput::from_datagram(&laser.to_datagram()).unwrap(), laser);
        let laser_off = RemoteInput::Laser { on: false, x: 0.0, y: 0.0 };
        assert_eq!(RemoteInput::from_datagram(&laser_off.to_datagram()).unwrap(), laser_off);

        // Button or key in a datagram is rejected.
        let click = RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Click };
        assert!(click.is_valid() && click.is_lane_allowed() && !click.is_datagram_allowed());
        assert!(RemoteInput::from_datagram(&click.to_datagram()).is_err());

        // Bounds checks.
        assert!(!RemoteInput::Move { dx: 5000.0, dy: 0.0 }.is_valid());
        assert!(!RemoteInput::Move { dx: f32::NAN, dy: 0.0 }.is_valid());
        assert!(!RemoteInput::Scroll { dx: 0.0, dy: 250.0 }.is_valid());
        assert!(!RemoteInput::Laser { on: true, x: 1.2, y: 0.5 }.is_valid());
        assert!(!RemoteInput::Laser { on: true, x: -0.1, y: 0.5 }.is_valid());

        // Text and keys.
        let text = RemoteInput::Text { text: "Hello 🐝 नमस्ते".into() };
        assert!(text.is_valid());
        assert!(!format!("{text:?}").contains("Hello"));
        assert!(!RemoteInput::Text { text: String::new() }.is_valid());
        assert!(!RemoteInput::Text { text: "bad\nnewline".into() }.is_valid());
        assert!(!RemoteInput::Text { text: "x".repeat(input::MAX_TEXT_BYTES + 1) }.is_valid());

        for k in remote_keys::NAMED {
            assert!(RemoteInput::Key { key: (*k).into(), mods: vec![] }.is_valid(), "{k}");
        }
        for s in remote_keys::SHORTCUTS {
            assert!(RemoteInput::Key { key: (*s).into(), mods: vec![] }.is_valid(), "{s}");
            assert!(!RemoteInput::Key { key: (*s).into(), mods: vec![KeyMod::Ctrl] }.is_valid(), "{s}");
        }
        assert!(RemoteInput::Key { key: "c".into(), mods: vec![KeyMod::Ctrl] }.is_valid());
        assert!(RemoteInput::Key { key: "z".into(), mods: vec![KeyMod::Ctrl, KeyMod::Shift] }.is_valid());
        assert!(
            !RemoteInput::Key { key: "c".into(), mods: vec![] }.is_valid(),
            "unmodified letter uses Text"
        );
        assert!(!RemoteInput::Key { key: "c".into(), mods: vec![KeyMod::Ctrl, KeyMod::Ctrl] }.is_valid());
        assert!(!RemoteInput::Key { key: "f13".into(), mods: vec![] }.is_valid());
        assert!(!RemoteInput::Key { key: "power".into(), mods: vec![] }.is_valid());

        // Slide round-trip on the input lane.
        let slide = RemoteInput::Slide { action: SlideAction::Next };
        let env = Envelope::new(types::INPUT_EVENT, &slide).unwrap();
        assert_eq!(env.body::<RemoteInput>().unwrap(), slide);
    }

    #[test]
    fn phone_toggles_validate_and_round_trip() {
        let state = PhoneToggles {
            dnd: false,
            ringer: ringer_modes::RING.into(),
            flashlight: Some(true),
            volume: 65,
            brightness: 50,
            wifi: true,
            bluetooth: true,
            hotspot: Some(false),
        };
        assert!(state.is_valid());
        let env = Envelope::new(types::TOGGLES_STATE, &state).unwrap();
        let back: PhoneToggles = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, state);

        // Without flash hardware, `flashlight` is omitted on the wire.
        let no_flash = PhoneToggles { flashlight: None, ..state.clone() };
        let env = Envelope::new(types::TOGGLES_STATE, &no_flash).unwrap();
        assert!(!format!("{:?}", env.b).contains("flashlight"));
        let back: PhoneToggles = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, no_flash);

        // Invalid ringer mode is rejected; out-of-range volume/brightness clamp in sanitized().
        assert!(!PhoneToggles { ringer: "loud".into(), ..state.clone() }.is_valid());
        assert_eq!(PhoneToggles { ringer: "loud".into(), ..state.clone() }.sanitized(), None);
        assert!(!PhoneToggles { volume: 120, ..state.clone() }.is_valid());
        assert_eq!(PhoneToggles { volume: 120, brightness: 200, ..state }.sanitized().unwrap().volume, 100);

        // `toggles.set` validation for every toggle ID and value kind.
        for id in [toggle_ids::DND, toggle_ids::FLASHLIGHT, toggle_ids::WIFI, toggle_ids::BLUETOOTH] {
            let set = PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Bool(true) };
            assert!(set.is_valid(), "{id}");
            let env = Envelope::new(types::TOGGLES_SET, &set).unwrap();
            assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PhoneToggleSet>().unwrap(), set);
            assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Level(1) }.is_valid());
            assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Mode("on".into()) }.is_valid());
        }
        for id in [toggle_ids::VOLUME, toggle_ids::BRIGHTNESS] {
            for level in [0, 50, 100] {
                let set = PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Level(level) };
                assert!(set.is_valid());
                let env = Envelope::new(types::TOGGLES_SET, &set).unwrap();
                assert_eq!(
                    Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PhoneToggleSet>().unwrap(),
                    set
                );
            }
            assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Level(101) }.is_valid());
            assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Bool(true) }.is_valid());
        }
        for mode in [ringer_modes::RING, ringer_modes::VIBRATE, ringer_modes::SILENT] {
            let set =
                PhoneToggleSet { id: toggle_ids::RINGER.into(), value: PhoneToggleValue::Mode(mode.into()) };
            assert!(set.is_valid());
            let env = Envelope::new(types::TOGGLES_SET, &set).unwrap();
            assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PhoneToggleSet>().unwrap(), set);
        }
        assert!(
            !PhoneToggleSet { id: toggle_ids::RINGER.into(), value: PhoneToggleValue::Mode("mute".into()) }
                .is_valid()
        );
        assert!(!PhoneToggleSet { id: "airplane".into(), value: PhoneToggleValue::Bool(true) }.is_valid());
    }

    #[test]
    fn magic_packet_has_sync_header_and_sixteen_mac_copies() {
        let mac = parse_mac("00-00-5E-00-53-01").unwrap();
        assert_eq!(mac, [0x00, 0x00, 0x5e, 0x00, 0x53, 0x01]);
        assert_eq!(format_mac(&mac), "00:00:5e:00:53:01");
        let pkt = magic_packet(&mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xff; 6]);
        for i in 0..16 {
            assert_eq!(&pkt[6 + i * 6..12 + i * 6], &mac);
        }
    }

    #[test]
    fn ipv4_broadcast_from_ip_and_prefix() {
        use std::net::Ipv4Addr;
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 24), Some(Ipv4Addr::new(192, 168, 1, 255)));
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(10, 0, 12, 5), 16), Some(Ipv4Addr::new(10, 0, 255, 255)));
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(172, 16, 5, 10), 20), Some(Ipv4Addr::new(172, 16, 15, 255)));
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 10, 1), 30), Some(Ipv4Addr::new(192, 168, 10, 3)));
        // Invalid prefix lengths or non-routable LAN addresses.
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 0), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 31), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(192, 168, 1, 42), 32), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::UNSPECIFIED, 24), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::LOCALHOST, 8), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(169, 254, 10, 20), 16), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::new(224, 0, 0, 1), 24), None);
        assert_eq!(ipv4_broadcast(Ipv4Addr::BROADCAST, 24), None);
    }

    #[test]
    fn wake_info_validates_sanitizes_and_round_trips() {
        let info = PcWakeInfo {
            macs: vec!["00:00:5e:00:53:01".into(), "00:00:5e:00:53:02".into()],
            broadcasts: vec!["192.168.1.255".into()],
        };
        assert!(info.is_valid());
        let debug = format!("{info:?}");
        assert!(!debug.contains("38:a7") && !debug.contains("192.168"), "{debug}");

        let env = Envelope::new(types::PC_WAKE_INFO, &info).unwrap();
        let back: PcWakeInfo = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, info);

        let stored = info.to_storage_string();
        assert_eq!(PcWakeInfo::from_storage_str(&stored), Some(info.clone()));
        assert_eq!(PcWakeInfo::from_storage_str(""), None);

        // Empty wake_info (sent when pc_actions is turned off) is valid on the wire.
        let empty = PcWakeInfo::default();
        assert!(empty.is_valid());
        assert_eq!(empty.to_storage_string(), "");

        // Invalid MACs and broadcast addresses are rejected by is_valid and stripped by sanitized.
        for bad_mac in [
            "",
            "00:00:00:00:00:00",
            "ff:ff:ff:ff:ff:ff",
            "FF-FF-FF-FF-FF-FF",
            "00:00:5e:00:53",
            "00:00:5e:00:53:01:00",
            "00:00:5e:00:53:zz",
        ] {
            assert!(!PcWakeInfo { macs: vec![bad_mac.into()], broadcasts: vec![] }.is_valid(), "{bad_mac}");
        }
        for bad_ip in ["", "0.0.0.0", "127.0.0.1", "169.254.1.255", "224.0.0.251", "not-an-ip"] {
            assert!(
                !PcWakeInfo { macs: vec!["00:00:5e:00:53:01".into()], broadcasts: vec![bad_ip.into()] }
                    .is_valid(),
                "{bad_ip}"
            );
        }

        let messy = PcWakeInfo {
            macs: vec!["00-00-5E-00-53-01".into(), "00:00:5e:00:53:01".into(), "00:00:00:00:00:00".into()],
            broadcasts: vec!["192.168.1.255".into(), "192.168.1.255".into(), "127.0.0.1".into()],
        }
        .sanitized();
        assert_eq!(messy.macs, vec!["00:00:5e:00:53:01"]);
        assert_eq!(messy.broadcasts, vec!["192.168.1.255"]);
    }

    #[test]
    fn device_reach_validates_bounds_hides_addresses_and_round_trips() {
        let reach = DeviceReach {
            tailnet: vec!["100.78.127.19:7718".into(), "[fd7a:115c:a1e0::1]:7718".into()],
            away: true,
        };
        assert!(reach.is_valid());
        let debug = format!("{reach:?}");
        assert!(!debug.contains("100.78") && !debug.contains("fd7a") && !debug.contains("7718"), "{debug}");

        let env = Envelope::new(types::DEVICE_REACH, &reach).unwrap();
        let back: DeviceReach = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, reach);
        assert_eq!(
            back.addrs(),
            vec!["100.78.127.19:7718".parse().unwrap(), "[fd7a:115c:a1e0::1]:7718".parse().unwrap()]
        );

        // An empty body is the defaults: no addresses, Away mode off.
        let empty: DeviceReach =
            Envelope::from_cbor(&Envelope::new(types::DEVICE_REACH, &Empty {}).unwrap().to_cbor())
                .unwrap()
                .body()
                .unwrap();
        assert_eq!(empty, DeviceReach::default());
        assert!(empty.is_valid() && empty.addrs().is_empty());

        for bad in ["100.78.127.19", "100.78.127.19:0", "fd7a:115c:a1e0::1", "guchu:7718", "", "[::1]:x"] {
            assert!(!DeviceReach { tailnet: vec![bad.into()], away: false }.is_valid(), "{bad}");
        }
        let too_many = DeviceReach {
            tailnet: (1..=reach::MAX_ADDRS + 1).map(|i| format!("100.64.0.{i}:7718")).collect(),
            away: false,
        };
        assert!(!too_many.is_valid());
        // Parsed, deduplicated and capped whatever came.
        assert_eq!(too_many.addrs().len(), reach::MAX_ADDRS);
        let messy = DeviceReach {
            tailnet: vec!["100.64.0.1:7718".into(), "nope".into(), "100.64.0.1:7718".into()],
            away: false,
        };
        assert_eq!(messy.addrs(), vec!["100.64.0.1:7718".parse().unwrap()]);
    }

    #[test]
    fn link_report_and_bye_validate_and_round_trip() {
        let report = LinkReport {
            now: 1_766_500_000,
            down: Some(1_766_499_000),
            cause: "own_no_network".into(),
            run_started: 1_766_400_000,
        };
        assert!(report.is_valid());
        round_trip(types::LINK_REPORT, &report);
        let quiet = LinkReport { down: None, cause: String::new(), ..report.clone() };
        assert!(quiet.is_valid(), "no gap known and no cause");
        round_trip(types::LINK_REPORT, &quiet);

        let cause = |cause: &str| LinkReport { cause: cause.into(), ..report.clone() }.is_valid();
        assert!(cause(&"a".repeat(link_why::MAX_CAUSE_BYTES)));
        assert!(!cause(&"a".repeat(link_why::MAX_CAUSE_BYTES + 1)));
        for bad in ["Own_no_network", "OWN", "own no network", "own-no-network", "own_2", "réseau"] {
            assert!(!cause(bad), "{bad:?}");
        }
        for bad in [0, -1, i64::MIN] {
            assert!(!LinkReport { now: bad, ..report.clone() }.is_valid(), "now {bad}");
            assert!(!LinkReport { down: Some(bad), ..report.clone() }.is_valid(), "down {bad}");
            assert!(!LinkReport { run_started: bad, ..report.clone() }.is_valid(), "run_started {bad}");
        }

        round_trip(types::LINK_BYE, &LinkBye { why: link_why::BYE_SLEEP.into() });
    }

    #[test]
    fn link_report_and_bye_decode_without_their_optional_fields() {
        #[derive(Serialize)]
        struct OnlyNow {
            now: i64,
        }
        let env = Envelope::new(types::LINK_REPORT, &OnlyNow { now: 5 }).unwrap();
        let report: LinkReport = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(report, LinkReport { now: 5, ..Default::default() });
        assert!(!report.is_valid(), "without the start of its run");

        let env = Envelope::new(types::LINK_BYE, &Empty {}).unwrap();
        let bye: LinkBye = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(bye, LinkBye::default());

        let env = Envelope::new(types::LINK_REPORT, &Empty {}).unwrap();
        assert!(env.body::<LinkReport>().is_err(), "`now` is required");
    }

    #[test]
    fn deck_layout_state_and_press_validate_sanitize_and_round_trip() {
        let layout = DeckLayout::default_layout();
        assert!(layout.is_valid());
        assert_eq!(layout.pages.len(), 1);
        assert!(layout.tile("play_pause").is_some());
        assert!(layout.tile("mic_mute").is_some());
        assert!(layout.tile("lock_pc").is_some());
        assert!(layout.tile("screenshot").is_some());
        assert!(layout.tile("show_desktop").is_some());

        // Debug output hides user labels and page names.
        let dbg = format!("{layout:?}");
        assert!(!dbg.contains("Play / pause") && !dbg.contains("Main"), "{dbg}");

        let env = Envelope::new(types::DECK_LAYOUT, &layout).unwrap();
        let back: DeckLayout = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, layout);

        // Duplicate tile IDs across pages are invalid and deduplicated by sanitized().
        let dup_tile = layout.pages[0].tiles[0].clone();
        let with_dup = DeckLayout {
            pages: vec![
                layout.pages[0].clone(),
                DeckPage { id: "page2".into(), name: "Second".into(), tiles: vec![dup_tile] },
            ],
        };
        assert!(!with_dup.is_valid());
        let clean = with_dup.sanitized().unwrap();
        assert!(clean.is_valid());
        assert!(clean.pages[1].tiles.is_empty());

        // Unknown icon/color fall back to the action kind's default in sanitized().
        let fallback = DeckTile {
            id: "cmd1".into(),
            label: "  Build\nnow  ".into(),
            icon: "unknown_icon".into(),
            color: "unknown_color".into(),
            kind: deck_kinds::RUN_COMMAND.into(),
        }
        .sanitized()
        .unwrap();
        assert_eq!(fallback.label, "Buildnow");
        assert_eq!(fallback.icon, deck_icons::TERMINAL);
        assert_eq!(fallback.color, deck_colors::CORAL);

        // Empty pages list is rejected.
        assert!(!DeckLayout { pages: vec![] }.is_valid());
        assert_eq!(DeckLayout { pages: vec![] }.sanitized(), None);

        // Live state round-trip and status formatting.
        let state = DeckState {
            playing: true,
            volume: 72,
            muted: false,
            mic_muted: Some(true),
            output_devices: vec![
                AudioOutputDevice {
                    id: "out:speakers".into(),
                    name: "Speakers (Realtek Audio)".into(),
                    is_default: true,
                },
                AudioOutputDevice {
                    id: "out:headphones".into(),
                    name: "Headphones".into(),
                    is_default: false,
                },
            ],
        };
        assert!(state.is_valid());
        assert_eq!(state.default_output_name(), Some("Speakers (Realtek Audio)"));
        assert!(!format!("{:?}", state.output_devices[0]).contains("Realtek"));
        assert_eq!(state.tile_status(deck_kinds::MEDIA_PLAY_PAUSE).as_deref(), Some("Playing"));
        assert_eq!(state.tile_status(deck_kinds::VOLUME_UP).as_deref(), Some("72%"));
        assert_eq!(state.tile_status(deck_kinds::MIC_MUTE).as_deref(), Some("Muted"));
        assert_eq!(state.tile_status(deck_kinds::LOCK_PC), None);
        let env = Envelope::new(types::DECK_STATE, &state).unwrap();
        let back: DeckState = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, state);

        // PC audio set validation and round-trip.
        let audio_set = PcAudioSet { volume: Some(65), muted: Some(false), output: None };
        assert!(audio_set.is_valid());
        let env = Envelope::new(types::DECK_AUDIO_SET, &audio_set).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PcAudioSet>().unwrap(), audio_set);
        assert!(!PcAudioSet::default().is_valid());
        assert!(!PcAudioSet { volume: Some(101), ..Default::default() }.is_valid());

        // Switching the output: an ID on its own is enough, and goes over the wire.
        let switch =
            PcAudioSet { output: Some("{0.0.0.00000000}.{headphones}".into()), ..Default::default() };
        assert!(switch.is_valid());
        let env = Envelope::new(types::DECK_AUDIO_SET, &switch).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PcAudioSet>().unwrap(), switch);
        assert!(!format!("{switch:?}").contains("headphones"), "the device ID stays out of logs");
        for bad in [String::new(), "  ".into(), "a\nb".into(), "x".repeat(deck::MAX_DEVICE_ID_BYTES + 1)] {
            assert!(!PcAudioSet { output: Some(bad), ..Default::default() }.is_valid());
        }

        // Press validation.
        let press = DeckPress { tile: "play_pause".into() };
        assert!(press.is_valid());
        let env = Envelope::new(types::DECK_PRESS, &press).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<DeckPress>().unwrap(), press);
        assert!(!DeckPress { tile: String::new() }.is_valid());
        assert!(!DeckPress { tile: "bad tile!".into() }.is_valid());
    }

    #[test]
    fn storage_paths_and_messages_validate_and_round_trip() {
        assert!(is_valid_storage_dir_path(""));
        assert!(!is_valid_storage_path(""));
        for good in ["DCIM", "DCIM/Camera/IMG_001.jpg", "Download/Report (2026) ✓.pdf", ".hidden/file.txt"]
        {
            assert!(is_valid_storage_path(good), "{good}");
            assert!(is_valid_storage_dir_path(good), "{good}");
        }
        for bad in [
            "/",
            "/DCIM",
            "DCIM/",
            "DCIM//Camera",
            ".",
            "..",
            "../etc/passwd",
            "DCIM/../secret",
            "DCIM/.",
            "DCIM\\Camera",
            "bad\0name",
            "bad\nname",
        ] {
            assert!(!is_valid_storage_path(bad), "{bad}");
            assert!(!is_valid_storage_dir_path(bad), "{bad}");
        }
        let deep = vec!["a"; storage::MAX_SEGMENTS + 1].join("/");
        assert!(!is_valid_storage_path(&deep));
        let long_seg = "x".repeat(storage::MAX_NAME_BYTES + 1);
        assert!(!is_valid_storage_path(&long_seg));

        let entry = StorageEntry {
            name: "photo.jpg".into(),
            size: 123_456,
            modified: 1_750_000_000_000,
            is_dir: false,
        };
        assert!(entry.is_valid());
        assert!(!format!("{entry:?}").contains("photo.jpg"));
        let dir_entry =
            StorageEntry { name: "DCIM".into(), size: 999, modified: -5, is_dir: true }.sanitized().unwrap();
        assert_eq!(dir_entry.size, 0);
        assert_eq!(dir_entry.modified, 0);

        // As it was before `incomplete`.
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct EntriesBefore {
            entries: Vec<StorageEntry>,
        }
        for incomplete in [false, true] {
            let entries = StorageEntries {
                entries: vec![entry.clone(), dir_entry.clone()],
                incomplete,
                ..Default::default()
            };
            let sent = Envelope::new(types::OK, &entries).unwrap().to_cbor();
            let env = Envelope::from_cbor(&sent).unwrap();
            assert_eq!(env.body::<StorageEntries>().unwrap(), entries);
            let before: EntriesBefore = env.body().unwrap();
            assert_eq!(before.entries, entries.entries);
            // A whole listing is sent, and understood, just as it was.
            let sent_before = Envelope::new(types::OK, &before).unwrap().to_cbor();
            assert_eq!(sent == sent_before, !incomplete);
            let back: StorageEntries = Envelope::from_cbor(&sent_before).unwrap().body().unwrap();
            assert!(!back.incomplete);
        }

        let read = StorageRead { path: "DCIM/photo.jpg".into(), offset: 4096, length: Some(65536) };
        assert!(read.is_valid());
        assert!(!format!("{read:?}").contains("photo.jpg"));
        let env = Envelope::new(types::STORAGE_READ, &read).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<StorageRead>().unwrap(), read);

        let write = StorageWriteOffer {
            id: "up-1".into(),
            path: "Download/notes.txt".into(),
            size: 512,
            modified: Some(1_750_000_000_000),
            blake3: None,
            expect: None,
        };
        assert!(write.is_valid());
        assert!(!format!("{write:?}").contains("notes.txt"));
        let env = Envelope::new(types::STORAGE_WRITE, &write).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<StorageWriteOffer>().unwrap(), write);

        let rename = StorageRename { from: "a.txt".into(), to: "b.txt".into() };
        assert!(rename.is_valid());
        assert!(!StorageRename { from: "a.txt".into(), to: "a.txt".into() }.is_valid());
    }

    #[test]
    fn play_on_phone_messages_validate() {
        let offer = MediaWatch { player: "Chrome".into(), title: Some("A video".into()), file: None };
        assert!(offer.is_valid());
        assert!(!MediaWatch { player: String::new(), title: None, file: None }.is_valid());
        assert!(!MediaWatch { player: "p".repeat(257), title: None, file: None }.is_valid());
        assert!(!MediaWatch { player: "Chrome".into(), title: Some("t".repeat(257)), file: None }.is_valid());

        // A file offer: a plain name and a size; it goes over the wire as is.
        let file = WatchFile { name: "Holiday.mp4".into(), size: 1_000, position: 61_500 };
        let with_file = MediaWatch { player: "vlc".into(), title: None, file: Some(file.clone()) };
        assert!(with_file.is_valid());
        let env = Envelope::new(types::MEDIA_WATCH, &with_file).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<MediaWatch>().unwrap(), with_file);
        for bad in [
            WatchFile { name: String::new(), ..file.clone() },
            WatchFile { name: "a/b.mp4".into(), ..file.clone() },
            WatchFile { name: "a\\b.mp4".into(), ..file.clone() },
            WatchFile { size: 0, ..file.clone() },
        ] {
            assert!(!MediaWatch { file: Some(bad.clone()), ..with_file.clone() }.is_valid(), "{bad:?}");
        }

        let screen = MirrorStart {
            max_size: 1280,
            fps: 30,
            bitrate: 4_000_000,
            audio: true,
            session: mirror::SCREEN,
            app: None,
            stay_awake: false,
            screen_off: false,
            watch: Some("Chrome".into()),
            sound_only: false,
            apps_only: false,
            agent: None,
        };
        let claude = || MirrorAgent { name: "Claude".into(), thread: "t1a2b3".into() };
        assert!(screen.is_valid());
        // Watching is of the PC's screen session only, never with an app.
        assert!(!MirrorStart { session: 3, ..screen.clone() }.is_valid());
        assert!(
            !MirrorStart { agent: Some(claude()), ..screen.clone() }.is_valid(),
            "an agent uses an app, not the screen"
        );
        let window =
            MirrorStart { session: 3, app: Some("com.example.app".into()), watch: None, ..screen.clone() };
        assert!(MirrorStart { agent: Some(claude()), ..window.clone() }.is_valid());
        for odd in [
            MirrorAgent { name: " ".into(), ..claude() },
            MirrorAgent { name: "a\nb".into(), ..claude() },
            MirrorAgent { name: "a".repeat(41), ..claude() },
            MirrorAgent { thread: String::new(), ..claude() },
            MirrorAgent { thread: "../x".into(), ..claude() },
        ] {
            assert!(!MirrorStart { agent: Some(odd), ..window.clone() }.is_valid());
        }
        assert!(
            !MirrorStart { session: 3, app: Some("com.example.app".into()), ..screen.clone() }.is_valid()
        );
        assert!(!MirrorStart { watch: Some(String::new()), ..screen.clone() }.is_valid());
        // Older PCs and phones leave it out.
        let plain = MirrorStart { watch: None, ..screen };
        let mut bytes = Vec::new();
        ciborium::into_writer(&plain, &mut bytes).unwrap();
        let back: MirrorStart = ciborium::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(back, plain);
    }

    #[test]
    fn webcam_messages_validate_and_round_trip() {
        let start = WebcamStart::default();
        assert!(start.is_valid());
        let env = Envelope::new(types::WEBCAM_START, &start).unwrap();
        let back: WebcamStart = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, start);

        let front_1080 = WebcamStart {
            camera: webcam::CAMERA_FRONT.into(),
            width: 1920,
            height: 1080,
            fps: 30,
            bitrate: 8_000_000,
        };
        assert!(front_1080.is_valid());
        assert!(!WebcamStart { camera: "telephoto".into(), ..start.clone() }.is_valid());
        assert!(!WebcamStart { width: 100, ..start.clone() }.is_valid());
        assert!(!WebcamStart { fps: 0, ..start }.is_valid());

        let cfg = WebcamConfig {
            codec: webcam::H264.into(),
            width: 1280,
            height: 720,
            camera: webcam::CAMERA_BACK.into(),
            fps: 30,
            max_height: 1080,
        };
        assert!(cfg.is_valid());
        assert_eq!(WebcamConfig::from_cbor(&cfg.to_cbor()).unwrap(), cfg);
        let hevc = WebcamConfig { codec: webcam::H265.into(), ..cfg.clone() };
        assert!(hevc.is_valid());
        assert_eq!(WebcamConfig::from_cbor(&hevc.to_cbor()).unwrap(), hevc);
        assert!(!WebcamConfig { codec: "vp8".into(), ..cfg.clone() }.is_valid());
        assert!(!WebcamConfig { width: 0, ..cfg }.is_valid());

        // A phone before 0.1.5 doesn't say what its camera can do: 4K stays offered.
        #[derive(Serialize)]
        struct Before {
            codec: &'static str,
            width: u32,
            height: u32,
            camera: &'static str,
            fps: u32,
        }
        let mut old = Vec::new();
        let before =
            Before { codec: webcam::H264, width: 1920, height: 1080, camera: webcam::CAMERA_FRONT, fps: 30 };
        ciborium::into_writer(&before, &mut old).unwrap();
        assert_eq!(WebcamConfig::from_cbor(&old).unwrap().max_height, 2160);
    }

    #[test]
    fn live_notification_round_trips_and_sanitizes() {
        let live = NotificationLive {
            v: 1,
            progress: Some(72),
            max: Some(100),
            indeterminate: false,
            chip: Some("4 min".into()),
            segments: vec![
                LiveSegment { length: 50, color: Some(0xFF4C_AF50) },
                LiveSegment { length: 50, color: None },
            ],
            points: vec![LivePoint { position: 50, color: Some(0xFFFF_C107) }],
            chronometer: true,
            countdown: true,
        };
        let mut n = notification();
        n.live = Some(live.clone());
        assert!(!format!("{live:?}").contains("4 min"));
        let env = Envelope::new(types::NOTIFY_POSTED, &n).unwrap();
        let back: Notification = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.sanitized(), Some(n));

        // Unknown schema version or empty live metadata drops cleanly.
        assert!(NotificationLive { v: 2, ..live.clone() }.sanitized().is_none());
        assert!(NotificationLive::default().sanitized().is_none());

        // Indeterminate clears determinate progress/max; progress > max clamps to max.
        let ind = NotificationLive {
            v: 1,
            progress: Some(40),
            max: Some(100),
            indeterminate: true,
            ..Default::default()
        }
        .sanitized()
        .unwrap();
        assert_eq!(ind.progress, None);
        assert_eq!(ind.max, None);
        assert!(ind.indeterminate);

        let clamped = NotificationLive {
            v: 1,
            progress: Some(150),
            max: Some(100),
            chip: Some("  Arriving\nsoon  ".into()),
            segments: vec![LiveSegment { length: 0, color: None }, LiveSegment { length: 100, color: None }],
            countdown: true,
            chronometer: false,
            ..Default::default()
        }
        .sanitized()
        .unwrap();
        assert_eq!(clamped.progress, Some(100));
        assert_eq!(clamped.chip.as_deref(), Some("Arrivingsoon"));
        assert_eq!(clamped.segments, vec![LiveSegment { length: 100, color: None }]);
        assert!(!clamped.countdown);
    }

    #[test]
    fn link_open_says_whether_the_user_shared_it() {
        #[derive(Serialize)]
        struct OldLinkOpen {
            url: String,
        }
        let old = Envelope::new(types::LINK_OPEN, &OldLinkOpen { url: "https://a.example".into() }).unwrap();
        let back: LinkOpen = Envelope::from_cbor(&old.to_cbor()).unwrap().body().unwrap();
        assert!(!back.user_shared, "an older sender's link asks first");

        let shared = LinkOpen { url: "https://a.example".into(), title: None, user_shared: true };
        let env = Envelope::new(types::LINK_OPEN, &shared).unwrap();
        let back: LinkOpen = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, shared);

        let asked = LinkOpen { user_shared: false, ..shared };
        let plain = Envelope::new(types::LINK_OPEN, &asked).unwrap();
        assert_eq!(plain.to_cbor(), old.to_cbor(), "false isn't sent");
    }

    #[test]
    fn task_notify_validates_round_trips_and_formats_duration() {
        let running = TaskNotify {
            id: "task-1234".into(),
            title: "cargo build --release".into(),
            active: true,
            elapsed_ms: 38_400,
            exit_code: None,
        };
        assert!(running.is_valid());
        assert!(!format!("{running:?}").contains("cargo build"));
        let env = Envelope::new(types::TASK_NOTIFY, &running).unwrap();
        let back: TaskNotify = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, running);

        let done = TaskNotify {
            id: "task-1234".into(),
            title: "cargo build --release".into(),
            active: false,
            elapsed_ms: 252_000,
            exit_code: Some(0),
        };
        assert!(done.is_valid());
        assert_eq!(done.clone().sanitized(), Some(done));

        // Active tasks cannot carry an exit code.
        let dirty = TaskNotify { exit_code: Some(1), ..running.clone() };
        assert!(!dirty.is_valid());
        assert_eq!(dirty.sanitized().unwrap().exit_code, None);

        // Blank title or invalid ID is rejected.
        assert!(!TaskNotify { id: "".into(), ..running.clone() }.is_valid());
        assert!(!TaskNotify { title: "   ".into(), ..running }.is_valid());

        assert_eq!(TaskNotify::format_took(38_000), "Took 38s");
        assert_eq!(TaskNotify::format_took(252_000), "Took 4m 12s");
        assert_eq!(TaskNotify::format_took(3_840_000), "Took 1h 04m");
    }

    #[test]
    fn continuity_camera_messages_round_trip() {
        let req = CameraCaptureRequest { request_id: "req-1".into(), mode: CameraCaptureMode::Scan };
        let env = Envelope::new(types::CAMERA_CAPTURE_REQUEST, &req).unwrap();
        let back: CameraCaptureRequest = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, req);

        let ok = CameraCaptureOk { request_id: "req-1".into() };
        let env_ok = Envelope::new(types::OK, &ok).unwrap();
        let back_ok: CameraCaptureOk = Envelope::from_cbor(&env_ok.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back_ok, ok);

        let cancel =
            CameraCaptureCancel { request_id: "req-1".into(), reason: Some("user dismissed".into()) };
        let env_cancel = Envelope::new(types::CAMERA_CAPTURE_CANCEL, &cancel).unwrap();
        let back_cancel: CameraCaptureCancel =
            Envelope::from_cbor(&env_cancel.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back_cancel, cancel);

        let meta = CameraCaptureResultMeta {
            request_id: "req-1".into(),
            mode: CameraCaptureMode::Photo,
            file_name: "IMG_20260409.jpg".into(),
            mime: "image/jpeg".into(),
            size: 12345,
            width: 1920,
            height: 1080,
        };
        let env_meta = Envelope::new(continuity_camera::RESULT_META, &meta).unwrap();
        let back_meta: CameraCaptureResultMeta =
            Envelope::from_cbor(&env_meta.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back_meta, meta);
    }

    #[test]
    fn clip_set_rich_text_validates_and_round_trips() {
        let plain = ClipSet { text: "Hello".into(), html: None, rtf: None, sensitive: false };
        assert!(plain.is_valid());
        let env_plain = Envelope::new(types::CLIP_SET, &plain).unwrap();
        assert!(!format!("{:?}", env_plain.b).contains("html"));
        assert!(!format!("{:?}", env_plain.b).contains("rtf"));
        let back_plain: ClipSet = Envelope::from_cbor(&env_plain.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back_plain, plain);

        let rich = ClipSet {
            text: "Hello world".into(),
            html: Some("<b>Hello</b> world".into()),
            rtf: Some(r"{\rtf1\ansi\b Hello\b0  world}".into()),
            sensitive: false,
        };
        assert!(rich.is_valid());
        assert!(!format!("{rich:?}").contains("Hello"));
        let env_rich = Envelope::new(types::CLIP_SET, &rich).unwrap();
        let back_rich: ClipSet = Envelope::from_cbor(&env_rich.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back_rich, rich);

        let oversized = ClipSet {
            text: "a".repeat(CLIP_MAX_BYTES),
            html: Some("<b>a</b>".into()),
            rtf: None,
            sensitive: false,
        };
        assert!(!oversized.is_valid());

        let secret = ClipSet { text: "x".into(), html: None, rtf: None, sensitive: true };
        let env_secret = Envelope::new(types::CLIP_SET, &secret).unwrap();
        let back_secret: ClipSet = Envelope::from_cbor(&env_secret.to_cbor()).unwrap().body().unwrap();
        assert!(back_secret.sensitive);
    }

    #[test]
    fn clip_changed_carries_a_kind_and_at_most_one_short_line() {
        let text = ClipChanged { kind: PcClipKind::Text, preview: Some("Meeting at 3".into()) };
        assert!(text.is_valid());
        assert!(!format!("{text:?}").contains("Meeting"));
        let env = Envelope::new(types::CLIP_CHANGED, &text).unwrap();
        let back: ClipChanged = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, text);

        let private = ClipChanged { kind: PcClipKind::Private, preview: None };
        let env = Envelope::new(types::CLIP_CHANGED, &private).unwrap();
        assert!(!format!("{:?}", env.b).contains("preview"));
        let back: ClipChanged = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, private);

        // A preview is for text, one line, within the limit.
        assert!(!ClipChanged { kind: PcClipKind::Private, preview: Some("x".into()) }.is_valid());
        assert!(!ClipChanged { kind: PcClipKind::Image, preview: Some("x".into()) }.is_valid());
        assert!(!ClipChanged { kind: PcClipKind::Text, preview: Some("a\nb".into()) }.is_valid());
        assert!(!ClipChanged { kind: PcClipKind::Text, preview: Some("a".repeat(81)) }.is_valid());

        #[derive(Serialize)]
        struct Future {
            kind: &'static str,
        }
        let env = Envelope::new(types::CLIP_CHANGED, &Future { kind: "video" }).unwrap();
        assert!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<ClipChanged>().is_err());
    }

    #[test]
    fn clip_preview_is_the_first_line_cut_short() {
        assert_eq!(clip_preview("\n  Hello there  \nsecond").as_deref(), Some("Hello there"));
        assert_eq!(clip_preview(" \n\t\n"), None);
        assert_eq!(clip_preview("a\tb").as_deref(), Some("a b"));
        let long = clip_preview(&"word ".repeat(40)).unwrap();
        assert_eq!(long.chars().count(), CLIP_PREVIEW_MAX_CHARS);
        assert!(long.ends_with("word…"));
        let wide = clip_preview(&"é".repeat(200)).unwrap();
        assert_eq!(wide.chars().count(), CLIP_PREVIEW_MAX_CHARS);
        assert!(ClipChanged { kind: PcClipKind::Text, preview: Some(wide) }.is_valid());
    }

    #[test]
    fn mirror_input_gamepad_round_trips_and_validates() {
        let gp = MirrorInput::Gamepad {
            buttons: 0x1001,
            lx: -12345,
            ly: 23456,
            rx: 0,
            ry: -32768,
            lt: 128,
            rt: 255,
        };
        assert!(gp.is_valid());
        assert_eq!(format!("{gp:?}"), "Gamepad(0x1001)");
        let env = mirror_input_envelope(&gp, mirror::SCREEN).unwrap();
        let back: MirrorInput = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, gp);

        let env_app = mirror_input_envelope(&gp, 2).unwrap();
        let back_app: MirrorInput = Envelope::from_cbor(&env_app.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back_app, gp);
    }

    #[test]
    fn fuzz_all_message_bodies_cbor_and_json_10k() {
        fn next_u64(seed: &mut u64) -> u64 {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            *seed
        }

        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut buf = Vec::with_capacity(256);
        for i in 0..10_000usize {
            let len = (next_u64(&mut seed) as usize) % 192;
            buf.clear();
            for _ in 0..len {
                buf.push((next_u64(&mut seed) & 0xFF) as u8);
            }
            // Also mix in structured CBOR map prefixes so deeper serde paths run.
            if i % 2 == 1 && !buf.is_empty() {
                buf[0] = 0xA0 | ((buf[0] & 0x0F).min(8));
            }

            if let Ok(env) = Envelope::from_cbor(&buf) {
                let _ = format!("{env:?}");
                let _ = env.body::<Hello>().map(|m| format!("{m:?}"));
                let _ = env.body::<HelloUpdate>().map(|m| format!("{m:?}"));
                let _ = env.body::<DeviceInfo>().map(|m| m.sanitized());
                let _ = env.body::<ScreenShape>().map(|m| m.sanitized());
                let _ = env.body::<Battery>().map(|m| m.sanitized());
                let _ = env.body::<Notification>().map(|m| m.sanitized());
                let _ = env.body::<NotificationLive>().map(|m| m.sanitized());
                let _ = env.body::<ClipSet>().map(|m| (m.is_valid(), format!("{m:?}")));
                let _ = env.body::<MirrorInput>().map(|m| (m.is_valid(), format!("{m:?}")));
                let _ = env.body::<TaskNotify>().map(|m| (m.is_valid(), m.sanitized()));
            }

            // Directly fuzz CBOR deserialization across message body types.
            macro_rules! try_decode {
                ($($ty:ty),+ $(,)?) => {{
                    $(
                        if let Ok(v) = ciborium::from_reader::<$ty, _>(buf.as_slice()) {
                            let _ = format!("{v:?}");
                        }
                    )+
                }};
            }

            match i % 6 {
                0 => try_decode!(Hello, HelloUpdate, DeviceInfo, ScreenShape, Ping, Battery, Ring, ErrorBody),
                1 => try_decode!(StreamHeader, PairRequest, PairAccept, PairCommit, PairNonce, PairReveal),
                2 => try_decode!(
                    Notification,
                    NotificationLive,
                    NotifySnapshot,
                    NotifyKey,
                    NotifyAction,
                    ClipSet
                ),
                3 => try_decode!(
                    MediaPlayer,
                    MediaState,
                    MediaCommand,
                    PcPower,
                    PcWakeInfo,
                    DeviceReach,
                    LinkReport,
                    LinkBye
                ),
                4 => try_decode!(
                    MirrorStart,
                    MirrorPower,
                    MirrorSession,
                    MirrorResize,
                    PhoneApp,
                    PhoneApps,
                    MirrorInput
                ),
                _ => try_decode!(
                    MirrorConfig,
                    MirrorAudioConfig,
                    WebcamStart,
                    WebcamConfig,
                    CallState,
                    CallAction,
                    CallLog,
                    CallDial,
                    CallSims,
                    SmsThreads,
                    SmsMessages,
                    SmsSend,
                    ContactsListGet,
                    ContactsList,
                    PhotoNew,
                    PhotoAlbumsList,
                    PhotoListGet,
                    PhotoItems,
                    PhotoThumbsGet,
                    PhotoThumbsList,
                    PhotoGet,
                    LinkOpen,
                    TaskNotify,
                    CameraCaptureRequest,
                    CameraCaptureOk,
                    CameraCaptureCancel,
                    CameraCaptureResultMeta,
                ),
            }
        }
    }

    #[test]
    fn fuzz_screen_shape_decode_and_sanitize_10k() {
        fn next_u64(seed: &mut u64) -> u64 {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            *seed
        }
        fn next_f32(seed: &mut u64) -> f32 {
            let r = next_u64(seed);
            match r % 10 {
                0 => f32::from_bits(r as u32), // includes NaN, Inf, subnormals
                1 => 0.0,
                2 => -0.0,
                3 => 1.0,
                4 => -1.0,
                5 => ((r >> 8) as f32) / ((u64::MAX >> 8) as f32), // 0.0..=1.0
                6 => (((r >> 8) as f32) / ((u64::MAX >> 8) as f32)) * 6.0 - 0.5, // -0.5..=5.5
                _ => f32::from_bits((r >> 32) as u32),
            }
        }

        let mut seed = 0xD1B5_4A32_D192_ED03u64;
        for i in 0..10_000usize {
            let v = if i % 5 == 0 { (next_u64(&mut seed) % 4) as u32 } else { screen_limits::VERSION };
            let aspect = next_f32(&mut seed);
            let corners = (next_u64(&mut seed) & 1 == 0).then(|| ScreenCorners {
                tl: next_f32(&mut seed),
                tr: next_f32(&mut seed),
                br: next_f32(&mut seed),
                bl: next_f32(&mut seed),
            });
            let cutout_count = (next_u64(&mut seed) % 8) as usize;
            let mut cutouts = Vec::with_capacity(cutout_count);
            for _ in 0..cutout_count {
                cutouts.push(ScreenRect {
                    x: next_f32(&mut seed),
                    y: next_f32(&mut seed),
                    w: next_f32(&mut seed),
                    h: next_f32(&mut seed),
                });
            }
            let cutout_path = match i % 4 {
                0 => None,
                1 => Some("M 0.45 0.01 L 0.55 0.01 Z".to_owned()),
                2 => Some(format!("M {} {} L <script>", next_f32(&mut seed), next_f32(&mut seed))),
                _ => {
                    let len = (next_u64(&mut seed) as usize) % 600;
                    let s: String = (0..len)
                        .map(|_| {
                            let b = (next_u64(&mut seed) & 0x7F) as u8;
                            b as char
                        })
                        .collect();
                    Some(s)
                }
            };

            let shape = ScreenShape { v, aspect, corners, cutouts, cutout_path };
            if let Some(clean) = shape.sanitized() {
                assert_eq!(clean.v, screen_limits::VERSION);
                assert!(clean.aspect.is_finite());
                assert!((screen_limits::MIN_ASPECT..=screen_limits::MAX_ASPECT).contains(&clean.aspect));
                if let Some(c) = clean.corners {
                    for r in [c.tl, c.tr, c.br, c.bl] {
                        assert!(r.is_finite() && (0.0..=screen_limits::MAX_CORNER_RADIUS).contains(&r));
                    }
                }
                assert!(clean.cutouts.len() <= screen_limits::MAX_CUTOUTS);
                for rect in &clean.cutouts {
                    assert!(rect.x.is_finite() && (0.0..=1.0).contains(&rect.x));
                    assert!(rect.y.is_finite() && (0.0..=1.0).contains(&rect.y));
                    assert!(rect.w.is_finite() && rect.w > 0.0 && rect.x + rect.w <= 1.0002);
                    assert!(rect.h.is_finite() && rect.h > 0.0 && rect.y + rect.h <= 1.0002);
                }
                if let Some(ref path) = clean.cutout_path {
                    assert!(!path.is_empty() && path.len() <= screen_limits::MAX_CUTOUT_PATH_BYTES);
                }
                // Idempotence and CBOR round-trip of sanitized ScreenShape.
                let again = clean.clone().sanitized().expect("sanitized shape stays valid");
                assert_eq!(clean, again);
                let mut cbor = Vec::new();
                ciborium::into_writer(&clean, &mut cbor).unwrap();
                let from_cbor: ScreenShape = ciborium::from_reader(cbor.as_slice()).unwrap();
                assert_eq!(from_cbor.sanitized().unwrap(), clean);
            }
        }
    }

    #[test]
    fn wake_relay_cbor_roundtrip() {
        let req =
            WakeRelay { mac: [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff], broadcast: Some("192.168.1.255".into()) };
        let env = crate::Envelope::new(types::PC_WAKE_RELAY, &req).unwrap();
        let decoded: WakeRelay = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(decoded, req);
    }

    #[test]
    fn edits_validate_and_round_trip() {
        let relative = RemoteInput::Edit {
            focus: 3,
            seq: 9,
            range: None,
            moves: -2,
            backspaces: 1,
            text: "é\nb".into(),
        };
        assert!(relative.is_valid() && relative.is_lane_allowed() && !relative.is_datagram_allowed());
        assert!(!format!("{relative:?}").contains('é'));
        let env = Envelope::new(types::INPUT_EVENT, &relative).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<RemoteInput>().unwrap(), relative);

        let mirrored = RemoteInput::Edit {
            focus: 3,
            seq: 10,
            range: Some((4, 7)),
            moves: 0,
            backspaces: 0,
            text: String::new(),
        };
        assert!(mirrored.is_valid());
        let env = Envelope::new(types::INPUT_EVENT, &mirrored).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<RemoteInput>().unwrap(), mirrored);

        let edit = |range, moves, backspaces, text: &str| RemoteInput::Edit {
            focus: 0,
            seq: 1,
            range,
            moves,
            backspaces,
            text: text.into(),
        };
        assert!(!edit(None, 0, 0, "").is_valid(), "an edit changes something");
        assert!(!edit(Some((5, 4)), 0, 0, "x").is_valid());
        assert!(!edit(Some((0, 2)), 1, 0, "x").is_valid(), "a range doesn't move too");
        assert!(!edit(None, 600, 0, "").is_valid());
        assert!(!edit(None, 0, 513, "").is_valid());
        assert!(!edit(None, 0, 0, "bell\u{7}").is_valid());
        assert!(!edit(None, 0, 0, &"x".repeat(input::MAX_EDIT_TEXT_BYTES + 1)).is_valid());
        assert!(edit(None, 0, 0, "tab\tand\nline").is_valid());

        let caret = RemoteInput::Caret { focus: 3, seq: 11, caret: 5, anchor: 2 };
        let env = Envelope::new(types::INPUT_EVENT, &caret).unwrap();
        assert_eq!(env.body::<RemoteInput>().unwrap(), caret);
    }

    #[test]
    fn text_state_round_trips_and_keeps_its_text_out_of_logs() {
        let state = RemoteTextState {
            focus: 2,
            field: 0x1234_5678_9abc,
            epoch: 1,
            rev: 5,
            applied: 9,
            kind: TextFieldKind::Mirror,
            app: Some("Firefox".into()),
            label: Some("Secret plans".into()),
            window: false,
            multiline: true,
            start: 10,
            before: "hello wor".into(),
            after: "ld".into(),
            anchor: Some(12),
            more_before: true,
            more_after: false,
            icon: Some("0123456789abcdef".into()),
        };
        assert!(state.is_valid());
        assert_eq!(state.caret(), 19);
        assert!(!format!("{state:?}").contains("hello"));
        assert!(!format!("{state:?}").contains("Secret"));
        assert!(
            !RemoteTextState { window: true, ..state.clone() }.is_valid(),
            "a window has no text to mirror"
        );
        let env = Envelope::new(types::INPUT_TEXT_STATE, &state).unwrap();
        let back: RemoteTextState = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back, state);

        let opaque = RemoteTextState { kind: TextFieldKind::Opaque, ..state.clone() };
        assert!(!opaque.is_valid(), "only a mirrored field carries text");
        let opaque = RemoteTextState { before: String::new(), after: String::new(), anchor: None, ..opaque };
        assert!(opaque.is_valid());
        for icon in ["0123456789ABCDEF", "0123456789abcde", "../../etc/passwd"] {
            assert!(!RemoteTextState { icon: Some(icon.into()), ..state.clone() }.is_valid(), "{icon}");
        }
        let long = RemoteTextState { before: "x".repeat(input::MAX_STATE_BEFORE + 1), ..state };
        assert!(!long.is_valid());

        // No icon, as from an older PC: the key isn't sent at all.
        let plain = RemoteTextState { icon: None, ..opaque.clone() };
        let env = Envelope::new(types::INPUT_TEXT_STATE, &plain).unwrap();
        let map = env.body::<ciborium::Value>().unwrap();
        assert!(!map.as_map().unwrap().iter().any(|(k, _)| k.as_text() == Some("icon")));
        assert_eq!(env.body::<RemoteTextState>().unwrap(), plain);

        let ask = RemoteAppIcon { key: "0123456789abcdef".into() };
        let env = Envelope::new(types::INPUT_APP_ICON, &ask).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<RemoteAppIcon>().unwrap(), ask);
        let icon = RemoteAppIconData { png: b"\x89PNG\r\n\x1a\nrest".to_vec() };
        assert!(icon.is_valid());
        assert!(!format!("{icon:?}").contains("PNG"));
        assert!(!RemoteAppIconData { png: b"GIF89a".to_vec() }.is_valid());
        assert!(!RemoteAppIconData { png: vec![0x89; input::MAX_ICON_BYTES + 1] }.is_valid());

        let watch = RemoteTextWatch { on: true };
        let env = Envelope::new(types::INPUT_TEXT_WATCH, &watch).unwrap();
        assert_eq!(env.body::<RemoteTextWatch>().unwrap(), watch);
    }

    #[test]
    fn text_focus_says_whether_the_pc_takes_text() {
        for editable in [true, false] {
            let focus = RemoteTextFocus { editable };
            let env = crate::Envelope::new(types::INPUT_TEXT_FOCUS, &focus).unwrap();
            let decoded: RemoteTextFocus =
                crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
            assert_eq!(decoded, focus);
        }
    }

    #[test]
    fn mirror_notices_carry_a_short_code() {
        let notice = MirrorNotice { session: 3, code: mirror::NOTICE_INPUT_BLOCKED.into() };
        assert!(notice.is_valid());
        let env = crate::Envelope::new(types::MIRROR_NOTICE, &notice).unwrap();
        let decoded: MirrorNotice = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(decoded, notice);
        for code in ["", "Input_Blocked", "input blocked", &"a".repeat(33), "über"] {
            assert!(!MirrorNotice { session: 0, code: code.into() }.is_valid(), "{code}");
        }
        // The PC's to the phone.
        for code in [mirror::NOTICE_PROMPT, mirror::NOTICE_NO_WINDOW] {
            assert!(MirrorNotice { session: mirror::SCREEN, code: code.into() }.is_valid(), "{code}");
        }
    }

    #[test]
    fn the_mirror_clock_answers_with_the_pcs_microseconds() {
        let env =
            crate::Envelope::new(types::MIRROR_CLOCK, &MirrorClock { now_us: 86_400_000_123_456 }).unwrap();
        let decoded: MirrorClock = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(decoded.now_us, 86_400_000_123_456);
        assert!(crate::Envelope::from_cbor(&crate::Envelope::empty(types::MIRROR_CLOCK).to_cbor()).is_ok());
    }

    #[test]
    fn pc_capture_results_name_a_transfer_and_a_plain_file() {
        let file = PcCaptureResult {
            transfer: "abcdefghijklmnop0123".into(),
            name: "G7 Link screenshot 2026-11-12 14.03.22.png".into(),
        };
        assert!(file.is_valid());
        let env = crate::Envelope::new(types::OK, &file).unwrap();
        let decoded: PcCaptureResult = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(decoded, file);
        assert!(!PcCaptureResult { transfer: "short".into(), ..file.clone() }.is_valid());
        assert!(!PcCaptureResult { transfer: "abcdefghijklmnop/123".into(), ..file.clone() }.is_valid());
        for name in ["", "..", "a/b.png", "a\nb.png"] {
            assert!(!PcCaptureResult { name: name.into(), ..file.clone() }.is_valid(), "{name}");
        }

        // A recording that ended without a file says so by leaving it out.
        let empty = PcCaptureRecordEnded::default();
        let ended = crate::Envelope::new(types::PC_CAPTURE_RECORD_ENDED, &empty).unwrap();
        assert_eq!(ended.body::<PcCaptureRecordEnded>().unwrap().file, None);
        let with_file = PcCaptureRecordEnded { file: Some(file.clone()) };
        let env = crate::Envelope::new(types::PC_CAPTURE_RECORD_ENDED, &with_file).unwrap();
        assert_eq!(env.body::<PcCaptureRecordEnded>().unwrap(), with_file);
    }

    /// A text state with every field at its longest, and `before`/`after`
    /// of `before` and `after` bytes made of `unit`.
    fn longest_state(unit: &str, before: usize, after: usize) -> RemoteTextState {
        RemoteTextState {
            focus: u32::MAX,
            field: u64::MAX,
            epoch: u32::MAX,
            rev: u32::MAX,
            applied: u32::MAX,
            kind: TextFieldKind::Mirror,
            app: Some("a".repeat(input::MAX_STATE_APP)),
            label: Some("l".repeat(input::MAX_STATE_LABEL)),
            window: false,
            multiline: true,
            start: u32::MAX,
            before: unit.repeat(before / unit.len()),
            after: unit.repeat(after / unit.len()),
            anchor: Some(u32::MAX),
            more_before: true,
            more_after: true,
            icon: Some("0123456789abcdef".into()),
        }
    }

    #[test]
    fn a_trimmed_text_state_fits_a_bluetooth_message() {
        // bluetooth.md §4.4: 345 bytes besides the text, so 2048 + 512 is 2905.
        const { assert!(2905 <= crate::ble::MAX_PLAIN) };
        for unit in ["x", "\u{1F600}"] {
            let state = longest_state(unit, input::MAX_BLE_STATE_BEFORE, input::MAX_BLE_STATE_AFTER);
            assert!(state.is_valid());
            let len = Envelope::new(types::INPUT_TEXT_STATE, &state).unwrap().to_cbor().len();
            assert!(len <= 2905, "{len} bytes");
            let small =
                longest_state(unit, input::MAX_BLE_STATE_SMALL_BEFORE, input::MAX_BLE_STATE_SMALL_AFTER);
            let len = Envelope::new(types::INPUT_TEXT_STATE, &small).unwrap().to_cbor().len();
            assert!(len <= 985, "{len} bytes");
        }
        // The full window doesn't fit: it has to be trimmed.
        let full = longest_state("x", input::MAX_STATE_BEFORE, input::MAX_STATE_AFTER);
        assert!(
            Envelope::new(types::INPUT_TEXT_STATE, &full).unwrap().to_cbor().len() > crate::ble::MAX_PLAIN
        );
        let trimmed = full.trimmed(input::MAX_BLE_STATE_BEFORE, input::MAX_BLE_STATE_AFTER);
        let len = Envelope::new(types::INPUT_TEXT_STATE, &trimmed).unwrap().to_cbor().len();
        assert!(len <= 2905, "{len} bytes");
    }

    #[test]
    fn trimming_cuts_on_characters_and_keeps_the_caret() {
        let state = RemoteTextState {
            focus: 1,
            field: 0,
            epoch: 0,
            rev: 1,
            applied: 0,
            kind: TextFieldKind::Mirror,
            app: None,
            label: None,
            window: false,
            multiline: false,
            start: 10,
            // 1 + 2 + 3 + 4 bytes, then the caret, then 4 + 3 + 2 + 1.
            before: "aé漢😀".into(),
            after: "😀漢éa".into(),
            anchor: Some(12),
            more_before: false,
            more_after: false,
            icon: None,
        };
        assert_eq!(state.trimmed(100, 100), state, "nothing to cut");

        let cut = state.trimmed(5, 5);
        assert_eq!(cut.before, "😀", "the last whole characters within 5 bytes");
        assert_eq!(cut.start, 13);
        assert_eq!(cut.after, "😀");
        assert!(cut.more_before && cut.more_after);
        assert_eq!(cut.caret(), state.caret());
        assert_eq!(cut.anchor, state.anchor);
        assert!(cut.is_valid());

        let cut = state.trimmed(7, 0);
        assert_eq!((cut.before.as_str(), cut.start), ("漢😀", 12));
        assert_eq!(cut.after, "");
        assert!(cut.more_after);
        assert_eq!(cut.caret(), state.caret());
        assert_eq!(cut_text_front("", 0), ("", 0));
        assert_eq!(cut_text("é", 1), "");
    }

    #[test]
    fn ble_use_says_where_a_hold_stands_and_reads_newer_states_as_off() {
        let ask = BleUse { on: true, ask: true, wait: true };
        let env = Envelope::new(types::BLE_USE, &ask).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<BleUse>().unwrap(), ask);
        // `ask` and `wait` are left out when false, and missing reads as false.
        let plain = BleUse { on: true, ask: false, wait: false };
        let renew = Envelope::new(types::BLE_USE, &plain).unwrap();
        let map = renew.body::<ciborium::Value>().unwrap();
        assert_eq!(map.as_map().unwrap().len(), 1, "only `on`");
        assert_eq!(renew.body::<BleUse>().unwrap(), plain);

        for (state, text) in [
            (BleUseState::Linked, "linked"),
            (BleUseState::Open, "open"),
            (BleUseState::Asking, "asking"),
            (BleUseState::Off, "off"),
            (BleUseState::Unavailable, "unavailable"),
            (BleUseState::Busy, "busy"),
        ] {
            let reply = BleUseReply { lease: Some(45), ..BleUseReply::new(state) };
            let env = Envelope::new(types::BLE_USE, &reply).unwrap();
            let body = env.body::<ciborium::Value>().unwrap();
            let sent = body.as_map().unwrap().iter().find(|(k, _)| k.as_text() == Some("state")).unwrap();
            assert_eq!(sent.1.as_text(), Some(text));
            assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<BleUseReply>().unwrap(), reply);
        }
        let newer = ciborium::Value::Map(vec![(
            ciborium::Value::Text("state".into()),
            ciborium::Value::Text("roaming".into()),
        )]);
        let reply: BleUseReply = newer.deserialized().unwrap();
        assert_eq!(reply, BleUseReply::new(BleUseState::Off));
    }

    #[test]
    fn ble_use_says_whether_the_window_is_open_and_older_devices_agree() {
        let keys = |env: &Envelope| -> Vec<String> {
            let body = env.body::<ciborium::Value>().unwrap();
            body.as_map().unwrap().iter().filter_map(|(k, _)| k.as_text().map(str::to_owned)).collect()
        };
        let round_trip = |reply: &BleUseReply| {
            let env = Envelope::new(types::BLE_USE, reply).unwrap();
            Envelope::from_cbor(&env.to_cbor()).unwrap().body::<BleUseReply>().unwrap()
        };
        let open = BleUseReply { lease: Some(45), window: Some(30), ..BleUseReply::new(BleUseState::Open) };
        assert_eq!(round_trip(&open), open);
        assert_eq!(open.window_open(), Some(true));
        let spent = BleUseReply {
            lease: Some(45),
            window: Some(0),
            retry: Some(140),
            ..BleUseReply::new(BleUseState::Open)
        };
        assert_eq!(round_trip(&spent), spent);
        assert_eq!(spent.window_open(), Some(false));

        // Without the new fields nothing new is sent: what a 0.1.13 PC sent, and reads.
        let old = BleUseReply { lease: Some(45), ..BleUseReply::new(BleUseState::Open) };
        let env = Envelope::new(types::BLE_USE, &old).unwrap();
        assert_eq!(keys(&env), ["state", "lease"]);
        assert_eq!(round_trip(&old), old);
        assert_eq!(old.window_open(), None, "an older PC doesn't say");
        let from_old_pc = ciborium::Value::Map(vec![
            (ciborium::Value::Text("state".into()), ciborium::Value::Text("open".into())),
            (ciborium::Value::Text("lease".into()), ciborium::Value::Integer(45.into())),
        ]);
        assert_eq!(from_old_pc.deserialized::<BleUseReply>().unwrap(), old);

        // A 0.1.13 phone reads the new reply as the old one: it skips what it doesn't know.
        #[derive(Debug, PartialEq, Deserialize)]
        struct OldReply {
            state: BleUseState,
            #[serde(default)]
            lease: Option<u32>,
        }
        let env = Envelope::new(types::BLE_USE, &spent).unwrap();
        assert_eq!(keys(&env), ["state", "lease", "window", "retry"]);
        let seen: OldReply = env.body().unwrap();
        assert_eq!(seen, OldReply { state: BleUseState::Open, lease: Some(45) });
    }
    fn agent_thread(id: &str) -> super::AgentThread {
        super::AgentThread {
            id: id.into(),
            agent: "claude".into(),
            folder: "g7linux".into(),
            title: "List the files here.".into(),
            state: super::agent::state::WORKING.into(),
            mode: super::agent::mode::ASK.into(),
            from_phone: true,
            updated: 1_795_000_000_000,
            asks: 1,
            summary: None,
            error: None,
            error_code: None,
            step: Some("Run command".into()),
            since: Some(1_794_999_990_000),
            plan: Some(vec![super::AgentPlanStep {
                text: "Read the tests".into(),
                status: "completed".into(),
            }]),
            ..Default::default()
        }
    }

    fn agent_item(seq: u64, text: &str) -> super::AgentItem {
        super::AgentItem {
            seq,
            id: format!("msg_01Ab:{seq}"),
            kind: super::agent::item::ASSISTANT.into(),
            when: 1_795_000_000_000 + seq,
            text: Some(text.into()),
            truncated: false,
            tool: None,
            ..Default::default()
        }
    }

    fn agent_ask() -> super::AgentAsk {
        super::AgentAsk {
            token: "0123456789abcdef0123456789abcdef".into(),
            thread: "a".repeat(32),
            thread_title: "Fix the build".into(),
            agent: "codex".into(),
            kind: super::agent::ask::COMMAND.into(),
            title: "Run command".into(),
            command: Some("cargo test".into()),
            diff: None,
            path: None,
            reason: Some("To check the fix.".into()),
            truncated: false,
            expires: 1_795_007_200_000,
            item: None,
            deny_stops: false,
        }
    }

    fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
        t: &str,
        body: &T,
    ) {
        let env = crate::Envelope::new(t, body).unwrap();
        let back = crate::Envelope::from_cbor(&env.to_cbor()).unwrap();
        assert_eq!(&back.body::<T>().unwrap(), body);
    }

    #[test]
    fn agent_bodies_round_trip() {
        use super::{
            AgentAnswer, AgentAsked, AgentCancel, AgentCatalog, AgentCatalogAgent, AgentCatalogFolder,
            AgentEvent, AgentItems, AgentRead, AgentSend, AgentStart, AgentThreads, AgentTool, AgentWatch,
            agent, types,
        };
        let catalog = AgentCatalog {
            agents: vec![AgentCatalogAgent {
                id: "claude".into(),
                name: "Claude".into(),
                installed: true,
                signed_in: true,
                login_hint: "claude auth login".into(),
                auth: Some("api_key".into()),
                ..Default::default()
            }],
            folders: vec![AgentCatalogFolder {
                id: "f0123456789ab".into(),
                label: "g7linux".into(),
                checkpoints: true,
                follow_remote: false,
                ..Default::default()
            }],
            push: false,
            add_folders: false,
        };
        assert!(catalog.is_valid());
        round_trip(types::AGENT_CATALOG, &catalog);
        // A catalog from before 0.1.31, with its own list of modes: read, the list skipped.
        let old = ciborium::Value::Map(vec![
            (ciborium::Value::Text("agents".into()), ciborium::Value::Array(vec![])),
            (
                ciborium::Value::Text("modes".into()),
                ciborium::Value::Array(vec![ciborium::Value::Text("supervised".into())]),
            ),
        ]);
        assert_eq!(old.deserialized::<AgentCatalog>().unwrap(), AgentCatalog::default());
        let thread = agent_thread(&"b".repeat(32));
        assert!(thread.is_valid());
        round_trip(types::AGENT_THREAD, &thread);
        round_trip(types::AGENT_THREADS, &AgentThreads { threads: vec![thread.clone()] });
        let mut tool = agent_item(2, "");
        tool.kind = agent::item::TOOL.into();
        tool.text = None;
        tool.tool = Some(AgentTool {
            name: "Bash".into(),
            title: "Run command".into(),
            detail: Some("ls -A".into()),
            status: agent::tool::OK.into(),
            output: Some("Cargo.toml\nsrc".into()),
            ..AgentTool::default()
        });
        let items = AgentItems {
            thread: thread.clone(),
            items: vec![agent_item(1, "Hi"), tool],
            more_before: false,
            asks: vec![agent_ask()],
            ..Default::default()
        };
        assert!(items.is_valid());
        round_trip(types::OK, &items);
        for event in [
            AgentEvent::state(thread.clone()),
            AgentEvent::delta(thread.id.clone(), 3, "msg_01Ab:0".into(), 12, "more".into()),
            AgentEvent::item(thread.id.clone(), agent_item(3, "Done.")),
            AgentEvent::done(thread.clone(), agent::outcome::DONE, "Done.".into()),
            AgentEvent::removed(thread.id.clone()),
        ] {
            assert!(event.is_valid(), "{event:?}");
            round_trip(types::AGENT_EVENT, &event);
        }
        let start = AgentStart {
            agent: "claude".into(),
            folder: "f0123456789ab".into(),
            prompt: "List the files here.".into(),
            mode: agent::mode::ASK.into(),
            ..Default::default()
        };
        assert!(start.is_valid());
        round_trip(types::AGENT_START, &start);
        round_trip(
            types::AGENT_SEND,
            &AgentSend { thread: thread.id.clone(), text: "Go on".into(), ..Default::default() },
        );
        round_trip(types::AGENT_CANCEL, &AgentCancel { thread: thread.id.clone() });
        round_trip(
            types::AGENT_READ,
            &AgentRead { thread: thread.id.clone(), before: Some(4), limit: Some(20) },
        );
        round_trip(types::AGENT_WATCH, &AgentWatch { thread: None });
        round_trip(
            types::AGENT_ANSWER,
            &AgentAnswer {
                token: "c".repeat(32),
                decision: agent::decision::ALLOW.into(),
                scope: None,
                message: None,
            },
        );
        round_trip(types::AGENT_ASK, &agent_ask());
        round_trip(
            types::AGENT_ASKED,
            &AgentAsked {
                token: "c".repeat(32),
                thread: thread.id,
                outcome: agent::asked::ALLOWED.into(),
                by_name: Some("guchu".into()),
                message: None,
            },
        );
    }

    #[test]
    fn agent_ids_are_short_lowercase_hex_or_words() {
        use super::is_valid_agent_id;
        assert!(is_valid_agent_id("claude"));
        assert!(is_valid_agent_id("f0123456789ab"));
        assert!(is_valid_agent_id(&"a".repeat(40)));
        for bad in ["", "Claude", "f01/23", "../etc", "a b", "a.b", "a-b", &"a".repeat(41)] {
            assert!(!is_valid_agent_id(bad), "{bad}");
        }
    }

    #[test]
    fn agent_requests_over_their_limits_are_invalid() {
        use super::{AgentAnswer, AgentRead, AgentSend, AgentStart, AgentWatch, agent};
        let start = |prompt: String, folder: &str, mode: &str| AgentStart {
            agent: "claude".into(),
            folder: folder.into(),
            prompt,
            mode: mode.into(),
            ..Default::default()
        };
        assert!(start("x".repeat(agent::MAX_PROMPT_BYTES), "f0123456789ab", "supervised").is_valid());
        assert!(!start("x".repeat(agent::MAX_PROMPT_BYTES + 1), "f0123456789ab", "supervised").is_valid());
        assert!(!start(String::new(), "f0123456789ab", "supervised").is_valid());
        assert!(!start("hi".into(), "/home/me", "supervised").is_valid());
        // A mode the PC doesn't offer is its call (DENIED), not a shape error.
        assert!(start("hi".into(), "f0123456789ab", "auto_edit").is_valid());
        assert!(!start("hi".into(), "f0123456789ab", "--dangerously").is_valid());
        assert!(!AgentSend { thread: "a".into(), text: "x".repeat(8193), ..Default::default() }.is_valid());
        assert!(!AgentRead { thread: "a".into(), before: None, limit: Some(0) }.is_valid());
        assert_eq!(AgentRead { thread: "a".into(), before: None, limit: Some(500) }.limit(), 50);
        assert_eq!(AgentRead { thread: "a".into(), before: None, limit: None }.limit(), 50);
        assert!(!AgentWatch { thread: Some("A".into()) }.is_valid());
        let answer = |decision: &str| AgentAnswer {
            token: "a".repeat(32),
            decision: decision.into(),
            scope: None,
            message: None,
        };
        assert!(answer("allow").is_valid() && answer("deny").is_valid());
        assert!(!answer("allow_thread").is_valid());
    }

    #[test]
    fn agent_text_is_cleaned_cut_and_flagged() {
        use super::{AgentEvent, AgentItems, agent};
        let mut item = agent_item(1, "");
        item.text = Some(format!("a\u{202E}b\u{1b}[31m\nc\td{}", "é".repeat(agent::MAX_ITEM_TEXT_BYTES)));
        let item = item.sanitized().unwrap();
        let text = item.text.as_deref().unwrap();
        assert!(text.starts_with("ab[31m\nc\td"), "{text:?}");
        assert!(text.len() <= agent::MAX_ITEM_TEXT_BYTES && item.truncated);

        let mut ask = agent_ask();
        ask.command = Some("x".repeat(agent::MAX_COMMAND_BYTES + 5));
        ask.thread_title = "line one\nline two".into();
        let ask = ask.sanitized().unwrap();
        assert!(ask.truncated && ask.command.as_ref().unwrap().len() == agent::MAX_COMMAND_BYTES);
        assert_eq!(ask.thread_title, "line oneline two");
        assert!(ask.is_valid());

        let mut bad = agent_ask();
        bad.kind = "sudo".into();
        assert!(bad.sanitized().is_none());

        // A page keeps the newest items, however large, and says there are
        // more: a page past a frame goes in parts.
        let big = "z".repeat(10_000);
        let items: Vec<_> = (1..=60).map(|seq| agent_item(seq, &big)).collect();
        let page =
            AgentItems { thread: agent_thread("abc"), items, ..Default::default() }.sanitized().unwrap();
        assert!(page.is_valid() && page.more_before);
        assert_eq!(page.items.last().unwrap().seq, 60);
        assert_eq!(page.items.len(), agent::MAX_ITEMS);

        // A delta is never cut: its offsets would no longer add up.
        let long = AgentEvent::delta("abc".into(), 1, "m".into(), 0, "y".repeat(agent::MAX_DELTA_BYTES + 1));
        assert!(!long.is_valid() && long.sanitized().is_none());
        let mut other = agent_thread("abd");
        other.state = "paused".into();
        assert!(AgentEvent::state(other).sanitized().is_none());
        let mut wrong = AgentEvent::state(agent_thread("abc"));
        wrong.thread = "abd".into();
        assert!(!wrong.is_valid());
    }

    #[test]
    fn agent_debug_never_shows_text_or_tokens() {
        use super::{AgentAnswer, AgentEvent, AgentSend, AgentStart};
        let ask = agent_ask();
        let shown = format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            ask,
            agent_item(1, "secret words"),
            agent_thread("abc"),
            AgentEvent::delta("abc".into(), 1, "m".into(), 0, "secret words".into()),
            AgentStart {
                agent: "claude".into(),
                folder: "f1".into(),
                prompt: "secret words".into(),
                mode: "supervised".into(),
                ..Default::default()
            },
            AgentSend { thread: "abc".into(), text: "secret words".into(), ..Default::default() },
        );
        assert!(
            !shown.contains("secret") && !shown.contains("cargo test") && !shown.contains(&ask.token),
            "{shown}"
        );
        assert!(!shown.contains("List the files"), "{shown}");
        let answer =
            AgentAnswer { token: ask.token.clone(), decision: "allow".into(), scope: None, message: None };
        assert!(!format!("{answer:?}").contains(&ask.token));
    }

    /// An item with every field added with `agent.items2`.
    fn agent_item2(seq: u64) -> super::AgentItem {
        use super::{AgentTool, agent};
        super::AgentItem {
            kind: agent::item::TOOL.into(),
            text: None,
            tool: Some(AgentTool {
                name: "Edit".into(),
                title: "Edit file".into(),
                detail: Some("-a\n+b".into()),
                status: agent::tool::OK.into(),
                output: None,
                class: Some(agent::tool_class::EDIT.into()),
                path: Some("src/main.rs".into()),
                by_rule: true,
                review: None,
            }),
            turn: Some(2),
            end: Some(1_795_000_000_900),
            group: Some("toolu_01Parent".into()),
            ..agent_item(seq, "")
        }
    }

    /// Re-reads `body` as another type, as a receiver built from other code would.
    fn read_as<A: serde::Serialize, B: serde::de::DeserializeOwned>(body: &A) -> B {
        let env = crate::Envelope::new(super::types::AGENT_EVENT, body).unwrap();
        crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body::<B>().unwrap()
    }

    #[test]
    fn agent_items2_fields_round_trip_and_keep_their_limits() {
        use super::{AgentAsk, AgentEvent, AgentItems, agent, types};
        let tool = agent_item2(2);
        let mut answer = agent_item(3, "Done.");
        answer.turn = Some(2);
        answer.phase = Some(agent::phase::FINAL.into());
        answer.end = Some(1_795_000_001_000);
        let mut denial = agent_item(4, "Use the test runner instead.");
        denial.kind = agent::item::USER.into();
        denial.deny_of = Some("toolu_01Edit".into());
        let mut thinking = agent_item(5, "**Reading the tests**");
        thinking.kind = agent::item::REASONING.into();
        let ask = AgentAsk { item: Some("toolu_01Edit".into()), ..agent_ask() };
        let page = AgentItems {
            thread: agent_thread(&"b".repeat(32)),
            items: vec![tool.clone(), answer.clone(), denial.clone(), thinking.clone()],
            more_before: false,
            asks: vec![ask.clone()],
            ..Default::default()
        };
        assert!(page.is_valid());
        assert_eq!(page.clone().sanitized().unwrap(), page, "nothing to clean");
        round_trip(types::OK, &page);
        let event = AgentEvent::item("b".repeat(32), tool.clone());
        assert!(event.is_valid());
        round_trip(types::AGENT_EVENT, &event);

        // A later word is absent here, not a reason to drop the item.
        let mut later = answer.clone();
        later.phase = Some("closing_remarks".into());
        let mut later_tool = tool.clone();
        later_tool.tool.as_mut().unwrap().class = Some("notebook".into());
        assert!(later.is_valid() && later_tool.is_valid());
        assert_eq!(later.sanitized().unwrap().phase, None);
        assert_eq!(later_tool.sanitized().unwrap().tool.unwrap().class, None);
        let mut long_word = answer.clone();
        long_word.phase = Some("x".repeat(agent::MAX_WORD_BYTES + 1));
        assert!(!long_word.is_valid());

        // Fields that don't belong to the kind go; turn 0 is no turn.
        let mut odd = tool.clone();
        odd.phase = Some(agent::phase::FINAL.into());
        odd.deny_of = Some("toolu_01Edit".into());
        odd.turn = Some(0);
        let odd = odd.sanitized().unwrap();
        assert_eq!((odd.phase, odd.deny_of, odd.turn), (None, None, None));

        // An id that names another item is whole or absent: never cut.
        let mut long_ref = denial.clone();
        long_ref.deny_of = Some("d".repeat(agent::MAX_ITEM_ID_BYTES + 1));
        long_ref.group = Some("g\u{202E}1".into());
        assert!(!long_ref.is_valid());
        let long_ref = long_ref.sanitized().unwrap();
        assert_eq!(long_ref.deny_of, None);
        assert_eq!(long_ref.group.as_deref(), Some("g1"));
        let mut bad_ask = ask.clone();
        bad_ask.item = Some("x".repeat(97));
        assert!(!bad_ask.is_valid());
        assert_eq!(bad_ask.sanitized().unwrap().item, None);
    }

    #[test]
    fn a_tool_path_never_leaves_the_folder() {
        use super::agent;
        let path_of = |path: &str| {
            let mut item = agent_item2(2);
            item.tool.as_mut().unwrap().path = Some(path.into());
            let item = item.sanitized().unwrap();
            (item.tool.unwrap().path, item.truncated)
        };
        assert_eq!(path_of("src/main.rs"), (Some("src/main.rs".into()), false));
        assert_eq!(path_of("/home/me/.ssh/config"), (Some("config".into()), false));
        assert_eq!(path_of("~/notes/plan.md"), (Some("plan.md".into()), false));
        assert_eq!(path_of("C:\\Users\\me\\a.txt"), (Some("a.txt".into()), false));
        assert_eq!(path_of("../../etc/passwd"), (Some("passwd".into()), false));
        assert_eq!(path_of("…/me/Code/other/notes.md"), (Some("notes.md".into()), false));
        assert_eq!(path_of("src/\u{202E}gnp.rs\n"), (Some("src/gnp.rs".into()), false));
        assert_eq!(path_of("/"), (None, false));
        let deep = format!("{}/last.rs", "d".repeat(agent::MAX_TOOL_PATH_BYTES));
        let (cut, truncated) = path_of(&deep);
        let cut = cut.unwrap();
        assert!(truncated && cut.len() <= agent::MAX_TOOL_PATH_BYTES, "{}", cut.len());
        assert!(cut.starts_with('…') && cut.ends_with("/last.rs"));
        let mut over = agent_item2(2);
        over.tool.as_mut().unwrap().path = Some(deep);
        assert!(!over.is_valid());
        // A request's path too.
        let ask = super::AgentAsk { path: Some("/home/me/app/src/lib.rs".into()), ..agent_ask() };
        let ask = ask.sanitized().unwrap();
        assert_eq!((ask.path.as_deref(), ask.truncated), (Some("lib.rs"), false));
    }

    #[test]
    fn a_reasoning_item_is_a_tool_step_for_an_older_phone() {
        use super::{AgentItem, AgentItems, agent};
        let mut thinking = agent_item(5, "**Reading the tests** first.");
        thinking.kind = agent::item::REASONING.into();
        thinking.turn = Some(1);
        let open = thinking.clone().for_legacy();
        assert_eq!(open.kind, agent::item::TOOL);
        assert_eq!((open.seq, open.id.as_str(), open.text.as_deref()), (5, thinking.id.as_str(), None));
        let tool = open.tool.as_ref().unwrap();
        assert_eq!((tool.name.as_str(), tool.title.as_str()), ("reasoning", "Thinking"));
        assert_eq!(tool.status, agent::tool::RUNNING);
        let ended = AgentItem { end: Some(1_795_000_000_100), ..thinking.clone() }.for_legacy();
        assert_eq!(ended.tool.unwrap().status, agent::tool::OK);
        let answer = agent_item(6, "Done.");
        assert_eq!(answer.clone().for_legacy(), answer, "other kinds are unchanged");

        // A 0.1.15 phone takes the page, which it wouldn't with the reasoning item in it.
        let page = |items: Vec<AgentItem>| AgentItems {
            thread: agent_thread(&"b".repeat(32)),
            items,
            ..Default::default()
        };
        let old: old::Items = read_as(&page(vec![thinking.clone(), agent_item2(6)]));
        assert!(!old.is_valid(), "a kind it doesn't know fails the whole page");
        let old: old::Items = read_as(&page(vec![thinking.for_legacy(), agent_item2(6)]));
        assert!(old.is_valid());
        assert_eq!(old.items[0].kind, "tool");
        assert_eq!(old.items[1].tool.as_ref().unwrap().status, "ok");
    }

    #[test]
    fn older_peers_read_the_new_fields_as_nothing_and_the_other_way_round() {
        use super::{AgentAnswer, AgentAsk, AgentAsked, AgentItem, agent};
        // A 0.1.15 phone decodes every new field away.
        let item = agent_item2(2);
        let seen: old::Item = read_as(&item);
        assert!(seen.is_valid());
        assert_eq!(seen.tool.unwrap().name, "Edit");
        let seen: old::Ask = read_as(&AgentAsk { item: Some("toolu_01".into()), ..agent_ask() });
        assert_eq!(seen.token, agent_ask().token);
        let asked = AgentAsked {
            token: "c".repeat(32),
            thread: "a".repeat(32),
            outcome: agent::asked::DENIED.into(),
            by_name: Some("Pixel".into()),
            message: Some("Use the test runner.".into()),
        };
        let seen: old::Asked = read_as(&asked);
        assert_eq!(seen.outcome, "denied");
        // A 0.1.15 PC reads a denial with a message as a plain denial.
        let answer = AgentAnswer {
            token: "c".repeat(32),
            decision: agent::decision::DENY.into(),
            scope: None,
            message: Some("Not that one.".into()),
        };
        let seen: old::Answer = read_as(&answer);
        assert_eq!(seen.decision, "deny");

        // What an older PC sends reads here with the new fields absent.
        let from_old: AgentItem = read_as(&old::Item {
            seq: 3,
            id: "msg_01:3".into(),
            kind: "assistant".into(),
            when: 1,
            text: Some("Hi".into()),
            truncated: false,
            tool: None,
        });
        assert!(from_old.is_valid());
        assert_eq!((from_old.turn, from_old.phase, from_old.end), (None, None, None));
        assert_eq!((from_old.group, from_old.deny_of), (None, None));
    }

    #[test]
    fn deny_messages_go_with_a_denial_only_and_within_their_limit() {
        use super::{AgentAnswer, AgentAsked, agent, clean_deny_message, types};
        let deny = |message: Option<String>| AgentAnswer {
            token: "a".repeat(32),
            decision: agent::decision::DENY.into(),
            scope: None,
            message,
        };
        assert!(deny(None).is_valid());
        assert!(deny(Some("Run the tests first.".into())).is_valid());
        assert!(deny(Some("x".repeat(agent::MAX_DENY_MESSAGE_BYTES))).is_valid());
        assert!(!deny(Some("x".repeat(agent::MAX_DENY_MESSAGE_BYTES + 1))).is_valid());
        assert!(!deny(Some(String::new())).is_valid());
        let allow = AgentAnswer { decision: agent::decision::ALLOW.into(), ..deny(Some("why".into())) };
        assert!(!allow.is_valid(), "a message goes with deny only");
        round_trip(types::AGENT_ANSWER, &deny(Some("Line one\nline two".into())));

        assert_eq!(clean_deny_message("a\u{202E}b\u{7}\nc\td").as_deref(), Some("ab\nc\td"));
        assert_eq!(clean_deny_message(" \n\u{2066}\t"), None);
        assert_eq!(clean_deny_message(&"é".repeat(1500)).unwrap().len(), 2000);

        let asked = |outcome: &str, message: &str| AgentAsked {
            token: "c".repeat(32),
            thread: "a".repeat(32),
            outcome: outcome.into(),
            by_name: Some("Pixel".into()),
            message: Some(message.into()),
        };
        let denied = asked(agent::asked::DENIED, "Use\u{202E} the runner.").sanitized().unwrap();
        assert_eq!(denied.message.as_deref(), Some("Use the runner."));
        round_trip(types::AGENT_ASKED, &denied);
        assert_eq!(asked(agent::asked::ALLOWED, "why").sanitized().unwrap().message, None);
        assert_eq!(asked(agent::asked::DENIED, " ").sanitized().unwrap().message, None);
        assert!(!asked(agent::asked::DENIED, &"x".repeat(2001)).is_valid());
        let shown = format!("{:?} {:?}", deny(Some("secret words".into())), denied);
        assert!(!shown.contains("secret") && !shown.contains("runner"), "{shown}");
    }

    #[test]
    fn a_reviewed_step_and_a_deny_that_stops_round_trip_and_keep_their_limits() {
        use super::{AgentAsk, AgentItems, AgentToolReview, agent, types};
        let mut tool = agent_item2(2);
        let review = AgentToolReview {
            status: agent::review::APPROVED.into(),
            risk: Some("low".into()),
            rationale: Some("The user asked for this exact request.".into()),
        };
        tool.tool.as_mut().unwrap().review = Some(review.clone());
        let ask = AgentAsk { deny_stops: true, ..agent_ask() };
        let page = AgentItems {
            thread: agent_thread(&"b".repeat(32)),
            items: vec![tool.clone()],
            asks: vec![ask.clone()],
            ..Default::default()
        };
        assert!(page.is_valid());
        assert_eq!(page.clone().sanitized().unwrap(), page, "nothing to clean");
        round_trip(types::OK, &page);
        round_trip(types::AGENT_ASK, &ask);

        // Absent from an older PC, and never sent when there's nothing to say.
        let plain: AgentAsk = read_as(&agent_ask());
        assert!(!plain.deny_stops);
        let bytes = crate::Envelope::new(types::AGENT_ASK, &agent_ask()).unwrap().to_cbor();
        assert!(!bytes.windows(b"deny_stops".len()).any(|w| w == b"deny_stops"), "not sent when false");
        let bytes = crate::Envelope::new(types::OK, &agent_item2(2)).unwrap().to_cbor();
        assert!(!bytes.windows(b"review".len()).any(|w| w == b"review"), "not sent when absent");
        let seen: old::Ask = read_as(&ask);
        assert_eq!(seen.token, ask.token, "an older phone reads the ask");

        // A status this build doesn't know leaves the step without a review.
        let mut later = tool.clone();
        later.tool.as_mut().unwrap().review.as_mut().unwrap().status = "escalated".into();
        assert!(!later.is_valid());
        let cleaned = later.sanitized().unwrap();
        assert_eq!(cleaned.tool.unwrap().review, None, "the step stays");

        // Text is cleaned and cut; a risk that isn't a short word goes.
        let mut long = tool.clone();
        let r = long.tool.as_mut().unwrap().review.as_mut().unwrap();
        r.rationale = Some(format!("{}\u{202e}", "why ".repeat(400)));
        r.risk = Some("x".repeat(agent::MAX_WORD_BYTES + 1));
        assert!(!long.is_valid());
        let cleaned = long.sanitized().unwrap().tool.unwrap().review.unwrap();
        assert!(cleaned.rationale.as_ref().unwrap().len() <= agent::MAX_REVIEW_RATIONALE_BYTES);
        assert!(!cleaned.rationale.unwrap().contains('\u{202e}'));
        assert_eq!(cleaned.risk, None);
        assert_eq!(cleaned.status, agent::review::APPROVED);
        let shown = format!("{review:?}");
        assert!(!shown.contains("exact request"), "{shown}");
    }

    /// The agent bodies as G7 Link 0.1.14 and 0.1.15 read them.
    mod old {
        use serde::{Deserialize, Serialize};

        const KINDS: &[&str] = &["user", "assistant", "tool", "notice"];

        #[derive(Debug, Serialize, Deserialize)]
        pub struct Tool {
            pub name: String,
            pub title: String,
            #[serde(default)]
            pub detail: Option<String>,
            pub status: String,
            #[serde(default)]
            pub output: Option<String>,
        }

        #[derive(Debug, Serialize, Deserialize)]
        pub struct Item {
            pub seq: u64,
            pub id: String,
            pub kind: String,
            pub when: u64,
            #[serde(default)]
            pub text: Option<String>,
            #[serde(default)]
            pub truncated: bool,
            #[serde(default)]
            pub tool: Option<Tool>,
        }

        impl Item {
            pub fn is_valid(&self) -> bool {
                self.seq >= 1
                    && KINDS.contains(&self.kind.as_str())
                    && self
                        .tool
                        .as_ref()
                        .is_none_or(|t| ["running", "ok", "error", "denied"].contains(&t.status.as_str()))
            }
        }

        #[derive(Debug, Deserialize)]
        pub struct Items {
            pub items: Vec<Item>,
        }

        impl Items {
            pub fn is_valid(&self) -> bool {
                self.items.iter().all(Item::is_valid)
            }
        }

        #[derive(Debug, Deserialize)]
        pub struct Ask {
            pub token: String,
        }

        #[derive(Debug, Deserialize)]
        pub struct Answer {
            pub decision: String,
        }

        #[derive(Debug, Deserialize)]
        pub struct Asked {
            pub outcome: String,
        }
    }

    fn agent_session(id: &str) -> super::AgentSession {
        super::AgentSession {
            id: id.into(),
            agent: "claude".into(),
            folder: "app".into(),
            title: "Fix the login test".into(),
            state: super::agent::session_state::NEEDS_YOU.into(),
            guess: false,
            source: super::agent::session_source::DESKTOP_APP.into(),
            updated: 1_795_000_100_000,
            step: Some("Run command".into()),
            summary: None,
            waiting_for: Some("permission prompt".into()),
            can_continue: false,
            blocked: Some(super::agent::session_blocked::OPEN.into()),
            since: Some(1_795_000_000_000),
            limit: None,
        }
    }

    #[test]
    fn agent_session_bodies_round_trip() {
        use super::{
            AgentSessionContinue, AgentSessionEvent, AgentSessionItem, AgentSessionItems, AgentSessionRead,
            AgentSessionWatch, AgentSessions, types,
        };
        let session = agent_session("sc0123456789abcdef0123456789abcdef");
        assert!(session.is_valid());
        round_trip(types::AGENT_SESSIONS, &AgentSessions { sessions: vec![session.clone()] });
        let changed = AgentSessionEvent { session: Some(session.clone()), removed: None };
        let removed = AgentSessionEvent { session: None, removed: Some(session.id.clone()) };
        assert!(changed.is_valid() && removed.is_valid());
        assert_eq!(changed.id(), Some(session.id.as_str()));
        round_trip(types::AGENT_SESSION, &changed);
        round_trip(types::AGENT_SESSION, &removed);
        assert!(!AgentSessionEvent::default().is_valid(), "one of the two");
        assert!(!AgentSessionEvent { session: Some(session.clone()), removed: Some("x".into()) }.is_valid());
        let read = AgentSessionRead { session: session.id.clone(), before: Some(64 << 6), limit: Some(20) };
        assert!(read.is_valid());
        round_trip(types::AGENT_SESSION_READ, &read);
        // A session's first item starts at byte 0 of its file: seq 0.
        let items = AgentSessionItems {
            session: session.clone(),
            items: vec![agent_item(0, "First"), agent_item(1 << 6, "Second")],
            more_before: false,
        };
        assert!(items.is_valid());
        round_trip(types::OK, &items);
        assert_eq!(items.clone().sanitized().unwrap().items.len(), 2, "seq 0 is kept");
        round_trip(types::AGENT_SESSION_WATCH, &AgentSessionWatch { session: Some(session.id.clone()) });
        let item = AgentSessionItem { session: session.id.clone(), item: agent_item(0, "First") };
        assert!(item.is_valid());
        round_trip(types::AGENT_SESSION_ITEM, &item);
        round_trip(types::AGENT_SESSION_CONTINUE, &AgentSessionContinue { session: session.id });
        // A thread's items are 1-based, as before.
        assert!(!agent_item(0, "x").is_valid() && agent_item(0, "x").sanitized().is_none());
    }

    #[test]
    fn a_session_at_its_usage_limit_says_so_and_an_older_body_reads_as_not() {
        use super::{AgentSessionEvent, AgentSessionLimit, agent, types};
        let limited = super::AgentSession {
            state: agent::session_state::IDLE.into(),
            limit: Some(AgentSessionLimit { resets_ms: Some(1_795_010_000_000) }),
            ..agent_session("sc0123456789abcdef0123456789abcdef")
        };
        assert!(limited.is_valid());
        let event = AgentSessionEvent { session: Some(limited.clone()), removed: None };
        round_trip(types::AGENT_SESSION, &event);
        assert_eq!(limited.clone().sanitized().unwrap().limit, limited.limit, "kept on the way");
        let unknown = super::AgentSession { limit: Some(AgentSessionLimit::default()), ..limited.clone() };
        round_trip(types::AGENT_SESSION, &AgentSessionEvent { session: Some(unknown), removed: None });
        // Absent when there's none, and a body without it (an older PC) reads as none.
        let plain = agent_session("sc0123456789abcdef0123456789abcdef");
        let env = crate::Envelope::new(types::AGENT_SESSION, &plain).unwrap();
        let value: ciborium::Value = ciborium::from_reader(env.to_cbor().as_slice()).unwrap();
        assert!(!format!("{value:?}").contains("limit"), "{value:?}");
        let back: super::AgentSession = crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
        assert_eq!(back.limit, None);
        assert!(format!("{limited:?}").contains("1795010000000"));
    }

    #[test]
    fn agent_exports_name_one_thing_and_keep_their_limits() {
        use super::{
            AgentExportMeta, AgentExportRequest, agent, clean_agent_export, clean_export_file_name,
            is_export_file_name, types,
        };
        let thread = AgentExportRequest { thread: Some("0123456789abcdef".into()), session: None };
        let session = AgentExportRequest { thread: None, session: Some("sc0123456789abcdef".into()) };
        assert!(thread.is_valid() && !thread.is_session());
        assert!(session.is_valid() && session.is_session());
        round_trip(types::AGENT_EXPORT, &thread);
        round_trip(types::AGENT_EXPORT, &session);
        assert!(!AgentExportRequest::default().is_valid(), "one of the two");
        assert!(
            !AgentExportRequest { thread: thread.thread.clone(), session: session.session.clone() }
                .is_valid()
        );
        assert!(!AgentExportRequest { thread: Some("../etc".into()), session: None }.is_valid());

        let meta =
            |length: u64, name: &str| AgentExportMeta { length, truncated: false, file_name: name.into() };
        assert!(meta(agent::MAX_EXPORT_BYTES as u64, "claude-fix-the-login-test-2026-11-19.md").is_valid());
        assert!(!meta(agent::MAX_EXPORT_BYTES as u64 + 1, "a.md").is_valid());
        round_trip(types::AGENT_EXPORT_META, &AgentExportMeta { truncated: true, ..meta(10, "a.md") });
        for bad in ["", ".hidden.md", "a/b.md", r"a\b.md", "a b.md", "é.md"] {
            assert!(!is_export_file_name(bad), "{bad:?}");
        }
        assert!(!is_export_file_name(&"a".repeat(agent::MAX_EXPORT_NAME_BYTES + 1)));
        assert_eq!(clean_export_file_name("../../etc/passwd"), "-..-etc-passwd");
        assert_eq!(clean_export_file_name("..."), "transcript.md");
        assert_eq!(clean_export_file_name("Fix é bug.md"), "Fix---bug.md");
        assert!(is_export_file_name(&clean_export_file_name(&"x/".repeat(200))));

        let (text, cut) = clean_agent_export("# Title\n\n```\ncode\t1\n```\n".into());
        assert_eq!((text.as_str(), cut), ("# Title\n\n```\ncode\t1\n```\n", false));
        let (text, cut) = clean_agent_export("a\u{1b}[31mb\u{202E}c\r\n".into());
        assert_eq!((text.as_str(), cut), ("a[31mbc\n", false));
        let (text, cut) = clean_agent_export("é".repeat(agent::MAX_EXPORT_BYTES));
        assert!(cut && text.len() <= agent::MAX_EXPORT_BYTES && text.len() >= agent::MAX_EXPORT_BYTES - 1);
    }

    #[test]
    fn agent_sessions_keep_their_limits_and_never_carry_a_path() {
        use super::{AgentSessionItems, AgentSessionRead, AgentSessions, agent};
        let mut session = agent_session("sx0123456789abcdef0123456789abcdef");
        session.folder = "/home/me/code/app/".into();
        assert!(!session.is_valid(), "a path is not a name");
        let clean = session.clone().sanitized().unwrap();
        assert_eq!(clean.folder, "app");
        assert!(clean.is_valid());
        session.folder = r"C:\Users\me\app".into();
        assert_eq!(session.clone().sanitized().unwrap().folder, "app");

        let mut long = agent_session("sx0123456789abcdef0123456789abcdef");
        long.step = Some("s".repeat(agent::MAX_STEP_BYTES + 1));
        long.waiting_for = Some("w\u{202E}".repeat(agent::MAX_WAITING_FOR_BYTES));
        assert!(!long.is_valid());
        let long = long.sanitized().unwrap();
        assert!(long.is_valid());
        assert_eq!(long.step.as_ref().unwrap().len(), agent::MAX_STEP_BYTES);
        assert_eq!(long.waiting_for.as_ref().unwrap().len(), agent::MAX_WAITING_FOR_BYTES);
        assert!(!long.waiting_for.as_ref().unwrap().contains('\u{202E}'));

        // A guess is never sent as the agent's own "needs you".
        let mut guessed = agent_session("sx0123456789abcdef0123456789abcdef");
        guessed.guess = true;
        assert!(!guessed.is_valid());
        let guessed = guessed.sanitized().unwrap();
        assert_eq!(guessed.state, agent::session_state::MAY_NEED_YOU);
        assert!(guessed.is_valid());
        let mut may = agent_session("sx0123456789abcdef0123456789abcdef");
        may.state = agent::session_state::MAY_NEED_YOU.into();
        assert!(may.sanitized().unwrap().guess, "may_need_you is always a guess");

        let mut odd = agent_session("sx0123456789abcdef0123456789abcdef");
        odd.source = "ide".into();
        odd.blocked = Some("moon".into());
        assert!(odd.is_valid(), "newer words still parse");
        let odd = odd.sanitized().unwrap();
        assert_eq!((odd.source.as_str(), odd.blocked), (agent::session_source::OTHER, None));

        let mut bad = agent_session("sx0123456789abcdef0123456789abcdef");
        bad.state = "sleeping".into();
        assert!(!bad.is_valid() && bad.sanitized().is_none());
        assert!(agent_session("S-1").sanitized().is_none());

        let many = AgentSessions { sessions: (0..60).map(|i| agent_session(&format!("s{i}"))).collect() };
        assert!(!many.is_valid());
        let many = many.sanitized();
        assert!(many.is_valid() && many.sessions.len() == agent::MAX_SESSIONS);

        let big = "z".repeat(10_000);
        let page = AgentSessionItems {
            session: agent_session("s1"),
            items: (0..60).map(|i| agent_item(i << 6, &big)).collect(),
            more_before: false,
        }
        .sanitized()
        .unwrap();
        assert!(page.is_valid() && page.more_before);
        assert_eq!(page.items.last().unwrap().seq, 59 << 6);
        assert_eq!(page.items.len(), agent::MAX_ITEMS);
        assert!(!AgentSessionRead { session: "s1".into(), before: None, limit: Some(0) }.is_valid());
        assert_eq!(AgentSessionRead { session: "s1".into(), before: None, limit: Some(500) }.limit(), 50);
    }

    #[test]
    fn a_threads_plan_is_cleaned_and_bounded() {
        use super::{AgentPlanStep, agent};
        let step = |text: &str, status: &str| AgentPlanStep { text: text.into(), status: status.into() };
        let mut thread = agent_thread("abc");
        thread.plan = Some(
            (0..25)
                .map(|i| step(&format!("Step {i}\u{1b}"), if i == 3 { "skipped" } else { "pending" }))
                .collect(),
        );
        assert!(!thread.is_valid());
        let thread = thread.sanitized().unwrap();
        assert!(thread.is_valid());
        let plan = thread.plan.as_ref().unwrap();
        assert_eq!(plan.len(), agent::MAX_PLAN_STEPS);
        assert!(plan.iter().all(|s| s.status == "pending" && !s.text.contains('\u{1b}')));
        assert!(!plan.iter().any(|s| s.text == "Step 3"), "an unknown status is left out");
        let mut long = agent_thread("abc");
        long.plan = Some(vec![step(&"p".repeat(agent::MAX_PLAN_TEXT_BYTES + 9), "in_progress")]);
        assert_eq!(long.sanitized().unwrap().plan.unwrap()[0].text.len(), agent::MAX_PLAN_TEXT_BYTES);
        assert!(!format!("{:?}", step("secret plan", "pending")).contains("secret"));
    }

    #[test]
    fn a_threads_step_is_cut_and_its_start_kept() {
        use super::agent;
        let mut thread = agent_thread("abc");
        thread.step = Some(format!("Run\ncommand{}", "x".repeat(agent::MAX_STEP_BYTES)));
        assert!(!thread.is_valid());
        let thread = thread.sanitized().unwrap();
        assert!(thread.is_valid());
        assert!(thread.step.as_ref().unwrap().starts_with("Runcommand"));
        assert_eq!(thread.since, Some(1_794_999_990_000));
        // Older PCs send neither.
        let mut old = agent_thread("abc");
        (old.step, old.since, old.plan) = (None, None, None);
        let env = crate::Envelope::new(super::types::AGENT_THREAD, &old).unwrap();
        let map = env.b.as_ref().unwrap().as_map().unwrap();
        assert!(!map.iter().any(|(k, _)| matches!(k.as_text(), Some("step" | "since" | "plan"))));
    }

    #[test]
    fn agent_session_debug_never_shows_text() {
        let mut session = agent_session("s1");
        session.title = "secret title".into();
        session.folder = "secretfolder".into();
        session.summary = Some("secret summary".into());
        let shown = format!("{session:?}");
        assert!(!shown.contains("secret"), "{shown}");
    }

    fn media_player() -> super::MediaPlayer {
        super::MediaPlayer {
            id: "spotify".into(),
            app: "Spotify".into(),
            title: Some("Song".into()),
            artist: None,
            album: None,
            playing: true,
            duration: Some(200_000),
            position: Some(10_000),
            actions: vec!["play".into(), "shuffle".into(), "loop".into()],
            art_key: Some("0123456789abcdef".into()),
            art: None,
            rate_milli: Some(1500),
            age: Some(300),
            art_full: Some("fedcba9876543210".into()),
            icon: Some("00112233aabbccdd".into()),
            shuffle: Some(true),
            repeat: Some(super::media_loop::PLAYLIST.into()),
        }
    }

    #[test]
    fn media_players_carry_rate_age_art_icon_shuffle_and_loop() {
        use super::{MediaState, types};
        let player = media_player();
        let state = MediaState { players: vec![player.clone()] };
        round_trip(types::MEDIA_STATE, &state);
        // On the wire: `rate` is a float and `loop` is the name.
        let env = crate::Envelope::new(types::MEDIA_STATE, &state).unwrap();
        let players = env.b.as_ref().unwrap().as_map().unwrap()[0].1.as_array().unwrap();
        let fields = players[0].as_map().unwrap();
        let field =
            |name: &str| fields.iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v.clone());
        assert_eq!(field("rate").and_then(|v| v.as_float()), Some(1.5));
        assert_eq!(field("loop").and_then(|v| v.as_text().map(str::to_owned)).as_deref(), Some("playlist"));
        assert!(field("rate_milli").is_none() && field("repeat").is_none());
        assert_eq!(player.clone().sanitized(), Some(player.clone()));

        // A player from an older version has none of them.
        let mut old = player.clone();
        (old.rate_milli, old.age, old.art_full, old.icon, old.shuffle, old.repeat) =
            (None, None, None, None, None, None);
        let env =
            crate::Envelope::new(types::MEDIA_STATE, &MediaState { players: vec![old.clone()] }).unwrap();
        let body = env.b.as_ref().unwrap();
        let fields = body.as_map().unwrap()[0].1.as_array().unwrap()[0].as_map().unwrap().len();
        assert_eq!(fields, 8, "only what was there before");
        round_trip(types::MEDIA_STATE, &MediaState { players: vec![old] });
    }

    #[test]
    fn a_bad_rate_is_dropped_and_other_fields_cleaned() {
        use super::{MediaState, media_limits, types};
        let with_rate = |rate: ciborium::Value| {
            let state = MediaState { players: vec![media_player()] };
            let mut value = crate::Envelope::new(types::MEDIA_STATE, &state).unwrap().b.unwrap();
            let ciborium::Value::Map(top) = &mut value else { unreachable!() };
            let ciborium::Value::Array(players) = &mut top[0].1 else { unreachable!() };
            let ciborium::Value::Map(fields) = &mut players[0] else { unreachable!() };
            for (k, v) in fields.iter_mut() {
                if k.as_text() == Some("rate") {
                    *v = rate.clone();
                }
            }
            let state: MediaState = value.deserialized().unwrap();
            state.players[0].rate_milli
        };
        assert_eq!(with_rate(ciborium::Value::Float(0.25)), Some(250));
        assert_eq!(with_rate(ciborium::Value::Float(4.0)), Some(4000));
        assert_eq!(with_rate(ciborium::Value::Integer(2.into())), Some(2000), "an integer is a rate too");
        assert_eq!(with_rate(ciborium::Value::Float(0.2)), None);
        assert_eq!(with_rate(ciborium::Value::Float(4.5)), None);
        assert_eq!(with_rate(ciborium::Value::Float(f64::NAN)), None);
        assert_eq!(with_rate(ciborium::Value::Float(f64::INFINITY)), None);
        assert_eq!(with_rate(ciborium::Value::Integer((-1).into())), None);
        assert_eq!(with_rate(ciborium::Value::Text("fast".into())), None, "not a number: no rate");

        let mut player = media_player();
        player.rate_milli = Some(5000);
        player.icon = Some("NOTHEX0123456789".into());
        player.art_full = Some("k".repeat(media_limits::ART_KEY_BYTES + 1));
        player.repeat = Some("forever".into());
        player.actions.push("bogus".into());
        let clean = player.sanitized().unwrap();
        assert_eq!((clean.rate_milli, clean.icon, clean.art_full, clean.repeat), (None, None, None, None));
        assert_eq!(clean.actions, ["play", "shuffle", "loop"]);
    }

    #[test]
    fn position_moves_on_with_rate_and_age() {
        let mut player = media_player();
        // 10 s, sampled 300 ms before sending, 1 s since it arrived, at 1.5×.
        assert_eq!(player.position_at(1_000), Some(10_000 + 1_950));
        player.rate_milli = None;
        assert_eq!(player.position_at(1_000), Some(11_300), "no rate is 1");
        player.age = None;
        assert_eq!(player.position_at(0), Some(10_000));
        assert_eq!(player.position_at(500_000), Some(200_000), "never past the end");
        player.playing = false;
        assert_eq!(player.position_at(5_000), Some(10_000), "paused stays put");
        player.position = None;
        assert_eq!(player.position_at(5_000), None);
    }

    #[test]
    fn shuffle_and_loop_commands_need_a_value() {
        use super::{
            MediaArtMeta, MediaCommand, MediaIcon, MediaKey, is_media_icon_key, media_limits, types,
        };
        let command = |action: &str, value: Option<&str>| MediaCommand {
            player: "spotify".into(),
            action: action.into(),
            position: None,
            value: value.map(str::to_owned),
        };
        assert!(command("shuffle", Some("on")).value_fits() && command("shuffle", Some("off")).value_fits());
        assert!(!command("shuffle", None).value_fits() && !command("shuffle", Some("yes")).value_fits());
        assert!(command("loop", Some("track")).value_fits() && !command("loop", Some("all")).value_fits());
        assert!(!command("loop", None).value_fits());
        assert!(command("play", None).value_fits() && command("play", Some("x")).value_fits());
        round_trip(types::MEDIA_COMMAND, &command("loop", Some("none")));

        round_trip(types::MEDIA_ICON, &MediaKey { key: "00112233aabbccdd".into() });
        round_trip(types::MEDIA_ICON, &MediaIcon { png: vec![0x89, b'P', b'N', b'G'] });
        assert!(is_media_icon_key("00112233aabbccdd"));
        assert!(
            !is_media_icon_key("00112233AABBCCDD") && !is_media_icon_key("0011") && !is_media_icon_key("")
        );
        let meta = |length: u64, format: &str| MediaArtMeta { length, format: format.into() };
        assert!(meta(1, "jpeg").is_valid() && meta(media_limits::ART_FULL_BYTES as u64, "png").is_valid());
        assert!(!meta(media_limits::ART_FULL_BYTES as u64 + 1, "png").is_valid());
        assert!(!meta(0, "png").is_valid() && !meta(10, "gif").is_valid());
        round_trip(types::MEDIA_ART_META, &meta(10, "png"));
    }
}
