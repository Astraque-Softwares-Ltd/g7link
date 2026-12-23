// SPDX-License-Identifier: GPL-3.0-or-later
//! The composer: the `@` and `/` lists, drafts and the prompts sent before.

use std::time::Duration;

use g7_agents::{
    api::{self, AgentId, Can, Draft, DraftSetParams, ErrorCode, FilesSearchParams, State},
    client::{Client, ClientError},
};
use g7_agents_render::GuardEvent;
use g7link_core::DeviceId;
use serde_json::{Value, json};

use super::*;
use crate::{core_host, i18n::tr};

// ---- The composer: `@`, `/`, drafts, history ----

/// The page's composer changed: its text, or only its cursor. `typed`:
/// the user typed it (not text the page set). While a question waits the
/// composer holds the answer's own words and nothing else happens with
/// them; otherwise it may open the `@` or `/` list and its draft is saved
/// half a second after the last change.
pub fn composer_edited(text: String, cursor: u32, typed: bool) {
    let mut search = None;
    let mut commands = None;
    let mut draft = None;
    let refresh = {
        let mut s = lock();
        let control = s.control;
        let client = s.client.clone();
        let (agent, folder) = s
            .open
            .as_ref()
            .and_then(|o| s.threads.get(&o.id))
            .map(|t| (Some(t.agent), t.folder_id.clone()))
            .unwrap_or((None, String::new()));
        let Some(open) = s.open.as_mut().filter(|o| o.kind == OpenKind::Thread) else { return };
        let edited = open.composer.text != text;
        let before = composer_shape(open);
        open.composer.text = text;
        open.composer.cursor = cursor;
        if let Some(q) = open.shown_question().cloned() {
            // The composer is the question's "Something else" field.
            if edited {
                open.answering.type_other(&q, &open.composer.text);
            }
            open.composer.popup = None;
        } else {
            if edited {
                open.composer.history_at = None;
                open.composer.draft_edit += 1;
                if control {
                    draft = Some((open.generation, open.composer.draft_edit));
                }
            }
            let trigger = control.then(|| control::trigger(&open.composer.text, cursor)).flatten();
            match trigger {
                None => open.composer.popup = None,
                Some(t) => {
                    let same = open.composer.popup.as_ref().is_some_and(|p| p.trigger == t);
                    if let Some(p) = open.composer.popup.as_mut().filter(|_| same) {
                        p.cursor = cursor;
                    } else {
                        let old = open.composer.popup.take();
                        let mut popup = Popup::new(t, cursor);
                        if let Some(old) = old.filter(|o| o.trigger.kind == popup.trigger.kind) {
                            popup.files = old.files;
                            popup.search = old.search;
                        }
                        match popup.trigger.kind {
                            control::TriggerKind::Mention => {
                                popup.loading = true;
                                popup.search += 1;
                                search = Some((
                                    open.generation,
                                    popup.search,
                                    open.id.clone(),
                                    popup.trigger.query.clone(),
                                ));
                            }
                            control::TriggerKind::Slash => {
                                if open.composer.commands.is_none() && !open.composer.commands_asked {
                                    open.composer.commands_asked = true;
                                    if let Some(agent) = agent {
                                        commands = Some((open.generation, agent, folder.clone()));
                                    }
                                }
                            }
                        }
                        open.composer.popup = Some(popup);
                    }
                }
            }
        }
        let after = composer_shape(open);
        (before != after).then_some(client).flatten()
    };
    if typed {
        guard_event(GuardEvent::Typed { now_ms: now_ms() });
    }
    if core_host::try_host().is_none() {
        return;
    }
    if let Some((generation, edit)) = draft {
        core_host::spawn(async move {
            tokio::time::sleep(DRAFT_QUIET).await;
            save_draft(generation, Some(edit)).await;
        });
    }
    if let Some((generation, search, thread_id, query)) = search {
        core_host::spawn(search_files(generation, search, thread_id, query));
    }
    if let Some((generation, agent, folder)) = commands {
        core_host::spawn(read_commands(generation, agent, folder));
    }
    if refresh.is_some() {
        changed();
    }
}

