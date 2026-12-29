// SPDX-License-Identifier: GPL-3.0-or-later
//! Phones' requests, and the sessions phones follow.

use std::collections::HashMap;

use g7_agents::{
    api::{
        self, AgentId, ApprovalAnswerParams, Decision, Dispatch, Draft, DraftSetParams, ErrorCode, Event,
        ExportFormat, FilesSearchParams, ImageRef, Mode, Origin, PlanImplementParams, QuestionAnswerParams,
        QueueEditParams, QueueItemParams, SessionContinueParams, SessionReadParams, ThreadConfigureParams,
        ThreadExportParams, ThreadExportResult, ThreadReadParams, ThreadSendParams, ThreadStartParams,
    },
    client::{self, Client, ClientError},
};
use g7link_core::{
    AgentCommand, AgentDraft, AgentDraftSaved, AgentExport, AgentFailure, AgentFileHit, AgentFiles,
    AgentItems, AgentReply, AgentRequest, AgentSessionItems, DeviceId, QueueAction, agent,
};

use super::*;
use crate::core_host;

// ---- Phones following a session ----

/// One extra host connection that watches a session for phones.
#[derive(Debug)]
pub(super) struct WatchConn {
    pub(super) session: String,
    pub(super) generation: u64,
    pub(super) task: Option<tokio::task::AbortHandle>,
}

/// What a phone's watch needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WatchPlan {
    /// It already watches that session.
    Have,
    /// Another phone's connection watches it.
    Share,
    /// A new connection is needed and allowed.
    Open,
    /// Two connections are in use for other sessions.
    Busy,
}

/// The sessions phones follow: at most [`PHONE_WATCHES`] connections, shared
/// by phones following the same session.
#[derive(Debug, Default)]
pub(super) struct PhoneWatches {
    pub(super) conns: Vec<WatchConn>,
    pub(super) by_phone: HashMap<DeviceId, String>,
}

impl PhoneWatches {
    pub(super) fn plan(&self, phone: &DeviceId, session: &str) -> WatchPlan {
        if self.by_phone.get(phone).is_some_and(|s| s == session) {
            WatchPlan::Have
        } else if self.conns.iter().any(|c| c.session == session) {
            WatchPlan::Share
        } else if self.conns.len().saturating_sub(usize::from(self.only_watcher(phone))) < PHONE_WATCHES {
            WatchPlan::Open
        } else {
            WatchPlan::Busy
        }
    }

    /// `phone` alone holds its current connection (it would be freed).
    fn only_watcher(&self, phone: &DeviceId) -> bool {
        self.by_phone.get(phone).is_some_and(|s| self.by_phone.iter().filter(|(_, w)| *w == s).count() == 1)
    }

    /// `phone` follows `session` (with `conn` when it opened one). Returns
    /// the connections no phone uses any more, to stop.
    pub(super) fn watch(
        &mut self,
        phone: DeviceId,
        session: String,
        conn: Option<WatchConn>,
    ) -> Vec<WatchConn> {
        let mut unused = self.unwatch(&phone);
        if let Some(conn) = conn {
            if self.conns.iter().any(|c| c.session == conn.session) {
                unused.push(conn);
            } else {
                self.conns.push(conn);
            }
        }
        self.by_phone.insert(phone, session);
        unused
    }

    /// `phone` follows nothing; returns the connections that became unused.
    pub(super) fn unwatch(&mut self, phone: &DeviceId) -> Vec<WatchConn> {
        if self.by_phone.remove(phone).is_none() {
            return Vec::new();
        }
        let (kept, unused): (Vec<WatchConn>, Vec<WatchConn>) = std::mem::take(&mut self.conns)
            .into_iter()
            .partition(|c| self.by_phone.values().any(|s| *s == c.session));
        self.conns = kept;
        unused
    }

    /// A connection closed by itself (the host went away): phones on it
    /// follow nothing now.
    pub(super) fn ended(&mut self, generation: u64) {
        let Some(at) = self.conns.iter().position(|c| c.generation == generation) else { return };
        let conn = self.conns.remove(at);
        self.by_phone.retain(|_, s| *s != conn.session);
    }
}

