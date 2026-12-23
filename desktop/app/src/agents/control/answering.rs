// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock: requests and questions in turn, and the answers being given to a
//! question.

use g7_agents::api::{self, Answer, Approval, Question};
use serde_json::{Value, json};

// ---- The dock: requests and questions in turn ----

/// Something the agent waits on: a request, or a question.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Waiting<'a> {
    Approval(&'a Approval),
    Question(&'a Question),
}

impl Waiting<'_> {
    pub(crate) fn token(&self) -> &str {
        match self {
            Waiting::Approval(a) => &a.token,
            Waiting::Question(q) => &q.token,
        }
    }

    fn created_ms(&self) -> u64 {
        match self {
            Waiting::Approval(a) => a.created_ms,
            Waiting::Question(q) => q.created_ms,
        }
    }
}

/// Requests and questions, oldest first (a request before a question of
/// the same moment).
pub(crate) fn waiting<'a>(asks: &'a [Approval], questions: &'a [Question]) -> Vec<Waiting<'a>> {
    let mut all: Vec<Waiting<'a>> =
        asks.iter().map(Waiting::Approval).chain(questions.iter().map(Waiting::Question)).collect();
    all.sort_by_key(|w| (w.created_ms(), matches!(w, Waiting::Question(_))));
    all
}

/// The one the dock shows: the first the typing guard doesn't hold, or the
/// first when it holds them all.
pub(crate) fn shown(all: &[Waiting<'_>], held: impl Fn(&str) -> bool) -> Option<usize> {
    all.iter().position(|w| !held(w.token())).or((!all.is_empty()).then_some(0))
}

// ---- Answering a question ----

/// A secret answer: kept only until it's sent or given up, never printed,
/// and overwritten when dropped.
#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Secret(String);

impl Secret {
    /// Takes `text` over: it's overwritten when this is dropped.
    pub(crate) fn new(text: String) -> Self {
        Self(text)
    }

    pub(crate) fn set(&mut self, text: &str) {
        self.clear();
        self.0.push_str(text);
    }

    pub(crate) fn clear(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret")
    }
}

/// One ask's answer so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct AskAnswer {
    /// Options picked, by index.
    picks: Vec<usize>,
    /// "Something else" is chosen: the composer's text is the answer.
    other_on: bool,
    /// What the composer held for this ask.
    pub(super) other: String,
    secret: Secret,
}

/// The answers being given to the question the dock shows. Its asks are
/// answered one at a time ("1 of 3"); nothing of it is saved anywhere.
#[derive(Debug, Default)]
pub(crate) struct Answering {
    token: String,
    at: usize,
    pub(super) answers: Vec<AskAnswer>,
    /// Goes up whenever the page must empty the secret field.
    clears: u64,
}

impl Answering {
    /// Follows the question the dock shows: a different one (or none) starts
    /// over, with the composer's `text` as the first ask's own words. True
    /// when it started over.
    pub(crate) fn follow(&mut self, shown: Option<&Question>, text: &str) -> bool {
        let token = shown.map(|q| q.token.as_str()).unwrap_or_default();
        if token == self.token {
            return false;
        }
        self.reset();
        if let Some(q) = shown {
            self.token = q.token.clone();
            self.answers = vec![AskAnswer::default(); q.asks.len()];
            if let Some(first) = self.answers.first_mut() {
                first.other = text.to_owned();
            }
        }
        true
    }

