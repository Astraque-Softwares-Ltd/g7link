// SPDX-License-Identifier: MPL-2.0
//! What the PC's core asks the platform for, once a phone's request passed its
//! checks.

use g7link_protocol::messages::AgentQuestionAnswer;

use crate::agent_history::TurnRange;

/// What a phone does to one queued message (`agent.queue`).
#[derive(Clone, PartialEq, Eq)]
pub enum QueueAction {
    /// Replace its text (cleaned, 1 to [`agent::MAX_QUEUED_TEXT_BYTES`]).
    Edit(String),
    Remove,
    /// Steer with it now when the thread works and the agent can, else
    /// start a turn with it.
    SendNow,
}

impl std::fmt::Debug for QueueAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edit(text) => f.debug_struct("Edit").field("bytes", &text.len()).finish(),
            Self::Remove => f.write_str("Remove"),
            Self::SendNow => f.write_str("SendNow"),
        }
    }
}

/// A phone's request, after the core checked the toggle, the limits and the
/// mode. Answered by [`Platform::agent_request`](crate::Platform::agent_request).
#[derive(Clone, PartialEq, Eq)]
pub enum AgentRequest {
    /// `agent.threads`: newest first, at most [`agent::MAX_THREADS`].
    Threads,
    /// `agent.threads` for a shelf (`show`: one of
    /// [`history::show`](g7link_protocol::messages::history::show)), or the
    /// next page (`before_ms`). Answered with `Threads`.
    ThreadsPage { show: Option<String>, before_ms: Option<u64> },
    /// `agent.start`. `mode` is a word of [`agent::mode`] in today's words
    /// (an old one is read as its new one); anything but `ask` comes only
    /// from a phone with `agent.control`, and the host refuses a mode the
    /// agent doesn't offer. `model`, `effort` and `images` come only from
    /// such a phone too (`model` as one argument: never a flag, no space).
    /// `custom_model`: the user typed `model` (it needn't be listed).
    /// `key`: 16 hex digits; one the thread took in the last 24 h starts nothing.
    Start {
        agent: String,
        folder: String,
        prompt: String,
        mode: String,
        model: Option<String>,
        effort: Option<String>,
        images: Vec<String>,
        custom_model: bool,
        key: Option<String>,
    },
    /// `agent.send`. `dispatch` (one of [`agent::dispatch`]) and `images`
    /// only from a phone with `agent.control`; without `dispatch` the turn
    /// must have ended. `text` may be empty with images. `key`: 16 hex
    /// digits; one the thread took in the last 24 h is answered
    /// `Duplicate` and nothing is sent.
    Send { thread: String, text: String, dispatch: Option<String>, images: Vec<String>, key: Option<String> },
    /// `agent.configure`: changes for the thread's next turn. An empty
    /// `model` or `effort` goes back to the default; `mode` is any word of
    /// [`agent::mode`] in today's words. Answered with `Thread`.
    Configure {
        thread: String,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
        custom_model: bool,
    },
    /// `agent.queue`: a change to the queued message `id` of `thread`.
    Queue { thread: String, id: String, action: QueueAction },
    /// `agent.reply` with answers, one per ask, by the asks' labels or the
    /// user's own words. Never for a secret question (the core refuses it).
    QuestionAnswer { token: String, answers: Vec<AgentQuestionAnswer> },
    /// `agent.reply` with `dismiss`: the user won't answer.
    QuestionDismiss { token: String },
    /// `agent.implement`: implement the thread's newest proposed plan
    /// (`item`) in `mode` (a word of [`agent::mode`], never `plan`); absent:
    /// the mode the folder remembers for the thread's agent, else `ask`.
    Implement { thread: String, item: String, mode: Option<String> },
    /// `agent.files`: files of a thread's folder, or of a folder, for `@`;
    /// at most `limit` (1 to [`agent::MAX_FILE_HITS`]). Paths relative to it.
    Files { thread: Option<String>, folder: Option<String>, query: String, limit: u32 },
    /// `agent.commands`: the slash commands `agent` offers in `folder`.
    Commands { agent: String, folder: String },
    /// `agent.draft.get`. Answered with `Draft`.
    DraftGet { key: String },
    /// `agent.draft.set`: store it when `rev` is the draft's (0: new).
    /// Answered with `DraftSaved`; tell the other phones with
    /// [`Node::agent_draft`](crate::Node::agent_draft).
    DraftSet { key: String, text: String, images: Vec<String>, rev: u64 },
    /// An image a phone sent on an `agent/image` stream, all its bytes (at
    /// most [`agent::MAX_IMAGE_BYTES`], not yet checked to be an image):
    /// hand it to the host's bounded decoder. `name` is a file name.
    /// Answered with `Image`.
    ImageAdd { name: String, bytes: Vec<u8> },
    /// A JPEG of image `id` no larger than `max` px a side and
    /// [`agent::MAX_THUMB_BYTES`]. Answered with `Thumb`.
    ImageThumb { id: String, max: u32 },
    /// `agent.cancel`: interrupt the running turn.
    Cancel { thread: String },
    /// `agent.read`: the newest `limit` items, or the ones before `before`;
    /// `whole`: the newest exchanges, with the steps in them left out
    /// (`AgentItems::left_out`).
    Read { thread: String, before: Option<u64>, limit: u32, whole: bool },
    /// `agent.answer`, for this time only. `message`: what the user said
    /// when denying (never with `allow`), cleaned, 1 to
    /// [`agent::MAX_DENY_MESSAGE_BYTES`]; only while this PC offers
    /// [`agent::SAY_WHY`].
    Answer { token: String, allow: bool, message: Option<String> },
    /// `agent.sessions`: sessions started on this PC outside G7 Link, at
    /// most [`agent::MAX_SESSIONS`], in the host's order.
    Sessions,
    /// `agent.session.read`: as [`Read`](Self::Read), of a session.
    SessionRead { session: String, before: Option<u64>, limit: u32, whole: bool },
    /// `agent.session.watch`: the session whose items the phone shows now
    /// (`None`: none). The core keeps the watch too; it also sends `None`
    /// when the connection ends or a toggle goes off.
    SessionWatch { session: Option<String> },
    /// `agent.session.continue`: make the session a thread started by the
    /// phone, in the mode its folder remembers for the agent (else `ask`).
    SessionContinue { session: String },
    /// `agent.export`: a thread, or a session, as Markdown (exactly one of
    /// the two; a session only with `agent_sessions` on).
    Export { thread: Option<String>, session: Option<String> },
    // ---- History and undo (`docs/protocol/agents.md` §6) ----
    /// `agent.turns`: a thread's turns, newest first, before `before`; at
    /// most `limit` (1 to 100). Answered with `Turns`.
    Turns { thread: String, before: Option<u32>, limit: u32 },
    /// `agent.diff.files`: what a turn or a range of turns changed. Answered
    /// with `TurnFiles`.
    DiffFiles { thread: String, range: TurnRange },
    /// `agent.diff.patch`: one page of a file's patch, from `offset`; the
    /// core asks again from the page's `next`, up to 1 MiB. `path` is one
    /// the diff lists: look it up, never pass it on trust. Answered with `Patch`.
    DiffPatch { thread: String, range: TurnRange, path: String, offset: Option<u64> },
    /// `agent.search` (one line, 1 to 200 bytes; `limit` 1 to 50). Answered with `Hits`.
    Search { query: String, limit: u32, cursor: Option<String>, archived: bool },
    /// `agent.mark`: 1 to 50 threads; `snooze` in the future, at most 30
    /// days ahead, or 0. Answered with `Threads`: those that changed.
    Mark {
        threads: Vec<String>,
        pinned: Option<bool>,
        archived: Option<bool>,
        unread: Option<bool>,
        snooze: Option<u64>,
    },
    /// `agent.rename`: `title` one line, 1 to 80 bytes. Answered with `Thread`.
    Rename { thread: String, title: String },
    /// `agent.fork`: from `turn`, or the latest, in the source's mode.
    /// Answered with `Thread`, the new one.
    Fork { thread: String, turn: Option<u32> },
    /// `agent.rewind.preview`: the conversation only, always. Answered with `RewindPlan`.
    RewindPreview { thread: String, turn: u32 },
    /// `agent.rewind.apply`: the conversation only (`include_later` is
    /// refused here). Answered with `Thread`.
    RewindApply { token: String, refill: bool },
    /// `agent.rewind.undo`: a rewind that put no files back. Answered with `Thread`.
    RewindUndo { thread: String },
    /// `agent.found` (`agent_sessions` on). Answered with `Found`; never a `cwd`.
    Found {
        query: Option<String>,
        agent: Option<String>,
        show: Option<String>,
        before_ms: Option<u64>,
        limit: u32,
    },
    /// `agent.found.preview` (`agent_sessions` on). Answered with `Items`,
    /// of which only `items` is read.
    FoundPreview { id: String, limit: u32 },
    /// `agent.import` (`agent_sessions` on): 1 to 50 found ids. Answered with `Job`.
    Import { ids: Vec<String> },
    /// `agent.import` with `cancel`. Answered with `Ok`.
    ImportCancel { job: String },
    // ---- Source control (`docs/protocol/agents.md` §8) ----
    /// `agent.git.status`: the thread's folder's status. Answered with `Git`.
    GitStatus { thread: String },
    /// `agent.git.patch`: the page at `offset` of a listed file's
    /// uncommitted patch (the core follows the pages up to 1 MiB). Answered
    /// with `GitPatch`.
    GitPatch { thread: String, path: String, offset: Option<u64> },
    /// `agent.git.review`: pins 1 to 200 listed paths as they are now.
    /// Answered with `Review`.
    GitReview { thread: String, paths: Vec<String> },
    /// `agent.git.commit`, after the core checked that the phone was given
    /// every file of its review whole: `paths` are that review's, `review`
    /// the host's id of it (`git.review`'s `review`). Answered with `GitJob`,
    /// or `Refused` when the host refuses before anything runs.
    GitCommit { thread: String, paths: Vec<String>, message: String, review: String },
    /// `agent.git.push` (the phone's `agent_push` is on). As `GitCommit`.
    GitPush { thread: String, remote: Option<String> },
    /// `agent.git.fetch`. As `GitCommit`.
    GitFetch { thread: String },
    /// `agent.git.branches`. Answered with `Branches`.
    GitBranches { thread: String, query: Option<String> },
    /// `agent.git.switch`: never with changes taken along (a phone can't).
    /// As `GitCommit`.
    GitSwitch { thread: String, branch: String, create: bool, track: bool },
    /// `agent.git.job`: a job as it stands. Answered with `GitJob`.
    GitJob { job: String },
    /// `agent.git.job` with `stop`. Answered with `GitJob`.
    GitStop { job: String },
    /// `agent.pr.view`. Answered with `Pr`.
    PrView { thread: String, refresh: bool },
    /// `agent.pr.create` (the phone's `agent_push` is on). As `GitCommit`.
    PrCreate { thread: String, title: String, body: String, base: Option<String>, draft: bool },
    /// `agent.pr.list`: `show` one of `pr::show`, `folder` with `folder`.
    /// Answered with `PrRows`.
    PrList { show: String, folder: Option<String>, refresh: bool },
    /// `agent.write`: "Ask <agent> to write it", `purpose` one of
    /// `git::purpose` (the host's `thread.send { purpose }`). Answered with `Thread`.
    Ask { thread: String, purpose: String },
    // ---- Reply on the PC (`docs/protocol/agents.md` §9) ----
    /// `agent.session.reply`, after the core checked that this PC offers
    /// `agent.reply`, the three toggles and the limits. `text: None` is a
    /// check: enter nothing, answer `ready` or `refused`. Otherwise enter
    /// `text` (1 to 8,192 bytes as the phone sent it, no control characters
    /// but `\n`, `\r` and `\t`: clean it and apply §9's rules first) into the
    /// session's window and press Enter. `confirm`: the nonce of an earlier
    /// `confirm` answer, only with `text`. Answered with `Replied`.
    SessionReply { session: String, text: Option<String>, confirm: Option<String> },
    /// `agent.session.move` (§9.1), after the core checked that this PC
    /// offers `agent.move`, §9's three toggles and the limits: close the
    /// session where it runs and, only once nothing has it open, continue
    /// it as a thread started by the phone that asked (as
    /// `SessionContinue`, whose host checks stay the judge). `confirm`: the
    /// nonce of an earlier `confirm` answer, §9's and shared with replies.
    /// Answered with `Moved`.
    SessionMove { session: String, confirm: Option<String> },
    // ---- Hand-off (`docs/protocol/agents.md` §10) ----
    /// `agent.handoff.open`, after the core checked the toggle and the
    /// limits: open `thread` on this PC's screen at item `seq` (the Agents
    /// page, as the host's `ui.open` does) and say it came from the phone.
    /// While the PC is locked, remember it (one, for 10 minutes) and open it
    /// at unlock. Never unlock, type or send. Answered with `HandedOff`.
    Handoff { thread: String, seq: Option<u64> },
    // ---- Project scripts (`docs/protocol/agents.md` §12) ----
    /// `agent.script.run`: run script `script` (its id) of the thread's
    /// folder, started by the phone that asked: the host gets `by` that
    /// phone, always, and checks the folder's "Phones can run these" itself.
    /// Answered with `ScriptRun`, or `Refused` with a word of
    /// `scripts::refused` (`phone_scripts_off`, `script_running`, `runs`,
    /// `no_script`, `folder_missing`).
    ScriptRun { thread: String, script: String },
    /// `agent.script.stop`, by the phone that asked. As `ScriptRun`.
    ScriptStop { run: String },
    /// `agent.script.runs`: the thread's runs, newest first. Answered with `ScriptRuns`.
    ScriptRuns { thread: String },
    /// `agent.script.output`: a run with the lines the host keeps. Answered
    /// with `ScriptRun`.
    ScriptOutput { run: String },
    // ---- Pull request detail (`docs/protocol/agents.md` §13) ----
    /// `agent.pr.detail`: the thread's branch's pull request (`thread`), or
    /// `repo`'s `number` (both or neither; the host checks it listed them).
    /// Answered with `PrDetail`.
    PrDetail { thread: Option<String>, repo: Option<String>, number: Option<u32>, refresh: bool },
    /// One page of `agent.pr.diff` from `offset` (the host's `pr.diff`):
    /// `path` as the detail listed it. Answered with `GitPatch`.
    PrDiff { repo: String, number: u32, path: String, offset: Option<u64> },
    /// `agent.write` with `purpose: "review"`: "Ask <agent> to review it",
    /// pull request `pr` (the host's `thread.send { purpose: "review", pr }`).
    /// Answered with `Thread`.
    AskReview { thread: String, pr: u32 },
    // ---- New thread in any folder (`docs/protocol/agents.md` §15) ----
    /// `agent.places`, after the core checked that this PC offers
    /// `agent.places`, the toggle and the limits: the roots for an empty
    /// `place`, else the folders in it from `offset` (the host's
    /// `places.list`). Answered with `Places`.
    Places { place: String, offset: Option<u32> },
    /// `agent.folder.add`: make the folder at `place` an agent folder (the
    /// host's `folders.add` by place, `by` the phone that asked). `ask`:
    /// the phone's `agent_folders` toggle is off, so someone at the PC
    /// approves it first (a sheet and a notification, with "Don't ask again
    /// for this phone", which turns the toggle on); the core gives the
    /// platform [`agent_places::ASK_SECS`] for that, and a refusal or no
    /// answer is `Denied`. Answered with `FolderAdded`.
    FolderAdd { place: String, ask: bool },
}

