// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 2 of the Agents page, without I/O: the model control from the
//! agent's own list, the choices remembered per agent and folder, which key
//! steers and which queues, the queue, the dock that shows requests and
//! questions in turn, the answers being given, the `@` and `/` lists, drafts
//! from other devices, and the file a pasted image passes through.
//!
//! Everything here is data for the page; its words are the page's own
//! (`qsTr`), except the agent's names and the CLI's model and effort names.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use g7_agents::api::{
    self, AgentId, AgentInfo, Dispatch, Draft, Limit, LimitState, Origin, OriginKind, ThreadInfo,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod answering;
mod models;
mod modes;
mod picks;
mod popup;
#[cfg(test)]
mod tests;

pub(crate) use answering::{Answering, Secret, Waiting, shown, waiting};
pub(crate) use g7_agents_render::{Trigger, TriggerKind, apply, trigger};
pub(crate) use models::{
    Setting, pick_effort, pick_model, picker_json, setting_name, takes_images, type_model,
};
use models::{api_word, chosen};
#[cfg(test)]
use models::{model_label, shown_name};
use modes::mode_text;
pub(crate) use modes::{mode_of, mode_word, modes_json, parse_mode, remembered_mode};
pub(crate) use picks::{
    FolderLast, FolderUse, PickFrom, QuickPick, agents_json, folder_last, lasts, left_out, picks_json,
    quick_picks, shown_effort, usable,
};
pub(crate) use popup::{
    CommandRow, MENTION_ROWS, command_hint, command_rows, command_rows_json, file_rows, remove_run,
};

// ---- Preferences: the follow-up key and the choices per agent and folder ----

/// What Enter does with a message while the agent works; Alt+Enter does the other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FollowUp {
    /// It reaches the running turn.
    #[default]
    Steer,
    /// It waits for the turn to end.
    Queue,
}

/// A model and effort the user picked for an agent in a folder; the next
/// thread there starts with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Choice {
    pub agent: AgentId,
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// `model` was typed, not picked from the list.
    #[serde(default)]
    pub custom: bool,
}

/// Choices kept; the oldest goes first.
pub(crate) const MAX_CHOICES: usize = 64;

/// The page's own settings, kept on this PC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Prefs {
    #[serde(default)]
    pub follow_up: FollowUp,
    #[serde(default)]
    pub choices: Vec<Choice>,
}

impl Prefs {
    pub(crate) fn choice(&self, agent: AgentId, folder: &str) -> Option<&Choice> {
        self.choices.iter().find(|c| c.agent == agent && c.folder == folder)
    }

    /// Remembers `choice` as the newest; true when something changed.
    pub(crate) fn remember(&mut self, choice: Choice) -> bool {
        if self.choices.last() == Some(&choice) {
            return false;
        }
        self.choices.retain(|c| !(c.agent == choice.agent && c.folder == choice.folder));
        self.choices.push(choice);
        if self.choices.len() > MAX_CHOICES {
            let extra = self.choices.len() - MAX_CHOICES;
            self.choices.drain(..extra);
        }
        true
    }
}

/// How a message sent while the agent works travels: the user's default,
/// or the other one with Alt+Enter. An agent that can't be steered queues.
pub(crate) fn dispatch(follow_up: FollowUp, other: bool, can_steer: bool) -> Dispatch {
    let steer = (follow_up == FollowUp::Steer) != other;
    if steer && can_steer { Dispatch::Steer } else { Dispatch::Queue }
}

/// A model name the user typed can be passed on: no control character, no
/// whitespace, not starting with `-`, at most 64 bytes (contract §Q7).
pub(crate) fn valid_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= api::MAX_MODEL_ID
        && !id.starts_with('-')
        && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// An effort as the page shows it: the CLI's word, its first letter capitalised.
pub(crate) fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

// ---- Queue, context, limits ----

/// A queued message's first line, for its one-line row.
fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim()
}

/// The messages waiting for the turn to end, and whether they're held.
pub(crate) fn queue_json(info: &ThreadInfo) -> Value {
    let items: Vec<Value> = info
        .queued
        .iter()
        .map(|q| {
            json!({
                "id": q.id,
                "text": first_line(&q.text),
                "full": q.text,
                "from": phone_name(&q.origin),
                "images": q.images.len(),
            })
        })
        .collect();
    json!({ "items": items, "held": info.queue_held })
}

