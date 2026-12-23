// SPDX-License-Identifier: MPL-2.0
//! Builders for every method of §2.3 except `hello` and the bridge's.

use super::*;

pub fn agents_list(refresh: bool) -> Call<Vec<AgentInfo>> {
    Call::new(method::AGENTS_LIST, &AgentsListParams { refresh }, |v| {
        parse_as::<AgentsListResult>(v).map(|r| r.agents)
    })
}

pub fn folders_list() -> Call<Vec<Folder>> {
    Call::new(method::FOLDERS_LIST, &Empty {}, |v| parse_as::<FoldersListResult>(v).map(|r| r.folders))
}

pub fn folders_add(path: String, label: Option<String>) -> Call<Folder> {
    let params = FoldersAddParams { path: Some(path), label, place: None, by: None };
    Call::new(method::FOLDERS_ADD, &params, |v| parse_as::<FolderResult>(v).map(|r| r.folder))
}

/// Adds a place from [`places_list`]: the same rules as a phone's choice;
/// `by` names the phone that chose it, so the PC is told.
pub fn folders_add_place(place: String, by: Option<Origin>) -> Call<Folder> {
    let params = FoldersAddParams { path: None, label: None, place: Some(place), by };
    Call::new(method::FOLDERS_ADD, &params, |v| parse_as::<FolderResult>(v).map(|r| r.folder))
}

/// The roots for an empty `place`, else one page of the folders in it.
pub fn places_list(place: String, offset: Option<u32>) -> Call<PlacesListResult> {
    Call::new(method::PLACES_LIST, &PlacesListParams { place, offset }, parse_as)
}

pub fn folders_remove(id: String) -> Call<()> {
    Call::new(method::FOLDERS_REMOVE, &FoldersRemoveParams { id }, unit)
}

pub fn threads_list(limit: Option<u32>, before_ms: Option<u64>) -> Call<Vec<ThreadInfo>> {
    threads_list_with(ThreadsListParams { limit, before_ms, show: None })
}

/// `threads.list` with every field; `show` only to a host that offers `cap::HISTORY`.
pub fn threads_list_with(params: ThreadsListParams) -> Call<Vec<ThreadInfo>> {
    Call::new(method::THREADS_LIST, &params, |v| parse_as::<ThreadsListResult>(v).map(|r| r.threads))
}

pub fn thread_start(params: ThreadStartParams) -> Call<ThreadInfo> {
    Call::new(method::THREAD_START, &params, |v| parse_as::<ThreadResult>(v).map(|r| r.thread))
}

pub fn thread_send(thread_id: String, text: String, origin: Origin) -> Call<()> {
    Call::new(method::THREAD_SEND, &ThreadSendParams::new(thread_id, text, origin), unit)
}

pub fn thread_interrupt(thread_id: String) -> Call<()> {
    Call::new(method::THREAD_INTERRUPT, &ThreadIdParams { thread_id }, unit)
}

pub fn thread_read(params: ThreadReadParams) -> Call<ThreadReadResult> {
    Call::new(method::THREAD_READ, &params, parse_as)
}

pub fn thread_delete(thread_id: String) -> Call<()> {
    Call::new(method::THREAD_DELETE, &ThreadIdParams { thread_id }, unit)
}

pub fn thread_terminal_command(thread_id: String) -> Call<TerminalCommandResult> {
    Call::new(method::THREAD_TERMINAL_COMMAND, &ThreadIdParams { thread_id }, parse_as)
}

pub fn approval_answer(token: String, decision: Decision, by: By) -> Call<()> {
    Call::new(method::APPROVAL_ANSWER, &ApprovalAnswerParams { token, decision, by, message: None }, unit)
}

/// `approval.answer` with every field: a denial with the user's words.
/// Send `message` only to a host that offers [`cap::DENY_MESSAGE`].
pub fn approval_answer_with(params: ApprovalAnswerParams) -> Call<()> {
    Call::new(method::APPROVAL_ANSWER, &params, unit)
}

pub fn subscribe(threads: ThreadSelection, deltas: bool) -> Call<()> {
    Call::new(method::SUBSCRIBE, &SubscribeParams { threads, deltas, sessions: false }, unit)
}

/// `subscribe` with every field, `sessions` included.
pub fn subscribe_with(params: SubscribeParams) -> Call<()> {
    Call::new(method::SUBSCRIBE, &params, unit)
}

