// SPDX-License-Identifier: MPL-2.0
//! The [`Node`]'s calls: what a PC's platform reports, and what a phone asks
//! for.

use std::sync::Arc;

use g7link_protocol::{
    DeviceId, Envelope,
    messages::{
        AgentCut, AgentDiffRequest, AgentForkRequest, AgentFoundItems, AgentFoundList, AgentFoundPreview,
        AgentFoundRequest, AgentHits, AgentImportJob, AgentImportProgress, AgentImportRequest, AgentItem,
        AgentMark, AgentPatch, AgentPatchRequest, AgentRename, AgentRewindApply, AgentRewindPlan,
        AgentRewindPreview, AgentRewindUndo, AgentSearchRequest, AgentSend, AgentThread, AgentThreads,
        AgentThreadsRequest, AgentTurn, AgentTurnEvent, AgentTurnFiles, AgentTurns, AgentTurnsRequest, Empty,
        agent, one_line, types,
    },
};

use super::{
    TurnRange,
    arrived::{cache_call, thread_arrived, threads_arrived, with_cache},
    now_ms,
    outbox::{emit_outbox, kick_flush, send_held},
    serve::{send_cut, send_import, send_turn},
};
use crate::{
    Error, Node, Result,
    agent_cache::{AgentCache, AgentHeld, Cached, CachedItems},
    agents,
    node::Shared,
};

fn invalid(what: &str) -> Error {
    agents::invalid(what)
}

async fn paged<T>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    t: &str,
    body: &impl serde::Serialize,
    cap: &str,
) -> Result<T>
where
    T: g7link_protocol::lanes::Paged + serde::de::DeserializeOwned + Send + 'static,
{
    agents::request_paged_of(shared, peer, Envelope::new(t, body)?, cap).await
}

async fn single<T: serde::de::DeserializeOwned>(
    shared: &Arc<Shared>,
    peer: DeviceId,
    t: &str,
    body: &impl serde::Serialize,
    cap: &str,
) -> Result<T> {
    agents::request_of(shared, peer, Envelope::new(t, body)?, cap).await
}

/// A thread a PC answered with, checked and kept.
async fn thread_reply(shared: &Arc<Shared>, peer: DeviceId, thread: AgentThread) -> Result<AgentThread> {
    let thread = thread.sanitized().ok_or_else(|| invalid("agent thread reply"))?;
    thread_arrived(shared, peer, &thread).await;
    Ok(thread)
}

/// The node's §6 methods. PC: what the platform pushes. Phone: requests to a
/// PC (`peer`), its saved threads and its held messages.
impl Node {
    /// PC: a turn of a thread started, ended, or its restore point settled;
    /// every phone with the `agents` toggle on gets it (`agent.turn`).
    pub async fn agent_turn(&self, thread: String, turn: AgentTurn) -> Result<()> {
        send_turn(self.shared(), AgentTurnEvent { thread, turn })
    }

    /// PC: items left a thread (a rewind), or came back (`restored`, its undo).
    pub async fn agent_cut(&self, cut: AgentCut) -> Result<()> {
        send_cut(self.shared(), cut)
    }

    /// PC: how an import of sessions found here goes, to the phones that may
    /// see them (both toggles on). At most 4 a second; the last has
    /// `done + failed == total`.
    pub async fn agent_import_progress(&self, progress: AgentImportProgress) -> Result<()> {
        send_import(self.shared(), progress)
    }

    /// Phone: a PC's threads on one shelf (`show`), or the next page
    /// (`before_ms`). The main list's newest is [`Node::agent_threads`].
    pub async fn agent_threads_shown(
        &self,
        peer: DeviceId,
        request: AgentThreadsRequest,
    ) -> Result<Vec<AgentThread>> {
        if !request.is_valid() {
            return Err(invalid("agent.threads"));
        }
        let shared = self.shared();
        let reply: AgentThreads = paged(shared, peer, types::AGENT_THREADS, &request, agent::HOST).await?;
        let threads = reply.sanitized().threads;
        let result = Ok(threads);
        threads_arrived(shared, peer, &result).await;
        result
    }

