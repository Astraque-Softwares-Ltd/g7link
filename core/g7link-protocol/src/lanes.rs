// SPDX-License-Identifier: MPL-2.0
//! Lanes (`docs/protocol/v1.md` §4): which stream each message type travels
//! on, the RPC operations, and the paging of their list answers. No I/O.
//!
//! Control carries session housekeeping. Each service has a lane per
//! direction for its events and the requests whose order matters. Every
//! other request is an RPC on a stream of its own: the opener sends the
//! header `{svc, op, v}` and one request frame `t = "<svc>.<op>"` without an
//! `id`, and the responder answers with `part` frames and then one `ok` or
//! `error`. A list answer is split into parts of about [`RPC_PART_TARGET`]
//! bytes ([`Paged`]).

#[cfg(test)]
mod tests;

use serde::Serialize;

use crate::messages::{
    AgentBranch, AgentBranches, AgentCommand, AgentCommands, AgentFileHit, AgentFiles, AgentFound,
    AgentFoundItems, AgentFoundList, AgentGitReview, AgentGitReviewFile, AgentHit, AgentHits, AgentItem,
    AgentItems, AgentPrRow, AgentPrRows, AgentSession, AgentSessionItems, AgentSessions, AgentThread,
    AgentThreads, AgentTurn, AgentTurnFile, AgentTurnFiles, AgentTurns, CallLog, CallLogEntry, Contact,
    ContactsList, PhoneApp, PhoneApps, PhotoAlbum, PhotoAlbumsList, PhotoItem, PhotoItems, PhotoThumb,
    PhotoThumbsList, SmsMessage, SmsMessages, SmsThread, SmsThreads, StorageEntries, StorageEntry, clip,
    continuity_camera, files, types,
};

/// The `op` of a lane's stream header.
pub const OP_LANE: &str = "lane";
/// The `v` of every lane and RPC stream header.
pub const VERSION: u32 = 1;
/// A paged answer is split so each `part`, and the `ok`, encodes to at most
/// this many bytes. An item larger than that goes alone in its frame, still
/// under [`crate::MAX_FRAME_LEN`].
pub const RPC_PART_TARGET: usize = 256 * 1024;

/// Service names: a lane's or an RPC's `svc`, its messages' prefix and its
/// capabilities' prefix.
pub mod svc {
    pub const NOTIFY: &str = "notify";
    pub const CLIP: &str = "clip";
    pub const MEDIA: &str = "media";
    pub const CALL: &str = "call";
    pub const CONTACTS: &str = "contacts";
    pub const SMS: &str = "sms";
    pub const PHOTOS: &str = "photos";
    pub const STORAGE: &str = "storage";
    pub const FILES: &str = "files";
    pub const PC: &str = "pc";
    pub const TASK: &str = "task";
    pub const TOGGLES: &str = "toggles";
    pub const DECK: &str = "deck";
    pub const INPUT: &str = "input";
    pub const MIRROR: &str = "mirror";
    pub const WEBCAM: &str = "webcam";
    pub const MIC: &str = "mic";
    pub const CAMERA: &str = "camera";
    pub const AGENT: &str = "agent";
    pub const LINK: &str = "link";
    pub const ELEVATED: &str = "elevated";
}

/// Services with a lane: each side opens at most one for each, the first
/// time it has something for it.
pub const LANE_SERVICES: &[&str] = &[
    svc::NOTIFY,
    svc::CLIP,
    svc::MEDIA,
    svc::CALL,
    svc::CONTACTS,
    svc::SMS,
    svc::PHOTOS,
    svc::STORAGE,
    svc::FILES,
    svc::PC,
    svc::TASK,
    svc::TOGGLES,
    svc::DECK,
    svc::INPUT,
    svc::MIRROR,
    svc::WEBCAM,
    svc::MIC,
    svc::CAMERA,
    svc::AGENT,
    svc::ELEVATED,
];

