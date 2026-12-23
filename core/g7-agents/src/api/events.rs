// SPDX-License-Identifier: MPL-2.0
//! Subscriptions, and every event a host sends.

use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::fields::is_false;
use super::{
    AgentsListResult, Approval, ApprovalOutcome, BesideEvent, By, EventLine, FoldersListResult, HandoffEvent,
    HostSettings, Item, Job, Origin, Outcome, PhoneUseCancelEvent, PhoneUseEvent, PhotoEvent, PrBrief,
    PresenceEvent, Question, QuestionOutcome, ScriptRun, Session, ThreadError, ThreadIdParams, ThreadResult,
    TurnInfo, event,
};

/// Which threads a subscription covers: `"all"` or a list of ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadSelection {
    All,
    Ids(Vec<String>),
}

impl ThreadSelection {
    pub fn contains(&self, thread_id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Ids(ids) => ids.iter().any(|id| id == thread_id),
        }
    }
}

impl Serialize for ThreadSelection {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::All => serializer.serialize_str("all"),
            Self::Ids(ids) => ids.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for ThreadSelection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(s) if s == "all" => Ok(Self::All),
            value @ Value::Array(_) => {
                serde_json::from_value(value).map(Self::Ids).map_err(de::Error::custom)
            }
            _ => Err(de::Error::custom("expected \"all\" or a list of thread ids")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscribeParams {
    pub threads: ThreadSelection,
    #[serde(default)]
    pub deltas: bool,
    /// Also `session.state` and `session.removed`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sessions: bool,
}

// ---- Events ----

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadItemEvent {
    pub thread_id: String,
    pub item: Item,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadDeltaEvent {
    pub thread_id: String,
    pub seq: u64,
    pub item_id: String,
    /// Byte offset of `text` in the item.
    pub offset: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequestedEvent {
    pub approval: Approval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalResolvedEvent {
    pub token: String,
    pub thread_id: String,
    pub outcome: ApprovalOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<By>,
    /// What the user said when denying it, cleaned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadDoneEvent {
    pub thread_id: String,
    pub outcome: Outcome,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ThreadError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadRemovedEvent {
    pub thread_id: String,
}

/// `session.state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionResult {
    pub session: Session,
}

/// `session.removed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRemovedEvent {
    pub session_id: String,
}

/// `session.item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionItemEvent {
    pub session_id: String,
    pub item: Item,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionRequestedEvent {
    pub question: Question,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionResolvedEvent {
    pub token: String,
    pub thread_id: String,
    pub outcome: QuestionOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<By>,
}

/// A draft changed: clients call `draft.get` for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftChangedEvent {
    pub key: String,
    pub rev: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Origin>,
}

/// A turn started, ended, or its restore point settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadTurnEvent {
    pub thread_id: String,
    pub turn: TurnInfo,
}

/// Items `from_seq..=to_seq` left the thread (a rewind) or came back
/// (`restored`, its undo): clients drop that range, or read it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadCutEvent {
    pub thread_id: String,
    pub from_seq: u64,
    pub to_seq: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub restored: bool,
}

/// How a `sessions.import` job goes; the last has `done + failed == total`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProgressEvent {
    pub job: String,
    pub done: u32,
    pub failed: u32,
    pub total: u32,
    /// The thread the newest session became.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
}

/// A scan for sessions found more (to connections that called `sessions.scan`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsScannedEvent {
    pub total: u32,
    pub scanning: bool,
    pub partial: bool,
}

/// `git.changed` (§SC3.2): a thread's summary changed; at most one a
/// second per thread, to connections subscribed to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitChangedEvent {
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub detached: bool,
    pub changed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrBrief>,
}

/// `git.progress`: a job's new lines (at most [`JOB_EVENTS_PER_SECOND`] a
/// second); the last has the final `phase`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitProgressEvent {
    pub job: Job,
}

