// SPDX-License-Identifier: GPL-3.0-or-later
//! Modes: an agent's own permission modes, in its words and order.

use g7_agents::api::{self, AgentId, AgentInfo, Mode};
use serde_json::{Value, json};

use super::{Setting, api_word, chosen};
use crate::i18n::tr;

// ---- Modes (plan modes-approvals-composer §4.2) ----

/// A mode's word (`ask`, `accept_edits`, `auto`, `plan`, `full`), as the
/// page and phones send it, or one of the words before 0.1.31
/// (`supervised`, `auto_edit`); `None` for any other.
pub(crate) fn parse_mode(word: &str) -> Option<Mode> {
    serde_json::from_value(Value::String(word.to_owned())).ok()
}

/// A mode as the page sends it back.
pub(crate) fn mode_word(mode: Mode) -> String {
    api_word(&mode)
}

/// A mode the page offers for `agent`: any word of the ones it lists.
pub(crate) fn mode_of(word: &str, agent: &AgentInfo) -> Option<Mode> {
    parse_mode(word).filter(|mode| agent.offers(*mode))
}

/// The mode a new thread of `agent` starts in (plan §2.2): the one `folder`
/// remembers for it while the agent still offers it, else `ask`; never
/// `plan`. Claude's Auto only while `model` (the CLI's default when `None`)
/// can run it.
pub(crate) fn remembered_mode(folder: Option<&api::Folder>, agent: &AgentInfo, model: Option<&str>) -> Mode {
    folder
        .and_then(|f| f.last_mode(agent.id))
        .filter(|mode| mode.remembered() && agent.offers(*mode) && auto_runs(agent, *mode, model))
        .unwrap_or(Mode::ask_first())
}

/// Claude's Auto runs with `model` unless the list says it can't; every
/// other mode does, and Codex's Approve for me with any model.
fn auto_runs(agent: &AgentInfo, mode: Mode, model: Option<&str>) -> bool {
    mode != Mode::Auto || agent.id != AgentId::Claude || chosen(agent, model).is_none_or(|m| m.auto)
}

/// A mode's name and its one line in the agent's own words (plan §4.2;
/// "Claude" and "Codex" stay names).
pub(crate) fn mode_text(agent: AgentId, mode: Mode) -> (String, String) {
    match (agent, mode) {
        (AgentId::Claude, Mode::Ask) => {
            (tr!("Agents", "Manual"), tr!("Agents", "Always ask before making changes"))
        }
        (AgentId::Claude, Mode::AcceptEdits) => {
            (tr!("Agents", "Accept edits"), tr!("Agents", "Automatically accept all file edits"))
        }
        (AgentId::Claude, Mode::Auto) => {
            (tr!("Agents", "Auto"), tr!("Agents", "Claude handles permission decisions"))
        }
        (AgentId::Claude, Mode::Plan) => {
            (tr!("Agents", "Plan"), tr!("Agents", "Create a plan before making changes"))
        }
        (AgentId::Claude, Mode::Full) => {
            (tr!("Agents", "Bypass permissions"), tr!("Agents", "Accepts all permissions"))
        }
        (AgentId::Codex, Mode::Ask) => (
            tr!("Agents", "Ask for approval"),
            tr!("Agents", "Asks before working outside the folder or using the internet"),
        ),
        // Codex has no such mode; a thread from elsewhere still says what it is.
        (AgentId::Codex, Mode::AcceptEdits) => {
            (tr!("Agents", "Accept edits"), tr!("Agents", "Automatically accept all file edits"))
        }
        (AgentId::Codex, Mode::Auto) => (
            tr!("Agents", "Approve for me"),
            tr!("Agents", "Only ask for actions detected as potentially unsafe"),
        ),
        (AgentId::Codex, Mode::Plan) => {
            (tr!("Agents", "Plan"), tr!("Agents", "Changes nothing until you say so"))
        }
        (AgentId::Codex, Mode::Full) => (
            tr!("Agents", "Full access"),
            tr!("Agents", "Unrestricted access to the internet and any file on your computer"),
        ),
    }
}

/// The modes the page offers for `agent` with `setting` (its model), in its
/// CLI's order, each with its name and line, and why one is off (Claude's
/// Auto with a model that can't run it; Plan with a Codex that can't);
/// `current` is checked, and listed last (off) when the agent no longer
/// offers it. Without `plan` for Implement.
pub(crate) fn modes_json(agent: &AgentInfo, setting: &Setting, current: Mode, plan: bool) -> Vec<Value> {
    // A mode the agent doesn't offer comes with why.
    let mut modes: Vec<(Mode, Option<String>)> =
        agent.modes.iter().filter(|m| plan || **m != Mode::Plan).map(|m| (*m, None)).collect();
    if plan && agent.id == AgentId::Codex && !agent.modes.is_empty() && !agent.offers(Mode::Plan) {
        modes.push((Mode::Plan, Some(tr!("Agents", "Plan isn't available with this version of Codex."))));
    }
    if !modes.iter().any(|(m, _)| *m == current) && (plan || current != Mode::Plan) {
        modes.push((current, Some(tr!("Agents", "Not available now"))));
    }
    modes
        .into_iter()
        .map(|(mode, not_offered)| {
            let (name, line) = mode_text(agent.id, mode);
            let runs = auto_runs(agent, mode, setting.model.as_deref());
            let on = not_offered.is_none() && runs;
            let why = match not_offered {
                Some(why) => why,
                None if !runs => tr!("Agents", "Not with this model"),
                None => String::new(),
            };
            json!({
                "id": mode_word(mode),
                "name": name,
                "line": line,
                "on": on,
                "why": why,
                "checked": mode == current,
                // Nothing is asked: shown in the warning tint.
                "warn": mode == Mode::Full,
            })
        })
        .collect()
}