    /// Phone: a thread's turns, newest first: before turn `before`, at most `limit` (1 to 100; default 30).
    pub async fn agent_turns(
        &self,
        peer: DeviceId,
        thread: String,
        before: Option<u32>,
        limit: Option<u32>,
    ) -> Result<Vec<AgentTurn>> {
        let body = AgentTurnsRequest { thread, before, limit };
        if !body.is_valid() {
            return Err(invalid("agent.turns"));
        }
        let reply: AgentTurns = paged(self.shared(), peer, types::AGENT_TURNS, &body, agent::HOST).await?;
        Ok(reply.sanitized().turns)
    }

    /// Phone: the files a turn, or a range of turns, changed.
    pub async fn agent_diff_files(
        &self,
        peer: DeviceId,
        thread: String,
        range: TurnRange,
    ) -> Result<AgentTurnFiles> {
        let (turn, from, to) = range.wire();
        let body = AgentDiffRequest { thread, turn, from, to };
        if !body.is_valid() {
            return Err(invalid("agent.diff.files"));
        }
        let reply: AgentTurnFiles =
            paged(self.shared(), peer, types::AGENT_DIFF_FILES, &body, agent::HOST).await?;
        Ok(reply.sanitized())
    }

    /// Phone: one listed file's patch in a turn or a range, at most 1 MiB
    /// (`truncated` past that).
    pub async fn agent_diff_patch(
        &self,
        peer: DeviceId,
        thread: String,
        range: TurnRange,
        path: String,
    ) -> Result<AgentPatch> {
        let (turn, from, to) = range.wire();
        let body = AgentPatchRequest { thread, turn, from, to, path };
        if !body.is_valid() {
            return Err(invalid("agent.diff.patch"));
        }
        let reply: AgentPatch =
            paged(self.shared(), peer, types::AGENT_DIFF_PATCH, &body, agent::HOST).await?;
        Ok(reply.sanitized())
    }

    /// Phone: searches what a PC holds. The query is made one line here.
    pub async fn agent_search(&self, peer: DeviceId, mut request: AgentSearchRequest) -> Result<AgentHits> {
        request.query = one_line(&request.query).trim().to_owned();
        if !request.is_valid() {
            return Err(invalid("agent.search"));
        }
        let reply: AgentHits = paged(self.shared(), peer, types::AGENT_SEARCH, &request, agent::HOST).await?;
        Ok(reply.sanitized())
    }

    /// Phone: pins, archives, marks unread or snoozes up to 50 threads; the
    /// threads that changed.
    pub async fn agent_mark(&self, peer: DeviceId, mark: AgentMark) -> Result<Vec<AgentThread>> {
        if !mark.is_valid() || !mark.is_snooze_in_range(now_ms()) {
            return Err(invalid("agent.mark"));
        }
        let shared = self.shared();
        let reply: AgentThreads = paged(shared, peer, types::AGENT_MARK, &mark, agent::HOST).await?;
        let threads = reply.sanitized().threads;
        let (saved, now) = (threads.clone(), now_ms());
        with_cache(shared, move |cache| cache.save_threads(&peer, &saved, now)).await;
        Ok(threads)
    }

    /// Phone: renames a thread (1 to 80 bytes, one line).
    pub async fn agent_rename(&self, peer: DeviceId, thread: String, title: String) -> Result<AgentThread> {
        let body = AgentRename { thread, title: one_line(&title).trim().to_owned() };
        if !body.is_valid() {
            return Err(invalid("agent.rename"));
        }
        let shared = self.shared();
        let thread: AgentThread = single(shared, peer, types::AGENT_RENAME, &body, agent::HOST).await?;
        thread_reply(shared, peer, thread).await
    }

