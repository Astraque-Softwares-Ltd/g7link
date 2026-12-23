// SPDX-License-Identifier: GPL-3.0-or-later
//! The queue, plans, and questions with their answers.

use g7_agents::api::{
    self, Mode, Origin, PlanImplementParams, Question, QuestionAnswerParams, QueueEditParams, QueueItemParams,
};
use g7_agents_render::GuardEvent;

use super::*;

// ---- The queue, plans, questions ----

/// "send_now", "remove" or "edit" (with `text`) a queued message of the open thread.
pub fn queue(op: &str, id: String, text: String) {
    let Some(thread_id) = open_id(OpenKind::Thread) else { return };
    let op = op.to_owned();
    if op == "edit" && text.trim().is_empty() {
        return;
    }
    page_request(
        Request::Queue,
        move |client| async move {
            match op.as_str() {
                "send_now" => client.queue_send_now(QueueItemParams { thread_id, id, by: None }).await,
                "remove" => client.queue_remove(QueueItemParams { thread_id, id, by: None }).await,
                _ => client.queue_edit(QueueEditParams { thread_id, id, text, by: None }).await,
            }
        },
        |()| {},
    );
}

/// Implements the open thread's plan `item_id` in `mode`, any of the
/// agent's modes but `plan` ("": the one the folder remembers for it).
pub fn implement(item_id: String, mode: &str) {
    let Some(thread_id) = open_id(OpenKind::Thread) else { return };
    let mode = {
        let s = lock();
        if mode.is_empty() {
            implement_mode(&s, &thread_id)
        } else {
            let agent = s.threads.get(&thread_id).and_then(|t| s.agents.iter().find(|a| a.id == t.agent));
            match agent.and_then(|a| control::mode_of(mode, a)).filter(|m| *m != Mode::Plan) {
                Some(mode) => mode,
                None => return,
            }
        }
    };
    page_request(
        Request::Implement,
        move |client| async move {
            client
                .plan_implement(PlanImplementParams { thread_id, item_id, mode, by: Origin::launcher() })
                .await
        },
        |()| {},
    );
}

/// A question the host announced: kept for its thread, and in the dock
/// when its thread is open.
pub(super) fn question_requested(bridge: &Bridge, question: Question) {
    let followup = {
        let mut s = bridge.lock();
        let list = s.questions.entry(question.thread_id.clone()).or_default();
        if !list.iter().any(|q| q.token == question.token) {
            list.push(question.clone());
            if list.len() > api::MAX_QUESTIONS_PER_THREAD * 2 {
                list.remove(0);
            }
        }
        match s.open.as_mut().filter(|o| o.is(OpenKind::Thread, &question.thread_id)) {
            Some(open) if !open.questions.iter().any(|q| q.token == question.token) => {
                open.questions.push(question);
                open.guard_requests(now_ms());
                Some(guard_followup(open))
            }
            _ => None,
        }
    };
    if let Some(followup) = followup {
        followup.run();
        changed();
        rerender();
    }
    lists_changed();
}

/// A question ended (answered here or elsewhere, dismissed, expired).
pub(super) fn question_resolved(bridge: &Bridge, token: &str, thread_id: &str) {
    let open = {
        let mut s = bridge.lock();
        if let Some(list) = s.questions.get_mut(thread_id) {
            list.retain(|q| q.token != token);
            if list.is_empty() {
                s.questions.remove(thread_id);
            }
        }
        match s.open.as_mut().filter(|o| o.is(OpenKind::Thread, thread_id)) {
            Some(open) if open.questions.iter().any(|q| q.token == token) => {
                open.questions.retain(|q| q.token != token);
                open.guard_requests(now_ms());
                true
            }
            _ => false,
        }
    };
    if open {
        changed();
        rerender();
    }
    lists_changed();
}

/// Applies `change` to the answers of the question the dock shows.
fn answering(change: impl FnOnce(&mut OpenView, &Question)) {
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        let Some(q) = open.shown_question().cloned() else { return };
        if open.answering.token() != q.token {
            return;
        }
        change(open, &q);
    }
    changed();
}

/// The user picked option `index` of the shown ask (just past the options:
/// "Something else").
pub fn question_pick(index: usize) {
    answering(|open, q| open.answering.pick(q, index));
}

/// The secret ask's masked field changed. The text is overwritten here once read.
pub fn question_secret(text: String) {
    let text = control::Secret::new(text);
    answering(|open, q| open.answering.type_secret(q, text.reveal()));
}

/// The next ask, or the one before; the composer holds that ask's own words.
pub fn question_step(next: bool) {
    answering(|open, q| {
        let moved = if next { open.answering.next(q) } else { open.answering.back() };
        if moved {
            let text = open.answering.other_text().to_owned();
            open.composer.put(text);
        }
    });
}

/// Sends the answers to the shown question, once every ask has one.
pub fn question_send() {
    let sending = {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        let Some(q) = open.shown_question().cloned() else { return };
        if open.answering.token() != q.token {
            return;
        }
        let Some(answers) = open.answering.answers(&q) else { return };
        // The composer's words went with an answer (never a secret's).
        let words = q.asks.iter().zip(&answers).any(|(ask, a)| !ask.secret && a.other.is_some());
        (q.token, answers, open.generation, words)
    };
    let (token, answers, generation, words) = sending;
    guard_event(GuardEvent::Sent);
    let answered = token.clone();
    page_request(
        Request::Question,
        move |client| async move {
            client.question_answer(QuestionAnswerParams { token, answers, by: Origin::launcher() }).await
        },
        move |()| {
            {
                let mut s = lock();
                if let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) {
                    open.questions.retain(|q| q.token != answered);
                    if words {
                        open.composer.put(String::new());
                    }
                    open.guard_requests(now_ms());
                }
            }
            changed();
            rerender();
        },
    );
}

/// Dismisses the shown question: the agent hears the user didn't answer.
pub fn question_dismiss() {
    let Some(token) = lock().open.as_ref().and_then(|o| o.shown_question()).map(|q| q.token.clone()) else {
        return;
    };
    page_request(
        Request::Question,
        move |client| async move { client.question_dismiss(token, Origin::launcher()).await },
        |()| {},
    );
}
