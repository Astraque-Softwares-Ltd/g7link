// SPDX-License-Identifier: MPL-2.0
//! How a turn ends: stopped, finished or steered, with what is left open; and closing idle
//! processes.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::entry::{clean_error, summary_of};
use super::events::flush_stream;
use super::{
    Entry, REPLY_NOT_SENT, Registry, STEER_GRACE, Turn, emit_item, emit_state, err, notify,
    notify_unless_viewed,
};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::{self, Answer, DenyReason, QuestionReply, SessionCmd, TurnEnd, UserInput, code};
use crate::host::notify::Note;
use crate::host::store::now_ms;

impl Host {
    pub fn thread_interrupt(self: &Arc<Self>, thread_id: &str) -> Result<(), RpcError> {
        let mut reg = self.lock_reg();
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        };
        if !entry.info.state.is_running() || entry.turn.interrupt_requested {
            return Ok(());
        }
        entry.turn.interrupt_requested = true;
        // Stopped before a denial's words went as the next turn: they don't.
        if entry.follow_up.take().is_some() {
            let notice = entry.notice(REPLY_NOT_SENT);
            emit_item(self, thread_id, &notice);
        }
        let turn_no = entry.turn_no;
        let sent = entry.session.as_ref().is_some_and(|s| s.cmds.send(SessionCmd::Interrupt).is_ok());
        if !sent {
            self.finish_turn(&mut reg, thread_id, TurnEnd::interrupted());
            return Ok(());
        }
        let host = Arc::downgrade(self);
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(agents::INTERRUPT_GRACE).await;
            let Some(host) = host.upgrade() else { return };
            let reg = host.lock_reg();
            if let Some(entry) = reg.threads.get(&thread)
                && entry.turn_no == turn_no
                && entry.info.state.is_running()
                && let Some(session) = &entry.session
            {
                // The agent didn't stop on its own: stop the process. The
                // exit ends the turn as interrupted.
                let _ = session.cmds.send(SessionCmd::Kill);
            }
        });
        Ok(())
    }

    /// Cancels the thread's waiting requests: the turn they belong to ended.
    fn cancel_requests(&self, reg: &mut Registry, thread_id: &str) {
        let tokens: Vec<String> = reg
            .approvals
            .iter()
            .filter(|(_, p)| p.approval.thread_id == thread_id)
            .map(|(t, _)| t.clone())
            .collect();
        for token in tokens {
            self.resolve(
                reg,
                &token,
                ApprovalOutcome::Cancelled,
                None,
                Answer::Deny(DenyReason::Cancelled),
                false,
            );
        }
        let questions: Vec<String> = reg
            .questions
            .iter()
            .filter(|(_, q)| q.question.thread_id == thread_id)
            .map(|(t, _)| t.clone())
            .collect();
        for token in questions {
            self.resolve_question(
                reg,
                &token,
                QuestionOutcome::Cancelled,
                None,
                QuestionReply::Cancelled,
                None,
            );
        }
    }

    /// Ends what the turn left open: text and thinking are finished, steps
    /// still running end (denied when their request was), each with its end
    /// time.
    fn close_turn_items(&self, thread_id: &str, turn: &mut Turn) {
        let now = now_ms();
        for (_, mut stream) in std::mem::take(&mut turn.streams) {
            flush_stream(self, thread_id, &mut stream);
            let mut item = stream.item;
            item.rev += u32::from(stream.shown);
            item.end_ms = Some(now);
            emit_item(self, thread_id, &item);
        }
        let mut tools: Vec<(u64, Item)> = std::mem::take(&mut turn.tools).into_iter().collect();
        tools.sort_by_key(|(seq, _)| *seq);
        for (seq, mut item) in tools {
            item.rev += 1;
            item.end_ms = Some(now);
            if let Some(tool) = item.tool.as_mut() {
                tool.status =
                    if turn.refused_tools.contains(&seq) { ToolStatus::Denied } else { ToolStatus::Error };
            }
            emit_item(self, thread_id, &item);
        }
    }

    /// Ends the running turn: open text is finished, steps still running
    /// end, pending approvals are cancelled, then `thread.state` and
    /// `thread.done`.
    pub(crate) fn finish_turn(self: &Arc<Self>, reg: &mut Registry, thread_id: &str, end: TurnEnd) {
        self.cancel_requests(reg, thread_id);
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        if !entry.info.state.is_running() {
            return;
        }
        let outcome = end.outcome;
        let mut turn = std::mem::take(&mut entry.turn);
        self.close_turn_items(thread_id, &mut turn);
        if entry.follow_up.take().is_some() {
            let notice = entry.notice(REPLY_NOT_SENT);
            emit_item(self, thread_id, &notice);
        }
        let plan_ready = turn.plan_ready && end.outcome == Outcome::Done;
        let summary = if plan_ready {
            crate::host::plan::PLAN_READY.to_owned()
        } else {
            end.summary
                .as_deref()
                .or(turn.final_text.as_deref())
                .or(turn.last_text.as_deref())
                .map(summary_of)
                .unwrap_or_default()
        };
        // What waits in the queue: the next turn after a turn that ended
        // done; held after one that failed or was stopped (§Q3.4).
        let dispatch =
            end.outcome == Outcome::Done && !entry.info.queued.is_empty() && !entry.info.queue_held;
        if end.outcome != Outcome::Done && !entry.info.queued.is_empty() {
            entry.info.queue_held = true;
        }
        entry.set_state(end.outcome.state());
        entry.info.pending = 0;
        entry.info.updated_ms = now_ms();
        entry.info.error = end.error.as_ref().filter(|_| end.outcome == Outcome::Failed).map(clean_error);
        // "Ask <agent> to write it": the answer, when this was that turn and it ended done.
        if let Some((purpose, asked_turn)) = entry.asked.take()
            && purpose != Purpose::Review
            && end.outcome == Outcome::Done
            && asked_turn == entry.turn_no
        {
            let answer = turn.final_text.as_deref().or(turn.last_text.as_deref()).unwrap_or_default();
            let text = crate::host::source::wrote_text(answer);
            if !text.is_empty() {
                entry.info.wrote = Some(Box::new(Wrote { purpose, turn: asked_turn, text, at_ms: now_ms() }));
            }
        }
        if end.outcome == Outcome::Done && !summary.is_empty() {
            entry.info.summary = Some(summary.clone());
        }
        emit_state(self, entry);
        self.hub.broadcast(&Event::ThreadDone(ThreadDoneEvent {
            thread_id: thread_id.to_owned(),
            outcome: end.outcome,
            summary: summary.clone(),
            error: entry.info.error.clone(),
        }));
        match end.outcome {
            Outcome::Done if plan_ready => {
                notify_unless_viewed(self, thread_id, Note::PlanReady { thread: entry.info.clone() });
            }
            Outcome::Done => {
                notify_unless_viewed(self, thread_id, Note::Done { thread: entry.info.clone(), summary });
            }
            Outcome::Failed => {
                let message = entry.info.error.as_ref().map(|e| e.message.clone()).unwrap_or_default();
                notify(self, Note::Failed { thread: entry.info.clone(), message });
                if let Some(error) = &entry.info.error {
                    self.limit_failed(entry.info.agent, error);
                }
            }
            Outcome::Interrupted => notify(self, Note::Removed { thread_id: thread_id.to_owned() }),
        }
        let agent = entry.info.agent;
        let login = entry.info.error.as_ref().filter(|e| e.code == code::LOGIN).map(|e| e.message.clone());
        let turn_no = entry.turn_no;
        let steering = !entry.steering.is_empty();
        let folder_id = entry.info.folder_id.clone();
        let worktree_dir = entry.worktree_dir.clone();
        self.schedule_idle_close(thread_id, turn_no);
        // Its row closes before a queued message can begin the next turn.
        self.close_turn(reg, thread_id, outcome);
        match worktree_dir {
            Some(dir) => self.files.turn_ended(&dir),
            None => {
                if let Some(folder) = reg.folders.iter().find(|f| f.id == folder_id) {
                    self.files.turn_ended(Path::new(&folder.path));
                }
            }
        }
        self.git_turn_ended(thread_id);
        if dispatch && steering {
            self.schedule_steer_check(thread_id, turn_no);
        } else if dispatch {
            self.dispatch_queue_later(thread_id);
        }
        if let Some(message) = login {
            let message =
                if message.is_empty() { format!("{} is signed out.", agent.display_name()) } else { message };
            reg.login_blocked.insert(agent, message);
            let host = self.clone();
            tokio::spawn(async move {
                host.agents(false).await;
            });
        }
    }

    /// The turn a request was denied in with the user's words has ended
    /// (Codex, §P8.3 step 4): it is not reported as an end. The next turn
    /// starts with those words, in the same process.
    pub(super) fn send_follow_up(self: &Arc<Self>, reg: &mut Registry, thread_id: &str) {
        self.cancel_requests(reg, thread_id);
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let alive = entry.session.as_ref().is_some_and(|s| !s.cmds.is_closed());
        let Some(follow) = entry.follow_up.take_if(|_| alive) else {
            // Nothing to send them to: the turn ends, and says so.
            return self.finish_turn(reg, thread_id, TurnEnd::interrupted());
        };
        let mut turn = std::mem::take(&mut entry.turn);
        self.close_turn_items(thread_id, &mut turn);
        entry.advance_turn();
        entry.set_state(State::Working);
        entry.info.pending = 0;
        let user = entry.user_item(&follow.text, &follow.by, follow.deny_of);
        emit_state(self, entry);
        emit_item(self, thread_id, &user);
        self.open_turn(entry, user.seq, None);
        let input = UserInput { id: user.id.clone(), text: follow.text, images: Vec::new() };
        let sent = entry.session.as_ref().is_some_and(|s| s.cmds.send(SessionCmd::Send(input)).is_ok());
        if !sent {
            let notice = entry.notice(REPLY_NOT_SENT);
            emit_item(self, thread_id, &notice);
            self.finish_turn(reg, thread_id, TurnEnd::interrupted());
        }
    }

    /// A turn ended with a steer the agent hasn't taken in: it may start a
    /// turn for it by itself. If none started after [`STEER_GRACE`], the
    /// steer no longer holds the queue back.
    fn schedule_steer_check(self: &Arc<Self>, thread_id: &str, turn_no: u32) {
        let host = Arc::downgrade(self);
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(STEER_GRACE).await;
            let Some(host) = host.upgrade() else { return };
            {
                let mut reg = host.lock_reg();
                let Some(entry) = reg.threads.get_mut(&thread) else { return };
                if entry.turn_no != turn_no || entry.info.state.is_running() {
                    return;
                }
                entry.steering.clear();
            }
            host.dispatch_queue_later(&thread);
        });
    }

    /// The agent started a turn by itself (Claude took in a steer after its
    /// `result`): the thread works again, and that steer is this turn's.
    pub(super) fn turn_started(self: &Arc<Self>, reg: &mut Registry, thread_id: &str) {
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        if entry.info.state.is_running() {
            return;
        }
        entry.turn = Turn::default();
        entry.advance_turn();
        entry.set_state(State::Working);
        entry.info.error = None;
        let mut prompt_seq = entry.info.last_seq;
        if !entry.steering.is_empty() {
            let mut item = entry.steering.remove(0);
            item.turn = entry.item_turn();
            item.rev += 1;
            prompt_seq = item.seq;
            emit_item(self, thread_id, &item);
        }
        emit_state(self, entry);
        self.open_turn(entry, prompt_seq, None);
    }

    /// Remembers `mode` as the folder's last for `agent` (plan §2.2): a new
    /// thread there starts in it. Never `plan`; saved and sent to clients
    /// when it changed.
    pub(crate) fn remember_mode(
        self: &Arc<Self>,
        reg: &mut Registry,
        folder_id: &str,
        agent: AgentId,
        mode: Mode,
    ) {
        let Some(folder) = reg.folders.iter_mut().find(|f| f.id == folder_id) else { return };
        if folder.remember_mode(agent, mode) {
            self.save_folders_soon();
        }
    }

    /// A plan is complete (§Q4.3): the `plan` item, proposed; the plan it
    /// follows is replaced; the turn ends with "Plan ready".
    pub(super) fn plan_done(self: &Arc<Self>, entry: &mut Entry, thread_id: &str, key: String, text: String) {
        let seq = match entry.turn.keys.get(&key) {
            Some(&seq) => seq,
            None => {
                let seq = entry.alloc();
                entry.turn.keys.insert(key.clone(), seq);
                seq
            }
        };
        let mut item = match entry.turn.streams.remove(&seq) {
            Some(mut stream) => {
                flush_stream(self, thread_id, &mut stream);
                stream.item
            }
            None => match entry.plan.as_ref().filter(|p| p.seq == seq) {
                Some(done) => Item { rev: done.rev + 1, ..done.clone() },
                None => Item {
                    turn: entry.item_turn(),
                    ..Item::new(seq, cut(&key, MAX_ITEM_ID), ItemKind::Plan, now_ms())
                },
            },
        };
        let (text, truncated) = clean_cut(&text, MAX_PLAN_ITEM);
        if !text.trim().is_empty() {
            item.text = Some(text);
            item.truncated = truncated;
        }
        item.text.get_or_insert_with(String::new);
        item.kind = ItemKind::Plan;
        item.plan_state = Some(PlanState::Proposed);
        let now = now_ms();
        item.end_ms = Some(now);
        entry.info.updated_ms = now;
        emit_item(self, thread_id, &item);
        if let Some(mut old) = entry.plan.take().filter(|old| old.seq != item.seq) {
            old.plan_state = Some(PlanState::Replaced);
            old.rev += 1;
            emit_item(self, thread_id, &old);
        }
        entry.plan = Some(item);
        entry.turn.plan_ready = true;
    }

    fn schedule_idle_close(self: &Arc<Self>, thread_id: &str, turn_no: u32) {
        let host = Arc::downgrade(self);
        let thread = thread_id.to_owned();
        let idle = self.config.agent_idle;
        tokio::spawn(async move {
            tokio::time::sleep(idle).await;
            let Some(host) = host.upgrade() else { return };
            let mut reg = host.lock_reg();
            let Some(entry) = reg.threads.get_mut(&thread) else { return };
            if entry.turn_no != turn_no || entry.info.state.is_running() {
                return;
            }
            if let Some(session) = entry.session.take() {
                let _ = session.cmds.send(SessionCmd::Close);
                if let Some(token) = session.bridge_token {
                    reg.bridges.remove(&token);
                }
            }
        });
    }

    // ---- Shutdown ----

    /// Interrupts running threads, then closes every agent's stdin, then
    /// stops what is left (§4.6).
    pub async fn shutdown_threads(self: &Arc<Self>) {
        let running: Vec<String> = {
            let reg = self.lock_reg();
            reg.threads.iter().filter(|(_, e)| e.info.state.is_running()).map(|(id, _)| id.clone()).collect()
        };
        for id in &running {
            let _ = self.thread_interrupt(id);
        }
        let deadline = tokio::time::Instant::now()
            + agents::INTERRUPT_GRACE
            + agents::TERM_GRACE
            + Duration::from_secs(1);
        while self.any_running() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        {
            let mut reg = self.lock_reg();
            let ids: Vec<String> = reg.threads.keys().cloned().collect();
            for id in ids {
                if reg.threads.get(&id).is_some_and(|e| e.info.state.is_running()) {
                    self.finish_turn(&mut reg, &id, TurnEnd::interrupted());
                }
                if let Some(entry) = reg.threads.get(&id)
                    && let Some(session) = &entry.session
                {
                    let _ = session.cmds.send(SessionCmd::Close);
                }
            }
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(9);
        loop {
            let alive = self.lock_reg().threads.values().any(|e| e.session.is_some());
            if !alive || tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
