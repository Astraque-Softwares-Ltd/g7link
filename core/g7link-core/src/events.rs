// SPDX-License-Identifier: MPL-2.0
//! Events the core pushes to the UI. UIs render from these; they never poll.

use std::path::PathBuf;

use g7link_protocol::{
    DeviceId,
    messages::{Battery, CameraCaptureMode, DeviceInfo, MediaPlayer, Notification, PcClipKind, PowerLevel},
};

use crate::{features::CapabilityMatrix, transfer::Transfer};

/// How a session is currently carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionPath {
    /// A direct connection on the local network.
    Lan,
    /// Over a USB cable (ADB port forward).
    Usb,
    /// Through a relay server (away mode).
    Relay,
    /// A direct connection over Tailscale: the selected path's peer address
    /// is a tailnet one ([`is_tailnet_ip`](crate::is_tailnet_ip)).
    /// Allowed and dialed exactly as [`Lan`](Self::Lan) is; only its name
    /// differs.
    Tailscale,
}

impl ConnectionPath {
    /// A direct path to an address the peer has on this network or its
    /// tailnet: [`Lan`](Self::Lan) or [`Tailscale`](Self::Tailscale).
    pub fn is_direct_ip(self) -> bool {
        matches!(self, Self::Lan | Self::Tailscale)
    }
}

/// Connection state of a paired device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    Offline { last_seen: Option<i64> },
    Connecting,
    Online { path: ConnectionPath, rtt_ms: u32 },
}

/// A device this device is paired with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub id: DeviceId,
    pub info: DeviceInfo,
    /// Unix seconds.
    pub paired_at: i64,
    pub link: LinkState,
    /// Whether a stored Wake-on-LAN address (`pc.wake_info`) is available
    /// for this device.
    pub can_wake: bool,
    /// Whether this device reconnects to it by itself (see
    /// [`Node::set_reconnect`](crate::Node::set_reconnect)).
    pub reconnect: bool,
}

/// A device found on the local network that could be paired with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDevice {
    pub id: DeviceId,
    /// The name it announces, if any.
    pub name: Option<String>,
}

/// Why pairing failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingFailure {
    /// The pairing code, proof or confirmation didn't match.
    Rejected,
    /// The user (on either device) declined.
    Declined,
    /// Pairing mode expired before anyone connected.
    Expired,
    /// The other device couldn't be reached.
    Unreachable,
    /// Anything else; the string is for logs.
    Other(String),
}

/// Progress of a pairing ceremony.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant, reason = "a few events per pairing; boxing would only add an allocation")]
pub enum PairingEvent {
    /// Show this 6-digit code and ask the user to confirm it matches.
    SasCode {
        peer: DeviceId,
        code: String,
    },
    Paired(PairedDevice),
    Failed(PairingFailure),
}