pub fn unsubscribe() -> Call<()> {
    Call::new(method::UNSUBSCRIBE, &Empty {}, unit)
}

pub fn ui_viewing(thread_id: Option<String>) -> Call<()> {
    Call::new(method::UI_VIEWING, &UiViewingParams { thread_id, session_id: None }, unit)
}

/// `ui.viewing` with every field, `session_id` included.
pub fn ui_viewing_with(params: UiViewingParams) -> Call<()> {
    Call::new(method::UI_VIEWING, &params, unit)
}

pub fn sessions_list(limit: Option<u32>) -> Call<Vec<Session>> {
    Call::new(method::SESSIONS_LIST, &SessionsListParams { limit }, |v| {
        parse_as::<SessionsListResult>(v).map(|r| r.sessions)
    })
}

pub fn session_read(params: SessionReadParams) -> Call<SessionReadResult> {
    Call::new(method::SESSION_READ, &params, parse_as)
}

pub fn session_watch(session_id: Option<String>) -> Call<()> {
    Call::new(method::SESSION_WATCH, &SessionWatchParams { session_id }, unit)
}

pub fn session_continue(params: SessionContinueParams) -> Call<ThreadInfo> {
    Call::new(method::SESSION_CONTINUE, &params, |v| parse_as::<ThreadResult>(v).map(|r| r.thread))
}

pub fn thread_export(params: ThreadExportParams) -> Call<ThreadExportResult> {
    Call::new(method::THREAD_EXPORT, &params, parse_as)
}

pub fn settings_get() -> Call<HostSettings> {
    Call::new(method::SETTINGS_GET, &Empty {}, parse_as)
}

/// Turns following sessions started outside G7 on or off; the new settings.
pub fn sessions_set_following(on: bool) -> Call<HostSettings> {
    Call::new(method::SESSIONS_SET_FOLLOWING, &SessionsSetFollowingParams { on }, parse_as)
}

// ---- Control (phase 2): only to a host that offers `cap::CONTROL` ----

/// `thread.send` with every field: steer or queue, images, settings.
pub fn thread_send_with(params: ThreadSendParams) -> Call<ThreadSendResult> {
    Call::new(method::THREAD_SEND, &params, parse_as)
}

pub fn thread_configure(params: ThreadConfigureParams) -> Call<ThreadInfo> {
    Call::new(method::THREAD_CONFIGURE, &params, |v| parse_as::<ThreadResult>(v).map(|r| r.thread))
}

pub fn queue_edit(params: QueueEditParams) -> Call<()> {
    Call::new(method::QUEUE_EDIT, &params, unit)
}

pub fn queue_remove(params: QueueItemParams) -> Call<()> {
    Call::new(method::QUEUE_REMOVE, &params, unit)
}

pub fn queue_send_now(params: QueueItemParams) -> Call<()> {
    Call::new(method::QUEUE_SEND_NOW, &params, unit)
}

pub fn question_answer(params: QuestionAnswerParams) -> Call<()> {
    Call::new(method::QUESTION_ANSWER, &params, unit)
}

pub fn question_dismiss(token: String, by: By) -> Call<()> {
    Call::new(method::QUESTION_DISMISS, &QuestionDismissParams { token, by }, unit)
}

pub fn plan_implement(params: PlanImplementParams) -> Call<()> {
    Call::new(method::PLAN_IMPLEMENT, &params, unit)
}

pub fn files_search(params: FilesSearchParams) -> Call<FilesSearchResult> {
    Call::new(method::FILES_SEARCH, &params, parse_as)
}

pub fn commands_list(agent: AgentId, folder_id: String) -> Call<Vec<crate::api::Command>> {
    Call::new(method::COMMANDS_LIST, &CommandsListParams { agent, folder_id }, |v| {
        parse_as::<CommandsListResult>(v).map(|r| r.commands)
    })
}

/// A picture on this PC, by path (PC clients only).
pub fn image_add_path(path: String) -> Call<ImageRef> {
    Call::new(method::IMAGE_ADD_PATH, &ImageAddPathParams { path }, |v| {
        parse_as::<ImageResult>(v).map(|r| r.image)
    })
}

