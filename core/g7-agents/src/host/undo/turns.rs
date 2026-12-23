// SPDX-License-Identifier: MPL-2.0
//! Turns and their restore points (§U5.2, §U5.3).

use std::path::Path;
use std::sync::Arc;

use crate::api::*;
use crate::host::agents::UserInput;
use crate::host::db::TurnRow;
use crate::host::store::now_ms;
use crate::host::threads::{Entry, Registry, err};
use crate::host::{Host, fork, git};

// ---- Turns and their restore points (§U5.2, §U5.3) ----

/// What a client is told it may do with each turn.
pub(crate) struct Verdicts<'a> {
    pub agent: AgentId,
    /// The agent's abilities.
    pub can: &'a [Can],
    /// The thread neither works nor waits.
    pub idle: bool,
    /// The asker is G7 Link on this PC (files may be put back for it).
    pub link: bool,
}

impl Verdicts<'_> {
    /// A copy of the session through turn `last` can be made.
    pub fn copies(&self, rows: &[TurnRow], last: u32) -> bool {
        match fork::through(self.agent, rows, last) {
            Some(fork::Through::Latest) => self.can.contains(&Can::Fork),
            Some(fork::Through::Mark(_)) => self.can.contains(&Can::ForkAt),
            None => false,
        }
    }

    /// `row` as a client sees it; `rows` are the thread's turns not rewound away.
    pub fn info(&self, row: &TurnRow, rows: &[TurnRow]) -> TurnInfo {
        let copy = |last: u32| self.copies(rows, last);
        TurnInfo {
            can_fork: self.idle && copy(row.turn),
            can_rewind: self.idle && (row.turn == 1 || copy(row.turn - 1)),
            can_restore: self.idle
                && self.link
                && row.checkpoint == Checkpoint::Ready
                && row.pre_oid.is_some(),
            ..row.info()
        }
    }
}

/// Where a thread's restore points would be taken.
pub(crate) enum Placed {
    At(git::Place),
    /// The folder's switch is off.
    Off,
    /// No git, no folder, or not a place git can use.
    Nowhere,
}

/// A restore point to take before a turn's message goes to the agent.
pub(crate) struct PreCapture {
    place: git::Place,
    refname: String,
    lock: Arc<tokio::sync::Mutex<()>>,
    pub(super) turn: u32,
}

/// Why a rewind can't be done, in the words of §U9.4.
pub(super) fn block_text(block: RewindBlock, agent: AgentId) -> String {
    match block {
        RewindBlock::Shared => "Another thread worked in this folder since then.".to_owned(),
        RewindBlock::Busy => {
            "Git is in the middle of something in this folder. Finish it, then try again.".to_owned()
        }
        RewindBlock::NoCheckpoint => "No restore point for this turn.".to_owned(),
        RewindBlock::NotGit => "This isn't a git repository, so G7 can't undo file changes here.".to_owned(),
        RewindBlock::Expired => "This restore point is no longer kept.".to_owned(),
        RewindBlock::Off => "Restore points are off for this folder.".to_owned(),
        RewindBlock::Agent => format!("{} can only be forked from its latest message.", agent.display_name()),
    }
}

/// A git failure as a client hears it.
pub(super) fn git_error(e: git::GitError) -> RpcError {
    match e {
        git::GitError::Busy => err(ErrorCode::Busy, "Git is busy in this folder."),
        git::GitError::Gone | git::GitError::NotFound => {
            err(ErrorCode::Unavailable, "This restore point is no longer kept.")
        }
        git::GitError::Changed => err(ErrorCode::Conflict, "The files changed. Look again."),
        _ => err(ErrorCode::Unavailable, "Git couldn't read the changes."),
    }
}

impl Host {
    /// Where `thread_id`'s restore points go: G7's repository for its
    /// folder, unless git is missing or the folder's switch is off.
    pub(crate) fn place_for(&self, reg: &Registry, thread_id: &str) -> Placed {
        let off = reg
            .threads
            .get(thread_id)
            .and_then(|e| reg.folders.iter().find(|f| f.id == e.info.folder_id))
            .is_some_and(|f| !f.checkpoints);
        if off {
            return Placed::Off;
        }
        self.place_any(reg, thread_id).map_or(Placed::Nowhere, Placed::At)
    }