/// Every service: those with a lane, and those with only RPCs.
pub const SERVICES: &[&str] = &[
    svc::NOTIFY,
    svc::CLIP,
    svc::MEDIA,
    svc::CALL,
    svc::CONTACTS,
    svc::SMS,
    svc::PHOTOS,
    svc::STORAGE,
    svc::FILES,
    svc::PC,
    svc::TASK,
    svc::TOGGLES,
    svc::DECK,
    svc::INPUT,
    svc::MIRROR,
    svc::WEBCAM,
    svc::MIC,
    svc::CAMERA,
    svc::AGENT,
    svc::LINK,
    svc::ELEVATED,
];

/// Where a message type travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// The session's control stream, opened first by the dialer.
    Control,
    /// This service's lane: its events and ordered requests, one lane per
    /// direction, answers coming back on the same stream with `re`.
    Service(&'static str),
    /// The one request frame of an RPC stream whose header is `svc`/`op`.
    Rpc { svc: &'static str, op: &'static str },
    /// A frame inside the media or bulk stream whose header is `svc`/`op`,
    /// after the header. Its contents are the service's own.
    Stream { svc: &'static str, op: &'static str },
    /// `ok` and `error`, on the stream of what they answer; `part`, on RPC
    /// streams only.
    Reply,
    /// `stream`: the first frame of every stream but control.
    Header,
    /// The pairing ceremony (`g7link-pair/0`), never a session.
    Pairing,
    /// Only the Bluetooth channel carries it (`docs/protocol/bluetooth.md` §4.4).
    Bluetooth,
}

/// An RPC operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RpcOp {
    /// The request frame's type: `<svc>.<op>`.
    pub t: &'static str,
    pub svc: &'static str,
    pub op: &'static str,
    /// Its answer is a list that may come in `part`s ([`Paged`]).
    pub paged: bool,
}

const fn rpc(t: &'static str, svc: &'static str, op: &'static str, paged: bool) -> RpcOp {
    RpcOp { t, svc, op, paged }
}

