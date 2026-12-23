// SPDX-License-Identifier: MPL-2.0
//! Turns and what can be undone (§U5, §U6): a thread's turns and their
//! restore points, the files a turn changed and their patches, rewind (its
//! preview, its apply and its undo) and fork.
//!
//! Rewind is two steps: a preview hands out a plan whose token is used
//! once, within [`REWIND_TOKEN_MS`], by the connection that asked. Files are
//! only ever put back for G7 Link on this PC, never for a phone or the
//! launcher.

mod rewind;
mod turns;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::api::*;
use crate::host::db::TurnRow;
use crate::host::store::now_ms;
use crate::host::threads::{Registry, err, random_hex};
use crate::host::{Host, fork, git};
use turns::{Placed, Verdicts, git_error};

/// Plans waiting to be applied, at most this many at once.
const MAX_PLANS: usize = 64;

/// What a `rewind.preview` promised, until `rewind.apply` takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRewind {
    /// The connection that asked.
    pub client: u64,
    pub thread_id: String,
    pub turn: u32,
    pub conversation: bool,
    /// The files part: what the preview found (apply refuses when the
    /// files changed since).
    pub files: Option<git::RestorePlan>,
    pub expires_ms: u64,
}

/// The plans handed out, by token.
#[derive(Debug, Default)]
pub struct RewindTokens {
    plans: HashMap<String, PendingRewind>,
}

impl RewindTokens {
    /// A new token for `plan`. Expired plans go first; past [`MAX_PLANS`]
    /// the one that expires soonest goes.
    pub fn issue(&mut self, plan: PendingRewind, now_ms: u64) -> String {
        self.plans.retain(|_, p| p.expires_ms > now_ms);
        if self.plans.len() >= MAX_PLANS
            && let Some(oldest) = self.plans.iter().min_by_key(|(_, p)| p.expires_ms).map(|(t, _)| t.clone())
        {
            self.plans.remove(&oldest);
        }
        let mut token = random_hex(16);
        while self.plans.contains_key(&token) {
            token = random_hex(16);
        }
        self.plans.insert(token.clone(), plan);
        token
    }

    /// The plan for `token`, once. Unknown, expired, used, or another
    /// connection's: `NOT_FOUND`, the same for each, and the plan stays
    /// with the connection it belongs to.
    pub fn take(&mut self, token: &str, client: u64, now_ms: u64) -> Result<PendingRewind, RpcError> {
        let gone = || err(ErrorCode::NotFound, "That rewind isn't there any more. Look again.");
        match self.plans.get(token) {
            Some(plan) if plan.client != client => Err(gone()),
            Some(plan) if plan.expires_ms <= now_ms => {
                self.plans.remove(token);
                Err(gone())
            }
            Some(_) => self.plans.remove(token).ok_or_else(gone),
            None => Err(gone()),
        }
    }

    /// A connection closed: its plans go.
    pub fn forget_client(&mut self, client: u64) {
        self.plans.retain(|_, p| p.client != client);
    }

    /// A thread changed under its plans (a turn started, it was deleted).
    pub fn forget_thread(&mut self, thread_id: &str) {
        self.plans.retain(|_, p| p.thread_id != thread_id);
    }
}

/// Files may be put back for this asker: G7 Link's own page on this PC,
/// never a phone (relayed through it) or the launcher.
pub fn may_restore_files(kind: ClientKind, by: Option<&Origin>) -> bool {
    kind == ClientKind::Link && by.is_none_or(|by| by.kind != OriginKind::Phone)
}

/// A `rewind.preview` that may go on: a turn named, at least one part
/// asked for, the files part only for G7 Link on this PC.
pub fn check_preview(p: &RewindPreviewParams, kind: ClientKind) -> Result<(), RpcError> {
    if p.by.as_ref().is_some_and(|by| !by.is_valid()) {
        return Err(err(ErrorCode::BadRequest, "Bad origin."));
    }
    if p.turn == 0 || !(p.conversation || p.files) {
        return Err(err(ErrorCode::BadRequest, "Name a turn, and the conversation, the files or both."));
    }
    if p.files && !may_restore_files(kind, p.by.as_ref()) {
        return Err(err(ErrorCode::Denied, "Files are put back from G7 Link on this PC."));
    }
    Ok(())
}