fn phone_name(origin: &Origin) -> String {
    match origin.kind {
        OriginKind::Phone => origin.device_name.clone().unwrap_or_default(),
        OriginKind::Launcher | OriginKind::Cli => String::new(),
    }
}

/// A token count as the context line shows it: "950", "475K", "1M", "1.5M".
pub(crate) fn compact_tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}K", (n + 500) / 1_000),
        _ => {
            let tenths = (n + 50_000) / 100_000;
            if tenths.is_multiple_of(10) {
                format!("{}M", tenths / 10)
            } else {
                format!("{}.{}M", tenths / 10, tenths % 10)
            }
        }
    }
}

/// "Context 12% of 1M" as data, once the CLI reported it.
pub(crate) fn context_json(info: &ThreadInfo) -> Value {
    match info.context {
        Some(c) if c.max > 0 => {
            let pct = (c.used.saturating_mul(100) / c.max).min(100);
            json!({ "pct": pct, "max": compact_tokens(c.max), "used": c.used })
        }
        _ => json!({}),
    }
}

fn limit_json(l: &Limit) -> Value {
    json!({
        "window": l.window,
        "usedPct": l.used_pct.map_or(-1, i32::from),
        "resetsMs": l.resets_ms.unwrap_or(0),
        "state": api_word(&l.state),
    })
}

/// Every usage window the agent reported, for setup.
pub(crate) fn limits_json(limits: &[Limit]) -> Value {
    Value::Array(limits.iter().take(api::MAX_LIMITS).map(limit_json).collect())
}

/// The one amber line above the composer: a window that's reached, else
/// one near its end (`{}` for none).
pub(crate) fn limit_line(agent: Option<&AgentInfo>) -> Value {
    let Some(agent) = agent else { return json!({}) };
    let pick = |state| agent.limits.iter().find(|l| l.state == state);
    pick(LimitState::Reached).or_else(|| pick(LimitState::Warn)).map_or_else(|| json!({}), limit_json)
}

// ---- Drafts from other devices ----

/// What a newer draft from another device does to the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DraftAction {
    /// The composer isn't in use: its text becomes the draft's.
    Replace(String),
    /// The user is typing: a line offers it ("A newer draft from …").
    Offer { by: String },
    /// It's what the composer holds already.
    Keep,
}

/// Replace when the composer isn't focused, offer when it is; an emptied
/// draft (its text was sent or cleared elsewhere) is never offered.
pub(crate) fn remote_draft(focused: bool, current: &str, draft: &Draft, this_pc: &str) -> DraftAction {
    if draft.text == current {
        return DraftAction::Keep;
    }
    if !focused {
        return DraftAction::Replace(draft.text.clone());
    }
    if draft.text.is_empty() && draft.images.is_empty() {
        return DraftAction::Keep;
    }
    let by = match &draft.by {
        Some(o) if o.kind == OriginKind::Phone => o.device_name.clone().unwrap_or_default(),
        _ => this_pc.to_owned(),
    };
    DraftAction::Offer { by }
}

// ---- A pasted image ----

/// A pasted image on its way to the host: a file only this user can read,
/// removed when this is dropped.
#[derive(Debug)]
pub(crate) struct PastedImage {
    path: PathBuf,
}

impl PastedImage {
    /// Writes `bytes` to a new file in `dir` (made `0700` if it isn't
    /// there), readable by this user only.
    pub(crate) fn write(dir: &Path, bytes: &[u8]) -> io::Result<Self> {
        Self::write_as(dir, "agent-paste", "png", bytes)
    }

    /// As [`Self::write`], named `<stem>-<random>.<ext>` (a phone's photo
    /// keeps its type).
    pub(crate) fn write_as(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.uid() != g7_agents::client::euid() || meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the folder isn't private"));
        }
        let path = dir.join(format!("{stem}-{:016x}.{ext}", rand::random::<u64>()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        let pasted = Self { path };
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(pasted)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PastedImage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Where pasted images pass: a private folder of this app's in the runtime directory.
pub(crate) fn paste_dir() -> Option<PathBuf> {
    dirs::runtime_dir().filter(|p| p.is_absolute()).map(|d| d.join("g7link").join("agents"))
}