/// How long the composer waits after the last change to save its draft.
const DRAFT_QUIET: Duration = Duration::from_millis(500);
/// How long `@` waits after the last change to search.
pub(super) const SEARCH_QUIET: Duration = Duration::from_millis(120);
/// The largest side of a thumbnail the page shows.
pub(super) const THUMB_PX: u16 = 160;
/// Thumbnails kept.
pub(super) const THUMBS_KEPT: usize = 32;

/// What of the composer the page shows besides its text: when it changes,
/// the page reads it again.
fn composer_shape(open: &OpenView) -> String {
    let popup = open.composer.popup.as_ref().map(|p| {
        format!(
            "{:?}{}{}{}{}{}",
            p.trigger.kind,
            p.trigger.start,
            p.trigger.query,
            p.selected,
            p.loading,
            p.files.len()
        )
    });
    let hint = open.composer.commands.as_deref().and_then(|c| control::command_hint(&open.composer.text, c));
    let answer = open.shown_question().map(|q| open.answering.json(q).to_string());
    format!("{popup:?}|{hint:?}|{answer:?}")
}

/// Searches the thread's folder for `@` once the user paused.
async fn search_files(generation: u64, search: u64, thread_id: String, query: String) {
    tokio::time::sleep(SEARCH_QUIET).await;
    let latest = |s: &BridgeState| {
        s.open
            .as_ref()
            .filter(|o| o.generation == generation)
            .and_then(|o| o.composer.popup.as_ref())
            .is_some_and(|p| p.search == search)
    };
    let Some(client) = ({
        let s = lock();
        latest(&s).then(|| s.client.clone()).flatten()
    }) else {
        return;
    };
    let params = FilesSearchParams {
        thread_id: Some(thread_id),
        query,
        limit: Some(control::MENTION_ROWS as u32),
        ..Default::default()
    };
    let found = client.files_search(params).await;
    {
        let mut s = lock();
        if !latest(&s) {
            return;
        }
        let Some(p) = s.open.as_mut().and_then(|o| o.composer.popup.as_mut()) else { return };
        p.loading = false;
        match found {
            Ok(found) => {
                p.files = found.files;
                p.files.truncate(control::MENTION_ROWS);
                p.more = found.more;
            }
            Err(e) => {
                tracing::debug!(error = %e, "the folder wasn't searched");
                p.files.clear();
            }
        }
        p.selected = p.selected.min(p.files.len().saturating_sub(1));
    }
    changed();
}

/// Reads the agent's `/` commands for the folder, once per focus.
async fn read_commands(generation: u64, agent: AgentId, folder: String) {
    let Some(client) = lock().client.clone() else { return };
    let commands = client.commands_list(agent, folder).await.unwrap_or_else(|e| {
        tracing::debug!(error = %e, "the agent's commands weren't read");
        Vec::new()
    });
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
        open.composer.commands = Some(commands);
    }
    changed();
}

/// The rows of the `/` list as it stands.
fn command_list(s: &BridgeState, open: &OpenView, query: &str) -> Vec<control::CommandRow> {
    let plan = s
        .threads
        .get(&open.id)
        .and_then(|t| s.agents.iter().find(|a| a.id == t.agent))
        .is_some_and(|a| a.can(Can::Plan));
    control::command_rows(open.composer.commands.as_deref().unwrap_or_default(), query, plan)
}

