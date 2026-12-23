// SPDX-License-Identifier: MPL-2.0
//! Questions an agent asks the user (§Q4.4).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;

use super::{
    PendingQuestion, Registry, emit_item, emit_state, err, notify, notify_unless_viewed, random_hex,
};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::{QuestionReply, QuestionSpec, SecretAnswers};
use crate::host::notify::Note;
use crate::host::store::now_ms;

impl Host {
    // ---- Questions (§Q4.4) ----

    /// An agent asks the user. A thread has at most
    /// [`MAX_QUESTIONS_PER_THREAD`] waiting; another is dismissed at once.
    pub(crate) fn request_question(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        generation: u64,
        spec: QuestionSpec,
        reply: oneshot::Sender<QuestionReply>,
        bridge_tool_use_id: Option<String>,
    ) {
        let lifetime = reg.approval_lifetime_ms;
        let waiting = reg.questions.values().filter(|q| q.question.thread_id == thread_id).count();
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            let _ = reply.send(QuestionReply::Cancelled);
            return;
        };
        let live = entry.info.state.is_running()
            && entry.session.as_ref().is_some_and(|s| s.generation == generation);
        let asks: Vec<Ask> = spec.asks.iter().filter_map(Ask::sanitized).take(MAX_ASKS).collect();
        if !live || asks.is_empty() {
            let _ = reply.send(QuestionReply::Cancelled);
            return;
        }
        if waiting >= MAX_QUESTIONS_PER_THREAD {
            let _ = reply.send(QuestionReply::Dismissed);
            return;
        }
        let mut token = random_hex(16);
        while reg.approvals.contains_key(&token)
            || reg.questions.contains_key(&token)
            || reg.answered.contains(&token)
        {
            token = random_hex(16);
        }
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let secret = asks.iter().any(|a| a.secret);
        let count = u8::try_from(asks.len()).unwrap_or(u8::MAX);
        let key = spec.key.filter(|k| !k.is_empty() && !entry.turn.keys.contains_key(k.as_str()));
        let item = Item {
            question: Some(QuestionInfo { count, secret, outcome: None }),
            ..entry.new_item(
                |seq| {
                    key.as_deref()
                        .map_or_else(|| format!("question-{seq}"), |k| cut(k, MAX_ITEM_ID).to_owned())
                },
                ItemKind::Question,
            )
        };
        if let Some(key) = key {
            entry.turn.keys.insert(key, item.seq);
        }
        emit_item(self, thread_id, &item);
        let now = now_ms();
        let question = Question {
            token: token.clone(),
            thread_id: thread_id.to_owned(),
            item_id: item.id.clone(),
            secret,
            asks,
            created_ms: now,
            expires_ms: now + lifetime,
        };
        entry.info.asking = entry.info.asking.saturating_add(1);
        entry.set_state(State::Waiting);
        entry.info.updated_ms = now;
        emit_state(self, entry);
        self.hub.broadcast(&Event::QuestionRequested(QuestionRequestedEvent { question: question.clone() }));
        notify_unless_viewed(
            self,
            thread_id,
            Note::Question { thread: entry.info.clone(), token: token.clone() },
        );
        reg.questions.insert(
            token.clone(),
            PendingQuestion { question, reply: Some(reply), item, generation, bridge_tool_use_id },
        );
        let host = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(lifetime)).await;
            if let Some(host) = host.upgrade() {
                let mut reg = host.lock_reg();
                if reg.questions.contains_key(&token) {
                    host.resolve_question(
                        &mut reg,
                        &token,
                        QuestionOutcome::Expired,
                        None,
                        QuestionReply::Expired,
                        None,
                    );
                }
            }
        });
    }

    /// Ends one question: the agent gets `reply`, every client gets
    /// `question.resolved`, and the `question` item its outcome (with the
    /// answers' text only when no ask is secret).
    pub(super) fn resolve_question(
        &self,
        reg: &mut Registry,
        token: &str,
        outcome: QuestionOutcome,
        by: Option<Origin>,
        reply: QuestionReply,
        text: Option<String>,
    ) {
        let Some(mut pending) = reg.questions.remove(token) else { return };
        reg.answered.insert(token.to_owned());
        let thread_id = pending.question.thread_id.clone();
        let mut item = pending.item;
        item.rev += 1;
        item.end_ms = Some(now_ms());
        if outcome == QuestionOutcome::Answered {
            item.origin = by.clone();
        }
        if let Some(info) = item.question.as_mut() {
            info.outcome = Some(outcome);
        }
        if !pending.question.secret {
            item.text = text.map(|t| clean_cut(&t, MAX_ITEM_TEXT).0);
        }
        emit_item(self, &thread_id, &item);
        if let Some(sender) = pending.reply.take() {
            let _ = sender.send(reply);
        }
        self.hub.broadcast(&Event::QuestionResolved(QuestionResolvedEvent {
            token: token.to_owned(),
            thread_id: thread_id.clone(),
            outcome,
            by,
        }));
        notify(self, Note::ApprovalGone { thread_id: thread_id.clone(), token: token.to_owned() });
        let Some(entry) = reg.threads.get_mut(&thread_id) else { return };
        entry.info.asking = entry.info.asking.saturating_sub(1);
        if entry.info.asking == 0 && entry.info.pending == 0 && entry.info.state == State::Waiting {
            entry.set_state(State::Working);
        }
        entry.info.updated_ms = now_ms();
        emit_state(self, entry);
    }

    /// `question.answer`: every ask answered, with its own options (or the
    /// user's words where it takes them). A secret question is answered on
    /// the PC only.
    pub fn question_answer(self: &Arc<Self>, p: QuestionAnswerParams) -> Result<(), RpcError> {
        if !p.by.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        if p.answers.len() > MAX_ASKS {
            return Err(err(ErrorCode::BadRequest, "Too many answers."));
        }
        let mut reg = self.lock_reg();
        let Some(pending) = reg.questions.get(&p.token) else {
            return Err(if reg.answered.contains(&p.token) {
                err(ErrorCode::AlreadyAnswered, "Already answered.")
            } else {
                err(ErrorCode::NotFound, "No such question.")
            });
        };
        if pending.question.secret && p.by.kind == OriginKind::Phone {
            return Err(err(ErrorCode::Denied, "Answer it on the PC."));
        }
        let answers = checked_answers(&pending.question.asks, p.answers)?;
        let text = answers_text(&pending.question.asks, &answers);
        self.resolve_question(
            &mut reg,
            &p.token,
            QuestionOutcome::Answered,
            Some(p.by),
            QuestionReply::Answered(SecretAnswers::new(answers)),
            Some(text),
        );
        Ok(())
    }

    /// `question.dismiss`: the agent is told the user didn't answer.
    pub fn question_dismiss(self: &Arc<Self>, token: &str, by: Origin) -> Result<(), RpcError> {
        if !by.is_valid() {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let mut reg = self.lock_reg();
        if !reg.questions.contains_key(token) {
            return Err(if reg.answered.contains(token) {
                err(ErrorCode::AlreadyAnswered, "Already answered.")
            } else {
                err(ErrorCode::NotFound, "No such question.")
            });
        }
        self.resolve_question(
            &mut reg,
            token,
            QuestionOutcome::Dismissed,
            Some(by),
            QuestionReply::Dismissed,
            None,
        );
        Ok(())
    }

    /// The thread's waiting questions, oldest first.
    pub(crate) fn questions_of(&self, thread_id: &str) -> Vec<Question> {
        let reg = self.lock_reg();
        let mut list: Vec<&PendingQuestion> =
            reg.questions.values().filter(|q| q.question.thread_id == thread_id).collect();
        list.sort_by_key(|q| q.item.seq);
        list.into_iter().map(|q| q.question.clone()).collect()
    }
}