fn stop(conns: Vec<WatchConn>) {
    for conn in conns {
        if let Some(task) = conn.task {
            task.abort();
        }
    }
}

// ---- Phones' requests ----

/// Answers a phone's request ([`g7link_core::Platform::agent_request`]):
/// called on a blocking thread, after the core checked the toggles, the
/// limits and the mode.
pub fn handle_request(from: &DeviceId, request: AgentRequest) -> Result<AgentReply, AgentFailure> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let from = *from;
    // An add someone here is asked about waits for them (§15).
    let limit = match &request {
        AgentRequest::FolderAdd { ask: true, .. } => phone_folders::ASK_WAIT + REQUEST_LIMIT,
        _ => REQUEST_LIMIT,
    };
    core_host::spawn(async move {
        let _ = tx.send(run_request(from, request).await);
    });
    rx.recv_timeout(limit).unwrap_or(Err(AgentFailure::Internal))
}

async fn run_request(from: DeviceId, request: AgentRequest) -> Result<AgentReply, AgentFailure> {
    if let AgentRequest::SessionWatch { session: None } = request {
        stop(lock().watches.unwatch(&from));
        return Ok(AgentReply::Ok);
    }
    let client = connected_client().await.ok_or(AgentFailure::Unsupported)?;
    let origin = || Origin::phone(from.to_string(), device_name(&from));
    let fail = |e: ClientError| failure(&e);
    Ok(match request {
        AgentRequest::Threads => {
            let threads = client.threads_list(Some(agent::MAX_THREADS as u32), None).await.map_err(fail)?;
            AgentReply::Threads(threads.iter().map(|t| thread(t, Some(&from))).collect())
        }
        AgentRequest::Start {
            agent: agent_id,
            folder,
            prompt,
            mode,
            model,
            effort,
            images,
            custom_model,
            key,
        } => {
            let agent_id = AgentId::parse(&agent_id).ok_or(AgentFailure::NotFound)?;
            // Any mode the agent offers (plan §2.3); the host refuses one it doesn't.
            let mode = control::parse_mode(&mode).ok_or(AgentFailure::BadMessage)?;
            let mut params = ThreadStartParams::new(agent_id, folder, prompt, mode, origin());
            params.model = model;
            params.effort = effort;
            params.images = images;
            params.custom_model = custom_model;
            // A held message sent again starts nothing: the thread it started answers.
            let info = match key {
                Some(key) => {
                    params.key = Some(key);
                    client.thread_start_with(params).await.map_err(fail)?.thread
                }
                None => client.thread_start(params).await.map_err(fail)?,
            };
            bridge().remember(&info);
            lists_changed();
            AgentReply::Thread(thread(&info, Some(&from)))
        }
        AgentRequest::Send { thread: thread_id, text, dispatch, images, key } => {
            if dispatch.is_none() && images.is_empty() && key.is_none() {
                client.thread_send(thread_id, text, origin()).await.map_err(fail)?;
                return Ok(AgentReply::Ok);
            }
            let mut params = ThreadSendParams::new(thread_id, text, origin());
            params.dispatch = dispatch.as_deref().map(|d| match d {
                agent::dispatch::STEER => Dispatch::Steer,
                agent::dispatch::QUEUE => Dispatch::Queue,
                _ => Dispatch::Auto,
            });
            params.images = images;
            params.key = key;
            // A held message the thread took already is sent once only.
            if client.thread_send_with(params).await.map_err(fail)?.duplicate {
                AgentReply::Duplicate
            } else {
                AgentReply::Ok
            }
        }
        AgentRequest::Configure { thread: thread_id, model, effort, mode, custom_model } => {
            let mode = match mode.as_deref() {
                None => None,
                Some(word) => Some(control::parse_mode(word).ok_or(AgentFailure::BadMessage)?),
            };
            let params =
                ThreadConfigureParams { thread_id, model, effort, mode, custom_model, by: Some(origin()) };
            let info = client.thread_configure(params).await.map_err(fail)?;
            bridge().remember(&info);
            lists_changed();
            AgentReply::Thread(thread(&info, Some(&from)))
        }
        AgentRequest::Queue { thread: thread_id, id, action } => {
            let by = Some(origin());
            match action {
                QueueAction::Edit(text) => {
                    client.queue_edit(QueueEditParams { thread_id, id, text, by }).await
                }
                QueueAction::Remove => client.queue_remove(QueueItemParams { thread_id, id, by }).await,
                QueueAction::SendNow => client.queue_send_now(QueueItemParams { thread_id, id, by }).await,
            }
            .map_err(fail)?;
            AgentReply::Ok
        }
        AgentRequest::QuestionAnswer { token, answers } => {
            let answers = answers
                .into_iter()
                .map(|a| api::Answer { id: a.id, labels: a.labels, other: a.other })
                .collect();
            client
                .question_answer(QuestionAnswerParams { token, answers, by: origin() })
                .await
                .map_err(fail)?;
            AgentReply::Ok
        }
        AgentRequest::QuestionDismiss { token } => {
            client.question_dismiss(token, origin()).await.map_err(fail)?;
            AgentReply::Ok
        }
        AgentRequest::Implement { thread: thread_id, item, mode } => {
            // In the mode the phone chose, or the one the folder remembers for the agent.
            let mode = match mode.as_deref() {
                Some(word) => {
                    control::parse_mode(word).filter(|m| *m != Mode::Plan).ok_or(AgentFailure::BadMessage)?
                }
                None => implement_mode(&lock(), &thread_id),
            };
            let params = PlanImplementParams { thread_id, item_id: item, mode, by: origin() };
            client.plan_implement(params).await.map_err(fail)?;
            AgentReply::Ok
        }
        AgentRequest::Files { thread: thread_id, folder, query, limit } => {
            let params = FilesSearchParams { folder_id: folder, thread_id, query, limit: Some(limit) };
            let found = client.files_search(params).await.map_err(fail)?;
            AgentReply::Files(AgentFiles {
                files: found.files.into_iter().map(|f| AgentFileHit { path: f.path, dir: f.dir }).collect(),
                more: found.more,
            })
        }
        AgentRequest::Commands { agent: agent_id, folder } => {
            let agent_id = AgentId::parse(&agent_id).ok_or(AgentFailure::NotFound)?;
            let commands = client.commands_list(agent_id, folder).await.map_err(fail)?;
            AgentReply::Commands(
                commands
                    .into_iter()
                    .map(|c| AgentCommand { name: c.name, note: c.note, hint: c.hint, kind: word(&c.kind) })
                    .collect(),
            )
        }
        AgentRequest::DraftGet { key } => {
            let draft = client.draft_get(key).await.map_err(fail)?;
            AgentReply::Draft(draft.as_ref().map(wire_draft))
        }
        AgentRequest::DraftSet { key, text, images, rev } => {
            let params = DraftSetParams { key: key.clone(), text, images, rev, by: Some(origin()) };
            match client.draft_set(params).await {
                Ok(rev) => {
                    // The host tells other connections; this one's page and
                    // the other phones hear it from here.
                    draft_changed_here(key, rev, Some(from));
                    AgentReply::DraftSaved(AgentDraftSaved { rev, conflict: None })
                }
                Err(ClientError::Remote(e)) if e.code == ErrorCode::Conflict => {
                    let stored = e.conflict_draft().ok_or(AgentFailure::Internal)?;
                    AgentReply::DraftSaved(AgentDraftSaved {
                        rev: stored.rev,
                        conflict: Some(wire_draft(&stored)),
                    })
                }
                Err(e) => return Err(fail(e)),
            }
        }
        AgentRequest::ImageAdd { name, bytes } => {
            AgentReply::Image(wire_image(&upload_image(&client, name, bytes).await?))
        }
        AgentRequest::ImageThumb { id, max } => {
            let max = u16::try_from(max).unwrap_or(api::MAX_THUMB_SIDE).min(api::MAX_THUMB_SIDE);
            let thumb = client.image_read(id, max).await.map_err(fail)?;
            let bytes =
                data_encoding::BASE64.decode(thumb.data.as_bytes()).map_err(|_| AgentFailure::Internal)?;
            if bytes.len() > api::MAX_THUMB_BYTES {
                return Err(AgentFailure::Internal);
            }
            AgentReply::Thumb(bytes)
        }
        AgentRequest::Cancel { thread: thread_id } => {
            client.thread_interrupt(thread_id).await.map_err(fail)?;
            AgentReply::Ok
        }
        AgentRequest::Read { thread: thread_id, before, limit, whole } => {
            let (head, page) = if whole {
                exchanges::thread(&client, &thread_id, before).await.map_err(fail)?
            } else {
                let params =
                    ThreadReadParams { thread_id, before_seq: before, after_seq: None, limit: Some(limit) };
                let mut read = client.thread_read(params).await.map_err(fail)?;
                let (items, more) = (std::mem::take(&mut read.items), read.more_before);
                (read, exchanges::Page { items, more, ..Default::default() })
            };
            AgentReply::Items(AgentItems {
                thread: thread(&head.thread, Some(&from)),
                items: page.items.iter().map(item).collect(),
                more_before: page.more,
                asks: head.pending.iter().map(|a| ask(a, Some(&head.thread))).collect(),
                questions: head.questions.iter().map(|q| wire_question(q, Some(&head.thread))).collect(),
                left_out: page.left_out.iter().map(wire_left_out).collect(),
            })
        }
        AgentRequest::Answer { token, allow, message } => {
            let decision = if allow { Decision::Allow } else { Decision::Deny };
            // The core passes words only with a denial, only while this PC
            // offers them; a host without them would drop them unsaid.
            if message.is_some() && (allow || !says_why()) {
                return Err(AgentFailure::Unsupported);
            }
            let params = ApprovalAnswerParams { token, decision, by: origin(), message };
            client.approval_answer_with(params).await.map_err(fail)?;
            AgentReply::Ok
        }
        AgentRequest::Sessions => {
            let sessions = client.sessions_list(Some(agent::MAX_SESSIONS as u32)).await.map_err(fail)?;
            AgentReply::Sessions(sessions.iter().map(session).collect())
        }
        AgentRequest::SessionRead { session: session_id, before, limit, whole } => {
            let (head, page) = if whole {
                exchanges::session(&client, &session_id, before).await.map_err(fail)?
            } else {
                let params = SessionReadParams { session_id, before_seq: before, limit: Some(limit) };
                let mut read = client.session_read(params).await.map_err(fail)?;
                let (items, more) = (std::mem::take(&mut read.items), read.more_before);
                (read, exchanges::Page { items, more, ..Default::default() })
            };
            AgentReply::SessionItems(AgentSessionItems {
                session: session(&head.session),
                items: page.items.iter().map(item).collect(),
                more_before: page.more,
                left_out: page.left_out.iter().map(wire_left_out).collect(),
            })
        }
        AgentRequest::SessionWatch { session: Some(session_id) } => {
            phone_watch(from, session_id).await?;
            AgentReply::Ok
        }
        AgentRequest::SessionWatch { session: None } => AgentReply::Ok,
        AgentRequest::SessionContinue { session: session_id } => {
            let mode = continue_mode(&lock(), &session_id);
            let params = SessionContinueParams { session_id, mode, origin: origin() };
            let info = client.session_continue(params).await.map_err(fail)?;
            bridge().remember(&info);
            lists_changed();
            AgentReply::Thread(thread(&info, Some(&from)))
        }
        AgentRequest::Export { thread: thread_id, session: session_id } => {
            let params = ThreadExportParams { thread_id, session_id, format: ExportFormat::Markdown };
            AgentReply::Export(export_reply(client.thread_export(params).await.map_err(fail)?))
        }
        // History and undo (§6): never a file, a path outside a folder or a `cwd`.
        request @ (AgentRequest::ThreadsPage { .. }
        | AgentRequest::Turns { .. }
        | AgentRequest::DiffFiles { .. }
        | AgentRequest::DiffPatch { .. }
        | AgentRequest::Search { .. }
        | AgentRequest::Mark { .. }
        | AgentRequest::Rename { .. }
        | AgentRequest::Fork { .. }
        | AgentRequest::RewindPreview { .. }
        | AgentRequest::RewindApply { .. }
        | AgentRequest::RewindUndo { .. }
        | AgentRequest::Found { .. }
        | AgentRequest::FoundPreview { .. }
        | AgentRequest::Import { .. }
        | AgentRequest::ImportCancel { .. }) => return history_page::phone(from, &client, request).await,
        request @ (AgentRequest::GitStatus { .. }
        | AgentRequest::GitPatch { .. }
        | AgentRequest::GitReview { .. }
        | AgentRequest::GitCommit { .. }
        | AgentRequest::GitPush { .. }
        | AgentRequest::GitFetch { .. }
        | AgentRequest::GitBranches { .. }
        | AgentRequest::GitSwitch { .. }
        | AgentRequest::GitJob { .. }
        | AgentRequest::GitStop { .. }
        | AgentRequest::PrView { .. }
        | AgentRequest::PrCreate { .. }
        | AgentRequest::PrList { .. }
        | AgentRequest::Ask { .. }
        | AgentRequest::PrDetail { .. }
        | AgentRequest::PrDiff { .. }
        | AgentRequest::AskReview { .. }) => return source_relay::phone(from, &client, request).await,
        // Project scripts (§12): as the phone; the host checks the folder's switch.
        request @ (AgentRequest::ScriptRun { .. }
        | AgentRequest::ScriptStop { .. }
        | AgentRequest::ScriptRuns { .. }
        | AgentRequest::ScriptOutput { .. }) => return scripts::phone(from, &client, request).await,
        // New thread in any folder (§15): browse by name, add (asking here first
        // unless the phone's switch is on).
        AgentRequest::Places { place, offset } => return phone_folders::places(&client, place, offset).await,
        AgentRequest::FolderAdd { place, ask } => return phone_folders::add(&client, from, place, ask).await,
        // Hand-off (§V8.5): the page opens the thread, now or when the PC is
        // unlocked; nothing is typed, sent or unlocked.
        AgentRequest::Handoff { thread: thread_id, seq } => {
            if bridge().known(&thread_id).is_none() {
                let read =
                    ThreadReadParams { thread_id: thread_id.clone(), limit: Some(1), ..Default::default() };
                let page = client.thread_read(read).await.map_err(fail)?;
                bridge().remember(&page.thread);
            }
            AgentReply::HandedOff(handoff::from_phone(from, thread_id, seq).await.wire())
        }
        // Reply on the PC (§9): into the session's own window, never through the host.
        AgentRequest::SessionReply { session: session_id, text, confirm } => {
            let folder = lock().sessions.iter().find(|s| s.id == session_id).map(|s| s.folder_label.clone());
            return reply::phone(from, &client, folder, session_id, text, confirm).await;
        }
        // Move to G7 (§9.1): the host ends the session's process, then
        // continues it for this phone, its own checks the judge.
        AgentRequest::SessionMove { session: session_id, confirm } => {
            let folder = lock().sessions.iter().find(|s| s.id == session_id).map(|s| s.folder_label.clone());
            return reply::move_here::phone(from, &client, origin(), folder, session_id, confirm).await;
        }
    })
}

