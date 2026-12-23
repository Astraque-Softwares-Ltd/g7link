// SPDX-License-Identifier: MPL-2.0
//! Rewinding a thread: the preview, the files and the conversation, and taking it back.

use std::sync::Arc;

use super::turns::{Placed, Verdicts, block_text};
use super::{PendingRewind, check_preview, may_restore_files, shared_by_sessions, shared_by_threads};
use crate::api::*;
use crate::host::db::TurnRow;
use crate::host::store::now_ms;
use crate::host::threads::{Entry, err};
use crate::host::{Host, fork, git};

impl Host {
    /// `rewind.preview`: what a rewind to before `turn` would do. Nothing
    /// changes but the snapshot of the files a files part takes.
    pub async fn rewind_preview(
        self: &Arc<Self>,
        p: RewindPreviewParams,
        client: u64,
        kind: ClientKind,
    ) -> Result<RewindPlan, RpcError> {
        check_preview(&p, kind)?;
        let thread = p.thread_id.clone();
        let (agent, idle) = self.turn_owner(&thread)?;
        if !idle {
            return Err(err(ErrorCode::Busy, "Wait until it finishes."));
        }
        let rows = self.live_turns(&thread).await?;
        let target = rows.iter().find(|r| r.turn == p.turn).cloned();
        let target = target.ok_or_else(|| err(ErrorCode::NotFound, "No such turn."))?;
        let can = self.agent_info(agent).await.info.can;
        let mut blocked = None;
        let mut cut = None;
        if p.conversation {
            let copy =
                p.turn == 1 || Verdicts { agent, can: &can, idle, link: false }.copies(&rows, p.turn - 1);
            if copy {
                let (owned, turn) = (thread.clone(), p.turn);
                let range = self.store.db(move |db| db.cut_preview(&owned, turn)).await;
                let range = range.map_err(|_| err(ErrorCode::Internal, "Couldn't read the thread."))?;
                cut = Some(RewindCut { turns: range.turns, messages: range.messages });
            } else {
                blocked = Some(RewindBlock::Agent);
            }
        }
        let mut files = None;
        if p.files {
            match self.plan_files(&thread, &target, &rows).await {
                Ok(plan) => files = Some(plan),
                Err(block) => blocked = Some(block),
            }
        }
        if cut.is_none() && files.is_none() {
            return Err(err(
                ErrorCode::Unavailable,
                block_text(blocked.unwrap_or(RewindBlock::Agent), agent),
            ));
        }
        let now = now_ms();
        let expires_ms = now + REWIND_TOKEN_MS;
        let wire = files.as_ref().map(git::RestorePlan::wire);
        let pending = PendingRewind {
            client,
            thread_id: thread.clone(),
            turn: p.turn,
            conversation: cut.is_some(),
            files,
            expires_ms,
        };
        let token = self.rewinds.lock().unwrap_or_else(|e| e.into_inner()).issue(pending, now);
        Ok(RewindPlan { token, expires_ms, thread_id: thread, turn: p.turn, cut, files: wire, blocked })
    }

    /// The thread's turns that weren't rewound away, newest first.
    pub(super) async fn live_turns(&self, thread: &str) -> Result<Vec<TurnRow>, RpcError> {
        let owned = thread.to_owned();
        self.store
            .db(move |db| db.turns(&owned, None, u32::MAX))
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't read the thread's turns."))
    }