/// The user's answers, checked against the asks and cleaned, in the asks'
/// order: one per ask; labels among the ask's options (one unless it is
/// multi-select); the user's own words only where the ask takes them.
fn checked_answers(
    asks: &[Ask],
    answers: Vec<crate::api::Answer>,
) -> Result<Vec<crate::api::Answer>, RpcError> {
    let bad = |m: &str| err(ErrorCode::BadRequest, m);
    if answers.iter().any(|a| !asks.iter().any(|ask| ask.id == a.id)) {
        return Err(bad("An answer is for a question that wasn't asked."));
    }
    let mut out = Vec::with_capacity(asks.len());
    for ask in asks {
        let mut mine = answers.iter().filter(|a| a.id == ask.id);
        let (Some(answer), None) = (mine.next(), mine.next()) else {
            return Err(bad("Answer each question once."));
        };
        let mut labels = Vec::new();
        let mut other = answer.other.as_deref().map(|o| clean(o).trim().to_owned()).filter(|o| !o.is_empty());
        for label in &answer.labels {
            if ask.options.iter().any(|o| o.label == *label) {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            } else if ask.other && other.is_none() {
                other = Some(clean(label).trim().to_owned()).filter(|o| !o.is_empty());
            } else {
                return Err(bad("That isn't one of the options."));
            }
        }
        if labels.len() > 1 && !ask.multi {
            return Err(bad("Pick one option."));
        }
        if other.is_some() && !ask.other {
            return Err(bad("This question takes one of its options."));
        }
        if other.as_ref().is_some_and(|o| o.len() > MAX_ANSWER_OTHER) {
            return Err(bad("The answer is too long."));
        }
        if labels.is_empty() && other.is_none() {
            return Err(bad("Answer each question."));
        }
        out.push(crate::api::Answer { id: ask.id.clone(), labels, other });
    }
    Ok(out)
}

/// A question item's text: "question: answer", one line each.
fn answers_text(asks: &[Ask], answers: &[crate::api::Answer]) -> String {
    let mut text = String::new();
    for (ask, answer) in asks.iter().zip(answers) {
        let mut said = answer.labels.join(", ");
        if let Some(other) = &answer.other {
            if !said.is_empty() {
                said.push_str(", ");
            }
            said.push_str(other);
        }
        let question = collapse_whitespace(&ask.text);
        text.push_str(&format!("- {question}: {}\n", collapse_whitespace(&said)));
    }
    text.trim_end().to_owned()
}
