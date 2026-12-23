// SPDX-License-Identifier: MPL-2.0
//! The requests a client makes, each to the part of the host that answers it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::connection::Role;
use super::hub::Caps;
use super::{Config, Host, attachments, catalog, env, scripts, source};
use crate::api::*;

pub(super) fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params).map_err(|e| RpcError::new(ErrorCode::BadRequest, e.to_string()))
}

pub(super) fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))
}

/// Methods that make or read threads beyond what is in memory: refused
/// when the thread database couldn't be opened.
const NEEDS_STORE: [&str; 6] = [
    method::THREAD_START,
    method::SESSION_CONTINUE,
    method::THREADS_SEARCH,
    method::STORE_INFO,
    method::THREAD_FORK,
    method::SESSIONS_IMPORT,
];

impl Host {
    pub(super) async fn dispatch(
        self: &Arc<Self>,
        role: &Role,
        client_id: u64,
        method_name: &str,
        params: Value,
    ) -> Result<Value, RpcError> {
        if let Role::Bridge { thread_id, generation } = role {
            return match method_name {
                method::BRIDGE_ASK => {
                    let p: BridgeAskParams = parse(params)?;
                    if p.tool_name.len() > MAX_BRIDGE_TOOL_NAME
                        || p.tool_use_id.len() > MAX_BRIDGE_TOOL_USE_ID
                    {
                        return Err(RpcError::new(ErrorCode::BadRequest, "field too long"));
                    }
                    let result = self.bridge_ask(thread_id, *generation, p).await;
                    to_value(&result)
                }
                method::BRIDGE_CANCEL => {
                    let p: BridgeCancelParams = parse(params)?;
                    self.bridge_cancel(thread_id, *generation, &p.tool_use_id);
                    Ok(json!({}))
                }
                method::BRIDGE_TOOLS => to_value(&BridgeToolsResult { phone: self.phone_offered() }),
                method::BRIDGE_PHONE => {
                    let p: BridgePhoneParams = parse(params)?;
                    if p.tool.len() > MAX_BRIDGE_TOOL_NAME || p.tool_use_id.len() > MAX_BRIDGE_TOOL_USE_ID {
                        return Err(RpcError::new(ErrorCode::BadRequest, "field too long"));
                    }
                    to_value(&self.bridge_phone(thread_id, *generation, p).await)
                }
                _ => Err(RpcError::new(ErrorCode::BadRequest, "a bridge may only ask")),
            };
        }
        let (kind, caps) = match role {
            Role::Client(kind, caps) => (*kind, *caps),
            Role::Bridge { .. } => (ClientKind::Bridge, Caps::default()),
        };
        // Whose pending images a request may use.
        let owner = client_owner(kind);
        if !self.store.has_db() && NEEDS_STORE.contains(&method_name) {
            return Err(RpcError::new(ErrorCode::Unavailable, "G7 couldn't open its thread store."));
        }
        match method_name {
            method::AGENTS_LIST => {
                let p: AgentsListParams = parse(params)?;
                let agents = self.agents(p.refresh).await;
                to_value(&AgentsListResult { agents })
            }
            method::FOLDERS_LIST => to_value(&FoldersListResult { folders: self.folders_list() }),
            method::FOLDERS_ADD => {
                let p: FoldersAddParams = parse(params)?;
                let folder = match (p.path, p.place) {
                    (Some(path), None) => self.folders_add(path, p.label).await?,
                    (None, Some(place)) => self.folders_add_place(place, p.label, p.by).await?,
                    _ => return Err(RpcError::new(ErrorCode::BadRequest, "Name a path or a place.")),
                };
                to_value(&FolderResult { folder })
            }
            method::PLACES_LIST => {
                let p: PlacesListParams = parse(params)?;
                to_value(&self.places_list(p).await?)
            }
            method::FOLDERS_REMOVE => {
                let p: FoldersRemoveParams = parse(params)?;
                self.folders_remove(&p.id).await?;
                Ok(json!({}))
            }
            method::THREADS_LIST => {
                let p: ThreadsListParams = parse(params)?;
                let threads = self.threads_list(p).iter().map(|t| t.for_client(caps.items3)).collect();
                to_value(&ThreadsListResult { threads })
            }
            method::THREAD_START => {
                let p: ThreadStartParams = parse(params)?;
                let p = self.review_start(kind, p).await?;
                if p.worktree.is_some() {
                    let mut result = self.thread_start_worktree(kind, p, owner).await?;
                    result.thread = result.thread.for_client(caps.items3);
                    return to_value(&result);
                }
                let (thread, duplicate) = self.thread_start_keyed(p, owner).await?;
                to_value(&ThreadStartResult { thread: thread.for_client(caps.items3), duplicate, job: None })
            }
            method::THREAD_SEND => {
                let p: ThreadSendParams = parse(params)?;
                let p = self.ask_params(p).await?;
                to_value(&self.thread_send(p, owner).await?)
            }
            method::THREAD_INTERRUPT => {
                let p: ThreadIdParams = parse(params)?;
                self.thread_interrupt(&p.thread_id)?;
                Ok(json!({}))
            }
            method::THREAD_READ => {
                let p: ThreadReadParams = parse(params)?;
                to_value(&self.thread_read(p, caps).await?)
            }
            method::THREAD_DELETE => {
                let p: ThreadDeleteParams = parse(params)?;
                to_value(&self.thread_delete_git(kind, p).await?)
            }
            method::THREAD_TERMINAL_COMMAND => {
                let p: ThreadIdParams = parse(params)?;
                to_value(&self.thread_terminal_command(&p.thread_id)?)
            }
            method::APPROVAL_ANSWER => {
                let p: ApprovalAnswerParams = parse(params)?;
                self.approval_answer(&p.token, p.decision, p.by, p.message)?;
                Ok(json!({}))
            }
            method::SESSIONS_LIST => {
                let p: SessionsListParams = parse(params)?;
                let limit = p.limit.map_or(MAX_SESSIONS, |l| (l as usize).clamp(1, MAX_SESSIONS));
                to_value(&SessionsListResult { sessions: self.sessions_list(limit).await })
            }
            method::SESSION_READ => {
                let p: SessionReadParams = parse(params)?;
                to_value(&self.session_read(p).await?)
            }
            method::SESSION_CONTINUE => {
                let p: SessionContinueParams = parse(params)?;
                let thread = self.session_continue(p).await?;
                to_value(&ThreadResult { thread: thread.for_client(caps.items3) })
            }
            method::SETTINGS_GET => to_value(&self.settings()),
            method::THREAD_EXPORT => {
                let p: ThreadExportParams = parse(params)?;
                to_value(&self.thread_export(p).await?)
            }
            method::SESSIONS_SET_FOLLOWING => {
                let p: SessionsSetFollowingParams = parse(params)?;
                to_value(&self.sessions_set_following(p.on).await?)
            }
            method::THREAD_CONFIGURE => {
                let p: ThreadConfigureParams = parse(params)?;
                let thread = self.thread_configure(p).await?;
                to_value(&ThreadResult { thread: thread.for_client(caps.items3) })
            }
            method::QUEUE_EDIT => {
                let p: QueueEditParams = parse(params)?;
                self.queue_edit(p)?;
                Ok(json!({}))
            }
            method::QUEUE_REMOVE => {
                let p: QueueItemParams = parse(params)?;
                self.queue_remove(p)?;
                Ok(json!({}))
            }
            method::QUEUE_SEND_NOW => {
                let p: QueueItemParams = parse(params)?;
                self.queue_send_now(p).await?;
                Ok(json!({}))
            }
            method::QUESTION_ANSWER => {
                let p: QuestionAnswerParams = parse(params)?;
                self.question_answer(p)?;
                Ok(json!({}))
            }
            method::QUESTION_DISMISS => {
                let p: QuestionDismissParams = parse(params)?;
                self.question_dismiss(&p.token, p.by)?;
                Ok(json!({}))
            }
            method::PLAN_IMPLEMENT => {
                let p: PlanImplementParams = parse(params)?;
                let thread_id = p.thread_id.clone();
                self.plan_implement(p).await?;
                self.sent_to(&thread_id);
                Ok(json!({}))
            }
            method::FILES_SEARCH => {
                let p: FilesSearchParams = parse(params)?;
                to_value(&self.files_search(p).await?)
            }
            method::COMMANDS_LIST => {
                let p: CommandsListParams = parse(params)?;
                to_value(&CommandsListResult { commands: self.commands_list(p.agent, &p.folder_id).await? })
            }
            method::IMAGE_ADD_PATH => {
                let p: ImageAddPathParams = parse(params)?;
                let images = self.image_store()?;
                let info = images.add_path(&p.path, owner).await.map_err(image_error)?;
                to_value(&ImageResult { image: image_ref(info) })
            }
            method::IMAGE_BEGIN => {
                let p: ImageBeginParams = parse(params)?;
                self.image_store()?;
                let upload = attachments::Upload::begin(&p.name, p.bytes).map_err(image_error)?;
                let id = upload.id().to_owned();
                self.lock_uploads().insert(client_id, upload);
                to_value(&ImageBeginResult { upload: id })
            }
            method::IMAGE_CHUNK => {
                let p: ImageChunkParams = parse(params)?;
                let mut uploads = self.lock_uploads();
                let upload = uploads
                    .get_mut(&client_id)
                    .filter(|u| u.id() == p.upload)
                    .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No such upload."))?;
                if let Err(e) = upload.chunk(p.seq, &p.data) {
                    uploads.remove(&client_id);
                    return Err(image_error(e));
                }
                Ok(json!({}))
            }
            method::IMAGE_END => {
                let p: ImageEndParams = parse(params)?;
                let images = self.image_store()?;
                let upload = {
                    let mut uploads = self.lock_uploads();
                    match uploads.get(&client_id) {
                        Some(u) if u.id() == p.upload => uploads.remove(&client_id),
                        _ => None,
                    }
                };
                let upload = upload.ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No such upload."))?;
                let (name, bytes) = upload.finish().map_err(image_error)?;
                let info = images.add_bytes(&name, bytes, owner).await.map_err(image_error)?;
                to_value(&ImageResult { image: image_ref(info) })
            }
            method::IMAGE_DROP => {
                let p: ImageIdParams = parse(params)?;
                self.image_store()?.drop_pending(&p.id, Some(owner)).await.map_err(image_error)?;
                Ok(json!({}))
            }
            method::IMAGE_READ => {
                let p: ImageReadParams = parse(params)?;
                to_value(&self.image_store()?.read(&p.id, p.max).await.map_err(image_error)?)
            }
            method::DRAFT_SET => {
                let p: DraftSetParams = parse(params)?;
                if p.images.len() > MAX_IMAGES {
                    return Err(RpcError::new(ErrorCode::BadRequest, "Up to 4 images go with a message."));
                }
                let mut images = Vec::with_capacity(p.images.len());
                for id in &p.images {
                    let info = self.images.as_ref().and_then(|store| store.info(id)).ok_or_else(|| {
                        RpcError::new(ErrorCode::NotFound, "That image isn't there any more.")
                    })?;
                    images.push(image_ref(info));
                }
                to_value(&DraftSetResult { rev: self.draft_set(p, images, client_id)? })
            }
            method::DRAFT_GET => {
                let p: DraftGetParams = parse(params)?;
                to_value(&DraftGetResult { draft: self.draft_get(&p.key)? })
            }
            method::HISTORY_LIST => {
                let p: HistoryListParams = parse(params)?;
                to_value(&HistoryListResult { prompts: self.history_list(p.limit) })
            }
            method::FOLDERS_SET => {
                let p: FoldersSetParams = parse(params)?;
                if p.follow_remote.is_some() {
                    source::check_may(kind, None, source::Ask::FollowRemote)?;
                }
                // A folder's scripts are typed in G7 Link on this PC, nowhere else.
                if (p.scripts.is_some() || p.phone_scripts.is_some()) && kind != ClientKind::Link {
                    return Err(RpcError::new(ErrorCode::Denied, source::DONE_ON_LINK));
                }
                to_value(&FolderResult { folder: self.folders_set(&p).await? })
            }
            method::SETTINGS_SET => {
                let p: SettingsSetParams = parse(params)?;
                to_value(&self.settings_set(p).await?)
            }
            // History (phase 3).
            method::THREAD_MARK => {
                let p: ThreadMarkParams = parse(params)?;
                let mut result = self.thread_mark(p).await?;
                for thread in &mut result.threads {
                    *thread = thread.for_client(caps.items3);
                }
                to_value(&result)
            }
            method::THREAD_RENAME => {
                let p: ThreadRenameParams = parse(params)?;
                let thread = self.thread_rename(p).await?;
                to_value(&ThreadResult { thread: thread.for_client(caps.items3) })
            }
            method::THREADS_SEARCH => {
                let p: ThreadsSearchParams = parse(params)?;
                to_value(&self.threads_search(p, client_id).await?)
            }
            method::SESSIONS_SCAN => {
                let p: SessionsScanParams = parse(params)?;
                self.hub.set(client_id, |slot| slot.scans = true);
                to_value(&self.sessions_scan(p).await?)
            }
            method::SESSIONS_IMPORT => {
                let p: SessionsImportParams = parse(params)?;
                to_value(&self.sessions_import(p).await?)
            }
            method::IMPORT_CANCEL => {
                let p: ImportCancelParams = parse(params)?;
                self.import_cancel(&p.job).await?;
                Ok(json!({}))
            }
            method::SESSION_PREVIEW => {
                let p: SessionPreviewParams = parse(params)?;
                let items = self.session_preview(p).await?;
                let items = items.iter().filter_map(|i| i.for_caps(caps.items2, caps.items3)).collect();
                to_value(&SessionPreviewResult { items })
            }
            method::STORE_INFO => to_value(&self.store_info().await?),
            method::UI_OPEN => {
                let p: ThreadIdParams = parse(params)?;
                if !self.lock_reg().threads.contains_key(&p.thread_id) {
                    return Err(RpcError::new(ErrorCode::NotFound, "No such thread."));
                }
                if self.hub.ui_open_in_link(&p.thread_id, client_id) == 0 {
                    return Err(RpcError::new(ErrorCode::Unavailable, "G7 Link isn't open."));
                }
                Ok(json!({}))
            }
            // Undo (phase 3).
            method::THREAD_TURNS => {
                let p: ThreadTurnsParams = parse(params)?;
                to_value(&ThreadTurnsResult { turns: self.thread_turns(p, kind).await? })
            }
            method::TURN_FILES => {
                let p: TurnFilesParams = parse(params)?;
                to_value(&self.turn_files(p).await?)
            }
            method::TURN_PATCH => {
                let p: TurnPatchParams = parse(params)?;
                to_value(&self.turn_patch(p).await?)
            }
            method::REWIND_PREVIEW => {
                let p: RewindPreviewParams = parse(params)?;
                to_value(&RewindPreviewResult { plan: self.rewind_preview(p, client_id, kind).await? })
            }
            method::REWIND_APPLY => {
                let p: RewindApplyParams = parse(params)?;
                let mut result = self.rewind_apply(p, client_id, kind).await?;
                result.thread = result.thread.for_client(caps.items3);
                to_value(&result)
            }
            method::REWIND_UNDO => {
                let p: RewindUndoParams = parse(params)?;
                let thread = self.rewind_undo(p, kind).await?;
                to_value(&ThreadResult { thread: thread.for_client(caps.items3) })
            }
            method::THREAD_FORK => {
                let p: ThreadForkParams = parse(params)?;
                let thread = self.thread_fork(p).await?;
                to_value(&ThreadResult { thread: thread.for_client(caps.items3) })
            }
            // Reply on the PC (0.1.21).
            method::SESSION_PLACE => {
                let p: SessionPlaceParams = parse(params)?;
                to_value(&self.session_place(&p.session_id).await?)
            }
            // Move to G7.
            method::SESSION_CLOSE => {
                let p: SessionCloseParams = parse(params)?;
                to_value(&self.session_close(kind, p).await?)
            }
            // Hand-off and the phone's camera (phase 5, wave 2).
            method::UI_HANDOFF => {
                let p: UiHandoffParams = parse(params)?;
                to_value(&self.ui_handoff(kind, p)?)
            }
            method::UI_PHOTO => {
                let p: UiPhotoParams = parse(params)?;
                to_value(&self.ui_photo(kind, client_id, p).await?)
            }
            method::UI_PHOTO_DONE => {
                let p: UiPhotoDoneParams = parse(params)?;
                self.ui_photo_done(kind, client_id, p).await?;
                Ok(json!({}))
            }
            method::UI_PHOTO_STOP => {
                self.ui_photo_stop(kind, client_id)?;
                Ok(json!({}))
            }
            // An app on the phone, for an agent.
            method::UI_PHONE_DONE => {
                let p: UiPhoneDoneParams = parse(params)?;
                self.ui_phone_done(kind, client_id, p).await?;
                Ok(json!({}))
            }
            method::UI_PHONE_STOP => {
                let p: UiPhoneStopParams = parse(params)?;
                self.ui_phone_stop(kind, &p.thread_id)?;
                Ok(json!({}))
            }
            method::UI_PHONE_HOLD => {
                let p: UiPhoneHoldParams = parse(params)?;
                self.ui_phone_hold(kind, client_id, &p.request)?;
                Ok(json!({}))
            }
            // The phone beside the PC (phase 5, wave 3).
            method::UI_BESIDE => {
                let p: UiBesideParams = parse(params)?;
                self.ui_beside(kind, p)?;
                Ok(json!({}))
            }
            m if source::METHODS.contains(&m) => self.git_call(kind, m, params).await,
            m if scripts::METHODS.contains(&m) => self.script_call(kind, m, params).await,
            method::HELLO => Err(RpcError::new(ErrorCode::BadRequest, "already said hello")),
            _ => Err(RpcError::new(ErrorCode::BadRequest, UNKNOWN_METHOD)),
        }
    }
}

