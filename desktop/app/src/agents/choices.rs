// SPDX-License-Identifier: GPL-3.0-or-later
//! Model, effort and mode, for a thread and for the new-thread form.

use std::sync::Mutex;

use g7_agents::api::{AgentId, Mode, ThreadConfigureParams, ThreadInfo};

use super::{
    BridgeState, NewForm, OpenKind, Request, bridge, changed, control, lists_changed, lock, new_thread,
    page_request,
};
use crate::core_host;

// ---- Model, effort, mode ----

/// The mode a new thread of `agent` in `folder_id` starts in (plan §2.2):
/// the one the folder remembers for that agent while it still offers it
/// (and, for Claude's Auto, while `model` can run it), else `ask`.
pub(super) fn folder_mode(
    s: &BridgeState,
    folder_id: Option<&str>,
    agent: AgentId,
    model: Option<&str>,
) -> Mode {
    let folder = folder_id.and_then(|id| s.folders.iter().find(|f| f.id == id));
    s.agents
        .iter()
        .find(|a| a.id == agent)
        .map_or(Mode::ask_first(), |a| control::remembered_mode(folder, a, model))
}

/// What a thread's plan is implemented in when no mode is named: the mode
/// its folder remembers for its agent, else `ask`.
pub(super) fn implement_mode(s: &BridgeState, thread_id: &str) -> Mode {
    s.threads
        .get(thread_id)
        .map_or(Mode::ask_first(), |t| folder_mode(s, Some(&t.folder_id), t.agent, t.model.as_deref()))
}

/// What "Continue here" starts a session's thread in: the mode its folder
/// remembers for the session's agent, else `ask` (a session outside every
/// folder, or one not listed).
pub(super) fn continue_mode(s: &BridgeState, session_id: &str) -> Mode {
    s.sessions
        .iter()
        .find(|x| x.id == session_id)
        .map_or(Mode::ask_first(), |x| folder_mode(s, x.folder_id.as_deref(), x.agent, None))
}

/// The new-thread form's setting for `agent` in `folder`: what the user
/// picked there, else what they last chose for them.
pub(super) fn new_form_setting(s: &BridgeState, agent: AgentId, folder: &str) -> control::Setting {
    if s.new_form.agent == Some(agent) && s.new_form.folder == folder {
        return s.new_form.setting.clone();
    }
    s.prefs
        .choice(agent, folder)
        .map(|c| control::Setting { model: c.model.clone(), effort: c.effort.clone(), mode: None })
        .unwrap_or_default()
}

/// The new-thread form shows `folder`, with `agent` the user chose under
/// "Other…" ("": the agent and setting the folder opens on, its newest
/// thread's; kept while the folder stays and its agent can start).
pub fn new_form(agent: String, folder: String) {
    let agent = match agent.as_str() {
        "" => None,
        word => match AgentId::parse(word) {
            Some(id) => Some(id),
            None => return,
        },
    };
    {
        let mut s = lock();
        let same_folder = s.new_form.folder == folder;
        let usable =
            s.new_form.agent.is_some_and(|id| s.agents.iter().any(|a| a.id == id && control::usable(a)));
        let next = match agent {
            Some(id) if same_folder && s.new_form.agent == Some(id) => return,
            Some(id) => Some((id, new_thread::agent_setting(&s, id, &folder))),
            None if same_folder && usable => return,
            None => new_thread::preselect(&s, &folder),
        };
        let added = s.new_form.added.clone().filter(|id| *id == folder);
        let (agent, setting) = next.map_or((None, control::Setting::default()), |(a, set)| (Some(a), set));
        let form = NewForm { agent, folder, setting, added };
        if s.new_form.agent == form.agent
            && s.new_form.folder == form.folder
            && s.new_form.setting == form.setting
        {
            return;
        }
        s.new_form = form;
    }
    changed();
}

/// "Run with": the form takes quick pick `index` (its agent, model and effort).
fn pick_quick(index: &str) {
    let Ok(index) = index.parse::<usize>() else { return };
    {
        let mut s = lock();
        let folder = s.new_form.folder.clone();
        let Some(pick) = new_thread::picks(&s, &folder).into_iter().nth(index) else { return };
        // The mode is read again for another agent (the folder's for it).
        let mode = s.new_form.setting.mode.filter(|_| s.new_form.agent == Some(pick.agent));
        let setting = control::Setting { model: pick.model.clone(), effort: pick.effort.clone(), mode };
        if s.new_form.agent == Some(pick.agent) && s.new_form.setting == setting {
            return;
        }
        let custom = pick.model.as_deref().is_some_and(|m| {
            s.agents.iter().find(|a| a.id == pick.agent).is_none_or(|a| a.model(m).is_none())
        });
        let choice =
            control::Choice { agent: pick.agent, folder, model: pick.model, effort: pick.effort, custom };
        if s.prefs.remember(choice) {
            s.prefs_set = true;
            core_host::spawn(save_prefs());
        }
        s.new_form.agent = Some(pick.agent);
        s.new_form.setting = setting;
    }
    changed();
}