/// The `@` or `/` list, as the page draws it (`{}` for none).
pub(super) fn popup_json(s: &BridgeState, open: &OpenView) -> Value {
    let Some(p) = open.composer.popup.as_ref() else { return json!({}) };
    match p.trigger.kind {
        control::TriggerKind::Mention => json!({
            "kind": "files",
            "rows": control::file_rows(&p.files),
            "selected": p.selected,
            "loading": p.loading,
            "more": p.more,
            "folder": s.threads.get(&open.id).map(|t| t.folder_label.clone()).unwrap_or_default(),
        }),
        control::TriggerKind::Slash => {
            let rows = command_list(s, open, &p.trigger.query);
            json!({
                "kind": "commands",
                "rows": control::command_rows_json(&rows),
                "selected": p.selected.min(rows.len().saturating_sub(1)),
                "loading": open.composer.commands.is_none(),
                "agentName": s.threads.get(&open.id).map(|t| t.agent.display_name()).unwrap_or_default(),
            })
        }
    }
}

/// Moves the list's selection (up or down, wrapping).
pub fn popup_move(by: i32) {
    {
        let mut s = lock();
        let len = match s.open.as_ref().and_then(|o| o.composer.popup.as_ref().map(|p| (o, p))) {
            Some((open, p)) => match p.trigger.kind {
                control::TriggerKind::Mention => p.files.len(),
                control::TriggerKind::Slash => command_list(&s, open, &p.trigger.query).len(),
            },
            None => return,
        };
        let Some(p) = s.open.as_mut().and_then(|o| o.composer.popup.as_mut()) else { return };
        if len == 0 {
            return;
        }
        let len = i64::try_from(len).unwrap_or(i64::MAX);
        let at = (i64::try_from(p.selected).unwrap_or(0) + i64::from(by)).rem_euclid(len);
        p.selected = usize::try_from(at).unwrap_or(0);
    }
    changed();
}

/// Closes the `@` or `/` list.
pub fn popup_close() {
    let closed = lock().open.as_mut().and_then(|o| o.composer.popup.take()).is_some();
    if closed {
        changed();
    }
}

/// What choosing a row of the list did: the composer's new text and
/// cursor, and G7's own command to run ("model", "effort", "plan"; "" for none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub text: String,
    pub cursor: u32,
    pub action: String,
}

/// Inserts row `index` of the list (the selected one when negative): a
/// file as `@path ` (a folder as `@path/`, which lists what's in it), a
/// command as `/name ` to send later. G7's own commands leave the composer
/// and act at once; nothing is ever sent from here.
pub(crate) fn popup_choose(index: i32) -> Option<Chosen> {
    let chosen = {
        let mut s = lock();
        let open = s.open.as_ref()?;
        let p = open.composer.popup.as_ref()?;
        let rows = command_list(&s, open, &p.trigger.query);
        let chosen = choose(p, &open.composer.text, &rows, index)?;
        let open = s.open.as_mut()?;
        open.composer.popup = None;
        open.composer.text = chosen.text.clone();
        open.composer.cursor = chosen.cursor;
        chosen
    };
    changed();
    Some(chosen)
}

/// The composer's text after choosing row `index` of the list (the
/// selected one when negative), and G7's own command to run, if it was one.
pub(super) fn choose(p: &Popup, text: &str, commands: &[control::CommandRow], index: i32) -> Option<Chosen> {
    let index = usize::try_from(index).unwrap_or(p.selected);
    Some(match p.trigger.kind {
        control::TriggerKind::Mention => {
            let hit = p.files.get(index)?;
            // A folder ends with `/`: it gets no space, and lists what's in it.
            let path =
                if hit.dir && !hit.path.ends_with('/') { format!("{}/", hit.path) } else { hit.path.clone() };
            let (text, cursor) = control::apply(text, &p.trigger, p.cursor, &path);
            Chosen { text, cursor, action: String::new() }
        }
        control::TriggerKind::Slash => {
            let row = commands.get(index)?;
            if row.own {
                let (text, cursor) = control::remove_run(text, &p.trigger, p.cursor);
                Chosen { text, cursor, action: row.name.clone() }
            } else {
                let (text, cursor) = control::apply(text, &p.trigger, p.cursor, &row.name);
                Chosen { text, cursor, action: String::new() }
            }
        }
    })
}