/// Whose pending images a connection may use: images added through one kind
/// of client (G7 Link's page and the phones it relays, or the launcher) are
/// that kind's, so a draft's images survive a reconnect.
pub(super) fn client_owner(kind: ClientKind) -> &'static str {
    match kind {
        ClientKind::Launcher => "launcher",
        ClientKind::Link => "link",
        ClientKind::Bridge => "bridge",
        ClientKind::Cli => "cli",
        ClientKind::Test => "test",
    }
}

pub(super) fn image_error(e: attachments::ImageError) -> RpcError {
    RpcError::new(e.code(), e.message())
}

fn image_ref(info: attachments::ImageInfo) -> ImageRef {
    info.image_ref()
}

/// The image store under the data directory. `image.add_path` never opens
/// anything in the agents' own configuration or a keyring.
pub(super) fn open_images(config: &Config) -> Option<attachments::ImageStore> {
    let mut refused = vec![config.claude_home.clone(), config.codex_home.clone(), config.data_dir.clone()];
    if let Some(home) = env::lookup(&config.env, "HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        refused.push(home.join(".local/share/keyrings"));
        refused.push(home.join(".local/share/kwalletd"));
        refused.push(home.join(".claude.json"));
        refused.push(home.join(".ssh"));
        refused.push(home.join(".gnupg"));
    }
    match attachments::ImageStore::open(config.data_dir.join("images"), refused) {
        Ok(store) => Some(store),
        Err(e) => {
            tracing::warn!("couldn't open the image store: {e}");
            None
        }
    }
}