/// The user picked in the model control: `what` is "model" (an id from the
/// list; "" for the CLI's default), "custom" (a typed name), "effort" ("" in
/// the new-thread form: the model's own) or "mode", for the open thread or
/// the new-thread form (`new`), which also takes "pick" (a quick pick's
/// index). A thread's takes effect at its next turn; a running thread's
/// can't change.
pub fn pick(new: bool, what: &str, value: String) {
    if new && what == "pick" {
        pick_quick(&value);
        return;
    }
    if !new && what == "effort" && value.is_empty() {
        return;
    }
    let mut s = lock();
    let (agent_id, folder, current) = if new {
        let Some(agent) = s.new_form.agent else { return };
        (agent, s.new_form.folder.clone(), s.new_form.setting.clone())
    } else {
        let Some(info) =
            s.open.as_ref().filter(|o| o.kind == OpenKind::Thread).and_then(|o| s.threads.get(&o.id))
        else {
            return;
        };
        if info.state.is_running() || !s.control {
            return;
        }
        (info.agent, info.folder_id.clone(), control::Setting::of_thread(info))
    };
    let Some(agent) = s.agents.iter().find(|a| a.id == agent_id) else { return };
    let next = match what {
        "model" => Some(control::pick_model(agent, &current, &value)),
        "custom" => control::type_model(&current, &value),
        "effort" => control::pick_effort(agent, &current, &value),
        "mode" => control::mode_of(&value, agent)
            .map(|mode| control::Setting { mode: Some(mode), ..current.clone() }),
        _ => None,
    };
    let Some(next) = next.filter(|n| *n != current) else { return };
    let custom = next.model.as_deref().is_some_and(|m| agent.model(m).is_none());
    if next.model != current.model || next.effort != current.effort {
        let choice = control::Choice {
            agent: agent_id,
            folder,
            model: next.model.clone(),
            effort: next.effort.clone(),
            custom,
        };
        if s.prefs.remember(choice) {
            s.prefs_set = true;
            core_host::spawn(save_prefs());
        }
    }
    if new {
        s.new_form.setting = next;
        drop(s);
        changed();
        return;
    }
    let Some(thread_id) = s.open.as_ref().map(|o| o.id.clone()) else { return };
    drop(s);
    // An empty model or effort goes back to the CLI's default.
    let params = ThreadConfigureParams {
        thread_id,
        model: (next.model != current.model).then(|| next.model.clone().unwrap_or_default()),
        effort: (next.effort != current.effort).then(|| next.effort.clone().unwrap_or_default()),
        mode: (next.mode != current.mode).then_some(next.mode).flatten(),
        custom_model: custom,
        by: None,
    };
    page_request(
        Request::Configure,
        move |client| async move { client.thread_configure(params).await },
        |info: ThreadInfo| {
            bridge().remember(&info);
            changed();
            lists_changed();
        },
    );
}

/// What Enter does while the agent works: "steer" or "queue" (Alt+Enter the other).
pub fn set_follow_up(word: &str) {
    let follow_up = if word == "queue" { control::FollowUp::Queue } else { control::FollowUp::Steer };
    {
        let mut s = lock();
        if s.prefs.follow_up == follow_up {
            return;
        }
        s.prefs.follow_up = follow_up;
        s.prefs_set = true;
    }
    changed();
    core_host::spawn(save_prefs());
}

pub(super) const PREFS_FILE: &str = "agents-prefs.json";

/// Saves the page's settings, whole or not at all; one save at a time,
/// each of the newest state.
pub(super) async fn save_prefs() {
    let Some(dir) = core_host::try_data_dir() else { return };
    static SAVING: Mutex<()> = Mutex::new(());
    let written = tokio::task::spawn_blocking(move || {
        let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let prefs = lock().prefs.clone();
        crate::atomic_file::write_json(&dir.join(PREFS_FILE), &prefs)
    })
    .await;
    if let Ok(Err(error)) = written {
        tracing::warn!(%error, "the Agents page's settings weren't saved");
    }
}
