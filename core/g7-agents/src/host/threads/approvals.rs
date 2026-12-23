// SPDX-License-Identifier: MPL-2.0
//! Approvals: asking the user, their answer, and a denial's words (§P8.3).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;

use super::entry::tool_item;
use super::{
    Entry, FollowUp, MAX_HELD_REVIEWS, PendingApproval, REPLY_NOT_SENT, Registry, emit_item, emit_state, err,
    notify, notify_unless_viewed, random_hex,
};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::{self, Answer, ApprovalSpec, DenyReason, SessionCmd, TurnEnd};
use crate::host::notify::Note;
use crate::host::store::{ApprovalRecord, now_ms};

impl Host {
    // ---- Approvals ----

    pub(crate) fn request_approval(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        generation: u64,
        spec: ApprovalSpec,
        reply: oneshot::Sender<Answer>,
        bridge_tool_use_id: Option<String>,
    ) {
        let lifetime = reg.approval_lifetime_ms;
        let pending_count = reg.pending_for(thread_id);
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            let _ = reply.send(Answer::Deny(DenyReason::Cancelled));
            return;
        };
        let live = entry.info.state.is_running()
            && entry.session.as_ref().is_some_and(|s| s.generation == generation);
        if !live {
            let _ = reply.send(Answer::Deny(DenyReason::Cancelled));
            return;
        }
        // The step comes before its approval.
        if let (Some(key), Some(tool)) = (&spec.tool_key, &spec.tool)
            && !entry.turn.keys.contains_key(key)
        {
            let seq = entry.alloc();
            entry.turn.keys.insert(key.clone(), seq);
            let item = Item { turn: entry.item_turn(), ..tool_item(seq, key, tool) };
            entry.turn.tools.insert(seq, item.clone());
            entry.turn.tool_steps.insert(seq, tool.step());
            emit_item(self, thread_id, &item);
        }
        let tool_seq = spec.tool_key.as_ref().and_then(|k| entry.turn.keys.get(k).copied());
        // Tool items take the agent's key, cut, as their id.
        let item_id = tool_seq.and(spec.tool_key.as_deref()).map(|k| cut(k, MAX_ITEM_ID).to_owned());
        let allowed = match spec.kind {
            ApprovalKind::Edit => entry.allow_edits,
            ApprovalKind::Command => spec.command.as_ref().is_some_and(|c| entry.allow_commands.contains(c)),
            ApprovalKind::Other => false,
        };
        if allowed {
            if let Some(seq) = tool_seq {
                self.tool_allowed(entry, thread_id, seq, true);
            }
            let _ = reply.send(Answer::Allow);
            return;
        }
        if pending_count >= MAX_PENDING_PER_THREAD {
            let _ = reply.send(Answer::Deny(DenyReason::TooMany));
            return;
        }
        let mut token = random_hex(16);
        while reg.approvals.contains_key(&token) || reg.answered.contains(&token) {
            token = random_hex(16);
        }
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let mut truncated = false;
        let mut field = |value: &Option<String>, max: usize| {
            value.as_ref().map(|v| {
                let (v, cut) = clean_cut(v, max);
                truncated |= cut;
                v
            })
        };
        let command = field(&spec.command, MAX_APPROVAL_COMMAND);
        let diff = field(&spec.diff, MAX_APPROVAL_DIFF);
        let path = field(&spec.path, MAX_APPROVAL_PATH);
        let reason = field(&spec.reason, MAX_APPROVAL_REASON);
        let now = now_ms();
        let approval = Approval {
            token: token.clone(),
            thread_id: thread_id.to_owned(),
            kind: spec.kind,
            title: clean_cut(&spec.title, MAX_APPROVAL_TITLE).0,
            command,
            diff,
            path,
            reason,
            truncated,
            can_allow_thread: spec.kind != ApprovalKind::Other,
            created_ms: now,
            expires_ms: now + lifetime,
            item_id,
            deny_stops: spec.deny_stops,
            phone: spec.phone,
        };
        entry.info.pending = u32::try_from(pending_count + 1).unwrap_or(u32::MAX);
        entry.set_state(State::Waiting);
        entry.info.updated_ms = now;
        emit_state(self, entry);
        self.hub.broadcast(&Event::ApprovalRequested(ApprovalRequestedEvent { approval: approval.clone() }));
        if pending_count == 0 {
            notify_unless_viewed(
                self,
                thread_id,
                Note::Approval { thread: entry.info.clone(), approval: Box::new(approval.clone()) },
            );
        }
        let order = reg.next_order;
        reg.next_order += 1;
        reg.approvals.insert(
            token.clone(),
            PendingApproval {
                approval,
                reply: Some(reply),
                raw_command: spec.command,
                tool_seq,
                bridge_tool_use_id,
                generation,
                order,
                by_rule: false,
            },
        );
        let host = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(lifetime)).await;
            if let Some(host) = host.upgrade() {
                let mut reg = host.lock_reg();
                if reg.approvals.contains_key(&token) {
                    host.resolve(
                        &mut reg,
                        &token,
                        ApprovalOutcome::Expired,
                        None,
                        Answer::Deny(DenyReason::Expired),
                        true,
                    );
                }
            }
        });
    }

    /// Answers one approval: the agent gets `answer`, every client gets
    /// `approval.resolved`. The token is gone before the agent hears back.
    pub(super) fn resolve(
        &self,
        reg: &mut Registry,
        token: &str,
        outcome: ApprovalOutcome,
        by: Option<Origin>,
        answer: Answer,
        announce_state: bool,
    ) {
        let Some(mut pending) = reg.approvals.remove(token) else { return };
        reg.answered.insert(token.to_owned());
        let thread_id = pending.approval.thread_id.clone();
        if outcome != ApprovalOutcome::Cancelled {
            self.store.append_approval(
                &thread_id,
                ApprovalRecord { tool_seq: pending.tool_seq, outcome, by: by.clone(), ts_ms: now_ms() },
            );
        }
        let message = match &answer {
            Answer::DenySaying(words) => Some(words.clone()),
            Answer::Allow | Answer::Deny(_) => None,
        };
        if let Some(reply) = pending.reply.take() {
            let _ = reply.send(answer);
        }
        let remaining = reg.pending_for(&thread_id);
        let next = reg.pending_list(&thread_id).into_iter().next();
        self.hub.broadcast(&Event::ApprovalResolved(ApprovalResolvedEvent {
            token: token.to_owned(),
            thread_id: thread_id.clone(),
            outcome,
            by,
            message,
        }));
        let Some(entry) = reg.threads.get_mut(&thread_id) else { return };
        if let Some(seq) = pending.tool_seq {
            if outcome == ApprovalOutcome::Allowed {
                self.tool_allowed(entry, &thread_id, seq, pending.by_rule);
            } else {
                entry.turn.refused_tools.insert(seq);
            }
        }
        entry.info.pending = u32::try_from(remaining).unwrap_or(u32::MAX);
        if remaining == 0 && entry.info.asking == 0 && entry.info.state == State::Waiting {
            entry.set_state(State::Working);
        }
        if announce_state {
            entry.info.updated_ms = now_ms();
            emit_state(self, entry);
        }
        match next {
            Some(approval) => {
                notify_unless_viewed(
                    self,
                    &thread_id,
                    Note::Approval { thread: entry.info.clone(), approval: Box::new(approval) },
                );
            }
            None => notify(self, Note::ApprovalGone { thread_id, token: token.to_owned() }),
        }
    }

    /// `approval.answer`. `message`: the user's words with a denial (§P8.3).
    pub fn approval_answer(
        self: &Arc<Self>,
        token: &str,
        decision: Decision,
        by: Origin,
        message: Option<String>,
    ) -> Result<(), RpcError> {
        if !by.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let words = match message {
            None => None,
            Some(_) if decision != Decision::Deny => {
                return Err(err(ErrorCode::BadRequest, "Words go only with a denial."));
            }
            Some(m) if m.is_empty() || m.len() > MAX_DENY_MESSAGE => {
                return Err(err(ErrorCode::BadRequest, "The message must be 1 to 2000 bytes."));
            }
            Some(m) => match clean(&m).trim() {
                "" => return Err(err(ErrorCode::BadRequest, "The message is empty.")),
                words => Some(words.to_owned()),
            },
        };
        let mut reg = self.lock_reg();
        let Some(pending) = reg.approvals.get(token) else {
            return Err(if reg.answered.contains(token) {
                err(ErrorCode::AlreadyAnswered, "Already answered.")
            } else {
                err(ErrorCode::NotFound, "No such request.")
            });
        };
        let thread_id = pending.approval.thread_id.clone();
        let kind = pending.approval.kind;
        let raw_command = pending.raw_command.clone();
        if decision == Decision::AllowThread
            && (!pending.approval.can_allow_thread || by.kind == OriginKind::Phone)
        {
            return Err(err(ErrorCode::Denied, "Only the PC can allow a whole thread."));
        }
        match decision {
            Decision::Allow => {
                self.resolve(&mut reg, token, ApprovalOutcome::Allowed, Some(by), Answer::Allow, true)
            }
            Decision::Deny => match words {
                Some(words) => self.deny_saying(&mut reg, token, by, words),
                None => self.resolve(
                    &mut reg,
                    token,
                    ApprovalOutcome::Denied,
                    Some(by),
                    Answer::Deny(DenyReason::User),
                    true,
                ),
            },
            Decision::AllowThread => {
                if let Some(entry) = reg.threads.get_mut(&thread_id) {
                    match kind {
                        ApprovalKind::Edit => entry.allow_edits = true,
                        ApprovalKind::Command => {
                            if let Some(command) = &raw_command {
                                entry.allow_commands.insert(command.clone());
                            }
                        }
                        ApprovalKind::Other => {}
                    }
                }
                self.resolve(
                    &mut reg,
                    token,
                    ApprovalOutcome::Allowed,
                    Some(by.clone()),
                    Answer::Allow,
                    true,
                );
                // Requests already waiting that the new rule covers.
                let covered: Vec<String> = reg
                    .approvals
                    .iter()
                    .filter(|(_, p)| {
                        p.approval.thread_id == thread_id
                            && p.approval.kind == kind
                            && (kind == ApprovalKind::Edit || p.raw_command == raw_command)
                    })
                    .map(|(t, _)| t.clone())
                    .collect();
                for t in covered {
                    // The new rule answers these, not the user.
                    if let Some(pending) = reg.approvals.get_mut(&t) {
                        pending.by_rule = true;
                    }
                    self.resolve(
                        &mut reg,
                        &t,
                        ApprovalOutcome::Allowed,
                        Some(by.clone()),
                        Answer::Allow,
                        true,
                    );
                }
            }
        }
        Ok(())
    }

    /// The agent's own reviewer decided about a step (plan §1.6, 4): shown
    /// on the step, kept for it when the agent hasn't reported it yet; a
    /// review of no step, a denial and a timeout are said as a notice too.
    pub(super) fn tool_reviewed(
        &self,
        entry: &mut Entry,
        thread_id: &str,
        key: Option<String>,
        review: ToolReview,
    ) {
        let agent = entry.info.agent.display_name();
        let why = review.rationale.as_deref().map(|r| format!(": {r}")).unwrap_or_else(|| ".".to_owned());
        let notice = match (review.status, &key) {
            (ReviewStatus::Denied, _) => Some(format!("{agent}'s reviewer denied a step{why}")),
            (ReviewStatus::TimedOut, _) => Some(format!("{agent}'s reviewer didn't decide in time.")),
            (ReviewStatus::Approved, None) => Some(format!("{agent}'s reviewer allowed a request{why}")),
            _ => None,
        };
        if let Some(key) = key {
            match entry.turn.keys.get(&key).copied() {
                Some(seq) => {
                    if let Some(item) = entry.turn.tools.get_mut(&seq) {
                        item.rev += 1;
                        if let Some(tool) = item.tool.as_mut() {
                            tool.review = Some(review);
                        }
                        let item = item.clone();
                        emit_item(self, thread_id, &item);
                    }
                }
                None if entry.turn.reviews.len() < MAX_HELD_REVIEWS => {
                    entry.turn.reviews.insert(key, review);
                }
                None => {}
            }
        }
        if let Some(text) = notice {
            let item = entry.notice(&clean_cut(&text, MAX_ITEM_TEXT).0);
            emit_item(self, thread_id, &item);
        }
    }

    /// A step was allowed: it runs from now, so its time is now (`end_ms −
    /// ts_ms` is how long it ran, not how long it waited), and it says when
    /// a rule allowed it. Clients get the update at once.
    fn tool_allowed(&self, entry: &mut Entry, thread_id: &str, seq: u64, by_rule: bool) {
        let Some(item) = entry.turn.tools.get_mut(&seq) else { return };
        item.ts_ms = now_ms();
        item.rev += 1;
        if let Some(tool) = item.tool.as_mut() {
            tool.by_rule |= by_rule;
        }
        let item = item.clone();
        emit_item(self, thread_id, &item);
    }

    /// Denies a request with the user's words (§P8.3). Claude gets them with
    /// the denial and goes on in the same turn; Codex declines, its turn is
    /// stopped, and the words go as the next turn.
    fn deny_saying(self: &Arc<Self>, reg: &mut Registry, token: &str, by: Origin, words: String) {
        let Some(pending) = reg.approvals.get(token) else { return };
        let thread_id = pending.approval.thread_id.clone();
        let deny_of = pending.approval.item_id.clone();
        let agent = reg.threads.get(&thread_id).map(|e| e.info.agent);
        self.resolve(
            reg,
            token,
            ApprovalOutcome::Denied,
            Some(by.clone()),
            Answer::DenySaying(words.clone()),
            true,
        );
        let Some(entry) = reg.threads.get_mut(&thread_id).filter(|e| e.info.state.is_running()) else {
            return;
        };
        match agent {
            Some(AgentId::Claude) => {
                let item = entry.user_item(&words, &by, deny_of);
                emit_item(self, &thread_id, &item);
            }
            Some(AgentId::Codex) => {
                entry.follow_up = Some(FollowUp { text: words, by, deny_of });
                self.schedule_follow_up_check(&thread_id, entry.turn_no);
            }
            None => {}
        }
    }

    /// The interrupt for a denial's words got no answer in time (§P8.3 step
    /// 5): the words are dropped and the turn is stopped as Stop would.
    fn schedule_follow_up_check(self: &Arc<Self>, thread_id: &str, turn_no: u32) {
        let host = Arc::downgrade(self);
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(agents::INTERRUPT_GRACE).await;
            let Some(host) = host.upgrade() else { return };
            let mut reg = host.lock_reg();
            let Some(entry) = reg.threads.get_mut(&thread) else { return };
            if entry.turn_no != turn_no || !entry.info.state.is_running() || entry.follow_up.take().is_none()
            {
                return;
            }
            let notice = entry.notice(REPLY_NOT_SENT);
            emit_item(&host, &thread, &notice);
            entry.turn.interrupt_requested = true;
            match &entry.session {
                Some(session) => {
                    let _ = session.cmds.send(SessionCmd::Kill);
                }
                None => host.finish_turn(&mut reg, &thread, TurnEnd::interrupted()),
            }
        });
    }
}