    /// The files part of a rewind to before `target`: refused while the
    /// folder is shared (§U6.4), without a restore point, or when git says so.
    async fn plan_files(
        self: &Arc<Self>,
        thread: &str,
        target: &TurnRow,
        rows: &[TurnRow],
    ) -> Result<git::RestorePlan, RewindBlock> {
        let (place, folder) = {
            let reg = self.lock_reg();
            let place = match self.place_for(&reg, thread) {
                Placed::At(place) => place,
                Placed::Off => return Err(RewindBlock::Off),
                Placed::Nowhere => return Err(RewindBlock::NotGit),
            };
            if shared_by_threads(&reg, thread, place.folder(), target.started_ms) {
                return Err(RewindBlock::Shared);
            }
            let folder = place.folder().to_owned();
            (place, folder)
        };
        let sessions = self.sessions_list(MAX_SESSIONS).await;
        if shared_by_sessions(&sessions, &folder, target.started_ms) {
            return Err(RewindBlock::Shared);
        }
        match target.checkpoint {
            Checkpoint::Expired => return Err(RewindBlock::Expired),
            Checkpoint::NotGit => return Err(RewindBlock::NotGit),
            _ if target.pre_oid.is_none() => {
                return Err(if target.why == Some(CheckpointWhy::Off) {
                    RewindBlock::Off
                } else {
                    RewindBlock::NoCheckpoint
                });
            }
            _ => {}
        }
        let pre = git::pre_ref(thread, target.turn).ok_or(RewindBlock::NoCheckpoint)?;
        let last_post =
            rows.iter().find(|r| r.post_oid.is_some()).and_then(|r| git::post_ref(thread, r.turn));
        git::plan_restore(&place, thread, &pre, last_post.as_deref(), &target.skipped)
            .await
            .map_err(git::Blocked::block)
    }

    /// `rewind.apply`, for the connection that asked for the plan.
    pub async fn rewind_apply(
        self: &Arc<Self>,
        p: RewindApplyParams,
        client: u64,
        kind: ClientKind,
    ) -> Result<RewindApplyResult, RpcError> {
        if !p.by.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let pending =
            self.rewinds.lock().unwrap_or_else(|e| e.into_inner()).take(&p.token, client, now_ms())?;
        if pending.files.is_some() && !may_restore_files(kind, Some(&p.by)) {
            return Err(err(ErrorCode::Denied, "Files are put back from G7 Link on this PC."));
        }
        let thread = pending.thread_id.clone();
        let (agent, idle) = self.turn_owner(&thread)?;
        if !idle {
            return Err(err(ErrorCode::Busy, "Wait until it finishes."));
        }
        let rows = self.live_turns(&thread).await?;
        let target = rows.iter().find(|r| r.turn == pending.turn).cloned();
        let target = target.ok_or_else(|| err(ErrorCode::NotFound, "No such turn."))?;
        // The prompt goes back to the composer: read before it is cut.
        let prompt = if p.refill { self.item_at(&thread, target.prompt_seq).await } else { None };
        let place = self.place_any(&self.lock_reg(), &thread);
        let mut left = Vec::new();
        let mut restored = 0u32;
        if let (Some(plan), Some(place)) = (&pending.files, &place) {
            left = git::apply_restore(place, plan, p.include_later).await.map_err(|e| match e {
                git::GitError::Changed | git::GitError::Busy => {
                    err(ErrorCode::Conflict, "The files changed. Look again.")
                }
                git::GitError::Gone => err(ErrorCode::Unavailable, "This restore point is no longer kept."),
                _ => err(ErrorCode::Internal, "Git couldn't put the files back."),
            })?;
            let changed = plan.files.iter().filter(|f| p.include_later || !f.later).count();
            restored = u32::try_from(changed.saturating_sub(left.len())).unwrap_or(u32::MAX);
        } else if pending.files.is_some() {
            return Err(err(ErrorCode::Unavailable, "Restore points are off for this folder."));
        }
        let files = pending.files.is_some();
        if pending.conversation
            && let Err(e) = self.cut_conversation(&thread, agent, &rows, pending.turn).await
        {
            // The thread is as it was: its files too.
            if files && let Some(place) = &place {
                self.put_back(place, &thread).await;
            }
            return Err(e);
        }
        let until_ms = now_ms() + UNDO_MS;
        let thread_info = {
            let mut reg = self.lock_reg();
            let entry =
                reg.threads.get_mut(&thread).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            entry.info.undo = Some(UndoInfo { until_ms, files });
            let (kind, text) = match (pending.conversation, p.refill) {
                (false, _) => (
                    NoticeKind::FilesRestored,
                    format!(
                        "Restored the files to before this message. {} still remembers what it did.",
                        agent.display_name()
                    ),
                ),
                (true, true) => (NoticeKind::EditFromHere, "Rewound to here".to_owned()),
                (true, false) if files => {
                    (NoticeKind::Rewound, format!("Rewound to here. Restored {restored} files."))
                }
                (true, false) => (NoticeKind::Rewound, "Rewound to here".to_owned()),
            };
            let notice = crate::host::threads::Entry::marked_notice(entry, &text, kind);
            crate::host::threads::emit_state(self, entry);
            crate::host::threads::emit_item(self, &thread, &notice);
            entry.info.clone()
        };
        if let Some(item) = prompt {
            self.draft_refill(&thread, item.text.unwrap_or_default(), item.images, Some(p.by.clone()));
        }
        let left = left
            .into_iter()
            .take(MAX_REWIND_LEFT)
            .map(|l| RewindLeft { path: l.path, why: cut(l.why.text(), MAX_LEFT_WHY).to_owned() })
            .collect();
        Ok(RewindApplyResult { thread: thread_info, left })
    }

