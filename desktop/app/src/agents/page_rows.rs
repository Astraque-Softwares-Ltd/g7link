// SPDX-License-Identifier: GPL-3.0-or-later
//! The page's JSON for threads, sessions, steps, changes and requests.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use g7_agents::api::{self, AgentInfo, Approval, Mode, OriginKind, Session, SessionState, State, ThreadInfo};
use g7_agents_render as render;
use serde_json::{Value, json};

use super::{
    CodePalette, Entry, LISTED_THREADS, STEP_DETAIL, STEPS_SHOWN, control, error_code, guessed_needs_you,
    history, rows, shown_path, word,
};

/// Threads in the page's order: waiting first, then the newest. Archived
/// and snoozed ones are on their own shelves.
pub(super) fn listed_threads(threads: &HashMap<String, ThreadInfo>, now_ms: u64) -> Vec<&ThreadInfo> {
    let mut list: Vec<&ThreadInfo> =
        threads.values().filter(|t| !t.archived && !history::is_snoozed(t, now_ms)).collect();
    list.sort_by(|a, b| {
        (b.state == State::Waiting).cmp(&(a.state == State::Waiting)).then(b.updated_ms.cmp(&a.updated_ms))
    });
    list.truncate(LISTED_THREADS);
    list
}

/// What certainly needs the user: threads waiting for an answer and
/// sessions the agent itself reports waiting. A guess never counts.
pub(super) fn needs_you<'a>(threads: impl IntoIterator<Item = &'a ThreadInfo>, sessions: &[Session]) -> i32 {
    let threads = threads.into_iter().filter(|t| t.state == State::Waiting).count();
    let sessions = sessions.iter().filter(|s| s.state == SessionState::NeedsYou && !s.state_guess).count();
    i32::try_from(threads + sessions).unwrap_or(i32::MAX)
}

pub(super) fn thread_row(t: &ThreadInfo) -> Value {
    json!({
        "id": t.id,
        "agent": t.agent.as_str(),
        "agent_name": t.agent.display_name(),
        "folder": t.folder_label,
        "folder_id": t.folder_id,
        "branch": t.branch.clone().unwrap_or_default(),
        "worktree": t.worktree.as_ref().map(|w| w.label.clone()).unwrap_or_default(),
        "title": t.title,
        "state": word(&t.state),
        "mode": word(&t.mode),
        "from": match t.origin.kind {
            OriginKind::Launcher => "pc",
            OriginKind::Phone => "phone",
            OriginKind::Cli => "cli",
        },
        "device": t.origin.device_name.clone().unwrap_or_default(),
        "updated_ms": t.updated_ms,
        "since_ms": t.state_since_ms,
        "pending": t.pending,
        "step": t.step.clone().unwrap_or_default(),
        "summary": t.summary.clone().unwrap_or_default(),
        "error_code": t.error.as_ref().map(|e| error_code(&e.code)).unwrap_or_default(),
        "error": t.error.as_ref().map(|e| e.message.clone()).unwrap_or_default(),
        "continued": t.continued,
        "plan": t.plan.as_deref().unwrap_or_default().iter()
            .map(|step| json!({ "text": step.text, "status": word(&step.status) }))
            .collect::<Vec<_>>(),
        "model": t.model.clone().unwrap_or_default(),
        "effort": t.effort.clone().unwrap_or_default(),
        "answered_model": t.answered_model.clone().unwrap_or_default(),
        "asking": t.asking,
        "queued": t.queued.len(),
        // A finished turn in plan mode ends with its plan (or a question).
        "plan_ready": t.mode == Mode::Plan && t.state == State::Done,
        "context": control::context_json(t),
        "mcp": t.mcp.as_ref().map_or_else(|| json!({}), |m| json!({
            "on": m.on,
            "connected": m.connected,
            "needLogin": m.need_login,
            "names": m.names,
        })),
    })
}

/// A thread's row with what phase 3 adds (marks, a fork's parent, undo).
pub(super) fn full_thread_row(t: &ThreadInfo, agents: &[AgentInfo], now_ms: u64) -> Value {
    let mut row = thread_row(t);
    let extras = history::thread_extras(t, agents.iter().find(|a| a.id == t.agent), now_ms);
    if let (Some(row), Value::Object(extras)) = (row.as_object_mut(), extras) {
        row.extend(extras);
    }
    row
}