/// Starts an upload of `bytes`; its id.
pub fn image_begin(name: String, bytes: u32) -> Call<String> {
    Call::new(method::IMAGE_BEGIN, &ImageBeginParams { name, bytes }, |v| {
        parse_as::<ImageBeginResult>(v).map(|r| r.upload)
    })
}

pub fn image_chunk(params: ImageChunkParams) -> Call<()> {
    Call::new(method::IMAGE_CHUNK, &params, unit)
}

pub fn image_end(upload: String) -> Call<ImageRef> {
    Call::new(method::IMAGE_END, &ImageEndParams { upload }, |v| parse_as::<ImageResult>(v).map(|r| r.image))
}

pub fn image_drop(id: String) -> Call<()> {
    Call::new(method::IMAGE_DROP, &ImageIdParams { id }, unit)
}

pub fn image_read(id: String, max: u16) -> Call<ImageReadResult> {
    Call::new(method::IMAGE_READ, &ImageReadParams { id, max }, parse_as)
}

/// The draft's new `rev`; a `CONFLICT` error carries the stored draft
/// ([`RpcError::conflict_draft`]).
pub fn draft_set(params: DraftSetParams) -> Call<u64> {
    Call::new(method::DRAFT_SET, &params, |v| parse_as::<DraftSetResult>(v).map(|r| r.rev))
}

pub fn draft_get(key: String) -> Call<Option<Draft>> {
    Call::new(method::DRAFT_GET, &DraftGetParams { key }, |v| parse_as::<DraftGetResult>(v).map(|r| r.draft))
}

/// Prompts sent from this PC, newest first (PC clients only).
pub fn history_list(limit: Option<u32>) -> Call<Vec<String>> {
    Call::new(method::HISTORY_LIST, &HistoryListParams { limit }, |v| {
        parse_as::<HistoryListResult>(v).map(|r| r.prompts)
    })
}

/// A folder's MCP switch (PC clients only).
pub fn folders_set(id: String, mcp: bool) -> Call<Folder> {
    folders_set_with(FoldersSetParams { id, mcp: Some(mcp), ..FoldersSetParams::default() })
}

/// `folders.set` with every field (PC clients only); `checkpoints` only
/// to a host that offers `cap::UNDO`.
pub fn folders_set_with(params: FoldersSetParams) -> Call<Folder> {
    Call::new(method::FOLDERS_SET, &params, |v| parse_as::<FolderResult>(v).map(|r| r.folder))
}

/// Changes host settings (PC clients only); the new settings.
pub fn settings_set(params: SettingsSetParams) -> Call<HostSettings> {
    Call::new(method::SETTINGS_SET, &params, parse_as)
}

// ---- History (phase 3): only to a host that offers `cap::HISTORY` ----

/// `thread.start` with its whole result: whether its `key` was taken
/// already, and the job of a new worktree.
pub fn thread_start_with(params: ThreadStartParams) -> Call<ThreadStartResult> {
    let worktree = params.worktree.is_some();
    let call = Call::new(method::THREAD_START, &params, parse_as);
    if worktree { Call { timeout: WORKTREE_REQUEST_TIMEOUT, ..call } } else { call }
}

/// The threads as they are now, and those left unarchived because they run.
pub fn thread_mark(params: ThreadMarkParams) -> Call<ThreadMarkResult> {
    Call::new(method::THREAD_MARK, &params, parse_as)
}

pub fn thread_rename(params: ThreadRenameParams) -> Call<ThreadInfo> {
    Call::new(method::THREAD_RENAME, &params, |v| parse_as::<ThreadResult>(v).map(|r| r.thread))
}

pub fn threads_search(params: ThreadsSearchParams) -> Call<ThreadsSearchResult> {
    Call::new(method::THREADS_SEARCH, &params, parse_as)
}

/// Starts or continues the scan; answers at once with what was found so far.
pub fn sessions_scan(params: SessionsScanParams) -> Call<SessionsScanResult> {
    Call::new(method::SESSIONS_SCAN, &params, parse_as)
}

pub fn sessions_import(ids: Vec<String>, by: By) -> Call<SessionsImportResult> {
    Call::new(method::SESSIONS_IMPORT, &SessionsImportParams { ids, by }, parse_as)
}

pub fn import_cancel(job: String) -> Call<()> {
    Call::new(method::IMPORT_CANCEL, &ImportCancelParams { job }, unit)
}