/// A draft as phones get it: who wrote it by name only.
fn wire_draft(d: &Draft) -> AgentDraft {
    AgentDraft {
        key: d.key.clone(),
        text: d.text.clone(),
        images: d.images.iter().map(wire_image).collect(),
        rev: d.rev,
        by_name: d.by.as_ref().and_then(|by| answered_by(by, this_pc_name)),
    }
}

/// A draft was set through this connection (the page's own, or a phone's):
/// the host tells only the others, so phones but `except` hear it from
/// here, and the open composer reads it.
pub(super) fn draft_changed_here(key: String, rev: u64, except: Option<DeviceId>) {
    if core_host::try_host().is_none() {
        return;
    }
    let reread = {
        let s = lock();
        let open = s.open.as_ref().filter(|o| o.is(OpenKind::Thread, &key) && o.composer.draft_rev != rev);
        open.and_then(|o| Some((s.client.clone()?, o.generation)))
    };
    if let Some((client, generation)) = reread {
        core_host::spawn(read_draft(client, generation, key.clone()));
    }
    if let Some(node) = core_host::node() {
        core_host::spawn(async move {
            let _ = node.agent_draft(key, rev, except).await;
        });
    }
}

/// A phone's picture, all its bytes, handed to the host in pieces; the
/// host decodes it with its own limits and re-encodes it.
async fn upload_image(client: &Client, name: String, bytes: Vec<u8>) -> Result<ImageRef, AgentFailure> {
    let fail = |e: ClientError| failure(&e);
    let size = u32::try_from(bytes.len()).map_err(|_| AgentFailure::BadMessage)?;
    if size > api::MAX_IMAGE_UPLOAD {
        return Err(AgentFailure::BadMessage);
    }
    let upload = client.image_begin(name, size).await.map_err(fail)?;
    // Base64 of 3 bytes is 4 characters: whole pieces stay under the host's limit.
    let piece = api::MAX_IMAGE_CHUNK / 4 * 3;
    for (seq, chunk) in bytes.chunks(piece).enumerate() {
        let seq = u32::try_from(seq).map_err(|_| AgentFailure::BadMessage)?;
        let data = data_encoding::BASE64.encode(chunk);
        client
            .image_chunk(api::ImageChunkParams { upload: upload.clone(), seq, data })
            .await
            .map_err(fail)?;
    }
    client.image_end(upload).await.map_err(fail)
}