/// Everything the UI needs to know about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeEvent {
    DeviceAdded(PairedDevice),
    DeviceRemoved(DeviceId),
    LinkChanged {
        device: DeviceId,
        link: LinkState,
    },
    /// Why an offline `device` is offline, when that changed; `None`: no
    /// reason is known, or it connected.
    WhyOffline {
        device: DeviceId,
        why: Option<crate::Why>,
    },
    PeerInfoChanged {
        device: DeviceId,
        info: DeviceInfo,
    },
    PeerPowerChanged {
        device: DeviceId,
        power: PowerLevel,
    },
    /// A paired `device` tried to connect with an older protocol: it needs
    /// an update of G7 Link before the two can talk. At most once a minute
    /// per device.
    PeerNeedsUpdate {
        device: DeviceId,
    },
    /// What works with a device changed (see `docs/architecture/capabilities.md`).
    Capabilities(CapabilityMatrix),
    Battery {
        device: DeviceId,
        battery: Battery,
    },
    /// `device` heard of a new G7 Link build on `channel` (`event.update`):
    /// worth checking that channel's feed now rather than at the next turn.
    UpdateHint {
        device: DeviceId,
        channel: String,
        version: String,
    },
    Ring {
        device: DeviceId,
        on: bool,
    },
    /// Whether a paired device is ringing at our request.
    RemoteRing {
        device: DeviceId,
        on: bool,
    },
    Discovered(DiscoveredDevice),
    DiscoveryExpired(DeviceId),
    Pairing(PairingEvent),
    /// Everything a phone shows now, replacing what was known before (no
    /// alerts for these). Empty when the phone stopped sharing them.
    NotificationsReset {
        device: DeviceId,
        items: Vec<Notification>,
    },
    /// A new notification, or an update of the one with the same key.
    NotificationPosted {
        device: DeviceId,
        notification: Notification,
    },
    NotificationRemoved {
        device: DeviceId,
        key: String,
    },
    /// A device put text on this device's clipboard.
    ClipboardReceived {
        device: DeviceId,
    },
    /// The local clipboard history changed (a clip was added, pinned, deleted, or cleared).
    ClipboardHistoryChanged,
    /// A file transfer started, progressed or finished.
    Transfer(Transfer),
    /// A device's media players changed (all of them; empty when nothing
    /// plays there, or the user turned media off for it). Artwork is
    /// attached when it's new for this session; keep it by `art_key`.
    MediaChanged {
        device: DeviceId,
        players: Vec<MediaPlayer>,
    },
    /// A phone took a photo or screenshot (with a preview); fetch it with
    /// [`Node::fetch_photo`](crate::Node::fetch_photo).
    PhotoAdded {
        device: DeviceId,
        photo: crate::Photo,
    },
    /// A phone's photo or video library changed.
    PhotosChanged {
        device: DeviceId,
    },
    /// A call on a phone rang, was answered or ended.
    Call {
        device: DeviceId,
        call: crate::CallState,
    },
    /// A phone's call history changed.
    CallLogChanged {
        device: DeviceId,
    },
    /// A phone's contacts changed.
    ContactsChanged {
        device: DeviceId,
    },
    /// A phone's screen started or stopped showing here.
    Mirroring {
        device: DeviceId,
        /// Which mirroring: 0 for the screen, others for app windows.
        session: u32,
        on: bool,
    },
    /// What has the keyboard focus on a PC takes text, or no longer does
    /// (`remote.text_focus`): the phone can open its keyboard.
    PcTextFocus {
        device: DeviceId,
        editable: bool,
    },
    /// The field that has the focus on a PC, for this phone's typing box
    /// (`remote.text_state`), while the phone watches it.
    PcTextState {
        device: DeviceId,
        state: g7link_protocol::messages::RemoteTextState,
    },
    /// A phone opened (`on`) or closed its typing box for this PC
    /// (`remote.text_watch`): the PC sends it the focused field while open.
    TextWatch {
        device: DeviceId,
        on: bool,
    },
    /// A PC's clipboard got something new (`clip.changed`): the phone can offer
    /// to paste it. `preview` is the text's first line, when the PC sends this
    /// phone what it copies anyway.
    PcClip {
        device: DeviceId,
        kind: PcClipKind,
        preview: Option<String>,
    },
    /// What keeps this PC from starting a phone's Elevated through its Wireless
    /// debugging changed ([`Node::elevated_adb_problem`](crate::Node::elevated_adb_problem)),
    /// or it just `started` there through this PC's adb.
    ElevatedAdbChanged {
        device: DeviceId,
        started: bool,
    },
    /// A PC is ready to try starting this phone's Elevated again
    /// (`elevated.usb.retry`).
    ElevatedRetry {
        device: DeviceId,
    },
    /// A phone says something about a mirroring shown here (`mirror.notice`),
    /// by code (`mirror::NOTICE_*`).
    MirrorNotice {
        device: DeviceId,
        session: u32,
        code: String,
    },
    /// A phone's messages changed: in `thread`, or anywhere when `None`.
    SmsChanged {
        device: DeviceId,
        thread: Option<String>,
    },
    /// A paired phone asked to control this PC's mouse and keyboard while its
    /// `remote_input` toggle is off (emitted once per phone so the UI can show
    /// a one-time prompt).
    RemoteInputRequested {
        device: DeviceId,
    },
    /// A paired phone asked to view this PC's screen while its `pc_mirror`
    /// toggle is off (so the PC UI can prompt the person at the PC).
    PcMirrorRequested {
        device: DeviceId,
        options: crate::MirrorStart,
    },
    /// A PC this phone asked for a screenshot or a recording shows its
    /// screen-sharing dialog (`pc.capture.prompt`): someone there has to answer it.
    PcCapturePrompt {
        device: DeviceId,
    },
    /// Phone: a PC asks its user about the folder this phone asked to add
    /// (`agent.folder.prompt`, `docs/protocol/agents.md` §15): someone there
    /// has to approve it. `place` is the one the add named; a prompt for an
    /// add the phone no longer waits on is ignored.
    AgentFolderPrompt {
        device: DeviceId,
        place: String,
    },
    /// A recording of a PC's screen this phone started ended on the PC by itself
    /// (`pc.capture.record.ended`); `file` names the transfer bringing it.
    PcCaptureRecordEnded {
        device: DeviceId,
        file: Option<crate::PcCaptureResult>,
    },
    /// A paired phone's quick settings state (on connect and on change).
    PhoneToggles {
        device: DeviceId,
        toggles: crate::PhoneToggles,
    },
    /// A paired PC's stored Wake-on-LAN info arrived, changed, or was cleared.
    WakeInfoChanged {
        device: DeviceId,
        can_wake: bool,
    },
    /// Reconnecting to a paired device by itself was turned off or back on
    /// ([`Node::set_reconnect`](crate::Node::set_reconnect)).
    ReconnectChanged {
        device: DeviceId,
        on: bool,
    },
    /// `device` changed a toggle for this one that both keep the same
    /// (`bt_media`, by `audio.bt_media`). Changes made here aren't reported.
    DeviceToggleChanged {
        device: DeviceId,
        toggle: String,
        on: bool,
    },
    /// A paired PC's Deck layout arrived or changed (`docs/protocol/deck.md`).
    DeckLayout {
        device: DeviceId,
        layout: crate::DeckLayout,
    },
    /// A paired PC's live Deck state arrived or changed (`docs/protocol/deck.md`).
    DeckState {
        device: DeviceId,
        state: crate::DeckState,
    },
    /// A paired PC asked to access this phone's storage while its `storage`
    /// toggle is off (emitted once per PC so the phone UI can prompt the user).
    StorageRequested {
        device: DeviceId,
    },
    /// A folder in a paired phone's shared storage changed (`docs/protocol/storage.md`).
    StorageChanged {
        device: DeviceId,
        path: String,
    },
    /// A paired phone's webcam stream started or stopped arriving on this PC.
    Webcam {
        device: DeviceId,
        on: bool,
    },
    /// A paired phone's microphone started or stopped arriving on this PC.
    Mic {
        device: DeviceId,
        on: bool,
    },
    /// A paired PC requested a Continuity Camera capture on this phone.
    CameraCaptureRequested {
        device: DeviceId,
        request_id: String,
        mode: CameraCaptureMode,
    },
    /// A paired phone completed a Continuity Camera capture and sent the image to this PC.
    CameraCaptureReceived {
        device: DeviceId,
        request_id: String,
        mode: CameraCaptureMode,
        file_name: String,
        mime: String,
        width: u32,
        height: u32,
        data: Vec<u8>,
        saved_path: Option<PathBuf>,
    },
    /// A Continuity Camera capture was cancelled by the peer.
    CameraCaptureCancelled {
        device: DeviceId,
        request_id: String,
        reason: Option<String>,
    },
    /// The local timeline of items shared with paired devices changed.
    TimelineChanged,
    /// LocalSend interop state or discovered LocalSend peers changed.
    LocalSendChanged,
    /// A piece of PC sound arrived from a paired PC (`docs/protocol/v1.md`
    /// §5). `seq` counts up by one per piece and wraps: a player drops one
    /// older than the last it played. `ts_ms` is when its first sample was
    /// captured, in ms since the PC's sound began, for a jitter buffer.
    PcAudioFrame {
        device: DeviceId,
        sample_rate: u32,
        channels: u8,
        seq: u16,
        ts_ms: u32,
        pcm: Vec<u8>,
    },
    /// The persistent outgoing send queue changed.
    QueueChanged,
    /// Queued outgoing items were dropped because a device was unpaired.
    QueueDroppedOnUnpair {
        peer: DeviceId,
        peer_name: String,
        dropped_count: u32,
    },
    /// The Bluetooth beacon keys this device shares with paired devices
    /// changed ([`Node::ble_beacon_keys`](crate::Node::ble_beacon_keys)).
    BleKeysChanged,
    /// The Bluetooth link end `endpoint` (its [`BleEndpoint::id`](crate::BleEndpoint::id))
    /// has values to send: the platform sends what `next_outbound` gives it.
    BleOutbound {
        endpoint: u64,
    },
    /// PC: there's something for `device` and no link with it; the platform
    /// lets the phone connect over Bluetooth for a while.
    BleWanted {
        device: DeviceId,
    },
    /// A Bluetooth link with `device` came up or went.
    BleLinkChanged {
        device: DeviceId,
        up: bool,
    },
    /// PC: a paired phone sent a one-time code from a notification over the
    /// Bluetooth link (it shares no network with this PC).
    OneTimeCode {
        device: DeviceId,
        code: String,
        source: Option<String>,
    },
    /// PC: a paired phone asked to use Bluetooth with this PC (`ble.use`)
    /// while its `ble_link` toggle is off here: the UI asks the user (at most
    /// once a minute per phone). "Allow" turns the toggle on; "Not now" is
    /// [`Node::ble_prompt_closed`](crate::Node::ble_prompt_closed).
    BleLinkRequested {
        device: DeviceId,
    },
    /// PC: a phone started or stopped holding its Bluetooth link with this
    /// PC (`ble.use`): while held, the link stays once the session is back.
    BleHoldChanged {
        device: DeviceId,
        held: bool,
    },
    /// Phone: the path the touchpad of the PC `device` takes, or a round-trip
    /// time shown for it (by 5 ms or more), changed.
    RemoteRouteChanged {
        device: DeviceId,
        state: crate::RouteState,
    },
    /// PC: a paired phone asked for agents while its `agents` toggle is off
    /// (emitted once per phone per run so the UI can show a one-time prompt).
    AgentsRequested {
        device: DeviceId,
    },
    /// Phone: what a PC lets this phone start (`agent.catalog`); `None` when
    /// nothing can run there or access is off. Sent again when only
    /// `can_say_why` changed.
    AgentCatalog {
        device: DeviceId,
        catalog: Option<crate::AgentCatalog>,
        /// The PC takes a denial with the user's words (`agent.say_why`).
        can_say_why: bool,
        /// The PC and this phone both offer `agent.control` (§5). Sent again
        /// when only this changed.
        can_control: bool,
    },
    /// Phone: a PC's agent thread changed (`agent.event`).
    AgentEvent {
        device: DeviceId,
        event: Box<crate::AgentEvent>,
    },
    /// Phone: an agent on a PC asks for an answer (`agent.ask`).
    AgentAsk {
        device: DeviceId,
        ask: crate::AgentAsk,
    },
    /// Phone: an ask on a PC ended (`agent.asked`): answered on some device,
    /// expired, or its turn ended.
    AgentAsked {
        device: DeviceId,
        token: String,
        thread: String,
        outcome: String,
        /// The device that answered, for `allowed` and `denied`.
        by_name: Option<String>,
        /// `denied`: what the user said when denying it, if they did.
        message: Option<String>,
    },
    /// PC: a paired phone asked for sessions started on this PC while its
    /// `agent_sessions` toggle is off (`agents` on). Once per phone per run,
    /// for a one-time prompt.
    AgentSessionsRequested {
        device: DeviceId,
    },
    /// PC: a paired phone asked to reply into a session started on this PC,
    /// or to move one to G7, while its `agent_reply` toggle is off (`agents`
    /// and `agent_sessions` on). Once per phone per run, for a one-time
    /// prompt (`docs/protocol/agents.md` §9, §9.1).
    AgentReplyRequested {
        device: DeviceId,
    },
    /// Phone: a session started on a PC outside G7 Link appeared or changed
    /// (`session`), or left the list (`removed`, its id) (`agent.session`).
    AgentSession {
        device: DeviceId,
        session: Option<crate::AgentSession>,
        removed: Option<String>,
    },
    /// Phone: an item of the session this phone watches was added or
    /// updated (`agent.session.item`).
    AgentSessionItem {
        device: DeviceId,
        session: String,
        item: crate::AgentItem,
    },
    /// Phone: an agent on a PC asks the user (`agent.question`). A secret
    /// question comes without its asks: it's answered on the PC.
    AgentQuestion {
        device: DeviceId,
        question: crate::AgentQuestion,
    },
    /// Phone: a question on a PC ended (`agent.questioned`).
    AgentQuestioned {
        device: DeviceId,
        token: String,
        thread: String,
        /// `answered`, `dismissed`, `expired` or `cancelled`.
        outcome: String,
        /// The device that answered or dismissed it.
        by_name: Option<String>,
    },
    /// Phone: a draft on a PC changed on another device (`agent.draft`); read
    /// it with `agent_draft_get` when it matters.
    AgentDraft {
        device: DeviceId,
        key: String,
        rev: u64,
    },
    /// Phone: a turn of a PC's thread started, ended, or its restore point
    /// settled (`agent.turn`).
    AgentTurn {
        device: DeviceId,
        thread: String,
        turn: crate::AgentTurn,
    },
    /// Phone: items of a PC's thread left it (a rewind), or came back
    /// (`restored`, its undo): drop that range, or read it again (`agent.cut`).
    AgentCut {
        device: DeviceId,
        cut: crate::AgentCut,
    },
    /// Phone: how an import of sessions found on a PC goes (`agent.import.progress`).
    AgentImport {
        device: DeviceId,
        progress: crate::AgentImportProgress,
    },
    /// Phone: this phone's held messages for a PC changed; all of them, in
    /// the order written.
    AgentOutbox {
        device: DeviceId,
        held: Vec<crate::AgentHeld>,
    },
    /// Phone: what a PC says about itself (`agent.presence`), until
    /// `until_ms`. Nothing says when it lapses or the link drops:
    /// [`Node::agent_presence_of`](crate::Node::agent_presence_of) is `None` then.
    AgentPresence {
        device: DeviceId,
        presence: crate::AgentPcPresence,
    },
    /// PC: what a phone shows (`agent.viewing`), each time it says so;
    /// `None`: nothing now. Not sent when the phone goes offline:
    /// [`Node::agent_views`](crate::Node::agent_views) has every fresh view.
    AgentViewing {
        device: DeviceId,
        view: Option<crate::AgentView>,
    },
    /// Phone: a PC's thread's folder changed (`agent.git`): its strip.
    /// Read `agent_git_status` again for the rest.
    AgentGit {
        device: DeviceId,
        change: crate::AgentGitChanged,
    },
    /// Phone: a source-control job's new lines and where it stands
    /// (`agent.git.progress`); the last has its final phase.
    AgentGitJob {
        device: DeviceId,
        job: crate::AgentJob,
    },
    /// Phone: a PC hands this phone a thread (`agent.handoff`): open it at
    /// `seq`, or offer it (`offer`: the PC locked with it on screen). It
    /// holds until `expires_ms`; nothing says when it lapses.
    AgentHandoff {
        device: DeviceId,
        handoff: crate::AgentPcHandoff,
    },
    /// Phone: the PC shows `thread` and asks this phone to show `pane`
    /// beside it (`agent.beside`): one of `presence::pane`, a word this
    /// build knows.
    AgentBeside {
        device: DeviceId,
        thread: String,
        pane: String,
    },
    /// Phone: a run of a PC's project script: its new lines and where it
    /// stands (`agent.script`); the last has its final phase.
    AgentScriptRun {
        device: DeviceId,
        run: crate::AgentScriptRun,
    },
}