/// A session's newest messages, before bringing it in.
pub fn session_preview(id: String, limit: Option<u32>) -> Call<Vec<Item>> {
    Call::new(method::SESSION_PREVIEW, &SessionPreviewParams { id, limit }, |v| {
        parse_as::<SessionPreviewResult>(v).map(|r| r.items)
    })
}

/// Asks G7 Link to show a thread; `UNAVAILABLE` when G7 Link isn't connected.
pub fn ui_open(thread_id: String) -> Call<()> {
    Call::new(method::UI_OPEN, &ThreadIdParams { thread_id }, unit)
}

/// G7 Link says who is at this PC and what its phones show (G7 Link
/// only; `DENIED` to anyone else). Only to a host that offers `cap::PRESENCE`.
pub fn ui_presence(params: UiPresenceParams) -> Call<()> {
    Call::new(method::UI_PRESENCE, &params, unit)
}

/// The size of what the host keeps (PC clients only).
pub fn store_info() -> Call<StoreInfo> {
    Call::new(method::STORE_INFO, &Empty {}, parse_as)
}

// ---- Undo (phase 3): only to a host that offers `cap::UNDO` ----

/// Newest first.
pub fn thread_turns(params: ThreadTurnsParams) -> Call<Vec<TurnInfo>> {
    Call::new(method::THREAD_TURNS, &params, |v| parse_as::<ThreadTurnsResult>(v).map(|r| r.turns))
}

pub fn turn_files(params: TurnFilesParams) -> Call<TurnFilesResult> {
    Call::new(method::TURN_FILES, &params, parse_as).slow()
}

pub fn turn_patch(params: TurnPatchParams) -> Call<TurnPatchResult> {
    Call::new(method::TURN_PATCH, &params, parse_as).slow()
}

/// What a rewind would do; nothing changes yet.
pub fn rewind_preview(params: RewindPreviewParams) -> Call<RewindPlan> {
    Call::new(method::REWIND_PREVIEW, &params, |v| parse_as::<RewindPreviewResult>(v).map(|r| r.plan)).slow()
}

pub fn rewind_apply(params: RewindApplyParams) -> Call<RewindApplyResult> {
    Call::new(method::REWIND_APPLY, &params, parse_as).slow()
}

pub fn rewind_undo(thread_id: String, by: By) -> Call<ThreadInfo> {
    Call::new(method::REWIND_UNDO, &RewindUndoParams { thread_id, by }, |v| {
        parse_as::<ThreadResult>(v).map(|r| r.thread)
    })
    .slow()
}

/// The new thread.
pub fn thread_fork(params: ThreadForkParams) -> Call<ThreadInfo> {
    Call::new(method::THREAD_FORK, &params, |v| parse_as::<ThreadResult>(v).map(|r| r.thread))
}

// ---- Source control (phase 4): only to a host that offers `cap::GIT` ----

/// Read now; never an error for a folder that isn't a repository.
pub fn git_status(params: GitStatusParams) -> Call<GitStatus> {
    Call::new(method::GIT_STATUS, &params, |v| parse_as::<GitStatusResult>(v).map(|r| r.status)).slow()
}

pub fn git_patch(params: GitPatchParams) -> Call<GitPatchResult> {
    Call::new(method::GIT_PATCH, &params, parse_as).slow()
}

pub fn git_review(params: GitReviewParams) -> Call<GitReviewResult> {
    Call::new(method::GIT_REVIEW, &params, parse_as).slow()
}

/// The job, running; `git.progress` follows it.
pub fn git_commit(params: GitCommitParams) -> Call<Job> {
    Call::new(method::GIT_COMMIT, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job)).slow()
}

pub fn git_push(params: GitPushParams) -> Call<Job> {
    Call::new(method::GIT_PUSH, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job)).slow()
}

pub fn git_fetch(params: GitFetchParams) -> Call<Job> {
    Call::new(method::GIT_FETCH, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job)).slow()
}

pub fn git_branches(params: GitBranchesParams) -> Call<GitBranchesResult> {
    Call::new(method::GIT_BRANCHES, &params, parse_as).slow()
}

pub fn git_switch(params: GitSwitchParams) -> Call<Job> {
    Call::new(method::GIT_SWITCH, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job)).slow()
}

