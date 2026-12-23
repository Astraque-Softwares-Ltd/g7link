// SPDX-License-Identifier: MPL-2.0
//! One typed method per call builder, for both clients.

/// Generates one typed method per call builder, async or blocking.
macro_rules! with_calls {
    ($gen:ident) => {
        $gen! {
            agents_list(refresh: bool) -> Vec<AgentInfo>;
            folders_list() -> Vec<Folder>;
            folders_add(path: String, label: Option<String>) -> Folder;
            folders_add_place(place: String, by: Option<Origin>) -> Folder;
            places_list(place: String, offset: Option<u32>) -> PlacesListResult;
            folders_remove(id: String) -> ();
            threads_list(limit: Option<u32>, before_ms: Option<u64>) -> Vec<ThreadInfo>;
            thread_start(params: ThreadStartParams) -> ThreadInfo;
            thread_send(thread_id: String, text: String, origin: Origin) -> ();
            thread_interrupt(thread_id: String) -> ();
            thread_read(params: ThreadReadParams) -> ThreadReadResult;
            thread_delete(thread_id: String) -> ();
            thread_terminal_command(thread_id: String) -> TerminalCommandResult;
            approval_answer(token: String, decision: Decision, by: By) -> ();
            approval_answer_with(params: ApprovalAnswerParams) -> ();
            subscribe(threads: ThreadSelection, deltas: bool) -> ();
            subscribe_with(params: SubscribeParams) -> ();
            unsubscribe() -> ();
            ui_viewing(thread_id: Option<String>) -> ();
            ui_viewing_with(params: UiViewingParams) -> ();
            sessions_list(limit: Option<u32>) -> Vec<Session>;
            session_read(params: SessionReadParams) -> SessionReadResult;
            session_watch(session_id: Option<String>) -> ();
            session_continue(params: SessionContinueParams) -> ThreadInfo;
            thread_export(params: ThreadExportParams) -> ThreadExportResult;
            settings_get() -> HostSettings;
            sessions_set_following(on: bool) -> HostSettings;
            thread_send_with(params: ThreadSendParams) -> ThreadSendResult;
            thread_configure(params: ThreadConfigureParams) -> ThreadInfo;
            queue_edit(params: QueueEditParams) -> ();
            queue_remove(params: QueueItemParams) -> ();
            queue_send_now(params: QueueItemParams) -> ();
            question_answer(params: QuestionAnswerParams) -> ();
            question_dismiss(token: String, by: By) -> ();
            plan_implement(params: PlanImplementParams) -> ();
            files_search(params: FilesSearchParams) -> FilesSearchResult;
            commands_list(agent: AgentId, folder_id: String) -> Vec<crate::api::Command>;
            image_add_path(path: String) -> ImageRef;
            image_begin(name: String, bytes: u32) -> String;
            image_chunk(params: ImageChunkParams) -> ();
            image_end(upload: String) -> ImageRef;
            image_drop(id: String) -> ();
            image_read(id: String, max: u16) -> ImageReadResult;
            draft_set(params: DraftSetParams) -> u64;
            draft_get(key: String) -> Option<Draft>;
            history_list(limit: Option<u32>) -> Vec<String>;
            folders_set(id: String, mcp: bool) -> Folder;
            settings_set(params: SettingsSetParams) -> HostSettings;
            threads_list_with(params: ThreadsListParams) -> Vec<ThreadInfo>;
            folders_set_with(params: FoldersSetParams) -> Folder;
            thread_start_with(params: ThreadStartParams) -> ThreadStartResult;
            thread_mark(params: ThreadMarkParams) -> ThreadMarkResult;
            thread_rename(params: ThreadRenameParams) -> ThreadInfo;
            threads_search(params: ThreadsSearchParams) -> ThreadsSearchResult;
            sessions_scan(params: SessionsScanParams) -> SessionsScanResult;
            sessions_import(ids: Vec<String>, by: By) -> SessionsImportResult;
            import_cancel(job: String) -> ();
            session_preview(id: String, limit: Option<u32>) -> Vec<Item>;
            store_info() -> StoreInfo;
            ui_open(thread_id: String) -> ();
            ui_presence(params: UiPresenceParams) -> ();
            thread_turns(params: ThreadTurnsParams) -> Vec<TurnInfo>;
            turn_files(params: TurnFilesParams) -> TurnFilesResult;
            turn_patch(params: TurnPatchParams) -> TurnPatchResult;
            rewind_preview(params: RewindPreviewParams) -> RewindPlan;
            rewind_apply(params: RewindApplyParams) -> RewindApplyResult;
            rewind_undo(thread_id: String, by: By) -> ThreadInfo;
            thread_fork(params: ThreadForkParams) -> ThreadInfo;
            git_status(params: GitStatusParams) -> GitStatus;
            git_patch(params: GitPatchParams) -> GitPatchResult;
            git_review(params: GitReviewParams) -> GitReviewResult;
            git_commit(params: GitCommitParams) -> Job;
            git_push(params: GitPushParams) -> Job;
            git_fetch(params: GitFetchParams) -> Job;
            git_branches(params: GitBranchesParams) -> GitBranchesResult;
            git_switch(params: GitSwitchParams) -> Job;
            git_job(job: String) -> Job;
            git_stop(params: GitJobParams) -> Job;
            thread_delete_with(params: ThreadDeleteParams) -> ThreadDeleteResult;
            worktree_list(folder_id: Option<String>) -> Vec<Worktree>;
            worktree_remove(params: WorktreeRemoveParams) -> WorktreeRemoveResult;
            gh_status(refresh: bool) -> GhState;
            pr_view(params: PrViewParams) -> PrViewResult;
            pr_create(params: PrCreateParams) -> Job;
            pr_merge(params: PrMergeParams) -> Job;
            pr_ready(params: PrReadyParams) -> Option<PrInfo>;
            pr_methods(thread_id: String) -> PrMethodsResult;
            pr_list(params: PrListParams) -> PrListResult;
            session_place(session_id: String) -> SessionPlaceResult;
            session_close(params: SessionCloseParams) -> SessionCloseResult;
            ui_handoff(params: UiHandoffParams) -> u32;
            ui_photo(by: By) -> UiPhotoResult;
            ui_photo_done(params: UiPhotoDoneParams) -> ();
            ui_photo_stop() -> ();
            ui_phone_done(params: UiPhoneDoneParams) -> ();
            ui_phone_stop(thread_id: String) -> ();
            ui_phone_hold(request: String) -> ();
            ui_beside(params: UiBesideParams) -> ();
            script_run(params: ScriptRunParams) -> ScriptRun;
            script_stop(params: ScriptStopParams) -> ScriptRun;
            script_runs(thread_id: String) -> Vec<ScriptRun>;
            script_output(params: ScriptOutputParams) -> ScriptRun;
            pr_detail(params: PrDetailParams) -> PrDetailResult;
            pr_diff(params: PrDiffParams) -> GitPatchResult;
        }
    };
}

macro_rules! async_methods {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            pub async fn $name(&self, $($arg: $ty),*) -> Result<$ret, ClientError> {
                self.run(calls::$name($($arg),*)).await
            }
        )*
    };
}

macro_rules! blocking_methods {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            pub fn $name(&mut self, $($arg: $ty),*) -> Result<$ret, ClientError> {
                self.run(calls::$name($($arg),*))
            }
        )*
    };
}
