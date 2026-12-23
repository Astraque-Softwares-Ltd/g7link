// SPDX-License-Identifier: MPL-2.0
//! What the platform answers an [`AgentRequest`](super::AgentRequest) with, or
//! why it can't.

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{
        AgentCommand, AgentDraft, AgentDraftSaved, AgentFiles, AgentImage, AgentItems, AgentSession,
        AgentSessionItems, AgentThread, clean_agent_export, clean_export_file_name,
    },
};

use crate::{
    agent_git::{
        AgentBranches, AgentGit, AgentGitPatchPage, AgentGitReviewed, AgentJob, AgentJobError, AgentPrRows,
        AgentPrView,
    },
    agent_history::{
        AgentFoundList, AgentHits, AgentImportJob, AgentPatchPage, AgentRewindPlan, AgentTurn, AgentTurnFiles,
    },
};

/// The platform's answer to an [`AgentRequest`]: `Threads` for `Threads`,
/// `Thread` for `Start`, `SessionContinue` and `Configure`, `Items` for
/// `Read`, `Sessions` for `Sessions`, `SessionItems` for `SessionRead`,
/// `Export` for `Export`, `Files` for `Files`, `Commands` for `Commands`,
/// `Draft` for `DraftGet`, `DraftSaved` for `DraftSet`, `Image` for
/// `ImageAdd`, `Thumb` for `ImageThumb`, `Replied` for `SessionReply`,
/// `Moved` for `SessionMove`, `HandedOff` for `Handoff`, `Ok` for the rest.
/// Threads carry `from_phone` for the phone that asked; the core makes
/// everything fit the phone that asked (legacy forms, no secret asks,
/// relative paths only).
#[derive(Clone, PartialEq, Eq)]
pub enum AgentReply {
    Ok,
    Threads(Vec<AgentThread>),
    Thread(AgentThread),
    Items(AgentItems),
    Sessions(Vec<AgentSession>),
    SessionItems(AgentSessionItems),
    Export(AgentExport),
    Files(AgentFiles),
    Commands(Vec<AgentCommand>),
    Draft(Option<AgentDraft>),
    DraftSaved(AgentDraftSaved),
    Image(AgentImage),
    /// A JPEG.
    Thumb(Vec<u8>),
    /// `Send` with a `key` the thread had already taken: nothing was sent.
    Duplicate,
    /// `Turns`, newest first.
    Turns(Vec<AgentTurn>),
    /// `DiffFiles`.
    TurnFiles(AgentTurnFiles),
    /// One page of `DiffPatch`.
    Patch(AgentPatchPage),
    /// `Search`.
    Hits(AgentHits),
    /// `RewindPreview`: the conversation part only; no file ever.
    RewindPlan(AgentRewindPlan),
    /// `Found`.
    Found(AgentFoundList),
    /// `Import`.
    Job(AgentImportJob),
    /// `GitStatus`.
    Git(AgentGit),
    /// One page of `GitPatch`.
    GitPatch(AgentGitPatchPage),
    /// `GitReview`.
    Review(AgentGitReviewed),
    /// A job a request started, or `GitJob`/`GitStop` read: `by` is the
    /// device that asked for it (`None`: this PC).
    GitJob {
        job: AgentJob,
        by: Option<DeviceId>,
    },
    /// `GitBranches`.
    Branches(AgentBranches),
    /// `PrView`.
    Pr(AgentPrView),
    /// `PrList`.
    PrRows(AgentPrRows),
    /// The host refused a source-control request before anything ran
    /// (its error's `data.reason`, the words of §8): for one that starts a
    /// job the phone gets a job that already failed with it.
    Refused(AgentJobError),
    /// `SessionReply`: `ready`, `sent`, `refused` or `failed` (§9). The
    /// core passes it on only when it answers that request whole
    /// ([`crate::agent_reply::AgentSessionReplied::answers`]); anything else
    /// is `Internal`.
    Replied(crate::agent_reply::AgentSessionReplied),
    /// `SessionMove`: `moved` (with the thread), `closed`, `refused` or
    /// `failed` (§9.1). The core passes it on only when it's whole
    /// ([`crate::agent_move::AgentSessionMoved::answers`]), its thread made
    /// to fit the phone that asked; anything else is `Internal`.
    Moved(crate::agent_move::AgentSessionMoved),
    /// `Handoff`: `opened`, `locked` or `away` (§10,
    /// [`crate::agent_handoff::AgentHandedOff`]'s constructors); any other
    /// word is `Internal`.
    HandedOff(crate::agent_handoff::AgentHandedOff),
    /// `ScriptRun`, `ScriptStop`, `ScriptOutput` (§12): the run with the
    /// lines the host gave (the core cuts them to fit the phone), its `by`
    /// the starting phone's name (`None`: this PC); `by` here is that
    /// phone's id, so the core can tell the one that asked it's `mine`.
    ScriptRun {
        run: crate::agent_scripts::AgentScriptRun,
        by: Option<DeviceId>,
    },
    /// `ScriptRuns`, newest first, each with the device that started it.
    ScriptRuns(Vec<(crate::agent_scripts::AgentScriptRun, Option<DeviceId>)>),
    /// `PrDetail` (§13).
    PrDetail(crate::agent_git::AgentPrDetail),
    /// `Places` (§15).
    Places(g7link_protocol::messages::AgentPlaces),
    /// `FolderAdd` (§15): the folder as the catalog lists it.
    FolderAdded(g7link_protocol::messages::AgentCatalogFolder),
}