/// The job with every line kept; `NOT_FOUND` once forgotten.
pub fn git_job(job: String) -> Call<Job> {
    Call::new(method::GIT_JOB, &GitJobParams { job, by: None }, |v| {
        parse_as::<GitJobResult>(v).map(|r| r.job)
    })
}

/// Stops a running commit or push; the job as it is.
pub fn git_stop(params: GitJobParams) -> Call<Job> {
    Call::new(method::GIT_STOP, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job))
}

/// `thread.delete` with "Also remove its worktree".
pub fn thread_delete_with(params: ThreadDeleteParams) -> Call<ThreadDeleteResult> {
    Call::new(method::THREAD_DELETE, &params, parse_as).slow()
}

/// G7's worktrees (PC clients only).
pub fn worktree_list(folder_id: Option<String>) -> Call<Vec<Worktree>> {
    Call::new(method::WORKTREE_LIST, &WorktreeListParams { folder_id }, |v| {
        parse_as::<WorktreeListResult>(v).map(|r| r.worktrees)
    })
    .slow()
}

/// G7 Link on this PC only.
pub fn worktree_remove(params: WorktreeRemoveParams) -> Call<WorktreeRemoveResult> {
    Call::new(method::WORKTREE_REMOVE, &params, parse_as).slow()
}

pub fn gh_status(refresh: bool) -> Call<GhState> {
    Call::new(method::GH_STATUS, &GhStatusParams { refresh }, parse_as).slow()
}

pub fn pr_view(params: PrViewParams) -> Call<PrViewResult> {
    Call::new(method::PR_VIEW, &params, parse_as).slow()
}

pub fn pr_create(params: PrCreateParams) -> Call<Job> {
    Call::new(method::PR_CREATE, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job)).slow()
}

/// G7 Link on this PC only.
pub fn pr_merge(params: PrMergeParams) -> Call<Job> {
    Call::new(method::PR_MERGE, &params, |v| parse_as::<GitJobResult>(v).map(|r| r.job)).slow()
}

/// G7 Link on this PC only; the pull request read again.
pub fn pr_ready(params: PrReadyParams) -> Call<Option<PrInfo>> {
    Call::new(method::PR_READY, &params, |v| parse_as::<PrReadyResult>(v).map(|r| r.pr)).slow()
}

/// G7 Link on this PC only.
pub fn pr_methods(thread_id: String) -> Call<PrMethodsResult> {
    Call::new(method::PR_METHODS, &ThreadIdParams { thread_id }, parse_as).slow()
}

pub fn pr_list(params: PrListParams) -> Call<PrListResult> {
    Call::new(method::PR_LIST, &params, parse_as).slow()
}

// ---- Reply on the PC (0.1.21): only to a host that offers `cap::PLACE` ----

/// Where a followed session runs now, for entering a reply on this PC.
/// Host-local: never send the answer on.
pub fn session_place(session_id: String) -> Call<SessionPlaceResult> {
    Call::new(method::SESSION_PLACE, &SessionPlaceParams { session_id }, parse_as)
}

// ---- Move to G7: only to a host that offers `cap::MOVE` ----

/// Ends the process a followed session runs in with one SIGTERM, if it
/// is still `pid` started at `start_ticks`, in a terminal, idle, and the
/// session could be continued afterwards; waits up to [`CLOSE_WAIT_MS`]
/// for it to exit. G7 Link on this PC only (`DENIED` to anyone else).
pub fn session_close(params: SessionCloseParams) -> Call<SessionCloseResult> {
    Call::new(method::SESSION_CLOSE, &params, parse_as)
}

// ---- Hand-off and the phone's camera (phase 5, wave 2) ----

/// Asks G7 Link to continue a thread on a phone (a launcher or G7 Link;
/// `DENIED` to anyone else); how many G7 Link connections it went to.
/// Only to a host that offers `cap::HANDOFF`.
pub fn ui_handoff(params: UiHandoffParams) -> Call<u32> {
    Call::new(method::UI_HANDOFF, &params, |v| parse_as::<UiHandoffResult>(v).map(|r| r.sent))
}