/// Every RPC operation (`docs/protocol/v1.md` §9.3).
pub const RPCS: &[RpcOp] = &[
    rpc(types::NOTIFY_DISMISS, svc::NOTIFY, "dismiss", false),
    rpc(types::NOTIFY_ACTION, svc::NOTIFY, "action", false),
    rpc(types::MEDIA_ICON, svc::MEDIA, "icon", false),
    rpc(types::CALL_LOG, svc::CALL, "log", true),
    rpc(types::CALL_DIAL, svc::CALL, "dial", false),
    rpc(types::CALL_SIMS, svc::CALL, "sims", false),
    rpc(types::CONTACTS_LIST, svc::CONTACTS, "list", true),
    rpc(types::SMS_THREADS, svc::SMS, "threads", true),
    rpc(types::SMS_MESSAGES, svc::SMS, "messages", true),
    rpc(types::SMS_SEND, svc::SMS, "send", false),
    rpc(types::SMS_PART, svc::SMS, "part", false),
    rpc(types::PHOTOS_ALBUMS, svc::PHOTOS, "albums", true),
    rpc(types::PHOTOS_LIST, svc::PHOTOS, "list", true),
    rpc(types::PHOTOS_THUMBS, svc::PHOTOS, "thumbs", true),
    rpc(types::PHOTOS_GET, svc::PHOTOS, "get", false),
    rpc(types::PHOTOS_DELETE, svc::PHOTOS, "delete", false),
    rpc(types::STORAGE_LIST, svc::STORAGE, "list", true),
    rpc(types::STORAGE_MKDIR, svc::STORAGE, "mkdir", false),
    rpc(types::STORAGE_RENAME, svc::STORAGE, "rename", false),
    rpc(types::STORAGE_DELETE, svc::STORAGE, "delete", false),
    rpc(types::PC_POWER, svc::PC, "power", false),
    rpc(types::PC_WAKE_RELAY, svc::PC, "wake.relay", false),
    rpc(types::PC_CAPTURE_SHOT, svc::PC, "capture.shot", false),
    rpc(types::PC_CAPTURE_RECORD_START, svc::PC, "capture.record.start", false),
    rpc(types::PC_CAPTURE_RECORD_STOP, svc::PC, "capture.record.stop", false),
    rpc(types::LINK_OPEN, svc::LINK, "open", false),
    rpc(types::ELEVATED_USB_START, svc::ELEVATED, "usb.start", false),
    rpc(types::INPUT_CHECK, svc::INPUT, "check", false),
    rpc(types::INPUT_APP_ICON, svc::INPUT, "app_icon", false),
    rpc(types::MIRROR_START, svc::MIRROR, "start", false),
    rpc(types::MIRROR_APPS, svc::MIRROR, "apps", true),
    rpc(types::MIRROR_ACT, svc::MIRROR, "act", false),
    rpc(types::WEBCAM_START, svc::WEBCAM, "start", false),
    rpc(types::MIC_START, svc::MIC, "start", false),
    rpc(types::CAMERA_CAPTURE_REQUEST, svc::CAMERA, "capture.request", false),
    rpc(types::AGENT_THREADS, svc::AGENT, "threads", true),
    rpc(types::AGENT_READ, svc::AGENT, "read", true),
    rpc(types::AGENT_SESSIONS, svc::AGENT, "sessions", true),
    rpc(types::AGENT_SESSION_READ, svc::AGENT, "session.read", true),
    rpc(types::AGENT_FILES, svc::AGENT, "files", true),
    rpc(types::AGENT_COMMANDS, svc::AGENT, "commands", true),
    rpc(types::AGENT_START, svc::AGENT, "start", false),
    rpc(types::AGENT_SEND, svc::AGENT, "send", false),
    rpc(types::AGENT_CANCEL, svc::AGENT, "cancel", false),
    rpc(types::AGENT_ANSWER, svc::AGENT, "answer", false),
    rpc(types::AGENT_CONFIGURE, svc::AGENT, "configure", false),
    rpc(types::AGENT_QUEUE, svc::AGENT, "queue", false),
    rpc(types::AGENT_REPLY, svc::AGENT, "reply", false),
    rpc(types::AGENT_IMPLEMENT, svc::AGENT, "implement", false),
    rpc(types::AGENT_WATCH, svc::AGENT, "watch", false),
    rpc(types::AGENT_SESSION_WATCH, svc::AGENT, "session.watch", false),
    rpc(types::AGENT_SESSION_CONTINUE, svc::AGENT, "session.continue", false),
    rpc(types::AGENT_DRAFT_GET, svc::AGENT, "draft.get", false),
    rpc(types::AGENT_DRAFT_SET, svc::AGENT, "draft.set", false),
    rpc(types::AGENT_TURNS, svc::AGENT, "turns", true),
    rpc(types::AGENT_DIFF_FILES, svc::AGENT, "diff.files", true),
    rpc(types::AGENT_DIFF_PATCH, svc::AGENT, "diff.patch", true),
    rpc(types::AGENT_SEARCH, svc::AGENT, "search", true),
    rpc(types::AGENT_MARK, svc::AGENT, "mark", true),
    rpc(types::AGENT_RENAME, svc::AGENT, "rename", false),
    rpc(types::AGENT_FORK, svc::AGENT, "fork", false),
    rpc(types::AGENT_REWIND_PREVIEW, svc::AGENT, "rewind.preview", false),
    rpc(types::AGENT_REWIND_APPLY, svc::AGENT, "rewind.apply", false),
    rpc(types::AGENT_REWIND_UNDO, svc::AGENT, "rewind.undo", false),
    rpc(types::AGENT_FOUND, svc::AGENT, "found", true),
    rpc(types::AGENT_FOUND_PREVIEW, svc::AGENT, "found.preview", true),
    rpc(types::AGENT_IMPORT, svc::AGENT, "import", false),
    rpc(types::AGENT_VIEWING, svc::AGENT, "viewing", false),
    rpc(types::AGENT_GIT_STATUS, svc::AGENT, "git.status", true),
    rpc(types::AGENT_GIT_PATCH, svc::AGENT, "git.patch", true),
    rpc(types::AGENT_GIT_REVIEW, svc::AGENT, "git.review", true),
    rpc(types::AGENT_GIT_COMMIT, svc::AGENT, "git.commit", false),
    rpc(types::AGENT_GIT_PUSH, svc::AGENT, "git.push", false),
    rpc(types::AGENT_GIT_FETCH, svc::AGENT, "git.fetch", false),
    rpc(types::AGENT_GIT_BRANCHES, svc::AGENT, "git.branches", true),
    rpc(types::AGENT_GIT_SWITCH, svc::AGENT, "git.switch", false),
    rpc(types::AGENT_GIT_JOB, svc::AGENT, "git.job", false),
    rpc(types::AGENT_PR_VIEW, svc::AGENT, "pr.view", false),
    rpc(types::AGENT_PR_CREATE, svc::AGENT, "pr.create", false),
    rpc(types::AGENT_PR_LIST, svc::AGENT, "pr.list", true),
    rpc(types::AGENT_WRITE, svc::AGENT, "write", false),
    rpc(types::AGENT_SESSION_REPLY, svc::AGENT, "session.reply", false),
    rpc(types::AGENT_SESSION_MOVE, svc::AGENT, "session.move", false),
    rpc(types::AGENT_PLACES, svc::AGENT, "places", false),
    rpc(types::AGENT_FOLDER_ADD, svc::AGENT, "folder.add", false),
    rpc(types::AGENT_HANDOFF_OPEN, svc::AGENT, "handoff.open", false),
    rpc(types::AGENT_SCRIPT_RUN, svc::AGENT, "script.run", false),
    rpc(types::AGENT_SCRIPT_STOP, svc::AGENT, "script.stop", false),
    rpc(types::AGENT_SCRIPT_RUNS, svc::AGENT, "script.runs", false),
    rpc(types::AGENT_SCRIPT_OUTPUT, svc::AGENT, "script.output", true),
    rpc(types::AGENT_PR_DETAIL, svc::AGENT, "pr.detail", true),
    rpc(types::AGENT_PR_DIFF, svc::AGENT, "pr.diff", true),
];

