// SPDX-License-Identifier: GPL-3.0-or-later
//! The new thread: what each folder last ran, and quick picks from it.

use std::collections::HashMap;

use g7_agents::api::{AgentId, AgentInfo, ThreadInfo};
use serde_json::{Value, json};

use super::{Setting, capitalized, chosen, setting_name};

// ---- The new thread: what each folder last ran, and quick picks ----

/// What a folder's newest thread ran with, and what it was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderLast {
    pub agent: AgentId,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The model that answered, for a thread with no model set.
    pub answered: Option<String>,
    pub title: String,
    /// The folder's branch as the thread last read it; never a worktree's.
    pub branch: Option<String>,
    pub used_ms: u64,
}

impl FolderLast {
    fn of(t: &ThreadInfo) -> Self {
        Self {
            agent: t.agent,
            model: t.model.clone(),
            effort: t.effort.clone(),
            answered: t.answered_model.clone(),
            title: t.title.clone(),
            branch: t.branch.clone().filter(|_| t.worktree.is_none()),
            used_ms: t.updated_ms,
        }
    }
}

/// Which of two threads is the newer (ties settled by start, then id).
fn newer(t: &ThreadInfo) -> (u64, u64, &str) {
    (t.updated_ms, t.created_ms, t.id.as_str())
}

/// The newest thread in `folder_id`, as [`FolderLast`].
pub(crate) fn folder_last<'a>(
    threads: impl IntoIterator<Item = &'a ThreadInfo>,
    folder_id: &str,
) -> Option<FolderLast> {
    threads
        .into_iter()
        .filter(|t| t.folder_id == folder_id)
        .max_by(|a, b| newer(a).cmp(&newer(b)))
        .map(FolderLast::of)
}

/// [`folder_last`] for every folder at once, by folder id.
pub(crate) fn lasts<'a>(threads: impl IntoIterator<Item = &'a ThreadInfo>) -> HashMap<String, FolderLast> {
    let mut newest: HashMap<&str, &ThreadInfo> = HashMap::new();
    for t in threads {
        let slot = newest.entry(t.folder_id.as_str()).or_insert(t);
        if newer(t) > newer(slot) {
            *slot = t;
        }
    }
    newest.into_iter().map(|(id, t)| (id.to_owned(), FolderLast::of(t))).collect()
}

/// A folder as quick picks read it.
#[derive(Debug, Clone)]
pub(crate) struct FolderUse<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub used_ms: u64,
    pub last: Option<FolderLast>,
}

/// Where a quick pick comes from: its sub-label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickFrom {
    /// "Last used here".
    Here,
    /// "Used in <folder>".
    Folder(String),
    /// "<Agent>'s default".
    Default,
    /// "Your choice": picked under "Other…".
    Yours,
}

/// What a new thread runs with: exactly what `thread.start` takes, without
/// the mode (that's chosen per task).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickPick {
    pub agent: AgentId,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// For no model set: the model that answered there, to name it.
    pub answered: Option<String>,
    pub from: PickFrom,
}

/// Quick picks shown at most.
pub(crate) const MAX_PICKS: usize = 3;

/// The agent can start a thread: installed, signed in, nothing wrong.
pub(crate) fn usable(agent: &AgentInfo) -> bool {
    agent.ready() && agent.problem.as_deref().is_none_or(str::is_empty)
}

/// A model and effort as a start sends them: the list's default model is no
/// model set, and an effort the (listed) model doesn't take now is dropped.
/// A model the list doesn't hold keeps its effort: nothing says it can't.
pub(crate) fn normalized(
    agent: &AgentInfo,
    model: Option<&str>,
    effort: Option<&str>,
) -> (Option<String>, Option<String>) {
    let model = model.filter(|id| !agent.model(id).is_some_and(|m| m.default)).map(str::to_owned);
    let listed = match model.as_deref() {
        Some(id) => agent.model(id),
        None => agent.default_model(),
    };
    let effort =
        effort.filter(|e| listed.is_none_or(|m| m.efforts.iter().any(|x| x == e))).map(str::to_owned);
    (model, effort)
}

