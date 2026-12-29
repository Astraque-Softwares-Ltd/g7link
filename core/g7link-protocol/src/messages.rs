// SPDX-License-Identifier: MPL-2.0
//! Message bodies for protocol v1 (`docs/protocol/v1.md` and the service specs).

mod actions;
pub use actions::*;
mod agent_asks;
pub use agent_asks::*;
mod agent_catalog;
pub use agent_catalog::*;
mod agent_events;
pub use agent_events::*;
mod agent_exports;
pub use agent_exports::*;
mod agent_items;
pub use agent_items::*;
mod agent_left_out;
pub use agent_left_out::{AgentLeftFile, AgentLeftOut};
mod agent_requests;
pub use agent_requests::*;
mod agent_sessions;
pub use agent_sessions::*;
mod agent_text;
pub use agent_text::*;
mod agent_thread;
pub use agent_thread::*;
mod camera_capture;
pub use camera_capture::*;
mod clipboard;
pub use clipboard::*;
mod deck_tiles;
pub use deck_tiles::*;
mod device;
pub use device::*;
mod file_transfer;
pub use file_transfer::*;
mod link_reports;
pub use link_reports::*;
mod media;
pub use media::*;
mod notifications;
pub use notifications::*;
mod pairing;
pub use pairing::*;
mod pc_screen_capture;
pub use pc_screen_capture::*;
mod phone_calls;
pub use phone_calls::*;
mod phone_contacts;
pub use phone_contacts::*;
mod phone_photos;
pub use phone_photos::*;
mod phone_storage;
pub use phone_storage::*;
mod phone_toggles;
pub use phone_toggles::*;
mod phone_webcam;
pub use phone_webcam::*;
mod remote_input;
pub use remote_input::*;
mod screen_mirror;
pub use screen_mirror::*;
#[cfg(test)]
mod tests;
mod texts;
pub use texts::*;

use serde::{Deserialize, Serialize};

use crate::ErrorCode;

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

mod sound_stats;
pub use sound_stats::MirrorSoundStats;

mod storage_expect;
pub use storage_expect::*;

// ---- Agents (docs/protocol/agents.md) ----

/// Capabilities, limits and wire strings of the agents service (`docs/protocol/agents.md`).
pub mod agent;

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