/// The RPC operation whose request frame has type `t`.
pub fn rpc_of(t: &str) -> Option<RpcOp> {
    RPCS.iter().find(|r| r.t == t).copied()
}

/// The RPC operation an incoming stream header names, if it names one.
pub fn rpc_by_header(svc: &str, op: &str) -> Option<RpcOp> {
    RPCS.iter().find(|r| r.svc == svc && r.op == op).copied()
}

/// The lane message type `t` travels on, or `None` for a type this build
/// doesn't know.
pub fn lane_of(t: &str) -> Option<Lane> {
    use types::*;
    if let Some(op) = rpc_of(t) {
        return Some(Lane::Rpc { svc: op.svc, op: op.op });
    }
    let lane = match t {
        HELLO | HELLO_UPDATE | PING | PONG | DEVICE_BATTERY | DEVICE_INFO | DEVICE_UPDATE | DEVICE_RING
        | DEVICE_RING_STOPPED | DEVICE_REACH | PAIR_REVOKE | BLE_KEY | BLE_USE => Lane::Control,
        LINK_REPORT | LINK_BYE => Lane::Control,
        OK | ERROR | PART => Lane::Reply,
        STREAM => Lane::Header,
        PAIR_REQUEST | PAIR_ACCEPT | PAIR_COMMIT | PAIR_NONCE | PAIR_REVEAL | PAIR_CONFIRM | PAIR_DONE => {
            Lane::Pairing
        }
        BLE_OTP => Lane::Bluetooth,

        NOTIFY_SNAPSHOT | NOTIFY_POSTED | NOTIFY_REMOVED | NOTIFY_SYNC | NOTIFY_HOLD => {
            Lane::Service(svc::NOTIFY)
        }
        CLIP_SET | CLIP_CHANGED => Lane::Service(svc::CLIP),
        MEDIA_STATE | MEDIA_SYNC | MEDIA_COMMAND | MEDIA_WATCH | MEDIA_BT => Lane::Service(svc::MEDIA),
        CALL_STATE | CALL_LOG_CHANGED | CALL_ACTION => Lane::Service(svc::CALL),
        CONTACTS_CHANGED => Lane::Service(svc::CONTACTS),
        SMS_CHANGED => Lane::Service(svc::SMS),
        PHOTOS_NEW | PHOTOS_CHANGED => Lane::Service(svc::PHOTOS),
        STORAGE_CHANGED => Lane::Service(svc::STORAGE),
        FILES_RESUME | FILES_CANCEL => Lane::Service(svc::FILES),
        PC_WAKE_INFO | PC_CAPTURE_PROMPT | PC_CAPTURE_RECORD_ENDED => Lane::Service(svc::PC),
        TASK_NOTIFY => Lane::Service(svc::TASK),
        TOGGLES_STATE | TOGGLES_SET => Lane::Service(svc::TOGGLES),
        DECK_LAYOUT | DECK_STATE | DECK_PRESS | DECK_AUDIO_SET => Lane::Service(svc::DECK),
        INPUT_EVENT | INPUT_TEXT_WATCH | INPUT_TEXT_STATE | INPUT_TEXT_FOCUS => Lane::Service(svc::INPUT),
        MIRROR_INPUT | MIRROR_KEYFRAME | MIRROR_RESIZE | MIRROR_SOUND | MIRROR_POWER | MIRROR_NOTICE
        | MIRROR_STOP | MIRROR_CLOCK | MIRROR_SOUND_STATS => Lane::Service(svc::MIRROR),
        WEBCAM_STOP | WEBCAM_KEYFRAME => Lane::Service(svc::WEBCAM),
        MIC_STOP => Lane::Service(svc::MIC),
        ELEVATED_USB_RETRY => Lane::Service(svc::ELEVATED),
        CAMERA_CAPTURE_CANCEL => Lane::Service(svc::CAMERA),
        AGENT_CATALOG
        | AGENT_THREAD
        | AGENT_EVENT
        | AGENT_ASK
        | AGENT_ASKED
        | AGENT_QUESTION
        | AGENT_QUESTIONED
        | AGENT_SESSION
        | AGENT_SESSION_ITEM
        | AGENT_DRAFT
        | AGENT_TURN
        | AGENT_CUT
        | AGENT_IMPORT_PROGRESS
        | AGENT_PRESENCE
        | AGENT_GIT
        | AGENT_GIT_PROGRESS
        | AGENT_HANDOFF
        | AGENT_BESIDE
        | AGENT_SCRIPT
        | AGENT_FOLDER_PROMPT => Lane::Service(svc::AGENT),

        MEDIA_FILE | MEDIA_FILE_META => Lane::Stream { svc: svc::MEDIA, op: "file" },
        MEDIA_ART | MEDIA_ART_META => Lane::Stream { svc: svc::MEDIA, op: "art" },
        STORAGE_READ | STORAGE_READ_META => Lane::Stream { svc: svc::STORAGE, op: "read" },
        STORAGE_WRITE | STORAGE_WRITE_ACCEPT | STORAGE_WRITE_DONE => {
            Lane::Stream { svc: svc::STORAGE, op: "write" }
        }
        AGENT_EXPORT | AGENT_EXPORT_META => Lane::Stream { svc: svc::AGENT, op: "export" },
        AGENT_IMAGE_META | AGENT_IMAGE => Lane::Stream { svc: svc::AGENT, op: "image" },
        AGENT_IMAGE_THUMB | AGENT_IMAGE_THUMB_META => Lane::Stream { svc: svc::AGENT, op: "thumb" },
        files::OFFER | files::ACCEPT | files::DONE => {
            Lane::Stream { svc: files::SERVICE, op: files::OP_SEND }
        }
        clip::IMAGE => Lane::Stream { svc: clip::SERVICE, op: clip::OP_IMAGE },
        continuity_camera::RESULT_META => {
            Lane::Stream { svc: continuity_camera::SERVICE, op: continuity_camera::OP_RESULT }
        }
        _ => return None,
    };
    Some(lane)
}