/// Two folders overlap: one contains, equals or is inside the other.
/// Both are compared as given, so pass canonical paths.
pub fn folders_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The shared-folder rule (§U6.4), for G7's own threads: another thread
/// whose folder overlaps `folder` runs now, or did something after
/// `since_ms` (when the target's restore point was made). Its last change
/// counts as "did something", so the rule errs towards refusing.
pub fn shared_by_threads(reg: &Registry, thread_id: &str, folder: &Path, since_ms: u64) -> bool {
    reg.threads.iter().filter(|(id, _)| id.as_str() != thread_id).any(|(_, entry)| {
        entry.cwd.as_deref().is_some_and(|cwd| folders_overlap(cwd, folder))
            && (entry.info.state.is_running() || entry.info.updated_ms > since_ms)
    })
}

/// The same rule for sessions started outside G7 that the host follows:
/// one open now, or written after `since_ms`, in an overlapping folder.
pub fn shared_by_sessions(sessions: &[Session], folder: &Path, since_ms: u64) -> bool {
    sessions.iter().any(|s| folders_overlap(Path::new(&s.cwd), folder) && (s.open || s.updated_ms > since_ms))
}

impl Host {
    /// `thread.turns`: newest first, turns rewound away left out, each with
    /// the host's verdicts for it.
    pub async fn thread_turns(
        &self,
        p: ThreadTurnsParams,
        kind: ClientKind,
    ) -> Result<Vec<TurnInfo>, RpcError> {
        let limit = p.limit.unwrap_or(DEFAULT_TURNS_LIMIT).clamp(1, MAX_TURNS_LIMIT) as usize;
        let (agent, idle) = self.turn_owner(&p.thread_id)?;
        let can = self.agent_info(agent).await.info.can;
        let thread = p.thread_id.clone();
        let rows = self
            .store
            .db(move |db| db.turns(&thread, None, u32::MAX))
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't read the thread's turns."))?;
        let verdicts = Verdicts { agent, can: &can, idle, link: kind == ClientKind::Link };
        Ok(rows
            .iter()
            .filter(|r| p.before_turn.is_none_or(|before| r.turn < before))
            .take(limit)
            .map(|r| verdicts.info(r, &rows))
            .collect())
    }

