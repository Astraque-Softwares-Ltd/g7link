// SPDX-License-Identifier: GPL-3.0-or-later
//! The model control: the models an agent offers, the chosen one and how hard
//! it thinks.

use g7_agents::api::{AgentId, AgentInfo, Can, Mode, ModelInfo, ThreadInfo};
use serde::Serialize;
use serde_json::{Value, json};

use super::{capitalized, mode_text, modes_json, valid_model_id};

// ---- The model control ----

/// What a thread (or the new-thread form) is set to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Setting {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<Mode>,
}

impl Setting {
    pub(crate) fn of_thread(info: &ThreadInfo) -> Self {
        Self { model: info.model.clone(), effort: info.effort.clone(), mode: Some(info.mode) }
    }
}

/// The model the setting stands for: the one it names, or the list's default.
pub(super) fn chosen<'a>(agent: &'a AgentInfo, model: Option<&str>) -> Option<&'a ModelInfo> {
    match model {
        Some(id) => agent.model(id),
        None => agent.default_model(),
    }
}

/// The selected model reads images (true when the list doesn't say).
pub(crate) fn takes_images(agent: &AgentInfo, model: Option<&str>) -> bool {
    agent.can(Can::Images) && chosen(agent, model).is_none_or(|m| m.images)
}

/// A model's name as the page shows it: the exact model it stands for when
/// the CLI says ("Opus 5"), else its listed name ("Opus"). `None` for the
/// CLI's default when the CLI doesn't say which model that is: the page then
/// writes "<Agent>'s default" rather than guess a version.
pub(crate) fn shown_name(m: &ModelInfo) -> Option<String> {
    match &m.exact {
        Some(exact) => Some(exact.clone()),
        None if m.default => None,
        None => Some(m.name.clone()),
    }
}

/// The shown name of what a setting's `model` runs: the listed model's, the
/// id itself for one the list doesn't hold, and for no model set the model
/// that answered there (`answered`, when the list has it), else the
/// default's. `None`: "<Agent>'s default", version unknown.
pub(crate) fn setting_name(agent: &AgentInfo, model: Option<&str>, answered: Option<&str>) -> Option<String> {
    match model {
        Some(id) => agent.model(id).map_or_else(|| Some(id.to_owned()), shown_name),
        None => {
            answered.and_then(|id| agent.model(id)).or_else(|| agent.default_model()).and_then(shown_name)
        }
    }
}

/// The control's label: the model's shown name ("" when no version is
/// known for the CLI's default, which the page calls "Default") and an
/// effort set by hand ("" for none). `answered`: the model that answered
/// a thread with no model set.
pub(crate) fn model_label(agent: &AgentInfo, setting: &Setting, answered: Option<&str>) -> (String, String) {
    let model = setting_name(agent, setting.model.as_deref(), answered).unwrap_or_default();
    (model, setting.effort.as_deref().map(capitalized).unwrap_or_default())
}

fn model_row(m: &ModelInfo, setting: &Setting, note: Option<&str>) -> Value {
    let checked = match setting.model.as_deref() {
        Some(id) => id == m.id,
        None => m.default,
    };
    json!({
        "id": m.id,
        "name": shown_name(m).unwrap_or_default(),
        "note": note.map_or_else(|| m.note.clone().unwrap_or_default(), str::to_owned),
        "isDefault": m.default,
        "checked": checked,
    })
}

/// Model chips the new-thread form shows before "More…".
pub(crate) const MAX_CHIPS: usize = 4;

/// The agent's models as rows: the short ones (the default first, then the
/// CLI's short names, each shown name once) and the rest. A short name that
/// reads like one already listed ("Opus 5" for both `default` and `opus`)
/// moves to the rest; there, rows that share a name carry their id as the
/// note.
fn model_rows(agent: &AgentInfo, setting: &Setting) -> (Vec<Value>, Vec<Value>) {
    let name = |m: &ModelInfo| shown_name(m).unwrap_or_default();
    let mut short_models: Vec<&ModelInfo> = agent.models.iter().filter(|m| m.default).collect();
    short_models.extend(agent.models.iter().filter(|m| m.short && !m.default));
    let mut seen: Vec<String> = Vec::new();
    let mut short = Vec::new();
    let mut rest: Vec<&ModelInfo> = Vec::new();
    for m in short_models {
        let n = name(m);
        if seen.contains(&n) {
            rest.push(m);
        } else {
            seen.push(n);
            short.push(model_row(m, setting, None));
        }
    }
    rest.extend(agent.models.iter().filter(|m| !m.short && !m.default));
    let shared = |m: &ModelInfo| agent.models.iter().filter(|o| name(o) == name(m)).count() > 1;
    let more = rest.into_iter().map(|m| model_row(m, setting, shared(m).then_some(m.id.as_str()))).collect();
    (short, more)
}