/// Walks the prompts sent from this PC with Up (`older`) and Down; `None`
/// when there's nothing further that way (Down past the newest gives "").
pub(crate) fn history_step(older: bool) -> Option<String> {
    let mut s = lock();
    let open = s.open.as_mut().filter(|o| o.kind == OpenKind::Thread)?;
    let history = open.composer.history.as_ref()?;
    let next = match (open.composer.history_at, older) {
        (None, true) => 0,
        (Some(at), true) => at + 1,
        (Some(0), false) => {
            open.composer.history_at = None;
            return Some(String::new());
        }
        (Some(at), false) => at - 1,
        (None, false) => return None,
    };
    let text = history.get(next)?.clone();
    open.composer.history_at = Some(next);
    Some(text)
}

pub(super) async fn read_history(generation: u64) {
    let Some(client) = lock().client.clone() else { return };
    let Ok(prompts) = client.history_list(Some(api::MAX_HISTORY_LIMIT)).await else { return };
    let mut s = lock();
    if let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) {
        open.composer.history = Some(prompts);
    }
}

/// Saves the composer's draft: after the pause following edit `edit`
/// (dropped when a newer edit came), or now (`None`, the composer lost the
/// keyboard). Not while a question waits: an answer never travels as a draft.
pub(super) async fn save_draft(generation: u64, edit: Option<u64>) {
    let (client, params) = {
        let s = lock();
        let Some(client) = s.client.clone().filter(|_| s.control) else { return };
        let Some(open) = s.open.as_ref().filter(|o| o.generation == generation) else { return };
        let Some(params) = draft_due(open, edit) else { return };
        (client, params)
    };
    let text = params.text.clone();
    match client.draft_set(params).await {
        Ok(rev) => {
            let key = {
                let mut s = lock();
                s.open.as_mut().filter(|o| o.generation == generation).map(|open| {
                    open.composer.draft_rev = rev;
                    open.composer.draft_saved = text;
                    open.id.clone()
                })
            };
            if let Some(key) = key {
                draft_changed_here(key, rev, None);
            }
        }
        Err(ClientError::Remote(e)) if e.code == ErrorCode::Conflict => {
            if let Some(stored) = e.conflict_draft() {
                take_remote_draft(generation, stored);
            }
        }
        Err(e) => tracing::debug!(error = %e, "the draft wasn't saved"),
    }
}

/// The draft to save for the open thread after edit `edit` (now: `None`):
/// none when a newer edit came, nothing changed, or a question waits (an
/// answer never travels as a draft).
pub(super) fn draft_due(open: &OpenView, edit: Option<u64>) -> Option<DraftSetParams> {
    let c = &open.composer;
    if open.kind != OpenKind::Thread
        || edit.is_some_and(|e| e != c.draft_edit)
        || !open.questions.is_empty()
        || c.text == c.draft_saved
        || (c.text.trim().is_empty() && c.draft_rev == 0)
    {
        return None;
    }
    Some(DraftSetParams {
        key: open.id.clone(),
        text: api::cut(&c.text, api::MAX_PROMPT).to_owned(),
        images: c.images.iter().map(|i| i.id.clone()).collect(),
        rev: c.draft_rev,
        by: None,
    })
}

/// Saves the composer's draft of `thread` now when it's open, before the
/// thread is handed to a phone; true when the thread has a draft (here, or
/// one another device left).
pub(super) async fn flush_draft(thread: &str) -> bool {
    let open = {
        let s = lock();
        s.open.as_ref().filter(|o| o.is(OpenKind::Thread, thread)).map(|o| {
            let c = &o.composer;
            (o.generation, !c.text.trim().is_empty() || !c.images.is_empty())
        })
    };
    if let Some((generation, here)) = open {
        save_draft(generation, None).await;
        if here {
            return true;
        }
    }
    let client = {
        let s = lock();
        s.client.clone().filter(|_| s.control)
    };
    let Some(client) = client else { return false };
    matches!(client.draft_get(thread.to_owned()).await,
        Ok(Some(d)) if !d.text.trim().is_empty() || !d.images.is_empty())
}