    /// One stored item, before a cut hides it.
    async fn item_at(&self, thread: &str, seq: u64) -> Option<Item> {
        let owned = thread.to_owned();
        let items = self.store.db(move |db| db.read_items(&owned, Some(seq + 1), 1)).await.ok()?;
        items.into_iter().find(|i| i.seq == seq && i.kind == ItemKind::User)
    }

    /// Puts the files back as they were before the last rewind changed them.
    async fn put_back(&self, place: &git::Place, thread: &str) -> bool {
        let Some(undo) = git::undo_ref(thread) else { return false };
        match git::plan_restore(place, thread, &undo, None, &[]).await {
            Ok(plan) => git::apply_restore(place, &plan, true).await.is_ok(),
            Err(_) => false,
        }
    }

    /// Cuts turns `from_turn`… from the conversation: the agent continues
    /// from a copy of its session ending before them (§U6.2, §U6.3 step 3-4).
    async fn cut_conversation(
        self: &Arc<Self>,
        thread: &str,
        agent: AgentId,
        rows: &[TurnRow],
        from_turn: u32,
    ) -> Result<(), RpcError> {
        // What the copy is made from, and how.
        let through = if from_turn == 1 {
            None
        } else {
            Some(fork::through(agent, rows, from_turn - 1).ok_or_else(|| {
                err(
                    ErrorCode::Unavailable,
                    format!("{} can only be forked from its latest message.", agent.display_name()),
                )
            })?)
        };
        let (native, pending, prior) = match &through {
            // Before the first turn: the next message starts a new session.
            None => {
                let prior = self.lock_reg().threads.get(thread).and_then(|e| e.info.native_id.clone());
                (String::new(), None, prior)
            }
            Some(through) => {
                let (job, pending_from, prior) = {
                    let reg = self.lock_reg();
                    let entry =
                        reg.threads.get(thread).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
                    let pending_from = entry.pending_fork.as_deref().and_then(fork::LaunchHint::decode);
                    let job = entry
                        .info
                        .native_id
                        .is_some()
                        .then(|| fork::fork_native(self, entry, through.mark()));
                    (job, pending_from, entry.info.native_id.clone())
                };
                match (job, pending_from) {
                    (Some(job), _) => match job.await? {
                        fork::Forked::Now(id) => (id, None, prior),
                        // Claude: the copy names itself when it first runs.
                        fork::Forked::AtNextStart(hint) => {
                            (prior.clone().unwrap_or_default(), Some(hint.encode()), prior)
                        }
                    },
                    // A fork not yet run: a new hint from the same source.
                    (None, Some(from)) => {
                        let hint = fork::LaunchHint::new(agent, &from.from, through.mark())
                            .ok_or_else(|| err(ErrorCode::Unavailable, "There is nothing to rewind yet."))?;
                        (String::new(), Some(hint.encode()), None)
                    }
                    (None, None) => {
                        return Err(err(ErrorCode::Unavailable, "There is nothing to rewind yet."));
                    }
                }
            }
        };
        // One undoable rewind at a time: an older one is made final first.
        let (owned, keep) = (thread.to_owned(), native.clone());
        let cut_range = self
            .store
            .db(move |db| match db.cut(&owned, from_turn, &keep) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let refs = db.purge_cut(&owned)?;
                    db.cut(&owned, from_turn, &keep).map(|range| (range, refs))
                }
                other => other.map(|range| (range, Vec::new())),
            })
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't rewind the thread."))?;
        let (range, purged) = cut_range;
        let place = self.place_any(&self.lock_reg(), thread);
        if let Some(place) = place {
            tokio::spawn(async move {
                for prefix in purged {
                    let _ = git::delete_refs(&place, &prefix).await;
                }
            });
        }
        let mut reg = self.lock_reg();
        let entry = reg.threads.get_mut(thread).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        entry.kept.prior_native_id = prior;
        entry.info.native_id = (!native.is_empty()).then_some(native);
        entry.pending_fork = pending;
        entry.info.turns = from_turn - 1;
        entry.row = None;
        self.hub.broadcast(&Event::ThreadCut(ThreadCutEvent {
            thread_id: thread.to_owned(),
            from_seq: range.from_seq,
            to_seq: range.to_seq,
            restored: false,
        }));
        Ok(())
    }

    /// `rewind.undo`: the last rewind is taken back while it can be.
    pub async fn rewind_undo(
        self: &Arc<Self>,
        p: RewindUndoParams,
        kind: ClientKind,
    ) -> Result<ThreadInfo, RpcError> {
        if !p.by.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let thread = p.thread_id.clone();
        let (undo, idle, place) = {
            let reg = self.lock_reg();
            let entry =
                reg.threads.get(&thread).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            (entry.info.undo, !entry.info.state.is_running(), self.place_any(&reg, &thread))
        };
        let undo = undo.ok_or_else(|| err(ErrorCode::NotFound, "There is nothing to undo."))?;
        if !idle {
            return Err(err(ErrorCode::Busy, "Wait until it finishes."));
        }
        if undo.files {
            if !may_restore_files(kind, Some(&p.by)) {
                return Err(err(ErrorCode::Denied, "Files are put back from G7 Link on this PC."));
            }
            let place =
                place.ok_or_else(|| err(ErrorCode::Unavailable, "This restore point is no longer kept."))?;
            if !self.put_back(&place, &thread).await {
                return Err(err(ErrorCode::Conflict, "The files couldn't be put back. Look again."));
            }
        }
        // A files-only rewind cut nothing: there is nothing to bring back.
        let owned = thread.clone();
        let range = self
            .store
            .db(move |db| db.uncut(&owned))
            .await
            .ok()
            .filter(|r| r.to_seq >= r.from_seq && r.to_seq > 0);
        let mut reg = self.lock_reg();
        let entry =
            reg.threads.get_mut(&thread).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        if range.is_some() {
            entry.info.native_id = entry.kept.prior_native_id.take().or(entry.info.native_id.take());
            entry.pending_fork = None;
        }
        entry.info.undo = None;
        crate::host::threads::emit_state(self, entry);
        let info = entry.info.clone();
        drop(reg);
        if let Some(range) = range {
            self.hub.broadcast(&Event::ThreadCut(ThreadCutEvent {
                thread_id: thread,
                from_seq: range.from_seq,
                to_seq: range.to_seq,
                restored: true,
            }));
        }
        Ok(info)
    }

    /// An undo that has run out (24 h) or that a new turn ended: the cut
    /// turns and their restore points go for good.
    pub(crate) fn end_undo(&self, entry: &mut Entry) {
        if entry.info.undo.take().is_none() {
            return;
        }
        entry.kept.prior_native_id = None;
        let thread = entry.info.id.clone();
        let store = self.store.clone();
        let place = self.place_for_entry(entry);
        tokio::spawn(async move {
            let owned = thread.clone();
            if let Ok(refs) = store.db(move |db| db.purge_cut(&owned)).await
                && let Some(place) = place
            {
                for prefix in refs {
                    let _ = git::delete_refs(&place, &prefix).await;
                }
            }
        });
    }

    /// `entry`'s place, from what it holds (its folder must still be listed).
    fn place_for_entry(&self, entry: &Entry) -> Option<git::Place> {
        let checkpoints = git::checkpoints_dir(&self.config.data_dir);
        git::Place::new(self.git.clone()?, &checkpoints, &entry.info.folder_id, entry.cwd.as_deref()?)
    }

    /// Undos past their time end, in every thread (the 5 s tick).
    pub(crate) fn expire_undos(&self) {
        let now = now_ms();
        let mut reg = self.lock_reg();
        for entry in reg.threads.values_mut().filter(|e| e.info.undo.is_some_and(|u| u.until_ms <= now)) {
            self.end_undo(entry);
            crate::host::threads::emit_state(self, entry);
        }
    }
}