/// The picker: the agent's models as its CLI listed them (short names
/// first, the rest under "More models"), the chosen model's efforts, and the
/// three modes with whether Plan is there. Before the CLI has listed any,
/// only "Default" and a typed name. The new-thread form also reads `chips`
/// (the first rows, and the chosen model when it isn't among them), `menu`
/// (the rows behind "More…"), `effortAuto` ("Auto" comes first: the model
/// says no default effort) and `effortWord` ("thinking" or "reasoning").
pub(crate) fn picker_json(agent: &AgentInfo, setting: &Setting, answered: Option<&str>) -> Value {
    let known = !agent.models.is_empty();
    let has_default = agent.models.iter().any(|m| m.default);
    // The CLI's default stands for "no model set"; one the list doesn't
    // flag gets a row of its own.
    let mut short: Vec<Value> = Vec::new();
    if !has_default {
        short.push(json!({
            "id": "",
            "name": "",
            "note": "",
            "isDefault": true,
            "checked": setting.model.is_none(),
        }));
    }
    let (listed_short, more) = model_rows(agent, setting);
    short.extend(listed_short);
    let custom = setting.model.as_deref().filter(|id| agent.model(id).is_none()).unwrap_or_default();
    // The new form's chips: the first short rows, and the chosen model in
    // the last place when it isn't among them; the rest go behind "More…".
    let rows: Vec<&Value> = short.iter().chain(&more).collect();
    let chosen_at = rows.iter().position(|r| r["checked"] == true && custom.is_empty());
    let mut shown = MAX_CHIPS.min(short.len());
    let hidden_choice = !custom.is_empty() || chosen_at.is_some_and(|i| i >= shown);
    if hidden_choice {
        shown = shown.min(MAX_CHIPS - 1);
    }
    let mut chips: Vec<Value> = rows[..shown].iter().map(|r| (*r).clone()).collect();
    let menu: Vec<Value> = rows
        .iter()
        .enumerate()
        .skip(shown)
        .filter(|(i, _)| Some(*i) != chosen_at)
        .map(|(_, r)| (*r).clone())
        .collect();
    match chosen_at.filter(|&i| i >= shown) {
        Some(i) => chips.push(rows[i].clone()),
        None if !custom.is_empty() => chips.push(json!({
            "id": custom, "name": custom, "note": "", "isDefault": false, "checked": true, "custom": true,
        })),
        None => {}
    }
    let model = chosen(agent, setting.model.as_deref());
    let efforts: Vec<Value> = model
        .map(|m| {
            m.efforts
                .iter()
                .map(|e| {
                    let is_default = m.default_effort.as_deref() == Some(e.as_str());
                    let checked = match setting.effort.as_deref() {
                        Some(set) => set == e,
                        None => is_default,
                    };
                    json!({ "value": e, "label": capitalized(e), "isDefault": is_default, "checked": checked })
                })
                .collect()
        })
        .unwrap_or_default();
    let effort_auto = model.is_some_and(|m| !m.efforts.is_empty() && m.default_effort.is_none());
    let mode = setting.mode.unwrap_or(Mode::Ask);
    let (mode_name, mode_line) = mode_text(agent.id, mode);
    let (label_model, label_effort) = model_label(agent, setting, answered);
    json!({
        "agent": agent.id.as_str(),
        "agentName": agent.name,
        "known": known,
        "short": short,
        "more": more,
        "chips": chips,
        "menu": menu,
        "custom": custom,
        "efforts": efforts,
        "effortAuto": effort_auto,
        "effortWord": effort_word(agent.id),
        "mode": api_word(&mode),
        "modeName": mode_name,
        "modeLine": mode_line,
        "modeWarn": mode == Mode::Full,
        "modes": modes_json(agent, setting, mode, true),
        "plan": agent.can(Can::Plan),
        "images": takes_images(agent, setting.model.as_deref()),
        "label": { "model": label_model, "effort": label_effort },
    })
}

/// What the agent calls its effort: Claude thinks, Codex reasons.
pub(crate) fn effort_word(agent: AgentId) -> &'static str {
    match agent {
        AgentId::Claude => "thinking",
        AgentId::Codex => "reasoning",
    }
}

pub(super) fn api_word<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The setting after picking model `id` from the list ("" or the default
/// model: the CLI's default). An effort the new model doesn't take is
/// dropped.
pub(crate) fn pick_model(agent: &AgentInfo, setting: &Setting, id: &str) -> Setting {
    let model = agent.model(id).filter(|m| !m.default).map(|m| m.id.clone());
    let effort = setting
        .effort
        .clone()
        .filter(|e| chosen(agent, model.as_deref()).is_some_and(|m| m.efforts.iter().any(|x| x == e)));
    Setting { model, effort, mode: setting.mode }
}

/// The setting after the user typed a model name; `None` when it can't be passed on.
pub(crate) fn type_model(setting: &Setting, id: &str) -> Option<Setting> {
    let id = id.trim();
    valid_model_id(id).then(|| Setting { model: Some(id.to_owned()), effort: None, mode: setting.mode })
}

/// The setting after picking an effort the chosen model lists, or "" (the
/// new-thread form's "Auto": the model's own).
pub(crate) fn pick_effort(agent: &AgentInfo, setting: &Setting, effort: &str) -> Option<Setting> {
    if effort.is_empty() {
        return Some(Setting { effort: None, ..setting.clone() });
    }
    let model = chosen(agent, setting.model.as_deref())?;
    model
        .efforts
        .iter()
        .any(|e| e == effort)
        .then(|| Setting { effort: Some(effort.to_owned()), ..setting.clone() })
}