/// `script.progress`: a run's new lines (at most [`JOB_EVENTS_PER_SECOND`]
/// a second, each at most [`MAX_RUN_EVENT_LINES`] and
/// [`MAX_RUN_EVENT_BYTES`]); the last has the final `phase`. To clients
/// that said `cap::SCRIPTS`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptProgressEvent {
    pub run: ScriptRun,
}

/// An event from the host, typed. Parse an [`EventLine`] with
/// [`Event::from_line`]; an unknown event name gives `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "params")]
pub enum Event {
    #[serde(rename = "thread.state")]
    ThreadState(ThreadResult),
    #[serde(rename = "thread.item")]
    ThreadItem(ThreadItemEvent),
    #[serde(rename = "thread.delta")]
    ThreadDelta(ThreadDeltaEvent),
    #[serde(rename = "approval.requested")]
    ApprovalRequested(ApprovalRequestedEvent),
    #[serde(rename = "approval.resolved")]
    ApprovalResolved(ApprovalResolvedEvent),
    #[serde(rename = "thread.done")]
    ThreadDone(ThreadDoneEvent),
    #[serde(rename = "thread.removed")]
    ThreadRemoved(ThreadRemovedEvent),
    #[serde(rename = "agents.changed")]
    AgentsChanged(AgentsListResult),
    #[serde(rename = "folders.changed")]
    FoldersChanged(FoldersListResult),
    #[serde(rename = "ui.open")]
    UiOpen(ThreadIdParams),
    #[serde(rename = "session.state")]
    SessionState(SessionResult),
    #[serde(rename = "session.removed")]
    SessionRemoved(SessionRemovedEvent),
    #[serde(rename = "session.item")]
    SessionItem(SessionItemEvent),
    #[serde(rename = "settings.changed")]
    SettingsChanged(HostSettings),
    #[serde(rename = "question.requested")]
    QuestionRequested(QuestionRequestedEvent),
    #[serde(rename = "question.resolved")]
    QuestionResolved(QuestionResolvedEvent),
    #[serde(rename = "draft.changed")]
    DraftChanged(DraftChangedEvent),
    #[serde(rename = "thread.turn")]
    ThreadTurn(ThreadTurnEvent),
    #[serde(rename = "thread.cut")]
    ThreadCut(ThreadCutEvent),
    #[serde(rename = "import.progress")]
    ImportProgress(ImportProgressEvent),
    #[serde(rename = "sessions.scanned")]
    SessionsScanned(SessionsScannedEvent),
    #[serde(rename = "ui.presence")]
    UiPresence(PresenceEvent),
    #[serde(rename = "git.changed")]
    GitChanged(GitChangedEvent),
    #[serde(rename = "git.progress")]
    GitProgress(GitProgressEvent),
    #[serde(rename = "ui.handoff")]
    UiHandoff(HandoffEvent),
    #[serde(rename = "ui.photo")]
    UiPhoto(PhotoEvent),
    #[serde(rename = "ui.photo.cancel")]
    UiPhotoCancel(PhotoEvent),
    #[serde(rename = "ui.phone")]
    UiPhone(PhoneUseEvent),
    #[serde(rename = "ui.phone.cancel")]
    UiPhoneCancel(PhoneUseCancelEvent),
    #[serde(rename = "ui.beside")]
    UiBeside(BesideEvent),
    #[serde(rename = "script.progress")]
    ScriptProgress(ScriptProgressEvent),
}

impl Event {
    /// The typed event, or `None` for an event this version doesn't know or
    /// whose params don't parse.
    pub fn from_line(line: &EventLine) -> Option<Self> {
        let value = serde_json::json!({ "event": line.event, "params": line.params });
        serde_json::from_value(value).ok()
    }