    /// Phone: a new thread from a copy of this one up to `turn` (the latest
    /// without it). Files aren't touched.
    pub async fn agent_fork(&self, peer: DeviceId, thread: String, turn: Option<u32>) -> Result<AgentThread> {
        let body = AgentForkRequest { thread, turn };
        if !body.is_valid() {
            return Err(invalid("agent.fork"));
        }
        let shared = self.shared();
        let thread: AgentThread = single(shared, peer, types::AGENT_FORK, &body, agent::HOST).await?;
        thread_reply(shared, peer, thread).await
    }

    /// Phone: what rewinding the conversation to before `turn` would leave
    /// out. Files are never changed from a phone.
    pub async fn agent_rewind_preview(
        &self,
        peer: DeviceId,
        thread: String,
        turn: u32,
    ) -> Result<AgentRewindPlan> {
        let body = AgentRewindPreview { thread, turn, files: false };
        if !body.is_valid() {
            return Err(invalid("agent.rewind.preview"));
        }
        let plan: AgentRewindPlan =
            single(self.shared(), peer, types::AGENT_REWIND_PREVIEW, &body, agent::HOST).await?;
        plan.sanitized().ok_or_else(|| invalid("agent.rewind.preview reply"))
    }

    /// Phone: rewinds as the preview said; `refill` puts the message back as
    /// the thread's draft (edit from here).
    pub async fn agent_rewind_apply(
        &self,
        peer: DeviceId,
        token: String,
        refill: bool,
    ) -> Result<AgentThread> {
        let body = AgentRewindApply { token, refill, include_later: false };
        if !body.is_valid() {
            return Err(invalid("agent.rewind.apply"));
        }
        let shared = self.shared();
        let thread: AgentThread = single(shared, peer, types::AGENT_REWIND_APPLY, &body, agent::HOST).await?;
        thread_reply(shared, peer, thread).await
    }

    /// Phone: brings back what the last rewind left out, while the thread's
    /// `undo` is set and doesn't need the PC (`undo.files`).
    pub async fn agent_rewind_undo(&self, peer: DeviceId, thread: String) -> Result<AgentThread> {
        let body = AgentRewindUndo { thread };
        if !body.is_valid() {
            return Err(invalid("agent.rewind.undo"));
        }
        let shared = self.shared();
        let thread: AgentThread = single(shared, peer, types::AGENT_REWIND_UNDO, &body, agent::HOST).await?;
        thread_reply(shared, peer, thread).await
    }

    /// Phone: the Claude and Codex sessions found on a PC (needs its
    /// `agent_sessions` toggle).
    pub async fn agent_found(
        &self,
        peer: DeviceId,
        mut request: AgentFoundRequest,
    ) -> Result<AgentFoundList> {
        request.query = request.query.map(|q| one_line(&q).trim().to_owned()).filter(|q| !q.is_empty());
        if !request.is_valid() {
            return Err(invalid("agent.found"));
        }
        let reply: AgentFoundList =
            paged(self.shared(), peer, types::AGENT_FOUND, &request, agent::SESSIONS).await?;
        Ok(reply.sanitized())
    }

    /// Phone: a found session's newest messages, read now and kept nowhere.
    pub async fn agent_found_preview(
        &self,
        peer: DeviceId,
        id: String,
        limit: Option<u32>,
    ) -> Result<Vec<AgentItem>> {
        let body = AgentFoundPreview { id, limit };
        if !body.is_valid() {
            return Err(invalid("agent.found.preview"));
        }
        let reply: AgentFoundItems =
            paged(self.shared(), peer, types::AGENT_FOUND_PREVIEW, &body, agent::SESSIONS).await?;
        Ok(reply.sanitized().items)
    }