pub(super) fn session_row(s: &Session, home: Option<&std::path::Path>) -> Value {
    json!({
        "id": s.id,
        "agent": s.agent.as_str(),
        "agent_name": s.agent.display_name(),
        "folder": s.folder_label,
        "shown_cwd": shown_path(&s.cwd, home),
        "title": s.title,
        // The page shows a guess as "needs you" with `guess`: "May need you",
        // and a session stopped at its usage limit as "limited" (paused, never
        // working): "Limit reached · resets 18:00".
        "state": if s.limit.is_some() {
            "limited".to_owned()
        } else if guessed_needs_you(s) {
            "needs_you".to_owned()
        } else {
            word(&s.state)
        },
        "resets_ms": s.limit.and_then(|l| l.resets_ms).unwrap_or(0),
        "guess": s.state_guess || s.state == SessionState::NeedsYouGuess,
        "since_ms": s.state_since_ms,
        "waiting_for": s.waiting_for.clone().unwrap_or_default(),
        "source": word(&s.source),
        "open": s.open,
        "updated_ms": s.updated_ms,
        "step": s.step.clone().unwrap_or_default(),
        "summary": s.summary.clone().unwrap_or_default(),
        "can_continue": s.can_continue,
        "blocked": s.blocked.as_ref().map(word).unwrap_or_default(),
    })
}

/// The open view's newest tool steps, oldest first.
pub(super) fn steps_json(entries: &[Arc<Entry>]) -> Value {
    let mut steps: Vec<Value> = entries
        .iter()
        .rev()
        .filter_map(|e| e.item.tool.as_ref().filter(|_| e.item.kind == api::ItemKind::Tool).map(|t| (e, t)))
        // Not the plan file plan mode writes, nor the agent looking for its tools.
        .filter(|(e, t)| e.class != render::ToolClass::Plan && t.name != "ToolSearch")
        .take(STEPS_SHOWN)
        .map(|(e, t)| {
            json!({
                "seq": e.item.seq.to_string(),
                "title": t.title,
                "status": word(&t.status),
                "detail": api::cut(t.detail.as_deref().unwrap_or_default(), STEP_DETAIL),
                "when_ms": e.item.ts_ms,
            })
        })
        .collect();
    steps.reverse();
    Value::Array(steps)
}

/// The files the open view's finished edits changed, with lines added and
/// removed, by path; `left_out` says it for the steps that weren't read.
pub(super) fn changes_json(entries: &[Arc<Entry>], left_out: &[render::LeftOut]) -> Value {
    let items: Vec<render::ItemIn<'_>> = entries
        .iter()
        .filter(|e| !left_out.iter().any(|l| l.has(e.item.seq)))
        .filter_map(|e| e.item_in())
        .collect();
    let (files, _, _, _) = render::changed_files(&items);
    let mut changed: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    for f in files.iter().chain(left_out.iter().flat_map(|l| &l.files)).filter(|f| !f.path.is_empty()) {
        let (added, removed) = changed.entry(&f.path).or_default();
        *added = added.saturating_add(f.adds);
        *removed = removed.saturating_add(f.dels);
    }
    let row = |(path, (added, removed))| json!({ "path": path, "added": added, "removed": removed });
    Value::Array(changed.into_iter().map(row).collect())
}

/// Diff rows the request dock shows; it scrolls inside.
const ASK_DIFF_ROWS: usize = 2_000;

/// The request the dock shows (`{}` for none), and how many more wait.
/// Oldest first; the shown one is the first the typing guard doesn't hold,
/// or the first when it holds them all. Answering it shows the next.
#[cfg(test)]
pub(super) fn ask_json(asks: &[Approval], held: impl Fn(&str) -> bool) -> (Value, i32) {
    let mut order: Vec<&Approval> = asks.iter().collect();
    order.sort_by_key(|a| a.created_ms);
    let Some(position) = order.iter().position(|a| !held(&a.token)).or((!order.is_empty()).then_some(0))
    else {
        return (json!({}), 0);
    };
    let a = order[position];
    let total = order.len();
    let more = i32::try_from(total - 1).unwrap_or(i32::MAX);
    (approval_json(a, position + 1, total, held(&a.token), &CodePalette::default()), more)
}

/// A request as the dock shows it, "`position` of `total`".
pub(super) fn approval_json(
    a: &Approval,
    position: usize,
    total: usize,
    held: bool,
    palette: &CodePalette,
) -> Value {
    let diff = a
        .diff
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(|d| rows::diff_json(&render::diff(d), ASK_DIFF_ROWS, palette));
    let cut = a.truncated || diff.as_ref().is_some_and(|d| d["more"] == true);
    json!({
        "token": a.token,
        "kind": word(&a.kind),
        "title": a.title,
        "command": a.command.clone().unwrap_or_default(),
        "commandStyled": rows::escaped(a.command.as_deref().unwrap_or_default(), true),
        "diff": a.diff.clone().unwrap_or_default(),
        "diffDoc": diff.map_or(String::new(), |d| d.to_string()),
        "path": a.path.clone().unwrap_or_default(),
        "reason": a.reason.clone().unwrap_or_default(),
        "truncated": cut,
        "can_allow_thread": a.can_allow_thread,
        "deny_stops": a.deny_stops,
        // The app on a phone it asks to use, as the phone names it.
        "phone": a.phone.as_ref().map(|p| json!({ "app": p.name, "device": p.device_name })),
        "created_ms": a.created_ms,
        "position": position,
        "total": total,
        "held": held,
        "itemId": a.item_id.clone().unwrap_or_default(),
    })
}