/// Never prints a prompt, text or token (protocol v0 §11).
impl std::fmt::Debug for AgentRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Threads => f.write_str("Threads"),
            Self::ThreadsPage { show, before_ms } => {
                f.debug_struct("ThreadsPage").field("show", show).field("before_ms", before_ms).finish()
            }
            Self::Start { agent, folder, mode, model, effort, images, custom_model, .. } => f
                .debug_struct("Start")
                .field("agent", agent)
                .field("folder", folder)
                .field("mode", mode)
                .field("model", model)
                .field("effort", effort)
                .field("images", &images.len())
                .field("custom_model", custom_model)
                .finish_non_exhaustive(),
            Self::Send { thread, dispatch, images, .. } => f
                .debug_struct("Send")
                .field("thread", thread)
                .field("dispatch", dispatch)
                .field("images", &images.len())
                .finish_non_exhaustive(),
            Self::Configure { thread, model, effort, mode, custom_model } => f
                .debug_struct("Configure")
                .field("thread", thread)
                .field("model", model)
                .field("effort", effort)
                .field("mode", mode)
                .field("custom_model", custom_model)
                .finish(),
            Self::Queue { thread, action, .. } => f
                .debug_struct("Queue")
                .field("thread", thread)
                .field("action", action)
                .finish_non_exhaustive(),
            Self::QuestionAnswer { answers, .. } => {
                f.debug_struct("QuestionAnswer").field("answers", answers).finish_non_exhaustive()
            }
            Self::QuestionDismiss { .. } => f.debug_struct("QuestionDismiss").finish_non_exhaustive(),
            Self::Implement { thread, mode, .. } => f
                .debug_struct("Implement")
                .field("thread", thread)
                .field("mode", mode)
                .finish_non_exhaustive(),
            Self::Files { thread, folder, limit, .. } => f
                .debug_struct("Files")
                .field("thread", thread)
                .field("folder", folder)
                .field("limit", limit)
                .finish_non_exhaustive(),
            Self::Commands { agent, folder } => {
                f.debug_struct("Commands").field("agent", agent).field("folder", folder).finish()
            }
            Self::DraftGet { .. } => f.debug_struct("DraftGet").finish_non_exhaustive(),
            Self::DraftSet { text, images, rev, .. } => f
                .debug_struct("DraftSet")
                .field("bytes", &text.len())
                .field("images", &images.len())
                .field("rev", rev)
                .finish_non_exhaustive(),
            Self::ImageAdd { bytes, .. } => {
                f.debug_struct("ImageAdd").field("bytes", &bytes.len()).finish_non_exhaustive()
            }
            Self::ImageThumb { max, .. } => {
                f.debug_struct("ImageThumb").field("max", max).finish_non_exhaustive()
            }
            Self::Cancel { thread } => f.debug_struct("Cancel").field("thread", thread).finish(),
            Self::Read { thread, before, limit, whole } => f
                .debug_struct("Read")
                .field("whole", whole)
                .field("thread", thread)
                .field("before", before)
                .field("limit", limit)
                .finish(),
            Self::Answer { allow, message, .. } => f
                .debug_struct("Answer")
                .field("allow", allow)
                .field("message_bytes", &message.as_ref().map(String::len))
                .finish_non_exhaustive(),
            Self::Sessions => f.write_str("Sessions"),
            Self::SessionRead { session, before, limit, whole } => f
                .debug_struct("SessionRead")
                .field("whole", whole)
                .field("session", session)
                .field("before", before)
                .field("limit", limit)
                .finish(),
            Self::SessionWatch { session } => {
                f.debug_struct("SessionWatch").field("session", session).finish()
            }
            Self::SessionContinue { session } => {
                f.debug_struct("SessionContinue").field("session", session).finish()
            }
            Self::Export { thread, session } => {
                f.debug_struct("Export").field("thread", thread).field("session", session).finish()
            }
            Self::Turns { thread, before, limit } => f
                .debug_struct("Turns")
                .field("thread", thread)
                .field("before", before)
                .field("limit", limit)
                .finish(),
            Self::DiffFiles { thread, range } => {
                f.debug_struct("DiffFiles").field("thread", thread).field("range", range).finish()
            }
            Self::DiffPatch { thread, range, offset, .. } => f
                .debug_struct("DiffPatch")
                .field("thread", thread)
                .field("range", range)
                .field("offset", offset)
                .finish_non_exhaustive(),
            Self::Search { limit, cursor, archived, query } => f
                .debug_struct("Search")
                .field("bytes", &query.len())
                .field("limit", limit)
                .field("paged", &cursor.is_some())
                .field("archived", archived)
                .finish(),
            Self::Mark { threads, pinned, archived, unread, snooze } => f
                .debug_struct("Mark")
                .field("threads", &threads.len())
                .field("pinned", pinned)
                .field("archived", archived)
                .field("unread", unread)
                .field("snooze", snooze)
                .finish(),
            Self::Rename { thread, .. } => {
                f.debug_struct("Rename").field("thread", thread).finish_non_exhaustive()
            }
            Self::Fork { thread, turn } => {
                f.debug_struct("Fork").field("thread", thread).field("turn", turn).finish()
            }
            Self::RewindPreview { thread, turn } => {
                f.debug_struct("RewindPreview").field("thread", thread).field("turn", turn).finish()
            }
            Self::RewindApply { refill, .. } => {
                f.debug_struct("RewindApply").field("refill", refill).finish_non_exhaustive()
            }
            Self::RewindUndo { thread } => f.debug_struct("RewindUndo").field("thread", thread).finish(),
            Self::Found { agent, show, before_ms, limit, query } => f
                .debug_struct("Found")
                .field("query_bytes", &query.as_ref().map(String::len))
                .field("agent", agent)
                .field("show", show)
                .field("before_ms", before_ms)
                .field("limit", limit)
                .finish(),
            Self::FoundPreview { id, limit } => {
                f.debug_struct("FoundPreview").field("id", id).field("limit", limit).finish()
            }
            Self::Import { ids } => f.debug_struct("Import").field("ids", &ids.len()).finish(),
            Self::ImportCancel { job } => f.debug_struct("ImportCancel").field("job", job).finish(),
            Self::GitStatus { thread } => f.debug_struct("GitStatus").field("thread", thread).finish(),
            Self::GitPatch { thread, offset, .. } => f
                .debug_struct("GitPatch")
                .field("thread", thread)
                .field("offset", offset)
                .finish_non_exhaustive(),
            Self::GitReview { thread, paths } => {
                f.debug_struct("GitReview").field("thread", thread).field("paths", &paths.len()).finish()
            }
            Self::GitCommit { thread, paths, message, review } => f
                .debug_struct("GitCommit")
                .field("thread", thread)
                .field("paths", &paths.len())
                .field("bytes", &message.len())
                .field("review", review)
                .finish(),
            Self::GitPush { thread, remote } => {
                f.debug_struct("GitPush").field("thread", thread).field("remote", remote).finish()
            }
            Self::GitFetch { thread } => f.debug_struct("GitFetch").field("thread", thread).finish(),
            Self::GitBranches { thread, query } => f
                .debug_struct("GitBranches")
                .field("thread", thread)
                .field("query_bytes", &query.as_ref().map(String::len))
                .finish(),
            Self::GitSwitch { thread, create, track, .. } => f
                .debug_struct("GitSwitch")
                .field("thread", thread)
                .field("create", create)
                .field("track", track)
                .finish_non_exhaustive(),
            Self::GitJob { job } => f.debug_struct("GitJob").field("job", job).finish(),
            Self::GitStop { job } => f.debug_struct("GitStop").field("job", job).finish(),
            Self::PrView { thread, refresh } => {
                f.debug_struct("PrView").field("thread", thread).field("refresh", refresh).finish()
            }
            Self::PrCreate { thread, body, draft, .. } => f
                .debug_struct("PrCreate")
                .field("thread", thread)
                .field("body_bytes", &body.len())
                .field("draft", draft)
                .finish_non_exhaustive(),
            Self::PrList { show, folder, refresh } => f
                .debug_struct("PrList")
                .field("show", show)
                .field("folder", folder)
                .field("refresh", refresh)
                .finish(),
            Self::Ask { thread, purpose } => {
                f.debug_struct("Ask").field("thread", thread).field("purpose", purpose).finish()
            }
            Self::SessionReply { session, text, confirm } => f
                .debug_struct("SessionReply")
                .field("session", session)
                .field("check", &text.is_none())
                .field("bytes", &text.as_ref().map(String::len))
                .field("confirm", &confirm.is_some())
                .finish(),
            Self::SessionMove { session, confirm } => f
                .debug_struct("SessionMove")
                .field("session", session)
                .field("confirm", &confirm.is_some())
                .finish(),
            Self::Handoff { thread, seq } => {
                f.debug_struct("Handoff").field("thread", thread).field("seq", seq).finish()
            }
            Self::ScriptRun { thread, script } => {
                f.debug_struct("ScriptRun").field("thread", thread).field("script", script).finish()
            }
            Self::ScriptStop { run } => f.debug_struct("ScriptStop").field("run", run).finish(),
            Self::ScriptRuns { thread } => f.debug_struct("ScriptRuns").field("thread", thread).finish(),
            Self::ScriptOutput { run } => f.debug_struct("ScriptOutput").field("run", run).finish(),
            Self::PrDetail { thread, number, refresh, .. } => f
                .debug_struct("PrDetail")
                .field("thread", thread)
                .field("number", number)
                .field("refresh", refresh)
                .finish_non_exhaustive(),
            Self::PrDiff { number, offset, .. } => f
                .debug_struct("PrDiff")
                .field("number", number)
                .field("offset", offset)
                .finish_non_exhaustive(),
            Self::AskReview { thread, pr } => {
                f.debug_struct("AskReview").field("thread", thread).field("pr", pr).finish()
            }
            // A place names folders: never printed.
            Self::Places { place, offset } => f
                .debug_struct("Places")
                .field("depth", &place.split('/').filter(|p| !p.is_empty()).count())
                .field("offset", offset)
                .finish(),
            Self::FolderAdd { ask, .. } => {
                f.debug_struct("FolderAdd").field("ask", ask).finish_non_exhaustive()
            }
        }
    }
}