    /// The event's name on the wire.
    pub fn name(&self) -> &'static str {
        match self {
            Self::ThreadState(_) => event::THREAD_STATE,
            Self::ThreadItem(_) => event::THREAD_ITEM,
            Self::ThreadDelta(_) => event::THREAD_DELTA,
            Self::ApprovalRequested(_) => event::APPROVAL_REQUESTED,
            Self::ApprovalResolved(_) => event::APPROVAL_RESOLVED,
            Self::ThreadDone(_) => event::THREAD_DONE,
            Self::ThreadRemoved(_) => event::THREAD_REMOVED,
            Self::AgentsChanged(_) => event::AGENTS_CHANGED,
            Self::FoldersChanged(_) => event::FOLDERS_CHANGED,
            Self::UiOpen(_) => event::UI_OPEN,
            Self::SessionState(_) => event::SESSION_STATE,
            Self::SessionRemoved(_) => event::SESSION_REMOVED,
            Self::SessionItem(_) => event::SESSION_ITEM,
            Self::SettingsChanged(_) => event::SETTINGS_CHANGED,
            Self::QuestionRequested(_) => event::QUESTION_REQUESTED,
            Self::QuestionResolved(_) => event::QUESTION_RESOLVED,
            Self::DraftChanged(_) => event::DRAFT_CHANGED,
            Self::ThreadTurn(_) => event::THREAD_TURN,
            Self::ThreadCut(_) => event::THREAD_CUT,
            Self::ImportProgress(_) => event::IMPORT_PROGRESS,
            Self::SessionsScanned(_) => event::SESSIONS_SCANNED,
            Self::UiPresence(_) => event::UI_PRESENCE,
            Self::GitChanged(_) => event::GIT_CHANGED,
            Self::GitProgress(_) => event::GIT_PROGRESS,
            Self::UiHandoff(_) => event::UI_HANDOFF,
            Self::UiPhoto(_) => event::UI_PHOTO,
            Self::UiPhotoCancel(_) => event::UI_PHOTO_CANCEL,
            Self::UiPhone(_) => event::UI_PHONE,
            Self::UiPhoneCancel(_) => event::UI_PHONE_CANCEL,
            Self::UiBeside(_) => event::UI_BESIDE,
            Self::ScriptProgress(_) => event::SCRIPT_PROGRESS,
        }
    }

    /// The thread the event is about, if any.
    pub fn thread_id(&self) -> Option<&str> {
        match self {
            Self::ThreadState(e) => Some(&e.thread.id),
            Self::ThreadItem(e) => Some(&e.thread_id),
            Self::ThreadDelta(e) => Some(&e.thread_id),
            Self::ApprovalRequested(e) => Some(&e.approval.thread_id),
            Self::ApprovalResolved(e) => Some(&e.thread_id),
            Self::ThreadDone(e) => Some(&e.thread_id),
            Self::ThreadRemoved(e) => Some(&e.thread_id),
            Self::UiOpen(e) => Some(&e.thread_id),
            Self::QuestionRequested(e) => Some(&e.question.thread_id),
            Self::QuestionResolved(e) => Some(&e.thread_id),
            Self::ThreadTurn(e) => Some(&e.thread_id),
            Self::ThreadCut(e) => Some(&e.thread_id),
            Self::GitChanged(e) => Some(&e.thread_id),
            Self::GitProgress(e) => Some(&e.job.thread_id),
            Self::UiHandoff(e) => Some(&e.thread_id),
            Self::UiPhone(e) => Some(&e.thread_id),
            Self::UiBeside(e) => Some(&e.thread_id),
            Self::ScriptProgress(e) => Some(&e.run.thread_id),
            Self::AgentsChanged(_)
            | Self::DraftChanged(_)
            | Self::FoldersChanged(_)
            | Self::SessionState(_)
            | Self::SessionRemoved(_)
            | Self::SessionItem(_)
            | Self::SettingsChanged(_)
            | Self::ImportProgress(_)
            | Self::SessionsScanned(_)
            | Self::UiPresence(_)
            | Self::UiPhoto(_)
            | Self::UiPhotoCancel(_)
            | Self::UiPhoneCancel(_) => None,
        }
    }

    /// The session the event is about, if any.
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::SessionState(e) => Some(&e.session.id),
            Self::SessionRemoved(e) => Some(&e.session_id),
            Self::SessionItem(e) => Some(&e.session_id),
            _ => None,
        }
    }

    /// The line as it travels, without the newline.
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}