// ---- Paging ----

/// Bytes an encoded part may spend besides its body's fields and items: the
/// envelope (`t`, `b`), the frame's length prefix and the list's own length.
const PART_OVERHEAD: usize = 32;

struct Counter(usize);

impl std::io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// How many bytes `value` takes in CBOR, without keeping them. Something
/// that can't be encoded counts as `usize::MAX`, so it goes alone in a part,
/// where encoding the part then fails.
pub fn encoded_len<T: Serialize + ?Sized>(value: &T) -> usize {
    let mut counter = Counter(0);
    match ciborium::into_writer(value, &mut counter) {
        Ok(()) => counter.0,
        Err(_) => usize::MAX,
    }
}

/// Groups a list's items into parts as they come, without I/O. Each part
/// holds what fits in the target beside the answer's other fields; an item
/// larger than that goes alone.
#[derive(Debug)]
pub struct PartBuilder<T> {
    room: usize,
    used: usize,
    items: Vec<T>,
}

impl<T: Serialize> PartBuilder<T> {
    /// For parts of about `target` bytes whose other fields take `shell`
    /// bytes ([`encoded_len`] of the body with its list empty).
    pub fn new(target: usize, shell: usize) -> Self {
        PartBuilder {
            room: target.saturating_sub(shell.saturating_add(PART_OVERHEAD)),
            used: 0,
            items: Vec::new(),
        }
    }

