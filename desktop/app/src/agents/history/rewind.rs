// SPDX-License-Identifier: GPL-3.0-or-later
//! The rewind dialog.

use g7_agents::api::{RewindAction, RewindBlock, RewindPlan};
use serde_json::{Value, json};

use crate::{agents::word, i18n::tr};

// ---- The rewind dialog ----

/// What a rewind puts back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Choice {
    #[default]
    Both,
    Conversation,
    Files,
}

impl Choice {
    pub fn parse(word: &str) -> Option<Choice> {
        match word {
            "both" => Some(Choice::Both),
            "conversation" => Some(Choice::Conversation),
            "files" => Some(Choice::Files),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Choice::Both => "both",
            Choice::Conversation => "conversation",
            Choice::Files => "files",
        }
    }

    /// The parts `rewind.preview` is asked for: (conversation, files).
    pub fn parts(self) -> (bool, bool) {
        match self {
            Choice::Both => (true, true),
            Choice::Conversation => (true, false),
            Choice::Files => (false, true),
        }
    }
}

/// How the user asked to rewind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Confirm {
    Click,
    /// Enter or Space.
    Key,
}

/// The dialog that asks before a rewind.
#[derive(Debug, Default)]
pub(crate) struct Rewind {
    pub thread_id: String,
    pub turn: u32,
    /// The message it goes back to before.
    pub quote: String,
    pub choice: Choice,
    /// What can be done at all, from the first preview: the conversation,
    /// the files, and why not the other.
    pub can_conversation: bool,
    pub can_files: bool,
    pub blocked: Option<RewindBlock>,
    /// Why the files weren't asked for (the message's own action word).
    pub files_why: String,
    /// Counts previews: only the newest one's plan is shown.
    pub seq: u64,
    pub loading: bool,
    /// The plan of the choice shown; its token is what Rewind uses.
    pub plan: Option<RewindPlan>,
    pub include_later: bool,
    /// The files changed between the preview and Rewind: the lists were read again.
    pub conflict: bool,
    pub applying: bool,
    /// The Rewind button has the keyboard (reached with Tab): Enter may confirm.
    pub button_focused: bool,
    /// Neither part can be done (the host's own reason, in the app's words).
    pub error: String,
}

impl Rewind {
    pub fn new(thread_id: String, turn: u32, quote: String, files: bool, files_why: String) -> Self {
        Self {
            thread_id,
            turn,
            quote,
            choice: if files { Choice::Both } else { Choice::Conversation },
            can_conversation: true,
            can_files: files,
            files_why,
            loading: true,
            ..Default::default()
        }
    }

    pub fn allowed(&self, choice: Choice) -> bool {
        match choice {
            Choice::Both => self.can_conversation && self.can_files,
            Choice::Conversation => self.can_conversation,
            Choice::Files => self.can_files,
        }
    }

    /// The preview `seq` answered; the first also says what can be done.
    pub fn previewed(&mut self, seq: u64, plan: Result<RewindPlan, String>, first: bool) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        match plan {
            Ok(plan) => {
                if first {
                    self.can_conversation = plan.cut.is_some();
                    self.can_files = plan.files.is_some();
                    self.blocked = plan.blocked;
                    if !self.allowed(self.choice) {
                        self.choice = [Choice::Both, Choice::Conversation, Choice::Files]
                            .into_iter()
                            .find(|c| self.allowed(*c))
                            .unwrap_or(Choice::Conversation);
                    }
                }
                self.error.clear();
                self.plan = Some(plan);
            }
            Err(why) => {
                self.plan = None;
                self.error = why;
            }
        }
        true
    }

    /// The user picked `choice`: the number of the preview to ask for, when
    /// it differs from the one shown and can be done.
    pub fn choose(&mut self, choice: Choice) -> Option<u64> {
        if choice == self.choice || !self.allowed(choice) || self.applying {
            return None;
        }
        self.choice = choice;
        self.include_later = false;
        self.conflict = false;
        Some(self.ask())
    }

    /// A new preview of the choice shown (the lists read again).
    pub fn ask(&mut self) -> u64 {
        self.seq += 1;
        self.loading = true;
        self.plan = None;
        self.seq
    }

    /// The token to rewind with, when `how` may confirm now: a click, or
    /// Enter on the Rewind button reached with Tab. Never a bare Enter.
    pub fn confirm(&mut self, how: Confirm) -> Option<(String, bool)> {
        if self.applying || self.loading || (how == Confirm::Key && !self.button_focused) {
            return None;
        }
        let plan = self.plan.as_ref()?;
        let files = plan.files.as_ref();
        let include_later = self.include_later && files.is_some_and(|f| f.later > 0);
        self.applying = true;
        Some((plan.token.clone(), include_later))
    }

    pub fn json(&self, agent_name: &str, folder: &str) -> Value {
        let plan = self.plan.as_ref();
        let files = plan.and_then(|p| p.files.as_ref());
        let list = |action: RewindAction, later: bool| -> Vec<&str> {
            files.map_or_else(Vec::new, |f| {
                f.change
                    .iter()
                    .filter(|c| c.action == action && c.later == later)
                    .map(|c| c.path.as_str())
                    .collect()
            })
        };
        let later: Vec<&str> = files.map_or_else(Vec::new, |f| {
            f.change.iter().filter(|c| c.later).map(|c| c.path.as_str()).collect()
        });
        json!({
            "turn": self.turn,
            "quote": self.quote,
            "agentName": agent_name,
            "folder": folder,
            "choice": self.choice.word(),
            "can": {
                "both": self.allowed(Choice::Both),
                "conversation": self.allowed(Choice::Conversation),
                "files": self.allowed(Choice::Files),
            },
            "blocked": self.blocked.as_ref().map(word).unwrap_or_default(),
            "filesWhy": self.files_why,
            "loading": self.loading,
            "applying": self.applying,
            "conflict": self.conflict,
            "error": self.error,
            "messages": plan.and_then(|p| p.cut).map_or(0, |c| c.messages),
            "turns": plan.and_then(|p| p.cut).map_or(0, |c| c.turns),
            "files": files.is_some(),
            "restore": list(RewindAction::Restore, false),
            "delete": list(RewindAction::Delete, false),
            "bringBack": list(RewindAction::BringBack, false),
            "more": files.map_or(0, |f| f.more),
            "later": later,
            "laterCount": files.map_or(0, |f| f.later.max(later.len() as u32)),
            "includeLater": self.include_later,
            "skipped": files.map_or(0, |f| f.skipped),
            "headMoved": files.is_some_and(|f| f.head_moved),
            "ready": plan.is_some() && !self.loading,
        })
    }
}

/// A file a rewind left, with its reason in the app's words (the host
/// writes English).
pub(crate) fn left_reason(why: &str) -> String {
    match why {
        "changed after the agent finished" => tr!("Agents", "changed after the agent finished"),
        "changed since you looked" => tr!("Agents", "changed since you looked"),
        "changed into a folder" => tr!("Agents", "changed into a folder"),
        "not a file" => tr!("Agents", "not a file"),
        "couldn't be changed back" => tr!("Agents", "couldn't be changed back"),
        other => other.to_owned(),
    }
}