    /// Phone: brings found sessions in as threads (1 to 50); progress comes
    /// as [`NodeEvent::AgentImport`].
    pub async fn agent_import(&self, peer: DeviceId, ids: Vec<String>) -> Result<AgentImportJob> {
        let body = AgentImportRequest { ids, cancel: None };
        if !body.is_valid() {
            return Err(invalid("agent.import"));
        }
        let job: AgentImportJob =
            single(self.shared(), peer, types::AGENT_IMPORT, &body, agent::SESSIONS).await?;
        if !job.is_valid() {
            return Err(invalid("agent.import reply"));
        }
        Ok(job)
    }

    /// Phone: stops an import job.
    pub async fn agent_import_cancel(&self, peer: DeviceId, job: String) -> Result<()> {
        let body = AgentImportRequest { ids: Vec::new(), cancel: Some(job) };
        if !body.is_valid() {
            return Err(invalid("agent.import"));
        }
        single::<Empty>(self.shared(), peer, types::AGENT_IMPORT, &body, agent::SESSIONS).await.map(|_| ())
    }

    /// Phone: sends a message; with `hold`, one the PC can't take now waits
    /// on this phone (`Some`) and goes once it's back. See [`send_held`].
    pub async fn agent_send_held(
        &self,
        peer: DeviceId,
        send: AgentSend,
        hold: bool,
    ) -> Result<Option<AgentHeld>> {
        send_held(self.shared(), peer, send, hold).await
    }

    /// Phone: a PC's saved threads, newest first, at once and offline.
    pub async fn agent_cached_threads(&self, pc: DeviceId) -> Result<Cached<Vec<AgentThread>>> {
        cache_call(self.shared(), move |cache| cache.threads(&pc)).await
    }

    /// Phone: a thread's saved items, oldest first.
    pub async fn agent_cached_items(&self, pc: DeviceId, thread: String) -> Result<Cached<CachedItems>> {
        cache_call(self.shared(), move |cache| cache.items(&pc, &thread)).await
    }

    /// Phone: a PC's held messages, in the order written.
    pub async fn agent_outbox(&self, pc: DeviceId) -> Result<Vec<AgentHeld>> {
        cache_call(self.shared(), move |cache| cache.held(&pc)).await
    }

    /// Phone: sends a held message that wasn't sent ("Send"): it waits again
    /// and goes when its PC and thread can take it.
    pub async fn agent_outbox_send(&self, pc: DeviceId, key: String) -> Result<()> {
        let now = now_ms();
        let held = cache_call(self.shared(), move |cache| cache.retry(&pc, &key, now)).await?;
        if !held {
            return Err(Error::NotFound);
        }
        emit_outbox(self.shared(), pc).await;
        kick_flush(self.shared(), pc);
        Ok(())
    }

    /// Phone: forgets a held message ("Discard").
    pub async fn agent_outbox_discard(&self, pc: DeviceId, key: String) -> Result<()> {
        let taken = cache_call(self.shared(), move |cache| cache.take(&pc, &key)).await?;
        if !taken {
            return Err(Error::NotFound);
        }
        emit_outbox(self.shared(), pc).await;
        Ok(())
    }

    /// Phone: forgets every saved thread ("Clear saved threads"). Held
    /// messages stay.
    pub async fn agent_cache_clear(&self) -> Result<()> {
        cache_call(self.shared(), AgentCache::clear).await
    }

    /// Phone: what the saved threads take on disk.
    pub async fn agent_cache_bytes(&self) -> Result<u64> {
        cache_call(self.shared(), AgentCache::bytes).await
    }

    /// Phone: "Keep threads on this phone". Off forgets what was kept and
    /// keeps nothing more; held messages still wait and go.
    pub async fn agent_cache_keep(&self, keep: bool) -> Result<()> {
        cache_call(self.shared(), move |cache| cache.set_keeps(keep)).await
    }

    /// Phone: whether threads are kept on this phone.
    pub async fn agent_cache_keeps(&self) -> Result<bool> {
        cache_call(self.shared(), AgentCache::keeps).await
    }
}