    /// Adds `item`. When it doesn't fit beside the items held, those come
    /// back first, as a full part, and `item` starts the next.
    pub fn push(&mut self, item: T) -> Option<Vec<T>> {
        let len = encoded_len(&item);
        let full = (!self.items.is_empty() && self.used.saturating_add(len) > self.room).then(|| {
            self.used = 0;
            std::mem::take(&mut self.items)
        });
        self.used = self.used.saturating_add(len);
        self.items.push(item);
        full
    }

    /// Whether no item is held.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The items of the last part (none for an empty list).
    pub fn finish(self) -> Vec<T> {
        self.items
    }
}

/// A list answer that may come as `part` frames before its `ok`. Every part,
/// and the `ok`, is a whole body of the same type. Its list is split across
/// them in order; the fields every part repeats are the same in each; what
/// only the first carries (an agent page's asks and questions) is empty in
/// the rest. A "more" flag is set if any part sets it.
pub trait Paged: Serialize + Sized {
    type Item: Serialize;

    /// Takes the list out, leaving the rest of the body.
    fn take_items(&mut self) -> Vec<Self::Item>;

    /// Puts `items` in as the list.
    fn set_items(&mut self, items: Vec<Self::Item>);

    /// The body of a part after the first: the fields every part repeats,
    /// and `items`.
    fn continued(&self, items: Vec<Self::Item>) -> Self;

    /// Adds the next part: its items after these, what else it carries.
    fn append(&mut self, more: Self);

    /// This answer as the bodies of its parts, in order, each encoding to
    /// about `target` bytes at most; the last goes as the `ok`. Always at
    /// least one: an empty list is one `ok`.
    fn split(mut self, target: usize) -> Vec<Self> {
        let items = self.take_items();
        let mut builder = PartBuilder::new(target, encoded_len(&self));
        let mut chunks = Vec::new();
        for item in items {
            chunks.extend(builder.push(item));
        }
        chunks.push(builder.finish());
        let mut chunks = chunks.into_iter();
        let first = chunks.next().unwrap_or_default();
        let mut parts = Vec::with_capacity(chunks.len() + 1);
        let rest: Vec<Self> = chunks.map(|items| self.continued(items)).collect();
        self.set_items(first);
        parts.push(self);
        parts.extend(rest);
        parts
    }
}