/// One photo from a phone's camera, through G7 Link (the launcher only;
/// `UNAVAILABLE` without G7 Link, `BUSY` while another is on its way).
/// Waits [`PHOTO_CALL_MS`]. Only to a host that offers `cap::PHOTO`.
pub fn ui_photo(by: By) -> Call<UiPhotoResult> {
    Call {
        timeout: Duration::from_millis(PHOTO_CALL_MS),
        ..Call::new(method::UI_PHOTO, &UiPhotoParams { by }, parse_as)
    }
}

/// G7 Link answers a `ui.photo` event (G7 Link only, on the connection
/// that got it).
pub fn ui_photo_done(params: UiPhotoDoneParams) -> Call<()> {
    Call::new(method::UI_PHOTO_DONE, &params, unit)
}

/// The launcher stops the photo it asked for (on the connection that
/// asked): its `ui.photo` answers `cancelled`. Nothing waiting: a no-op.
/// `DENIED` to anyone else.
pub fn ui_photo_stop() -> Call<()> {
    Call::new(method::UI_PHOTO_STOP, &Empty {}, unit)
}

// ---- An app on the phone, for an agent: only to a host that offers `cap::PHONE_USE` ----

/// G7 Link answers a `ui.phone` event (G7 Link only, on the connection
/// that got it).
pub fn ui_phone_done(params: UiPhoneDoneParams) -> Call<()> {
    Call::new(method::UI_PHONE_DONE, &params, unit)
}

/// The user stopped a thread's agent using an app on the phone (G7 Link only).
pub fn ui_phone_stop(thread_id: String) -> Call<()> {
    Call::new(method::UI_PHONE_STOP, &UiPhoneStopParams { thread_id }, unit)
}

/// The user took the app over: `request` is answered once they give it
/// back (G7 Link only, on the connection that got it).
pub fn ui_phone_hold(request: String) -> Call<()> {
    Call::new(method::UI_PHONE_HOLD, &UiPhoneHoldParams { request }, unit)
}

// ---- The phone beside the PC (phase 5, wave 3) ----

/// G7 Link shows `pane` on the phone that shows the thread beside this
/// PC: the host sends the `ui.beside` event to G7 Link's connections
/// that said `cap::BESIDE`. G7 Link only; `NOT_FOUND` unless that phone
/// shows that thread (G7 Link's `ui.presence`). Only to a host that
/// offers `cap::BESIDE`.
pub fn ui_beside(params: UiBesideParams) -> Call<()> {
    Call::new(method::UI_BESIDE, &params, unit)
}

// ---- Project scripts (phase 6): only to a host that offers `cap::SCRIPTS` ----

/// A person starts one of the thread's folder's scripts: the run,
/// running (or `failed` with `error.reason: "spawn"`); `script.progress` follows it.
pub fn script_run(params: ScriptRunParams) -> Call<ScriptRun> {
    Call::new(method::SCRIPT_RUN, &params, |v| parse_as::<ScriptRunResult>(v).map(|r| r.run))
}

/// Stops a running run (`TERM`, then `KILL` after [`RUN_STOP_GRACE_MS`]); the run as it is.
pub fn script_stop(params: ScriptStopParams) -> Call<ScriptRun> {
    Call::new(method::SCRIPT_STOP, &params, |v| parse_as::<ScriptRunResult>(v).map(|r| r.run))
}

/// A thread's runs, newest first, without their lines.
pub fn script_runs(thread_id: String) -> Call<Vec<ScriptRun>> {
    Call::new(method::SCRIPT_RUNS, &ScriptRunsParams { thread_id }, |v| {
        parse_as::<ScriptRunsResult>(v).map(|r| r.runs)
    })
}

/// A run with its kept lines numbered `from` and later; `NOT_FOUND` once forgotten.
pub fn script_output(params: ScriptOutputParams) -> Call<ScriptRun> {
    Call::new(method::SCRIPT_OUTPUT, &params, |v| parse_as::<ScriptRunResult>(v).map(|r| r.run))
}

// ---- Pull request detail (phase 6): only to a host that offers `cap::PR_DETAIL` ----

/// A pull request's description, files, checks and comments: read-only.
pub fn pr_detail(params: PrDetailParams) -> Call<PrDetailResult> {
    Call::new(method::PR_DETAIL, &params, parse_as).slow()
}

/// One page of a file's part of a pull request's diff.
pub fn pr_diff(params: PrDiffParams) -> Call<GitPatchResult> {
    Call::new(method::PR_DIFF, &params, parse_as).slow()
}