    /// The thread's agent, and whether it is idle; `NOT_FOUND` for none.
    fn turn_owner(&self, thread_id: &str) -> Result<(AgentId, bool), RpcError> {
        let reg = self.lock_reg();
        let entry = reg.threads.get(thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        Ok((entry.info.agent, !entry.info.state.is_running()))
    }

    /// Where `thread_id`'s restore points are, for reading them.
    fn place_of_thread(&self, thread_id: &str) -> Result<git::Place, RpcError> {
        match self.place_for(&self.lock_reg(), thread_id) {
            Placed::At(place) => Ok(place),
            _ => Err(err(ErrorCode::Unavailable, "Changes weren't recorded for this turn.")),
        }
    }

    /// The refs a range's diff runs between: the first turn's `pre`, the
    /// last one's `post`; `UNAVAILABLE` unless every turn in it is ready.
    async fn range_refs(
        &self,
        thread_id: &str,
        range: TurnRange,
    ) -> Result<(String, String, Vec<TurnRow>), RpcError> {
        let thread = thread_id.to_owned();
        let rows = self
            .store
            .db(move |db| db.turns(&thread, None, u32::MAX))
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't read the thread's turns."))?;
        let span: Vec<TurnRow> =
            rows.into_iter().filter(|r| (range.first()..=range.last()).contains(&r.turn)).collect();
        let whole = range.last() - range.first() + 1;
        if span.len() != whole as usize || span.iter().any(|r| r.checkpoint != Checkpoint::Ready) {
            return Err(err(ErrorCode::Unavailable, "Changes weren't recorded for this turn."));
        }
        let refs = git::pre_ref(thread_id, range.first()).zip(git::post_ref(thread_id, range.last()));
        let (from, to) = refs.ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
        Ok((from, to, span))
    }

    /// `turn.files`: one turn's stored list, or a fresh diff for a range.
    pub async fn turn_files(&self, p: TurnFilesParams) -> Result<TurnFilesResult, RpcError> {
        let range =
            p.range().ok_or_else(|| err(ErrorCode::BadRequest, "Name a turn, or the first and last."))?;
        self.turn_owner(&p.thread_id)?;
        let (from, to, span) = self.range_refs(&p.thread_id, range).await?;
        if let TurnRange::One(turn) = range {
            let thread = p.thread_id.clone();
            let files = self
                .store
                .db(move |db| db.turn_files(&thread, turn))
                .await
                .map_err(|_| err(ErrorCode::Internal, "Couldn't read the turn's files."))?;
            let row = &span[0];
            return Ok(TurnFilesResult {
                more: row.files as usize
                    > files.iter().filter(|f| f.status != FileStatus::Unrecorded).count(),
                files,
                adds: row.adds,
                dels: row.dels,
            });
        }
        let place = self.place_of_thread(&p.thread_id)?;
        let stats = git::turn_stats(&place, &from, &to).await.map_err(git_error)?;
        Ok(TurnFilesResult { files: stats.rows, more: stats.more, adds: stats.adds, dels: stats.dels })
    }

    /// `turn.patch`: a page of one listed file's patch. The whole patch is
    /// made each time (bounded by git's own limits) and cut at line ends.
    pub async fn turn_patch(&self, p: TurnPatchParams) -> Result<TurnPatchResult, RpcError> {
        let range =
            p.range().ok_or_else(|| err(ErrorCode::BadRequest, "Name a turn, or the first and last."))?;
        if p.path.is_empty() || p.path.len() > MAX_DIFF_PATH {
            return Err(err(ErrorCode::BadRequest, "Bad path."));
        }
        // The path is looked up in the turn's own list, never taken on trust.
        let files = self
            .turn_files(TurnFilesParams {
                thread_id: p.thread_id.clone(),
                turn: p.turn,
                from_turn: p.from_turn,
                to_turn: p.to_turn,
            })
            .await?;
        if !files.files.iter().any(|f| f.path == p.path) {
            return Err(err(ErrorCode::BadRequest, "That file isn't in these changes."));
        }
        let (from, to, _) = self.range_refs(&p.thread_id, range).await?;
        let place = self.place_of_thread(&p.thread_id)?;
        let patch = git::patch(&place, &from, &to, &p.path).await.map_err(git_error)?;
        if patch.binary || patch.unrecorded {
            return Ok(TurnPatchResult {
                binary: patch.binary,
                truncated: patch.truncated,
                ..Default::default()
            });
        }
        let (page, next) =
            patch.page(p.offset.unwrap_or(0)).ok_or_else(|| err(ErrorCode::BadRequest, "Bad offset."))?;
        Ok(TurnPatchResult { patch: page.to_owned(), next, truncated: patch.truncated, binary: false })
    }

    /// `thread.fork`: a new thread whose conversation is a copy of this one
    /// through `turn` (the latest when absent). Nothing runs now: the copy
    /// is made when the new thread's first message is sent (reconcile §5).
    pub async fn thread_fork(self: &Arc<Self>, p: ThreadForkParams) -> Result<ThreadInfo, RpcError> {
        if !p.by.is_valid() || p.turn == Some(0) {
            return Err(err(ErrorCode::BadRequest, "Bad fork."));
        }
        let thread = p.thread_id.clone();
        let (agent, idle) = self.turn_owner(&thread)?;
        if !idle {
            return Err(err(ErrorCode::Busy, "Wait until it finishes."));
        }
        let rows = self.live_turns(&thread).await?;
        let last = p
            .turn
            .or_else(|| rows.first().map(|r| r.turn))
            .ok_or_else(|| err(ErrorCode::Unavailable, "There is nothing to fork yet."))?;
        if !rows.iter().any(|r| r.turn == last) {
            return Err(err(ErrorCode::NotFound, "No such turn."));
        }
        let can = self.agent_info(agent).await.info.can;
        let through = fork::through(agent, &rows, last).filter(|t| match t {
            fork::Through::Latest => can.contains(&Can::Fork),
            fork::Through::Mark(_) => can.contains(&Can::ForkAt),
        });
        let through = through.ok_or_else(|| {
            err(
                ErrorCode::Unavailable,
                format!("{} can only be forked from its latest message.", agent.display_name()),
            )
        })?;
        let (new, hint, worktree_dir) = {
            let reg = self.lock_reg();
            if reg.threads.len() >= MAX_THREADS_STORED {
                return Err(err(ErrorCode::Limit, "G7 keeps up to 5,000 threads. Delete some first."));
            }
            let entry =
                reg.threads.get(&thread).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            if entry.cwd.is_none() || entry.info.readonly.is_some() {
                return Err(err(ErrorCode::Denied, "Its folder isn't one of your agent folders."));
            }
            let hint = match (
                fork::launch_hint(entry, through.mark()),
                entry.pending_fork.as_deref().and_then(fork::LaunchHint::decode),
            ) {
                (Ok(hint), _) => hint,
                (Err(_), Some(from)) => fork::LaunchHint::new(agent, &from.from, through.mark())
                    .ok_or_else(|| err(ErrorCode::Unavailable, "There is nothing to fork yet."))?,
                (Err(e), None) => return Err(e),
            };
            let mut id = random_hex(16);
            while reg.threads.contains_key(&id) {
                id = random_hex(16);
            }
            let now = now_ms();
            let parent = &entry.info;
            // A copy keeps its source's mode, whoever made it.
            let new = ThreadInfo {
                id,
                state: State::Done,
                mode: parent.mode,
                origin: p.by.clone(),
                created_ms: now,
                updated_ms: now,
                state_since_ms: now,
                last_seq: 0,
                pending: 0,
                summary: None,
                error: None,
                native_id: None,
                step: None,
                plan: None,
                continued: false,
                answered_model: None,
                queued: Vec::new(),
                queue_held: false,
                context: None,
                asking: 0,
                pinned: false,
                archived: false,
                unread: false,
                snoozed_until_ms: None,
                turns: last,
                forked_from: Some(Box::new(ForkedFrom {
                    thread_id: thread.clone(),
                    turn: p.turn,
                    title: parent.title.clone(),
                })),
                found: false,
                readonly: None,
                undo: None,
                wrote: None,
                ports: Vec::new(),
                runs: Vec::new(),
                ..parent.clone()
            };
            // A worktree thread's fork works in the same worktree.
            (new, hint, entry.worktree_dir.clone())
        };
        let (from, info) = (thread.clone(), new.clone());
        let loaded = self
            .store
            .db(move |db| {
                db.copy_thread(&from, last, &info)?;
                db.load_thread(&info.id)
            })
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't copy the thread."))?
            .ok_or_else(|| err(ErrorCode::Internal, "Couldn't copy the thread."))?;
        let folder_label = new.folder_label.clone();
        let info = {
            let mut reg = self.lock_reg();
            let folders = reg.folders.clone();
            let mut entry = crate::host::threads::Registry::entry_from(loaded, &folders);
            if entry.info.worktree.is_some() {
                entry.worktree_dir = worktree_dir;
                entry.cwd = reg.work_dir(&entry);
            }
            entry.pending_fork = Some(hint.encode());
            entry.info.forked_from = new.forked_from.clone();
            // After the copied items, so it shows under them (§U6.5).
            let notice = crate::host::threads::Entry::marked_notice(
                &mut entry,
                &format!("Forked from here. The files in {folder_label} are as they are now."),
                NoticeKind::Forked,
            );
            crate::host::threads::emit_state(self, &mut entry);
            crate::host::threads::emit_item(self, &entry.info.id.clone(), &notice);
            let info = entry.info.clone();
            reg.threads.insert(info.id.clone(), entry);
            info
        };
        if p.by.kind == OriginKind::Phone {
            crate::host::threads::notify(
                self,
                crate::host::notify::Note::PhoneStarted { thread: info.clone(), continued: false },
            );
        }
        Ok(info)
    }
}

#[cfg(test)]
mod tests;