/// What a walk-away offer needs of `thread`: its state, and the first
/// message on screen when it's open and read further up.
pub(super) fn walk_away_facts(thread: &str) -> (Option<State>, Option<u64>) {
    let s = lock();
    let seq = s.open.as_ref().filter(|o| o.is(OpenKind::Thread, thread)).and_then(|o| o.reading_at);
    (s.threads.get(thread).map(|t| t.state), seq)
}

/// The first message on screen (its item id), or "" while the newest are
/// shown: a phone the thread is handed to opens it there.
pub fn reading_at(item_id: String) {
    let mut s = lock();
    let Some(open) = s.open.as_mut().filter(|o| o.kind == OpenKind::Thread) else { return };
    open.reading_at = if item_id.is_empty() {
        None
    } else {
        open.entries.iter().find(|e| e.item.id == item_id).map(|e| e.item.seq)
    };
}

/// "Continue on <phone>": the draft is saved, then the phone opens the
/// thread where this screen shows it. `device` is the phone's id.
pub fn handoff_to(device: String) {
    let Ok(device) = device.parse::<DeviceId>() else { return };
    let open =
        lock().open.as_ref().filter(|o| o.kind == OpenKind::Thread).map(|o| (o.id.clone(), o.reading_at));
    let Some((thread, seq)) = open else { return };
    core_host::spawn(async move {
        if !handoff::to_phone(device, thread, seq).await {
            crate::bridge::app::show_message(tr!("Agents", "%1 isn't reachable.", device_name(&device)));
        }
    });
}

/// A message can be sent from the composer: never while a question waits.
pub(super) fn may_send(open: &OpenView) -> bool {
    open.kind == OpenKind::Thread && open.questions.is_empty()
}

/// Reads the thread's draft (at open, or another device changed it).
pub(super) async fn read_draft(client: Client, generation: u64, key: String) {
    match client.draft_get(key).await {
        Ok(Some(draft)) => take_remote_draft(generation, draft),
        Ok(None) => {}
        Err(e) => tracing::debug!(error = %e, "the draft wasn't read"),
    }
}

/// A draft newer than the composer's: it takes the composer when the user
/// isn't typing in it, else a line offers it. Never while a question waits.
fn take_remote_draft(generation: u64, draft: Draft) {
    let this_pc = this_pc_name();
    let took = {
        let mut s = lock();
        let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
        apply_remote_draft(open, draft, &this_pc)
    };
    if took {
        changed();
    }
}

/// [`take_remote_draft`] on the open view; `false` for a draft older than
/// the composer's. A newer draft always replaces what an older one offered:
/// once that one was sent or cleared, nothing is offered.
pub(super) fn apply_remote_draft(open: &mut OpenView, draft: Draft, this_pc: &str) -> bool {
    let c = &mut open.composer;
    if draft.rev <= c.draft_rev && c.draft_rev != 0 {
        return false;
    }
    // Edit from here's message takes the composer even while it's in use.
    let busy = (c.focused && !c.refill) || !open.questions.is_empty();
    c.draft_rev = draft.rev;
    match control::remote_draft(busy, &c.text, &draft, this_pc) {
        control::DraftAction::Keep => c.offer = None,
        control::DraftAction::Replace(text) => {
            c.put(text.clone());
            c.draft_saved = text;
            c.offer = None;
            c.refill = false;
        }
        // Saving now would only meet the same conflict again: the rev moved on.
        control::DraftAction::Offer { by } => c.offer = Some((draft, by)),
    }
    true
}

/// The user took the draft another device offered.
pub fn use_draft() {
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        let Some((draft, _)) = open.composer.offer.take() else { return };
        open.composer.put(draft.text.clone());
        open.composer.draft_saved = draft.text;
        open.composer.draft_rev = draft.rev;
    }
    changed();
}