impl Host {
    pub(super) fn lock_uploads(&self) -> std::sync::MutexGuard<'_, HashMap<u64, attachments::Upload>> {
        self.uploads.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn image_store(&self) -> Result<&attachments::ImageStore, RpcError> {
        self.images
            .as_ref()
            .ok_or_else(|| RpcError::new(ErrorCode::Unavailable, "Images aren't available here."))
    }

    /// Uploads not ended in time are dropped.
    pub(super) fn drop_stale_uploads(&self) {
        self.lock_uploads().retain(|_, upload| !upload.expired());
    }

    /// `files.search` in a folder, or a thread's folder.
    async fn files_search(&self, p: FilesSearchParams) -> Result<FilesSearchResult, RpcError> {
        if p.query.len() > MAX_FILES_QUERY * 4 || p.query.chars().count() > MAX_FILES_QUERY {
            return Err(RpcError::new(ErrorCode::BadRequest, "The query is too long."));
        }
        // A worktree thread's files are in its worktree (§SC3.8).
        let folder = {
            let reg = self.lock_reg();
            let (folder_id, worktree) = match (&p.folder_id, &p.thread_id) {
                (Some(id), _) => (id.clone(), None),
                (None, Some(thread)) => {
                    let entry = reg
                        .threads
                        .get(thread)
                        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No such thread."))?;
                    let worktree = entry.info.worktree.is_some().then(|| entry.worktree_dir.clone());
                    (entry.info.folder_id.clone(), worktree)
                }
                (None, None) => {
                    return Err(RpcError::new(ErrorCode::BadRequest, "Name a folder or a thread."));
                }
            };
            match worktree {
                Some(dir) => dir
                    .filter(|d| d.is_dir())
                    .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "Its worktree is gone."))?,
                None => reg
                    .folders
                    .iter()
                    .find(|f| f.id == folder_id)
                    .map(|f| PathBuf::from(&f.path))
                    .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No such folder."))?,
            }
        };
        let found = self.files.search(&folder, &p.query, p.limit).await?;
        Ok(FilesSearchResult {
            files: found.files.into_iter().map(|h| FileHit { path: h.path, dir: h.dir }).collect(),
            more: found.more,
        })
    }

    /// `commands.list`: Claude's from its catalog and the folder's last
    /// `system/init`; Codex's skills in the folder, asked once.
    async fn commands_list(
        &self,
        agent: AgentId,
        folder_id: &str,
    ) -> Result<Vec<crate::api::Command>, RpcError> {
        let folder = {
            let reg = self.lock_reg();
            reg.folders
                .iter()
                .find(|f| f.id == folder_id)
                .map(|f| PathBuf::from(&f.path))
                .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No such folder."))?
        };
        let mut commands = match agent {
            AgentId::Claude => {
                self.probe(false).await;
                self.lock_commands().list(AgentId::Claude, folder_id)
            }
            AgentId::Codex => {
                // Asked once per folder; `commands.rs` filters them (G7's own
                // names) and adds `compact`.
                if !self.lock_commands().has_codex_skills(folder_id) {
                    let probe = self.probe(false).await[AgentId::Codex as usize].clone();
                    let Some(bin) = probe.bin.filter(|_| probe.info.ready()) else { return Ok(Vec::new()) };
                    let child_env = env::child_env(AgentId::Codex, self.config.env.iter().cloned());
                    let skills = catalog::codex_skills(&bin, &child_env, &folder).await;
                    self.lock_commands().set_codex_skills(folder_id, &skills);
                }
                self.lock_commands().list(AgentId::Codex, folder_id)
            }
        };
        commands.truncate(MAX_COMMANDS);
        Ok(commands)
    }

    /// `settings.set`: stored, announced, and keep-awake follows at once.
    async fn settings_set(&self, p: SettingsSetParams) -> Result<HostSettings, RpcError> {
        let _serial = self.folders_lock.lock().await;
        let now = self.settings();
        let settings = HostSettings {
            keep_awake: p.keep_awake.unwrap_or(now.keep_awake),
            limit_alarm: p.limit_alarm.unwrap_or(now.limit_alarm),
            ..now
        };
        if settings == now {
            return Ok(now);
        }
        self.store
            .save_settings(settings)
            .await
            .map_err(|_| RpcError::new(ErrorCode::Internal, "Couldn't save the setting."))?;
        if settings.keep_awake != now.keep_awake {
            self.keep_awake.store(settings.keep_awake, Ordering::SeqCst);
            self.awake.set_enabled(settings.keep_awake);
        }
        self.limit_alarm.store(settings.limit_alarm, Ordering::SeqCst);
        self.hub.broadcast(&Event::SettingsChanged(settings));
        Ok(settings)
    }
}
