// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel's fields: what the agent may fill, names for new branches, and
//! when a commit is allowed.

use std::collections::BTreeSet;

use g7_agents::api::{GitChange, GitStatus, RepoState};
use serde_json::{Value, json};

use super::{MAX_NEW_BRANCH, SUBJECT_LONG};

// ---- Fields the agent can fill (§SC5.4) ----

/// A field "Ask <agent> to write it" may fill: the answer goes in only
/// when the user hasn't typed in it since asking; otherwise it's offered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AskField {
    pub text: String,
    /// Counts texts the app put in: the page takes each once.
    pub set_n: u64,
    /// Asked; the answer hasn't come yet.
    pub asking: bool,
    /// The user typed since asking.
    pub typed: bool,
    /// The answer, when it wasn't put in ("Use <agent>'s message").
    pub offer: Option<String>,
    /// The answer last taken, so a repeated `thread.state` doesn't take it again.
    pub taken: Option<(u32, u64)>,
    /// When it was last asked and not answered: an answer written since
    /// still fills it, even after the turn's end came first.
    pub asked_ms: Option<u64>,
}

impl AskField {
    /// The user changed the text (the page's echo of a put changes nothing).
    pub fn typed(&mut self, text: String) {
        if text != self.text {
            self.text = text;
            if self.asked_ms.is_some() {
                self.typed = true;
            }
        }
    }

    /// The app puts `text` in.
    pub fn put(&mut self, text: String) {
        self.text = text;
        self.set_n += 1;
        self.offer = None;
    }

    pub fn ask(&mut self, now_ms: u64) {
        self.asking = true;
        self.asked_ms = Some(now_ms);
        self.typed = false;
        self.offer = None;
    }

    /// The answer (turn `turn`, written at `at_ms`) arrived: true when it went in.
    pub fn answered(&mut self, turn: u32, at_ms: u64, text: &str) -> bool {
        let asked = self.asking || self.asked_ms.is_some_and(|t| at_ms >= t);
        if !asked || self.taken == Some((turn, at_ms)) {
            return false;
        }
        self.taken = Some((turn, at_ms));
        self.asking = false;
        self.asked_ms = None;
        if self.typed && !self.text.trim().is_empty() {
            self.offer = Some(text.to_owned());
            false
        } else {
            self.put(text.to_owned());
            true
        }
    }

    pub fn gave_up(&mut self) {
        self.asking = false;
    }

    pub(super) fn json(&self) -> Value {
        json!({ "set": { "n": self.set_n, "text": self.text }, "asking": self.asking, "offer": self.offer.is_some() })
    }
}

/// A pull request's title and description from the agent's answer.
pub(crate) fn split_title(text: &str) -> (String, String) {
    match text.trim().split_once('\n') {
        Some((title, rest)) => (title.trim().to_owned(), rest.trim().to_owned()),
        None => (text.trim().to_owned(), String::new()),
    }
}

/// The subject (first line) is past 72 characters.
pub(crate) fn subject_long(message: &str) -> bool {
    message.lines().next().unwrap_or_default().chars().count() > SUBJECT_LONG
}

// ---- New branch names (§SC3.1; the host checks again, with git) ----

pub(crate) fn branch_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NEW_BRANCH
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
        && !name.starts_with(['-', '/', '.'])
        && !name.contains("..")
        && !name.contains("//")
        && !name.ends_with(['/', '.'])
        && !name.split('/').any(|part| part.starts_with('.') || part.ends_with(".lock"))
        && name != "HEAD"
}

/// A worktree branch from a thread's words: `g7/`, then lowercase ASCII
/// letters and digits, other runs one `-`, at most 40.
pub(crate) fn worktree_branch(words: &str) -> String {
    let mut slug = String::new();
    for c in words.chars() {
        if slug.len() >= 40 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "g7/new-thread".to_owned() } else { format!("g7/{slug}") }
}

// ---- What the commit box allows (§SC3.4, §SC9.4) ----

/// Why Commit can't be pressed, as a word the page words (`None`: it can).
pub(crate) fn commit_blocked(
    st: &GitStatus,
    picked: usize,
    thread_running: bool,
    job_running: bool,
) -> Option<&'static str> {
    if st.repo != RepoState::Ok {
        Some("not_git")
    } else if st.locked {
        Some("git_busy")
    } else if st.doing.is_some() {
        Some("doing")
    } else if st.detached.is_some() {
        Some("detached")
    } else if st.conflicts > 0 || st.files.iter().any(|f| f.status == GitChange::Conflict) {
        Some("conflicts")
    } else if thread_running {
        Some("thread_busy")
    } else if job_running {
        Some("job")
    } else if picked == 0 {
        Some("nothing")
    } else {
        None
    }
}

/// The paths a commit takes: the ticked ones, never a conflict. (The host
/// adds a rename's old name itself.)
pub(crate) fn picked_paths(st: &GitStatus, unticked: &BTreeSet<String>) -> Vec<String> {
    st.files
        .iter()
        .filter(|f| f.status != GitChange::Conflict && !unticked.contains(&f.path))
        .map(|f| f.path.clone())
        .collect()
}
