// SPDX-License-Identifier: GPL-3.0-or-later
//! What each folder last ran, and quick picks.

use g7_agents::api::{self, AgentId, AgentInfo, Mode, ThreadInfo};

use super::*;

fn at(
    folder: &str,
    updated_ms: u64,
    agent: AgentId,
    model: Option<&str>,
    effort: Option<&str>,
) -> ThreadInfo {
    let mut t = thread();
    t.id = format!("{folder}{updated_ms:024}");
    t.folder_id = folder.into();
    t.updated_ms = updated_ms;
    t.agent = agent;
    t.model = model.map(str::to_owned);
    t.effort = effort.map(str::to_owned);
    t.title = format!("Thread at {updated_ms}");
    t.branch = Some("main".into());
    t
}

#[test]
fn a_folders_last_is_its_newest_thread_and_a_worktree_gives_no_branch() {
    let mut worktree = at("f1", 30, AgentId::Claude, Some("sonnet"), Some("high"));
    worktree.worktree = Some(api::WorktreeTag {
        id: "0123456789ab".into(),
        branch: "g7/fix".into(),
        label: "fix".into(),
        missing: false,
    });
    worktree.branch = Some("g7/fix".into());
    worktree.answered_model = Some("claude-sonnet-4-6".into());
    let threads =
        [at("f1", 10, AgentId::Codex, None, None), worktree, at("f2", 50, AgentId::Codex, None, None)];
    let last = folder_last(&threads, "f1").unwrap();
    assert_eq!(
        (last.agent, last.model.as_deref(), last.effort.as_deref()),
        (AgentId::Claude, Some("sonnet"), Some("high"))
    );
    assert_eq!(last.title, "Thread at 30");
    assert_eq!(last.branch, None, "a worktree's branch isn't the folder's");
    assert_eq!((last.used_ms, last.answered.as_deref()), (30, Some("claude-sonnet-4-6")));
    assert_eq!(folder_last(&threads, "f2").unwrap().branch.as_deref(), Some("main"));
    assert_eq!(folder_last(&threads, "f3"), None);
    let all = lasts(&threads);
    assert_eq!(all.len(), 2);
    assert_eq!(all["f1"], last, "the same answer for every folder at once");
}