    /// Where `thread_id`'s restore points are, whatever its folder's switch
    /// says now (to read or delete the ones already taken).
    pub(crate) fn place_any(&self, reg: &Registry, thread_id: &str) -> Option<git::Place> {
        let entry = reg.threads.get(thread_id)?;
        let folder = reg.folders.iter().find(|f| f.id == entry.info.folder_id)?;
        git::Place::new(
            self.git.clone()?,
            &git::checkpoints_dir(&self.config.data_dir),
            &folder.id,
            entry.cwd.as_deref()?,
        )
    }

    /// A folder's own place (its whole repository).
    pub(crate) fn folder_place(&self, folder: &Folder) -> Option<git::Place> {
        let checkpoints = git::checkpoints_dir(&self.config.data_dir);
        git::Place::new(self.git.clone()?, &checkpoints, &folder.id, Path::new(&folder.path))
    }

    /// Turns that were running when the host stopped: each closes as
    /// stopped, with a second restore point taken now (§U5.3).
    pub(crate) fn recover_turns(self: &Arc<Self>, threads: Vec<String>) {
        if threads.is_empty() {
            return;
        }
        let host = self.clone();
        tokio::spawn(async move {
            for thread in threads {
                let owned = thread.clone();
                let Ok(rows) = host.store.db(move |db| db.turns(&owned, None, 1)).await else { continue };
                let Some(mut row) = rows.into_iter().next().filter(|r| r.ended.is_none()) else { continue };
                row.ended = Some(TurnEnd::Stopped);
                row.ended_ms = Some(now_ms());
                let placed = {
                    let reg = host.lock_reg();
                    row.last_seq = reg.threads.get(&thread).map(|e| e.info.last_seq);
                    host.place_any(&reg, &thread).map_or(Placed::Nowhere, Placed::At)
                };
                let row = host.settle_turn(&thread, row, placed).await;
                if let Some(entry) = host.lock_reg().threads.get_mut(&thread) {
                    entry.row = Some(row);
                }
            }
        });
    }

    /// Refs of threads the database no longer has, in every folder's
    /// repository, are deleted (§U5.6): at start.
    pub(crate) fn sweep_orphan_refs(self: &Arc<Self>) {
        let (places, known): (Vec<git::Place>, std::collections::HashSet<String>) = {
            let reg = self.lock_reg();
            (
                reg.folders.iter().filter_map(|f| self.folder_place(f)).collect(),
                reg.threads.keys().cloned().collect(),
            )
        };
        tokio::spawn(async move {
            for place in places {
                if !place.repo().is_dir() {
                    continue;
                }
                let Ok(ids) = git::thread_ids(&place).await else { continue };
                for id in ids.iter().filter(|id| !known.contains(*id)) {
                    if let Some(prefix) = git::thread_refs(id) {
                        let _ = git::delete_refs(&place, &prefix).await;
                    }
                }
            }
        });
    }

    /// The row of the turn `entry` just began. A turn that starts with a
    /// person's message (`placed` given) gets a restore point first: what
    /// it needs is returned, and the message must wait for it. Other turns
    /// (one the agent started for a steer, a denial's words) get none.
    pub(crate) fn open_turn(
        &self,
        entry: &mut Entry,
        prompt_seq: u64,
        placed: Option<Placed>,
    ) -> Option<PreCapture> {
        // A new turn ends what the last rewind could undo.
        if entry.info.undo.is_some() {
            self.end_undo(entry);
            crate::host::threads::emit_state(self, entry);
        }
        let thread = entry.info.id.clone();
        let mut row = TurnRow::new(entry.turn_no(), prompt_seq, now_ms());
        let pre = match placed {
            None => {
                row.checkpoint = Checkpoint::Missing;
                None
            }
            Some(Placed::Off) => {
                row.checkpoint = Checkpoint::Missing;
                row.why = Some(CheckpointWhy::Off);
                None
            }
            Some(Placed::Nowhere) => {
                row.checkpoint = Checkpoint::NotGit;
                None
            }
            Some(Placed::At(place)) => git::pre_ref(&thread, row.turn).map(|refname| PreCapture {
                place,
                refname,
                lock: entry.captures.clone(),
                turn: row.turn,
            }),
        };
        if pre.is_none() && row.checkpoint == Checkpoint::Pending {
            row.checkpoint = Checkpoint::NotGit;
        }
        self.save_turn(&thread, &row, None);
        self.hub.broadcast(&Event::ThreadTurn(ThreadTurnEvent { thread_id: thread, turn: row.info() }));
        entry.row = Some(row);
        pre
    }