/// Never prints a thumbnail's bytes.
impl std::fmt::Debug for AgentReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ok => f.write_str("Ok"),
            Self::Threads(threads) => f.debug_tuple("Threads").field(threads).finish(),
            Self::Thread(thread) => f.debug_tuple("Thread").field(thread).finish(),
            Self::Items(items) => f.debug_tuple("Items").field(items).finish(),
            Self::Sessions(sessions) => f.debug_tuple("Sessions").field(sessions).finish(),
            Self::SessionItems(items) => f.debug_tuple("SessionItems").field(items).finish(),
            Self::Export(export) => f.debug_tuple("Export").field(export).finish(),
            Self::Files(files) => f.debug_tuple("Files").field(&files.files.len()).finish(),
            Self::Commands(commands) => f.debug_tuple("Commands").field(&commands.len()).finish(),
            Self::Draft(draft) => f.debug_tuple("Draft").field(draft).finish(),
            Self::DraftSaved(saved) => f.debug_tuple("DraftSaved").field(saved).finish(),
            Self::Image(image) => f.debug_tuple("Image").field(image).finish(),
            Self::Thumb(bytes) => f.debug_struct("Thumb").field("bytes", &bytes.len()).finish(),
            Self::Duplicate => f.write_str("Duplicate"),
            Self::Turns(turns) => f.debug_tuple("Turns").field(&turns.len()).finish(),
            Self::TurnFiles(files) => f.debug_tuple("TurnFiles").field(&files.files.len()).finish(),
            Self::Patch(page) => f.debug_tuple("Patch").field(page).finish(),
            Self::Hits(hits) => f.debug_tuple("Hits").field(&hits.hits.len()).finish(),
            Self::RewindPlan(plan) => f.debug_tuple("RewindPlan").field(plan).finish(),
            Self::Found(found) => f.debug_tuple("Found").field(&found.found.len()).finish(),
            Self::Job(job) => f.debug_tuple("Job").field(job).finish(),
            Self::Git(status) => f.debug_tuple("Git").field(status).finish(),
            Self::GitPatch(page) => f.debug_tuple("GitPatch").field(page).finish(),
            Self::Review(review) => f.debug_tuple("Review").field(review).finish(),
            Self::GitJob { job, by } => {
                f.debug_struct("GitJob").field("job", job).field("by", &by.map(|d| d.short())).finish()
            }
            Self::Branches(branches) => f.debug_tuple("Branches").field(&branches.branches.len()).finish(),
            Self::Pr(view) => f.debug_tuple("Pr").field(view).finish(),
            Self::PrRows(rows) => f.debug_tuple("PrRows").field(&rows.prs.len()).finish(),
            Self::Refused(error) => f.debug_tuple("Refused").field(error).finish(),
            Self::Replied(replied) => f.debug_tuple("Replied").field(replied).finish(),
            Self::Moved(moved) => f.debug_tuple("Moved").field(moved).finish(),
            Self::HandedOff(done) => f.debug_tuple("HandedOff").field(&done.result).finish(),
            Self::ScriptRun { run, by } => {
                f.debug_struct("ScriptRun").field("run", run).field("by", &by.map(|d| d.short())).finish()
            }
            Self::ScriptRuns(runs) => f.debug_tuple("ScriptRuns").field(&runs.len()).finish(),
            Self::PrDetail(detail) => f.debug_tuple("PrDetail").field(detail).finish(),
            Self::Places(places) => f.debug_tuple("Places").field(places).finish(),
            Self::FolderAdded(folder) => f.debug_tuple("FolderAdded").field(&folder.id).finish(),
        }
    }
}

/// A thread or a session as Markdown (`docs/protocol/agents.md` §4).
#[derive(Clone, PartialEq, Eq)]
pub struct AgentExport {
    /// At most [`agent::MAX_EXPORT_BYTES`], without control characters
    /// other than newline and tab.
    pub text: String,
    /// Items were left out to fit.
    pub truncated: bool,
    /// A name to save it as: `[A-Za-z0-9._-]`, not starting with a dot.
    pub file_name: String,
}

/// Never prints the text or the name (which carries the title).
impl std::fmt::Debug for AgentExport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentExport")
            .field("bytes", &self.text.len())
            .field("truncated", &self.truncated)
            .finish_non_exhaustive()
    }
}

impl AgentExport {
    /// Within its limits: the text cleaned and cut (then `truncated`), the
    /// name made a file name.
    pub fn sanitized(self) -> Self {
        let (text, cut) = clean_agent_export(self.text);
        Self { text, truncated: self.truncated || cut, file_name: clean_export_file_name(&self.file_name) }
    }
}

/// Why the platform refused an [`AgentRequest`]; each is the protocol error
/// of the same name (`docs/protocol/agents.md` §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentFailure {
    /// The host can't be reached, or the agent isn't installed or signed in.
    Unsupported,
    /// The folder was removed, or the host refused.
    Denied,
    BadMessage,
    /// Unknown agent, folder, thread or token, or a token already answered.
    NotFound,
    /// The thread is working, or too many threads are running.
    Busy,
    Internal,
}

impl AgentFailure {
    fn code(self) -> ErrorCode {
        match self {
            Self::Unsupported => ErrorCode::Unsupported,
            Self::Denied => ErrorCode::Denied,
            Self::BadMessage => ErrorCode::BadMessage,
            Self::NotFound => ErrorCode::NotFound,
            Self::Busy => ErrorCode::Busy,
            Self::Internal => ErrorCode::Internal,
        }
    }

    pub(crate) fn reply(self, message: &str) -> Envelope {
        Envelope::error(self.code(), message)
    }
}
