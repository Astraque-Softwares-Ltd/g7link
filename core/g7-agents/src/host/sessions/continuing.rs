// SPDX-License-Identifier: MPL-2.0
//! Continuing a session as a thread, and what stops it.

use std::path::PathBuf;
use std::sync::Arc;

use super::listing::{Ctx, OpenQuery, folder_of, last_component, open_now};
use super::reader::collect;
use super::{CODEX_APP_MESSAGE, codex_app, not_found, paths, place, still_open_message};
use crate::api::*;
use crate::host::Host;
use crate::host::store::now_ms;
use crate::host::threads::{Continued, subdir_of};

/// Where `session.continue` puts a session: its agent folder, and the
/// folder under it.
struct ContinueTarget {
    folder_id: String,
    subdir: Option<String>,
}

/// What stops `session.continue` besides something having the session open.
enum Unable {
    /// [`ContinueBlock::Folder`]: `DENIED`.
    Folder(RpcError),
    /// [`ContinueBlock::Agent`]: `UNAVAILABLE`.
    Agent(RpcError),
    /// The check itself failed.
    Failed(RpcError),
}

impl Unable {
    fn into_error(self) -> RpcError {
        match self {
            Unable::Folder(e) | Unable::Agent(e) | Unable::Failed(e) => e,
        }
    }
}

impl Host {
    /// Whether something else has one of our threads' sessions open (the
    /// resume guard), and where.
    pub(crate) async fn open_elsewhere(
        self: &Arc<Self>,
        agent: AgentId,
        native: &str,
        ours_until: u64,
    ) -> Option<SessionSource> {
        if !self.sessions.enabled || !paths::is_uuid(native) {
            return None;
        }
        let roots = self.sessions.roots.clone();
        let uuid = native.to_owned();
        let euid = crate::client::euid();
        let pid = std::process::id();
        tokio::task::spawn_blocking(move || {
            let query = OpenQuery { agent, uuid: &uuid, path: None, cwd: None, ours_until: Some(ours_until) };
            open_now(&roots, euid, pid, query, now_ms())
        })
        .await
        .ok()
        .flatten()
    }

    /// The checks `session.continue` makes once nothing has the session
    /// open: its folder, then its agent. `session.place` answers them as
    /// `continue_block` (Move to G7), so the two can't drift.
    async fn continue_target(self: &Arc<Self>, agent: AgentId, cwd: &str) -> Result<ContinueTarget, Unable> {
        let (canonical, folder) = {
            let cwd = cwd.to_owned();
            let folders = self.session_folders();
            tokio::task::spawn_blocking(move || {
                let (canonical, folder) = folder_of(&cwd, &folders);
                (canonical, folder.cloned())
            })
            .await
            .map_err(|_| Unable::Failed(RpcError::new(ErrorCode::Internal, "The check failed.")))?
        };
        let Some((folder_id, _, folder_path)) = folder else {
            return Err(Unable::Folder(RpcError::new(
                ErrorCode::Denied,
                format!("Add {} to your agent folders first.", last_component(cwd)),
            )));
        };
        let subdir = subdir_of(&canonical, &folder_path)
            .map_err(|()| Unable::Folder(RpcError::new(ErrorCode::Denied, "That folder isn't allowed.")))?;
        let probe = self.probe(false).await[agent as usize].clone();
        if probe.bin.is_none() || !probe.info.ready() {
            return Err(Unable::Agent(Self::unavailable(&probe)));
        }
        if let Some(message) = self.lock_reg().login_blocked.get(&agent) {
            return Err(Unable::Agent(RpcError::new(ErrorCode::Unavailable, message)));
        }
        Ok(ContinueTarget { folder_id, subdir })
    }

    /// `SessionPlace.continue_block` for the listed session `ctx`: what would
    /// still stop `session.continue` once its process is gone.
    pub(super) async fn continue_block(
        self: &Arc<Self>,
        ctx: &Ctx,
    ) -> Result<Option<ContinueBlock>, RpcError> {
        // The Codex app's own server may keep it open with no trace.
        if codex_app(ctx.agent, ctx.source) {
            return Ok(Some(ContinueBlock::Open));
        }
        match self.continue_target(ctx.agent, &ctx.cwd).await {
            Ok(_) => Ok(None),
            Err(Unable::Folder(_)) => Ok(Some(ContinueBlock::Folder)),
            Err(Unable::Agent(_)) => Ok(Some(ContinueBlock::Agent)),
            Err(Unable::Failed(e)) => Err(e),
        }
    }

    /// `session.continue` (§A2.9).
    pub async fn session_continue(
        self: &Arc<Self>,
        p: SessionContinueParams,
    ) -> Result<ThreadInfo, RpcError> {
        if !p.origin.is_valid() {
            return Err(RpcError::new(ErrorCode::BadRequest, "Bad origin."));
        }
        let listed = self.listed(&p.session_id).await.ok_or_else(not_found)?;
        let ctx = listed.ctx.clone();
        let agent = ctx.agent;
        if codex_app(agent, ctx.source) {
            return Err(RpcError::new(ErrorCode::Busy, CODEX_APP_MESSAGE));
        }
        let open = {
            let roots = self.sessions.roots.clone();
            let ctx = ctx.clone();
            let euid = crate::client::euid();
            let pid = std::process::id();
            tokio::task::spawn_blocking(move || {
                let query = OpenQuery {
                    agent: ctx.agent,
                    uuid: &ctx.uuid,
                    path: Some(ctx.path.clone()),
                    cwd: Some(ctx.cwd.as_str()),
                    ours_until: None,
                };
                open_now(&roots, euid, pid, query, now_ms())
            })
            .await
            .map_err(|_| RpcError::new(ErrorCode::Internal, "The check failed."))?
        };
        if let Some(source) = open {
            return Err(RpcError::new(ErrorCode::Busy, still_open_message(agent, source)));
        }
        let ContinueTarget { folder_id, subdir } =
            self.continue_target(agent, &ctx.cwd).await.map_err(Unable::into_error)?;
        // Any mode the agent offers, from anyone.
        let probe = self.agent_info(agent).await;
        crate::host::dispatch::check_settings(&probe.info, None, None, None, false, Some(p.mode), None)?;
        let read_ctx = ctx.clone();
        let items = tokio::task::spawn_blocking(move || {
            collect(read_ctx.agent, &read_ctx.path, Some(PathBuf::from(&read_ctx.cwd)), None, CONTINUE_ITEMS)
        })
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "The read failed."))?
        .map_err(|_| not_found())?
        .0;
        let thread = self.insert_continued(Continued {
            agent,
            folder_id,
            subdir,
            title: listed.session.title.clone(),
            mode: p.mode,
            origin: p.origin,
            native_id: ctx.uuid.clone(),
            items,
            notice: format!("Continued from a session started in {}.", place(agent, ctx.source)),
        })?;
        self.remember_mode(&mut self.lock_reg(), &thread.folder_id, agent, thread.mode);
        {
            let mut inner = self.sessions.lock();
            inner.list.retain(|l| l.session.id != p.session_id);
            inner.sent.remove(&p.session_id);
            inner.since.remove(&p.session_id);
            inner.cache.remove(&p.session_id);
            inner.watches.remove(&p.session_id);
        }
        self.hub.broadcast(&Event::SessionRemoved(SessionRemovedEvent { session_id: p.session_id }));
        Ok(thread)
    }
}