    fn save_turn(&self, thread_id: &str, row: &TurnRow, files: Option<Vec<TurnFile>>) {
        let (thread, row) = (thread_id.to_owned(), row.clone());
        self.store.db_later("save a turn", move |db| db.save_turn(&thread, &row, files.as_deref()));
    }

    /// Takes `pre`'s restore point (at most [`git::PRE_BUDGET`], after the
    /// last turn's own has settled), then gives the agent `input`, unless the
    /// turn ended meanwhile.
    pub(crate) fn deliver_after(
        self: &Arc<Self>,
        thread_id: &str,
        pre: PreCapture,
        input: UserInput,
        bin: Option<std::path::PathBuf>,
    ) {
        let host = self.clone();
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            let guard = pre.lock.clone().lock_owned().await;
            let captured = git::capture(&pre.place, &pre.refname, git::PRE_BUDGET).await;
            let mut reg = host.lock_reg();
            let Some(entry) = reg.threads.get_mut(&thread) else { return };
            if let Some(row) = entry.row.as_mut().filter(|r| r.turn == pre.turn) {
                match captured {
                    git::Capture::Ready { oid, head, skipped, .. } => {
                        row.pre_oid = Some(oid);
                        row.pre_head = Some(head);
                        row.skipped = skipped;
                        row.skipped.truncate(crate::host::db::MAX_SKIPPED);
                    }
                    git::Capture::Missing(why) => {
                        row.checkpoint = Checkpoint::Missing;
                        row.why = Some(why);
                    }
                    git::Capture::NotGit => row.checkpoint = Checkpoint::NotGit,
                }
                let row = row.clone();
                host.save_turn(&thread, &row, None);
                if row.checkpoint != Checkpoint::Pending {
                    let event = ThreadTurnEvent { thread_id: thread.clone(), turn: row.info() };
                    host.hub.broadcast(&Event::ThreadTurn(event));
                }
            }
            drop(guard);
            if entry.turn_no() == pre.turn && entry.info.state.is_running() {
                host.deliver_input(&mut reg, &thread, input, bin.as_deref());
            }
        });
    }

    /// The agent's mark of the running turn (`Step::TurnMark`): kept once.
    pub(crate) fn turn_marked(&self, entry: &mut Entry, mark: String) {
        let Some(row) = entry.row.as_mut().filter(|r| r.native_mark.is_none()) else { return };
        if fork::is_mark(&mark) {
            row.native_mark = Some(mark);
            let row = row.clone();
            self.save_turn(&entry.info.id, &row, None);
        }
    }

    /// The running turn ended with `outcome`: its row closes, and its
    /// second restore point and what changed follow in the background
    /// (at most [`git::POST_BUDGET`]).
    pub(crate) fn close_turn(self: &Arc<Self>, reg: &Registry, thread_id: &str, outcome: Outcome) {
        let placed = self.place_for(reg, thread_id);
        let Some(entry) = reg.threads.get(thread_id) else { return };
        let Some(mut row) = entry.row.clone().filter(|r| r.ended.is_none()) else { return };
        row.ended = Some(match outcome {
            Outcome::Done => TurnEnd::Done,
            Outcome::Failed => TurnEnd::Failed,
            Outcome::Interrupted => TurnEnd::Stopped,
        });
        row.ended_ms = Some(now_ms());
        row.last_seq = Some(entry.info.last_seq);
        let (lock, agent) = (entry.captures.clone(), entry.info.agent);
        self.save_turn(thread_id, &row, None);
        self.hub.broadcast(&Event::ThreadTurn(ThreadTurnEvent {
            thread_id: thread_id.to_owned(),
            turn: row.info(),
        }));
        let host = self.clone();
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            // After this turn's first restore point, whenever that settles.
            let _guard = lock.lock_owned().await;
            let settled = {
                let mut reg = host.lock_reg();
                let current =
                    reg.threads.get_mut(&thread).and_then(|e| e.row.as_mut()).filter(|r| r.turn == row.turn);
                if let Some(current) = current {
                    current.ended = row.ended;
                    current.ended_ms = row.ended_ms;
                    current.last_seq = row.last_seq;
                    row = current.clone();
                }
                row.clone()
            };
            let row = host.settle_turn(&thread, settled, placed).await;
            if let Some(current) = host
                .lock_reg()
                .threads
                .get_mut(&thread)
                .and_then(|e| e.row.as_mut())
                .filter(|r| r.turn == row.turn)
            {
                *current = row.clone();
            }
            host.announce_turns(&thread, agent, &[row.turn, row.turn.saturating_sub(1)]).await;
        });
    }

    /// Takes a closed turn's second restore point and what changed.
    async fn settle_turn(self: &Arc<Self>, thread: &str, mut row: TurnRow, placed: Placed) -> TurnRow {
        let refs = git::pre_ref(thread, row.turn).zip(git::post_ref(thread, row.turn));
        let (Placed::At(place), Some((pre, post)), Some(_)) = (placed, refs, row.pre_oid.clone()) else {
            if row.checkpoint == Checkpoint::Pending {
                row.checkpoint = Checkpoint::Missing;
            }
            self.save_turn(thread, &row, None);
            return row;
        };
        let mut files = None;
        match git::capture(&place, &post, git::POST_BUDGET).await {
            git::Capture::Ready { oid, head, skipped, .. } => {
                row.post_oid = Some(oid);
                row.post_head = Some(head);
                for path in skipped {
                    if row.skipped.len() < crate::host::db::MAX_SKIPPED && !row.skipped.contains(&path) {
                        row.skipped.push(path);
                    }
                }
                match git::turn_stats(&place, &pre, &post).await {
                    Ok(stats) => {
                        row.checkpoint = Checkpoint::Ready;
                        row.why = None;
                        (row.files, row.adds, row.dels) = (stats.files, stats.adds, stats.dels);
                        files = Some(stats.rows);
                    }
                    Err(_) => {
                        row.checkpoint = Checkpoint::Missing;
                        row.why = Some(CheckpointWhy::Refused);
                    }
                }
            }
            git::Capture::Missing(why) => {
                row.checkpoint = Checkpoint::Missing;
                row.why = Some(why);
            }
            git::Capture::NotGit => row.checkpoint = Checkpoint::NotGit,
        }
        self.save_turn(thread, &row, files);
        // Only the newest restore points are kept.
        let owned = thread.to_owned();
        if let Ok(refs) = self.store.db(move |db| db.expire_turns(&owned, KEPT_RESTORE_POINTS)).await {
            for prefix in refs {
                let _ = git::delete_refs(&place, &prefix).await;
            }
        }
        row
    }

    /// Sends `thread.turn` for `turns` as they are now, with the verdicts
    /// an idle thread has (each client still hides them while it works).
    pub(crate) async fn announce_turns(&self, thread: &str, agent: AgentId, turns: &[u32]) {
        let owned = thread.to_owned();
        let Ok(rows) = self.store.db(move |db| db.turns(&owned, None, u32::MAX)).await else { return };
        let can = self.agent_info(agent).await.info.can;
        let idle = self.lock_reg().threads.get(thread).is_some_and(|e| !e.info.state.is_running());
        let verdicts = Verdicts { agent, can: &can, idle, link: true };
        for row in rows.iter().filter(|r| turns.contains(&r.turn)) {
            let mut turn = verdicts.info(row, &rows);
            // `can_restore` is per client: an event says what the PC may do.
            turn.can_restore = turn.can_restore && row.pre_oid.is_some();
            self.hub.broadcast(&Event::ThreadTurn(ThreadTurnEvent { thread_id: thread.to_owned(), turn }));
        }
    }
}