/// [`Paged`] for an answer that is its list, and fields every part repeats.
macro_rules! paged {
    ($body:ty, $item:ty, $list:ident $(, keep: $keep:ident)* $(, flag: $flag:ident)*) => {
        impl Paged for $body {
            type Item = $item;

            fn take_items(&mut self) -> Vec<$item> {
                std::mem::take(&mut self.$list)
            }

            fn set_items(&mut self, items: Vec<$item>) {
                self.$list = items;
            }

            fn continued(&self, items: Vec<$item>) -> Self {
                Self { $list: items, $($keep: self.$keep.clone(),)* $($flag: self.$flag,)* }
            }

            fn append(&mut self, more: Self) {
                self.$list.extend(more.$list);
                $(self.$flag |= more.$flag;)*
            }
        }
    };
}

paged!(CallLog, CallLogEntry, entries);
paged!(ContactsList, Contact, contacts);
paged!(SmsThreads, SmsThread, threads, keep: app);
paged!(SmsMessages, SmsMessage, messages);
paged!(PhotoAlbumsList, PhotoAlbum, albums);
paged!(PhotoItems, PhotoItem, items);
paged!(PhotoThumbsList, PhotoThumb, thumbs);
paged!(StorageEntries, StorageEntry, entries, flag: more, flag: incomplete);
paged!(PhoneApps, PhoneApp, apps);
paged!(AgentThreads, AgentThread, threads);
paged!(AgentSessions, AgentSession, sessions);
paged!(AgentFiles, AgentFileHit, files, flag: more);
paged!(AgentCommands, AgentCommand, commands);
paged!(AgentTurns, AgentTurn, turns);
paged!(AgentTurnFiles, AgentTurnFile, files, keep: adds, keep: dels, flag: more);
paged!(AgentHits, AgentHit, hits, keep: next, flag: titles_only);
paged!(AgentFoundList, AgentFound, found, keep: next_ms, keep: total, flag: scanning, flag: partial);
paged!(AgentFoundItems, AgentItem, items);
paged!(AgentGitReview, AgentGitReviewFile, files, keep: review);
paged!(AgentBranches, AgentBranch, branches, keep: current, flag: more);
paged!(AgentPrRows, AgentPrRow, prs, keep: gh, flag: more);

impl Paged for AgentItems {
    type Item = AgentItem;

    fn take_items(&mut self) -> Vec<AgentItem> {
        std::mem::take(&mut self.items)
    }

    fn set_items(&mut self, items: Vec<AgentItem>) {
        self.items = items;
    }

    /// The thread and `more_before` repeat; the asks, the questions and
    /// what's left out go in the first part only.
    fn continued(&self, items: Vec<AgentItem>) -> Self {
        AgentItems {
            thread: self.thread.clone(),
            items,
            more_before: self.more_before,
            asks: Vec::new(),
            questions: Vec::new(),
            left_out: Vec::new(),
        }
    }

    fn append(&mut self, more: Self) {
        self.items.extend(more.items);
        self.asks.extend(more.asks);
        self.questions.extend(more.questions);
        self.left_out.extend(more.left_out);
        self.more_before |= more.more_before;
    }
}

impl Paged for AgentSessionItems {
    type Item = AgentItem;

    fn take_items(&mut self) -> Vec<AgentItem> {
        std::mem::take(&mut self.items)
    }

    fn set_items(&mut self, items: Vec<AgentItem>) {
        self.items = items;
    }

    /// As [`AgentItems`]'s.
    fn continued(&self, items: Vec<AgentItem>) -> Self {
        AgentSessionItems {
            session: self.session.clone(),
            items,
            more_before: self.more_before,
            left_out: Vec::new(),
        }
    }

    fn append(&mut self, more: Self) {
        self.items.extend(more.items);
        self.left_out.extend(more.left_out);
        self.more_before |= more.more_before;
    }
}