    /// Forgets everything, the secrets first.
    pub(crate) fn reset(&mut self) {
        for a in &mut self.answers {
            a.secret.clear();
        }
        self.answers.clear();
        self.token.clear();
        self.at = 0;
        self.clears += 1;
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    pub(crate) fn at(&self) -> usize {
        self.at
    }

    #[cfg(test)]
    pub(super) fn clears(&self) -> u64 {
        self.clears
    }

    fn current(&mut self) -> Option<&mut AskAnswer> {
        self.answers.get_mut(self.at)
    }

    /// Picks option `index` of the shown ask; the index just past the
    /// options is "Something else". One answer: the pick replaces the
    /// others; several: it toggles.
    pub(crate) fn pick(&mut self, q: &Question, index: usize) {
        let Some(ask) = q.asks.get(self.at) else { return };
        let options = ask.options.len();
        let multi = ask.multi;
        let other_allowed = ask.other && !ask.secret;
        let Some(answer) = self.current() else { return };
        if index == options {
            if !other_allowed {
                return;
            }
            if multi {
                answer.other_on = !answer.other_on;
            } else {
                answer.picks.clear();
                answer.other_on = true;
            }
        } else if index < options {
            if multi {
                match answer.picks.iter().position(|&p| p == index) {
                    Some(at) => {
                        answer.picks.remove(at);
                    }
                    None => answer.picks.push(index),
                }
            } else {
                answer.picks = vec![index];
                answer.other_on = false;
            }
        }
    }

    /// The composer's text changed while the ask allows its own words:
    /// typing chooses "Something else".
    pub(crate) fn type_other(&mut self, q: &Question, text: &str) {
        let Some(ask) = q.asks.get(self.at) else { return };
        if !ask.other || ask.secret {
            return;
        }
        let multi = ask.multi;
        let Some(answer) = self.current() else { return };
        let typed = !text.trim().is_empty() && text != answer.other;
        answer.other = api::cut(text, api::MAX_ANSWER_OTHER).to_owned();
        if typed {
            answer.other_on = true;
            if !multi {
                answer.picks.clear();
            }
        }
    }

    /// The masked field of a secret ask changed.
    pub(crate) fn type_secret(&mut self, q: &Question, text: &str) {
        if !q.asks.get(self.at).is_some_and(|a| a.secret) {
            return;
        }
        if let Some(answer) = self.current() {
            answer.secret.set(api::cut(text, api::MAX_ANSWER_OTHER));
        }
    }

    /// Whether ask `i` has an answer.
    fn answered(&self, q: &Question, i: usize) -> bool {
        let (Some(ask), Some(a)) = (q.asks.get(i), self.answers.get(i)) else { return false };
        if ask.secret {
            return !a.secret.is_empty();
        }
        !a.picks.is_empty() || (a.other_on && !a.other.trim().is_empty())
    }

    /// Goes to the next ask; the composer then holds that ask's words.
    pub(crate) fn next(&mut self, q: &Question) -> bool {
        if self.at + 1 >= q.asks.len() || !self.answered(q, self.at) {
            return false;
        }
        self.at += 1;
        self.clears += 1;
        true
    }

    pub(crate) fn back(&mut self) -> bool {
        if self.at == 0 {
            return false;
        }
        self.at -= 1;
        self.clears += 1;
        true
    }

    /// What the composer holds for the shown ask.
    pub(crate) fn other_text(&self) -> &str {
        self.answers.get(self.at).map(|a| a.other.as_str()).unwrap_or_default()
    }

    /// Every ask's answer, once each has one. A secret stays here until the
    /// question goes (answered, or gone elsewhere), so a reply that fails
    /// can be sent again.
    pub(crate) fn answers(&self, q: &Question) -> Option<Vec<Answer>> {
        if q.asks.is_empty() || !(0..q.asks.len()).all(|i| self.answered(q, i)) {
            return None;
        }
        let answers = q
            .asks
            .iter()
            .zip(&self.answers)
            .map(|(ask, a)| {
                let labels: Vec<String> =
                    a.picks.iter().filter_map(|&i| ask.options.get(i)).map(|o| o.label.clone()).collect();
                let other = if ask.secret {
                    Some(a.secret.reveal().to_owned())
                } else {
                    (a.other_on && !a.other.trim().is_empty()).then(|| a.other.trim().to_owned())
                };
                Answer { id: ask.id.clone(), labels, other }
            })
            .collect();
        Some(answers)
    }

    /// The shown ask as the dock draws it.
    pub(crate) fn json(&self, q: &Question) -> Value {
        let Some(ask) = q.asks.get(self.at) else { return json!({}) };
        let empty = AskAnswer::default();
        let a = self.answers.get(self.at).unwrap_or(&empty);
        let options: Vec<Value> = ask
            .options
            .iter()
            .enumerate()
            .map(|(i, o)| {
                json!({
                    "label": o.label,
                    "note": o.note.clone().unwrap_or_default(),
                    "checked": a.picks.contains(&i),
                })
            })
            .collect();
        let last = self.at + 1 >= q.asks.len();
        let ready =
            if last { (0..q.asks.len()).all(|i| self.answered(q, i)) } else { self.answered(q, self.at) };
        json!({
            "id": ask.id,
            "header": ask.header,
            "text": ask.text,
            "multi": ask.multi,
            "other": ask.other && !ask.secret,
            "secret": ask.secret,
            "options": options,
            "otherOn": a.other_on,
            "otherFilled": !a.other.trim().is_empty(),
            "secretFilled": !a.secret.is_empty(),
            "at": self.at,
            "count": q.asks.len(),
            "last": last,
            "ready": ready,
            "clears": self.clears,
        })
    }
}