/// The quick picks for folder `folder_id`, distinct by agent, model and
/// effort, at most [`MAX_PICKS`]: what its newest thread ran, then what
/// other folders' newest threads ran (the most recently used folder first),
/// then each ready agent's default not yet among them. Agents that can't
/// start a thread are left out.
pub(crate) fn quick_picks(
    folders: &[FolderUse<'_>],
    agents: &[AgentInfo],
    folder_id: &str,
) -> Vec<QuickPick> {
    let mut others: Vec<&FolderUse<'_>> = folders.iter().filter(|f| f.id != folder_id).collect();
    others.sort_by(|a, b| b.used_ms.cmp(&a.used_ms).then_with(|| a.id.cmp(b.id)));
    let here = folders.iter().filter(|f| f.id == folder_id).map(|f| (f, PickFrom::Here));
    let elsewhere = others.into_iter().map(|f| (f, PickFrom::Folder(f.label.to_owned())));
    let history = here.chain(elsewhere).filter_map(|(f, from)| {
        let last = f.last.as_ref()?;
        let agent = agents.iter().find(|a| a.id == last.agent).filter(|a| usable(a))?;
        let (model, effort) = normalized(agent, last.model.as_deref(), last.effort.as_deref());
        let answered = model.is_none().then(|| last.answered.clone()).flatten();
        Some(QuickPick { agent: agent.id, model, effort, answered, from })
    });
    let mut picks: Vec<QuickPick> = Vec::with_capacity(MAX_PICKS);
    let same =
        |a: &QuickPick, b: &QuickPick| a.agent == b.agent && a.model == b.model && a.effort == b.effort;
    for pick in history {
        if picks.len() == MAX_PICKS {
            return picks;
        }
        if !picks.iter().any(|p| same(p, &pick)) {
            picks.push(pick);
        }
    }
    for agent in agents.iter().filter(|a| usable(a)) {
        if picks.len() == MAX_PICKS {
            break;
        }
        if !picks.iter().any(|p| p.agent == agent.id) {
            let pick = QuickPick {
                agent: agent.id,
                model: None,
                effort: None,
                answered: None,
                from: PickFrom::Default,
            };
            picks.push(pick);
        }
    }
    picks
}

/// Agents whose pick would be among the folder's history but can't start a
/// thread now: a line under Run with says why.
pub(crate) fn left_out(folders: &[FolderUse<'_>], agents: &[AgentInfo]) -> Vec<AgentId> {
    AgentId::ALL
        .into_iter()
        .filter(|id| folders.iter().any(|f| f.last.as_ref().is_some_and(|l| l.agent == *id)))
        .filter(|id| agents.iter().find(|a| a.id == *id).is_none_or(|a| !usable(a)))
        .collect()
}

/// The effort a pick shows: its own, else its model's default.
pub(crate) fn shown_effort(agent: &AgentInfo, model: Option<&str>, effort: Option<&str>) -> String {
    let default = || chosen(agent, model).and_then(|m| m.default_effort.clone());
    effort.map(str::to_owned).or_else(default).as_deref().map(capitalized).unwrap_or_default()
}

/// A pick as Run with shows it: `name` is the model's shown name ("" when
/// no version is known for the CLI's default), `delisted` a model the list
/// doesn't hold now, `checked` the one the form is set to.
fn pick_json(agent: &AgentInfo, pick: &QuickPick, index: usize, checked: bool) -> Value {
    let (from, folder) = match &pick.from {
        PickFrom::Here => ("here", ""),
        PickFrom::Folder(label) => ("folder", label.as_str()),
        PickFrom::Default => ("default", ""),
        PickFrom::Yours => ("yours", ""),
    };
    let model = pick.model.as_deref();
    json!({
        "index": index,
        "agent": agent.id.as_str(),
        "agentName": agent.name,
        "model": model.unwrap_or_default(),
        "name": setting_name(agent, model, pick.answered.as_deref()).unwrap_or_default(),
        "effort": shown_effort(agent, model, pick.effort.as_deref()),
        "from": from,
        "folder": folder,
        "delisted": !agent.models.is_empty() && model.is_some_and(|id| agent.model(id).is_none()),
        "checked": checked,
    })
}

/// Run with's pills: the quick picks, and the form's own setting as "Your
/// choice" when it is none of them (`current`: its agent and setting).
pub(crate) fn picks_json(
    picks: &[QuickPick],
    agents: &[AgentInfo],
    current: Option<(AgentId, &Setting)>,
) -> Value {
    let wanted = current.and_then(|(id, setting)| {
        let agent = agents.iter().find(|a| a.id == id)?;
        let (model, effort) = normalized(agent, setting.model.as_deref(), setting.effort.as_deref());
        Some((id, model, effort))
    });
    let is_wanted = |p: &QuickPick| {
        wanted.as_ref().is_some_and(|(id, m, e)| p.agent == *id && p.model == *m && p.effort == *e)
    };
    let mut out: Vec<Value> = picks
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            agents.iter().find(|a| a.id == p.agent).map(|a| pick_json(a, p, i, is_wanted(p)))
        })
        .collect();
    if let Some((id, model, effort)) = wanted.as_ref().filter(|_| !picks.iter().any(is_wanted))
        && let Some(agent) = agents.iter().find(|a| a.id == *id)
    {
        let yours = QuickPick {
            agent: *id,
            model: model.clone(),
            effort: effort.clone(),
            answered: None,
            from: PickFrom::Yours,
        };
        out.push(pick_json(agent, &yours, picks.len(), true));
    }
    Value::Array(out)
}

/// Every agent and whether it can start a thread, for "Other…": "ready",
/// "signed_out", "missing" or "problem".
pub(crate) fn agents_json(agents: &[AgentInfo]) -> Value {
    Value::Array(
        agents
            .iter()
            .map(|a| {
                let state = if !a.installed {
                    "missing"
                } else if !a.signed_in {
                    "signed_out"
                } else if !usable(a) {
                    "problem"
                } else {
                    "ready"
                };
                json!({ "id": a.id.as_str(), "name": a.name, "state": state, "loginHint": a.login_hint })
            })
            .collect(),
    )
}