fn uses<'a>(folders: &'a [(&'a str, u64)], threads: &[ThreadInfo]) -> Vec<FolderUse<'a>> {
    let lasts = lasts(threads);
    folders
        .iter()
        .map(|(id, used)| FolderUse { id, label: id, used_ms: *used, last: lasts.get(*id).cloned() })
        .collect()
}

fn summary(picks: &[QuickPick]) -> Vec<(AgentId, Option<&str>, Option<&str>, PickFrom)> {
    picks.iter().map(|p| (p.agent, p.model.as_deref(), p.effort.as_deref(), p.from.clone())).collect()
}

fn ready_codex() -> AgentInfo {
    let mut a = codex();
    a.installed = true;
    a.signed_in = true;
    a
}

#[test]
fn quick_picks_are_this_folders_last_then_other_folders_then_defaults() {
    let agents = [claude_exact(), ready_codex()];
    let threads = [
        at("here", 10, AgentId::Claude, Some("sonnet"), Some("high")),
        at("b", 40, AgentId::Codex, Some("gpt-y"), Some("low")),
        at("c", 30, AgentId::Claude, Some("sonnet"), Some("high")),
        at("d", 20, AgentId::Claude, Some("opus"), Some("max")),
    ];
    let folders = [("here", 10), ("c", 90), ("b", 80), ("d", 70), ("never", 100)];
    let f = uses(&folders, &threads);
    let picks = quick_picks(&f, &agents, "here");
    assert_eq!(
        summary(&picks),
        [
            (AgentId::Claude, Some("sonnet"), Some("high"), PickFrom::Here),
            (AgentId::Codex, Some("gpt-y"), Some("low"), PickFrom::Folder("b".into())),
            (AgentId::Claude, Some("opus"), Some("max"), PickFrom::Folder("d".into())),
        ],
        "c ran the same as here: it's shown once; at most three"
    );

    // No history at all: each ready agent's default, in the agents' order.
    let picks = quick_picks(&uses(&[("here", 1)], &[]), &agents, "here");
    assert_eq!(
        summary(&picks),
        [(AgentId::Claude, None, None, PickFrom::Default), (AgentId::Codex, None, None, PickFrom::Default)]
    );
    // A folder never used: what others ran, then the defaults of agents not among them.
    let threads = [at("b", 40, AgentId::Codex, Some("gpt-y"), None)];
    let picks = quick_picks(&uses(&[("new", 1), ("b", 40)], &threads), &agents, "new");
    assert_eq!(
        summary(&picks),
        [
            (AgentId::Codex, Some("gpt-y"), None, PickFrom::Folder("b".into())),
            (AgentId::Claude, None, None, PickFrom::Default)
        ]
    );
}

#[test]
fn an_agent_that_cant_start_is_left_out_and_said_so() {
    let mut signed_out = claude_exact();
    signed_out.signed_in = false;
    let agents = [signed_out, ready_codex()];
    let threads = [at("here", 10, AgentId::Claude, Some("sonnet"), None)];
    let f = uses(&[("here", 10)], &threads);
    let picks = quick_picks(&f, &agents, "here");
    assert_eq!(summary(&picks), [(AgentId::Codex, None, None, PickFrom::Default)]);
    assert_eq!(left_out(&f, &agents), [AgentId::Claude]);
    let mut troubled = ready_codex();
    troubled.problem = Some("It crashed".into());
    assert!(!usable(&troubled));
    assert_eq!(
        left_out(&uses(&[("here", 10)], &[]), &agents),
        Vec::<AgentId>::new(),
        "no history, nothing to say"
    );
    assert_eq!(agents_json(&agents)[0]["state"], "signed_out");
    assert_eq!(agents_json(&[troubled, AgentInfo::missing(AgentId::Claude)])[0]["state"], "problem");
    assert_eq!(agents_json(&[AgentInfo::missing(AgentId::Claude)])[0]["state"], "missing");
}

#[test]
fn a_pick_drops_an_effort_its_model_lost_and_keeps_a_model_the_list_lost() {
    let agents = [claude_exact()];
    let threads = [
        at("here", 30, AgentId::Claude, Some("sonnet"), Some("max")),
        at("b", 20, AgentId::Claude, Some("claude-opus-4-1"), Some("high")),
        at("c", 10, AgentId::Claude, Some("default"), Some("medium")),
    ];
    let f = uses(&[("here", 30), ("b", 20), ("c", 10)], &threads);
    let picks = quick_picks(&f, &agents, "here");
    assert_eq!(
        summary(&picks),
        [
            (AgentId::Claude, Some("sonnet"), None, PickFrom::Here),
            (AgentId::Claude, Some("claude-opus-4-1"), Some("high"), PickFrom::Folder("b".into())),
            (AgentId::Claude, None, Some("medium"), PickFrom::Folder("c".into())),
        ],
        "Sonnet takes no max now; the default row is no model set"
    );
    let json = picks_json(&picks, &agents, Some((AgentId::Claude, &Setting::default())));
    assert_eq!(
        (json[1]["name"].as_str(), json[1]["delisted"].as_bool()),
        (Some("claude-opus-4-1"), Some(true))
    );
    assert_eq!((json[2]["name"].as_str(), json[2]["effort"].as_str()), (Some("Opus 5"), Some("Medium")));
    assert_eq!(json[0]["from"], "here");
    assert_eq!(json[1]["folder"], "b");
    assert_eq!(json.as_array().unwrap().len(), 4, "the form's own setting is none of them: 'Your choice'");
    assert_eq!((json[3]["from"].as_str(), json[3]["checked"].as_bool()), (Some("yours"), Some(true)));

    let set = Setting { model: Some("sonnet".into()), effort: None, mode: Some(Mode::Plan) };
    let json = picks_json(&picks, &agents, Some((AgentId::Claude, &set)));
    assert_eq!(json.as_array().unwrap().len(), 3);
    assert_eq!((json[0]["checked"].as_bool(), json[1]["checked"].as_bool()), (Some(true), Some(false)));
}

#[test]
fn a_pick_names_what_answered_and_its_models_default_effort() {
    let mut codex = ready_codex();
    codex.models[0].exact = Some("GPT-X 5".into());
    let agents = [codex];
    let mut t = at("here", 10, AgentId::Codex, None, None);
    t.answered_model = Some("gpt-y".into());
    let f = uses(&[("here", 10)], &[t]);
    let picks = quick_picks(&f, &agents, "here");
    let json = picks_json(&picks, &agents, None);
    assert_eq!((json[0]["name"].as_str(), json[0]["effort"].as_str()), (Some("GPT Y"), Some("Medium")));
    let json = picks_json(&quick_picks(&uses(&[("here", 1)], &[]), &agents, "here"), &agents, None);
    assert_eq!((json[0]["name"].as_str(), json[0]["from"].as_str()), (Some("GPT-X 5"), Some("default")));
}
