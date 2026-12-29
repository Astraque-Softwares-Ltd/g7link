// SPDX-License-Identifier: GPL-3.0-or-later
//! Phones' requests about history.

use g7_agents::{
    api::{
        AgentId, FoundShow, RewindApplyParams, RewindPreviewParams, SessionsScanParams, ThreadForkParams,
        ThreadMarkParams, ThreadRenameParams, ThreadShow, ThreadTurnsParams, ThreadsListParams,
        ThreadsSearchParams, TurnFilesParams, TurnPatchParams,
    },
    client::{Client, ClientError},
};
use g7link_core::{
    AgentFailure, AgentImportJob, AgentItems, AgentPatchPage, AgentReply, AgentRequest, AgentThread,
    DeviceId, agent, history as wire_history,
};

use super::{bridge, failure, history, item, lists_changed, origin_of, shelf_update, thread};

// ---- Phones' requests ----

/// Answers a phone's history and undo request (`docs/protocol/agents.md`
/// §6): never a file restore, a path outside a folder or a `cwd`.
pub(in crate::agents) async fn phone(
    from: DeviceId,
    client: &Client,
    request: AgentRequest,
) -> Result<AgentReply, AgentFailure> {
    let fail = |e: ClientError| failure(&e);
    let origin = || origin_of(&from);
    Ok(match request {
        AgentRequest::ThreadsPage { show, before_ms } => {
            let show = match show.as_deref() {
                None | Some(wire_history::show::MAIN) => None,
                Some(wire_history::show::ARCHIVED) => Some(ThreadShow::Archived),
                Some(wire_history::show::SNOOZED) => Some(ThreadShow::Snoozed),
                Some(_) => return Err(AgentFailure::BadMessage),
            };
            let params = ThreadsListParams { limit: Some(agent::MAX_THREADS as u32), before_ms, show };
            let threads = client.threads_list_with(params).await.map_err(fail)?;
            AgentReply::Threads(threads.iter().map(|t| thread(t, Some(&from))).collect())
        }
        AgentRequest::Turns { thread: thread_id, before, limit } => {
            let params = ThreadTurnsParams { thread_id, before_turn: before, limit: Some(limit) };
            let turns = client.thread_turns(params).await.map_err(fail)?;
            AgentReply::Turns(turns.iter().map(history::wire_turn).collect())
        }
        AgentRequest::DiffFiles { thread: thread_id, range } => {
            let params = TurnFilesParams::new(thread_id, history::api_range(range));
            AgentReply::TurnFiles(history::wire_files(client.turn_files(params).await.map_err(fail)?))
        }
        AgentRequest::DiffPatch { thread: thread_id, range, path, offset } => {
            let params = TurnPatchParams::new(thread_id, history::api_range(range), path, offset);
            let page = client.turn_patch(params).await.map_err(fail)?;
            AgentReply::Patch(AgentPatchPage {
                patch: page.patch,
                next: page.next,
                truncated: page.truncated,
                binary: page.binary,
            })
        }
        AgentRequest::Search { query, limit, cursor, archived } => {
            let params = ThreadsSearchParams { query, limit: Some(limit), cursor, archived };
            AgentReply::Hits(history::wire_hits(client.threads_search(params).await.map_err(fail)?))
        }
        AgentRequest::Mark { threads, pinned, archived, unread, snooze } => {
            let mut params = ThreadMarkParams::new(threads, origin());
            params.pinned = pinned;
            params.archived = archived;
            params.unread = unread;
            params.snooze_until_ms = snooze;
            let result = client.thread_mark(params).await.map_err(fail)?;
            for t in &result.threads {
                bridge().remember(t);
                shelf_update(bridge(), t);
            }
            lists_changed();
            AgentReply::Threads(result.threads.iter().map(|t| thread(t, Some(&from))).collect())
        }
        AgentRequest::Rename { thread: thread_id, title } => {
            let params = ThreadRenameParams { thread_id, title, by: Some(origin()) };
            let info = client.thread_rename(params).await.map_err(fail)?;
            bridge().remember(&info);
            lists_changed();
            AgentReply::Thread(thread(&info, Some(&from)))
        }
        AgentRequest::Fork { thread: thread_id, turn } => {
            // A fork keeps its source's mode, from a phone too.
            let info =
                client.thread_fork(ThreadForkParams { thread_id, turn, by: origin() }).await.map_err(fail)?;
            bridge().remember(&info);
            lists_changed();
            AgentReply::Thread(thread(&info, Some(&from)))
        }
        AgentRequest::RewindPreview { thread: thread_id, turn } => {
            // A phone rewinds the conversation only: its files are never asked about.
            let params =
                RewindPreviewParams { thread_id, turn, conversation: true, files: false, by: Some(origin()) };
            let plan = client.rewind_preview(params).await.map_err(fail)?;
            AgentReply::RewindPlan(history::wire_plan(&plan).ok_or(AgentFailure::Unsupported)?)
        }
        AgentRequest::RewindApply { token, refill } => {
            let params = RewindApplyParams { token, include_later: false, refill, by: origin() };
            let result = client.rewind_apply(params).await.map_err(fail)?;
            bridge().remember(&result.thread);
            lists_changed();
            AgentReply::Thread(thread(&result.thread, Some(&from)))
        }
        AgentRequest::RewindUndo { thread: thread_id } => {
            // A rewind that put files back is undone on this PC only.
            if bridge().known(&thread_id).and_then(|t| t.undo).is_some_and(|u| u.files) {
                return Err(AgentFailure::Denied);
            }
            let info = client.rewind_undo(thread_id, origin()).await.map_err(fail)?;
            bridge().remember(&info);
            lists_changed();
            AgentReply::Thread(thread(&info, Some(&from)))
        }
        AgentRequest::Found { query, agent: agent_id, show, before_ms, limit } => {
            let agent_id = match agent_id.as_deref() {
                None => None,
                Some(word) => Some(AgentId::parse(word).ok_or(AgentFailure::BadMessage)?),
            };
            let show = match show.as_deref() {
                None | Some(wire_history::found_show::ALL_SESSIONS) => FoundShow::All,
                Some(wire_history::found_show::NEW) => FoundShow::New,
                Some(_) => return Err(AgentFailure::BadMessage),
            };
            let params = SessionsScanParams {
                query,
                agent: agent_id,
                show: Some(show),
                before_ms,
                limit: Some(limit),
            };
            AgentReply::Found(history::wire_found(client.sessions_scan(params).await.map_err(fail)?))
        }
        AgentRequest::FoundPreview { id, limit } => {
            let items = client.session_preview(id, Some(limit)).await.map_err(fail)?;
            AgentReply::Items(AgentItems {
                thread: AgentThread::default(),
                items: items.iter().map(item).collect(),
                more_before: false,
                asks: Vec::new(),
                questions: Vec::new(),
                left_out: Vec::new(),
            })
        }
        AgentRequest::Import { ids } => {
            let job = client.sessions_import(ids, origin()).await.map_err(fail)?;
            AgentReply::Job(AgentImportJob { job: job.job, total: job.total })
        }
        AgentRequest::ImportCancel { job } => {
            client.import_cancel(job).await.map_err(fail)?;
            AgentReply::Ok
        }
        _ => return Err(AgentFailure::Unsupported),
    })
}