/// The host's export as a phone gets it (the core keeps it within the wire's limits).
pub(super) fn export_reply(result: ThreadExportResult) -> AgentExport {
    AgentExport { text: result.text, truncated: result.truncated, file_name: result.file_name }
}

/// A phone follows `session_id`: one host connection watches a session (the
/// page's own uses the main one), so phones get their own, shared by phones
/// following the same session, at most two.
async fn phone_watch(from: DeviceId, session_id: String) -> Result<(), AgentFailure> {
    let plan = lock().watches.plan(&from, &session_id);
    match plan {
        WatchPlan::Have => return Ok(()),
        WatchPlan::Busy => return Err(AgentFailure::Busy),
        WatchPlan::Share => {
            stop(lock().watches.watch(from, session_id, None));
            return Ok(());
        }
        WatchPlan::Open => {}
    }
    let fail = |e: ClientError| failure(&e);
    let (client, mut events) = Client::connect(&client::socket_path(), watch_hello()).await.map_err(fail)?;
    client.session_watch(Some(session_id.clone())).await.map_err(fail)?;
    let Some(node) = core_host::node() else { return Err(AgentFailure::Unsupported) };
    let generation = lock().next_gen();
    let task = tokio::spawn(async move {
        // Holding the client keeps the connection, and with it the watch.
        let _client = client;
        while let Some(event) = events.recv().await {
            if let Event::SessionItem(e) = event
                && let Err(err) = node.agent_session_item(e.session_id, item(&e.item)).await
            {
                tracing::debug!(error = %err, "a session item wasn't passed on");
            }
        }
        lock().watches.ended(generation);
    });
    let conn = WatchConn { session: session_id.clone(), generation, task: Some(task.abort_handle()) };
    let mut s = lock();
    // Another phone may have taken the last connection meanwhile.
    if s.watches.plan(&from, &session_id) == WatchPlan::Busy {
        drop(s);
        task.abort();
        return Err(AgentFailure::Busy);
    }
    let unused = s.watches.watch(from, session_id, Some(conn));
    drop(s);
    stop(unused);
    Ok(())
}
