// SPDX-License-Identifier: GPL-3.0-or-later
//! The `@` and `/` lists over the composer.

use g7_agents::api::{Command, CommandKind, FileHit};
use g7_agents_render::{Trigger, TriggerKind};
use serde_json::{Value, json};

// ---- `@` and `/` ----

/// The text without the trigger's run (for `/` its whole first word), and
/// the cursor where it was: a command G7 runs itself leaves nothing behind.
pub(crate) fn remove_run(text: &str, trigger: &Trigger, cursor: u32) -> (String, u32) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let start = (trigger.start as usize).min(units.len());
    let mut end = (cursor as usize).clamp(start, units.len());
    if trigger.kind == TriggerKind::Slash {
        let space = |u: &u16| char::from_u32(u32::from(*u)).is_some_and(char::is_whitespace);
        end = end.max(units.iter().position(space).unwrap_or(units.len()));
    }
    // Its space goes with it.
    if units.get(end) == Some(&u16::from(b' ')) {
        end += 1;
    }
    let mut out = units[..start].to_vec();
    out.extend_from_slice(&units[end..]);
    (String::from_utf16_lossy(&out), start as u32)
}

/// The files `@` lists: up to 8.
pub(crate) const MENTION_ROWS: usize = 8;
/// The commands `/` lists.
const COMMAND_ROWS: usize = 50;

/// G7's own commands: they act at once and are never sent.
pub(crate) const OWN_COMMANDS: [&str; 3] = ["model", "effort", "plan"];

/// A file hit as the `@` list shows it.
pub(crate) fn file_rows(hits: &[FileHit]) -> Value {
    Value::Array(
        hits.iter()
            .take(MENTION_ROWS)
            .map(|h| {
                let path = h.path.trim_end_matches('/');
                let (parent, name) = path.rsplit_once('/').map_or(("", path), |(p, n)| (p, n));
                json!({
                    "path": h.path,
                    "dir": h.dir,
                    "name": if h.dir { format!("{name}/") } else { name.to_owned() },
                    "parent": if parent.is_empty() { String::new() } else { format!("{parent}/") },
                })
            })
            .collect(),
    )
}

/// One row of the `/` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandRow {
    pub name: String,
    pub note: String,
    pub hint: String,
    /// G7's own (`/model`, `/effort`, `/plan`).
    pub own: bool,
    pub skill: bool,
}

/// G7's three first, then the agent's; in each, names that start with the
/// query before names that contain it, in the agent's order.
pub(crate) fn command_rows(commands: &[Command], query: &str, plan: bool) -> Vec<CommandRow> {
    let query = query.to_lowercase();
    let own: Vec<CommandRow> = OWN_COMMANDS
        .iter()
        .filter(|n| plan || **n != "plan")
        .map(|name| CommandRow {
            name: (*name).to_owned(),
            note: String::new(),
            hint: String::new(),
            own: true,
            skill: false,
        })
        .collect();
    let theirs: Vec<CommandRow> = commands
        .iter()
        .filter(|c| !OWN_COMMANDS.contains(&c.name.as_str()))
        .map(|c| CommandRow {
            name: c.name.clone(),
            note: c.note.clone().unwrap_or_default(),
            hint: c.hint.clone().unwrap_or_default(),
            own: false,
            skill: c.kind == CommandKind::Skill,
        })
        .collect();
    let mut rows = Vec::new();
    for group in [own, theirs] {
        let lower = |r: &CommandRow| r.name.to_lowercase();
        rows.extend(group.iter().filter(|r| lower(r).starts_with(&query)).cloned());
        rows.extend(
            group.iter().filter(|r| !lower(r).starts_with(&query) && lower(r).contains(&query)).cloned(),
        );
    }
    rows.truncate(COMMAND_ROWS);
    rows
}

pub(crate) fn command_rows_json(rows: &[CommandRow]) -> Value {
    Value::Array(
        rows.iter()
            .map(
                |r| json!({ "name": r.name, "note": r.note, "hint": r.hint, "own": r.own, "skill": r.skill }),
            )
            .collect(),
    )
}

/// The argument hint shown after a command the composer holds alone
/// (`/name ` and nothing after it).
pub(crate) fn command_hint<'a>(text: &str, commands: &'a [Command]) -> Option<&'a str> {
    let name = text.strip_prefix('/')?.strip_suffix(' ')?;
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    commands.iter().find(|c| c.name == name)?.hint.as_deref().filter(|h| !h.is_empty())
}
