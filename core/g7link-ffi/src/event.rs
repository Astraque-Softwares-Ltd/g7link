// SPDX-License-Identifier: MPL-2.0
//! [`Event`]: what the core tells the app.

use crate::agent_catalog_records::AgentCatalog;
use crate::agent_enums::{AgentAskOutcome, AgentOutcome};
use crate::agent_session_records::AgentSession;
use crate::agent_thread_records::{AgentAsk, AgentItem, AgentThread};
use crate::clipboard_records::PcClipKind;
use crate::control_records::{DeckLayout, DeckState, PhoneToggles};
use crate::device_records::{
    Battery, DeviceInfo, DiscoveredDevice, Feature, Link, PairedDevice, PairingFailure, PowerLevel,
};
use crate::media_records::MediaPlayer;
use crate::mirror_records::PcMirrorNoticeKind;
use crate::notification_records::Notification;
use crate::remote_records::{RouteState, TextFieldState};
use crate::transfer_records::Transfer;
use crate::{
    AgentHeld, AgentImportProgress, AgentJob, AgentPane, AgentPrBrief, AgentPresence, AgentQuestion,
    AgentQuestionOutcome, AgentScriptRun, AgentTurn, WhyOffline,
};

/// Everything the UI needs to know about, as it happens.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Event {
    DeviceAdded {
        device: PairedDevice,
    },
    DeviceRemoved {
        id: String,
    },
    LinkChanged {
        id: String,
        link: Link,
    },
    PeerInfoChanged {
        id: String,
        info: DeviceInfo,
    },
    PeerPowerChanged {
        id: String,
        power: PowerLevel,
    },
    Battery {
        id: String,
        battery: Battery,
    },
    /// A device heard of a new G7 Link build on `channel` ("stable" or
    /// "nightly"): check that channel's feed now.
    UpdateHint {
        id: String,
        channel: String,
        version: String,
    },
    /// Paired device `id` tried to connect with an older G7 Link: it needs
    /// an update before the two can talk. At most once a minute per device.
    PeerNeedsUpdate {
        id: String,
    },
    /// A device asked this one to start (or stop) ringing.
    Ring {
        id: String,
        on: bool,
    },
    RemoteRing {
        id: String,
        on: bool,
    },
    /// What has the focus on PC `id` takes text, or no longer does.
    PcTextFocus {
        id: String,
        editable: bool,
    },
    /// The field that has the focus on PC `id`, while the typing box watches it.
    PcTextState {
        id: String,
        state: TextFieldState,
    },
    /// PC `id` is ready to try starting this phone's Elevated again
    /// (`elevated_usb_start`): its user asked for it.
    ElevatedRetry {
        id: String,
    },
    /// PC `id`'s clipboard got something new: offer to paste it. `preview` is
    /// the text's first line, when that PC sends this phone what it copies.
    PcClip {
        id: String,
        kind: PcClipKind,
        preview: Option<String>,
    },
    Discovered {
        device: DiscoveredDevice,
    },
    DiscoveryExpired {
        id: String,
    },
    /// Show this 6-digit code and ask the user whether it matches.
    PairingCode {
        peer: String,
        code: String,
    },
    Paired {
        device: PairedDevice,
    },
    PairingFailed {
        failure: PairingFailure,
    },
    Capabilities {
        id: String,
        features: Vec<Feature>,
    },
    NotificationsReset {
        id: String,
        items: Vec<Notification>,
    },
    NotificationPosted {
        id: String,
        notification: Notification,
    },
    NotificationRemoved {
        id: String,
        key: String,
    },
    /// A device put text on this phone's clipboard.
    ClipboardReceived {
        id: String,
    },
    /// The local clipboard history changed.
    ClipboardHistoryChanged,
    /// A file transfer started, progressed or finished.
    Transfer {
        transfer: Transfer,
    },
    /// A device's media players (all of them; empty when nothing plays
    /// there, or media is off for it).
    MediaChanged {
        id: String,
        players: Vec<MediaPlayer>,
    },
    /// A paired phone took a photo (PCs only; phones announce theirs).
    PhotoAdded {
        id: String,
        photo_id: String,
    },
    /// A call on a paired phone changed (PCs only; phones report theirs).
    CallChanged {
        id: String,
        call_id: String,
    },
    /// A paired phone's call history changed (PCs only).
    CallLogChanged {
        id: String,
    },
    /// A paired phone's contacts changed (PCs only).
    ContactsChanged {
        id: String,
    },
    /// A paired phone's screen (session 0) or app window started or
    /// stopped showing (PCs only).
    Mirroring {
        id: String,
        session: u32,
        on: bool,
    },
    /// A paired phone's messages changed (PCs only).
    SmsChanged {
        id: String,
        thread: Option<String>,
    },
    /// A paired phone's photo library changed (PCs only).
    PhotosChanged {
        id: String,
    },
    /// A paired phone asked to control this PC while `remote_input` is off
    /// (PCs only).
    RemoteInputRequested {
        id: String,
    },
    /// A paired phone's quick settings state (PCs only).
    PhoneToggles {
        id: String,
        toggles: PhoneToggles,
    },
    /// A paired PC's stored Wake-on-LAN addresses changed (phones only).
    WakeInfoChanged {
        id: String,
        can_wake: bool,
    },
    /// Why offline device `id` is offline changed. Null: no reason is known,
    /// or it connected.
    WhyOffline {
        id: String,
        why: Option<WhyOffline>,
    },
    /// Reconnecting to a paired device by itself was turned off or back on
    /// (`set_reconnect`).
    ReconnectChanged {
        id: String,
        on: bool,
    },
    /// Device `id` changed a toggle for this one that both keep the same
    /// (`bt_media`); changes made here aren't reported.
    DeviceToggleChanged {
        id: String,
        toggle: String,
        on: bool,
    },
    /// A paired PC's Deck layout arrived or changed (phones only).
    DeckLayout {
        id: String,
        layout: DeckLayout,
    },
    /// A paired PC's live Deck state arrived or changed (phones only).
    DeckState {
        id: String,
        state: DeckState,
    },
    /// A paired phone's camera started or stopped streaming as a webcam
    /// (PCs only).
    Webcam {
        id: String,
        on: bool,
    },
    /// A paired PC asked to browse this phone's storage while `storage` is off
    /// (phones only).
    StorageRequested {
        id: String,
    },
    /// A folder on a paired phone changed (PCs only).
    StorageChanged {
        id: String,
        path: String,
    },
    /// The local cross-device timeline changed.
    TimelineChanged,
    /// The LocalSend compatibility setting or discovered LocalSend peers changed.
    LocalSendChanged,
    /// A piece of PC sound arrived from a paired PC (`docs/protocol/v1.md`
    /// §5). `seq` counts up by one per piece and wraps: a player drops one
    /// that isn't after the last it played. `ts_ms` is when its first sample
    /// was captured, in ms since the PC's sound began.
    PcAudioFrame {
        device: String,
        sample_rate: u32,
        channels: u8,
        seq: u16,
        ts_ms: u32,
        pcm: Vec<u8>,
    },
    /// A paired PC started streaming its screen to this phone (`mirror` video stream config).
    PcMirrorConfig {
        id: String,
        codec: String,
        width: u32,
        height: u32,
    },
    /// An encoded video frame arrived from a paired PC's screen stream.
    /// `seq` counts packets from 0 after each `PcMirrorConfig`, one up per
    /// packet: a gap means one was lost on the way to the decoder. `time_us`
    /// is the PC's monotonic clock when the picture reached its app (see
    /// `pc_mirror_clock`).
    PcMirrorFrame {
        id: String,
        seq: u64,
        keyframe: bool,
        time_us: u64,
        data: Vec<u8>,
    },
    /// A paired PC's screen stream ended.
    PcMirrorEnded {
        id: String,
    },
    /// A paired PC says something about sharing its screen with this phone
    /// (`mirror.notice`).
    PcMirrorNotice {
        id: String,
        notice: PcMirrorNoticeKind,
    },
    /// A PC this phone asked for a screenshot or a recording shows its
    /// screen-sharing dialog: someone there has to answer it (phones only).
    PcCapturePrompt {
        id: String,
    },
    /// PC `id` asks its user about the folder this phone asked to add at
    /// `place`: show "Approve on <PC>" while `agent_folder_add` waits.
    /// Ignore one for a place it no longer waits on (phones only).
    AgentFolderPrompt {
        id: String,
        place: String,
    },
    /// A recording of a PC's screen this phone started ended on the PC by
    /// itself. `transfer` brings the video named `name`, when it was saved
    /// (phones only).
    PcCaptureRecordEnded {
        id: String,
        transfer: Option<String>,
        name: Option<String>,
    },
    /// The persistent outgoing send queue changed.
    QueueChanged,
    /// Pending outgoing queue items were dropped because the peer was unpaired.
    QueueDroppedOnUnpair {
        device_id: String,
        device_name: String,
        dropped_count: u32,
    },
    /// The Bluetooth beacon keys shared with paired PCs changed: read them
    /// again with `Node::ble_beacon_keys`.
    BleKeysChanged,
    /// The Bluetooth link end `endpoint` has values to write.
    BleOutbound {
        endpoint: u64,
    },
    /// A Bluetooth link with a PC came up or went.
    BleLinkChanged {
        id: String,
        up: bool,
    },
    /// The path a PC's touchpad takes, or a round-trip time shown for it
    /// (by 5 ms or more), changed. Send `remote_text_watch(on)` again when
    /// `active` changes while the typing box is open.
    RemoteRouteChanged {
        id: String,
        state: RouteState,
    },
    /// What a PC lets this phone start (`agent.catalog`). `None`: nothing
    /// can run there now, or access is off.
    AgentCatalog {
        id: String,
        catalog: Option<AgentCatalog>,
    },
    /// A thread on a PC changed: its state, asks, title or summary.
    AgentThreadChanged {
        id: String,
        thread: AgentThread,
    },
    /// A thread on a PC was deleted.
    AgentThreadRemoved {
        id: String,
        thread: String,
    },
    /// Assistant text streaming into item `item_id` (`seq`) of the watched
    /// thread, at byte `offset` of its text. A gap (`offset` past what you
    /// have) means read the thread again.
    AgentDelta {
        id: String,
        thread: String,
        item_id: String,
        seq: u64,
        offset: u32,
        text: String,
    },
    /// An item of the watched thread was added or updated (it replaces the
    /// streamed text).
    AgentItemChanged {
        id: String,
        thread: String,
        item: AgentItem,
    },
    /// A turn of a thread on a PC ended.
    AgentDone {
        id: String,
        thread: AgentThread,
        outcome: AgentOutcome,
        summary: String,
    },
    /// An agent on a PC asks for an answer.
    AgentAsk {
        id: String,
        ask: AgentAsk,
    },
    /// An ask ended: answered on some device, expired, or its turn ended.
    AgentAsked {
        id: String,
        token: String,
        thread: String,
        outcome: AgentAskOutcome,
        /// The device that answered ("Allowed on guchu"), for `Allowed` and
        /// `Denied`. Added after contract §6.3.
        #[uniffi(default = None)]
        by_name: Option<String>,
        /// `Denied`: what the user said when denying it, if they did.
        #[uniffi(default = None)]
        message: Option<String>,
    },
    /// A session started on a PC outside G7 Link appeared or changed.
    AgentSessionChanged {
        id: String,
        session: AgentSession,
    },
    /// A session left a PC's list: it left the 7 days, its file went, or it
    /// became a thread.
    AgentSessionRemoved {
        id: String,
        session: String,
    },
    /// An item of the session this phone watches was added or updated.
    AgentSessionItem {
        id: String,
        session: String,
        item: AgentItem,
    },
    /// An agent on a PC asks the user (`agent.control`). A secret question
    /// has no asks: "Answer it on <PC>."
    AgentQuestion {
        id: String,
        question: AgentQuestion,
    },
    /// A question ended: answered on some device, dismissed, or it lapsed.
    AgentQuestioned {
        id: String,
        token: String,
        thread: String,
        outcome: AgentQuestionOutcome,
        /// The device that answered ("Answered on %1").
        by_name: Option<String>,
    },
    /// A draft changed on another device: while its composer isn't focused,
    /// read it (`agent_draft_get`) and take its text; while it is, offer
    /// "Use the draft from %1".
    AgentDraftChanged {
        id: String,
        key: String,
        rev: u64,
    },
    /// A turn of a thread started, ended, or its restore point settled:
    /// replace that turn (`agent_turns` has the rest).
    AgentTurn {
        id: String,
        thread: String,
        turn: AgentTurn,
    },
    /// Messages `from_seq` to `to_seq` left a thread (a rewind): drop them;
    /// `restored` (its undo): read the thread again.
    AgentCut {
        id: String,
        thread: String,
        from_seq: u64,
        to_seq: u64,
        restored: bool,
    },
    /// How an import of sessions found on a PC goes.
    AgentImport {
        id: String,
        progress: AgentImportProgress,
    },
    /// This phone's held messages for a PC changed: all of them, in the
    /// order written.
    AgentOutbox {
        id: String,
        held: Vec<AgentHeld>,
    },
    /// What a PC says about itself, sent on every change and at least every
    /// 20 s while it's online. Nothing says when it lapses: it holds until
    /// `presence.until_ms`, and `agent_presence` is null after that or while
    /// the link is down.
    AgentPresence {
        id: String,
        presence: AgentPresence,
    },
    /// A thread's folder on a PC changed: its strip. Read `agent_git_status`
    /// again for the rest while its panel shows; a review on screen starts
    /// again ("The files changed. Read them again.").
    AgentGit {
        id: String,
        thread: String,
        branch: Option<String>,
        detached: bool,
        /// Files with changes ("%n changed").
        changed: u32,
        /// "↑2", "↓1" (as of the last fetch).
        ahead: Option<u32>,
        behind: Option<u32>,
        pr: Option<AgentPrBrief>,
    },
    /// A source-control job's new lines and where it stands: append
    /// `job.lines` (they follow on from what came before; `job.from` is the
    /// first one's number). The last has its final `phase`.
    AgentGitJob {
        id: String,
        job: AgentJob,
    },
    /// A PC hands this phone `thread`: open it at item `seq` (load its draft
    /// with `agent_draft_get`) when the app is in front, else post "Continue
    /// on this phone". `offer`: the PC locked with it on screen; post it on
    /// the quiet channel, and take it away when the PC's presence says
    /// someone is at it again. It holds until `expires_ms` (this phone's
    /// clock, Unix ms); nothing says when it lapses.
    AgentHandoff {
        id: String,
        thread: String,
        seq: Option<u64>,
        offer: bool,
        expires_ms: i64,
    },
    /// PC `id` shows `thread` and asks this phone to show `pane` beside it
    /// (its menu "%1 shows %2"). Act on it only while this phone shows that
    /// thread beside the PC (`AgentBesideScreen`), and report the new pane
    /// with `agent_viewing`; otherwise ignore it. `Thread` means the thread
    /// screen itself.
    AgentBeside {
        id: String,
        thread: String,
        pane: AgentPane,
    },
    /// A run of PC `id`'s project script: append `run.lines` (they follow
    /// on from what came before; `run.from` is the first one's number; a gap
    /// means some weren't sent, read `agent_script_output` again). The last
    /// has its final `phase`. Show them as plain text.
    AgentScriptRun {
        id: String,
        run: AgentScriptRun,
    },
}
