// SPDX-License-Identifier: GPL-3.0-or-later
//! Modes.

use g7_agents::api::{AgentId, Mode};
use serde_json::Value;

use super::*;

#[test]
fn modes_are_read_in_the_new_words_and_the_old_ones() {
    assert_eq!(parse_mode("ask"), Some(Mode::Ask));
    assert_eq!(parse_mode("supervised"), Some(Mode::Ask), "a stored word from before 0.1.31");
    assert_eq!(parse_mode("auto_edit"), Some(Mode::AcceptEdits));
    assert_eq!(parse_mode("accept_edits"), Some(Mode::AcceptEdits));
    assert_eq!(
        (parse_mode("auto"), parse_mode("plan"), parse_mode("full")),
        (Some(Mode::Auto), Some(Mode::Plan), Some(Mode::Full))
    );
    assert_eq!(parse_mode("bypass"), None);
    assert_eq!(parse_mode(""), None);
    for mode in Mode::ALL {
        assert_eq!(parse_mode(&mode_word(mode)), Some(mode), "{mode:?} goes there and back");
    }
}

#[test]
fn the_mode_menu_lists_the_agents_own_modes_in_its_words_and_order() {
    let agent = claude_auto();
    let p = picker_json(&agent, &Setting { mode: Some(Mode::Full), ..Setting::default() }, None);
    let rows = p["modes"].as_array().unwrap();
    let shown: Vec<(&str, &str)> =
        rows.iter().map(|m| (m["id"].as_str().unwrap(), m["name"].as_str().unwrap())).collect();
    assert_eq!(
        shown,
        [
            ("auto", "Auto"),
            ("ask", "Manual"),
            ("accept_edits", "Accept edits"),
            ("plan", "Plan"),
            ("full", "Bypass permissions")
        ]
    );
    assert_eq!(rows[0]["line"], "Claude handles permission decisions");
    assert!(rows.iter().all(|m| m["on"] == true && m["why"] == ""));
    let checked: Vec<&str> =
        rows.iter().filter(|m| m["checked"] == true).map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(checked, ["full"]);
    let warned: Vec<&str> =
        rows.iter().filter(|m| m["warn"] == true).map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(warned, ["full"], "only nothing-asked is in the warning tint");
    assert_eq!((p["modeName"].as_str(), p["modeWarn"].as_bool()), (Some("Bypass permissions"), Some(true)));
    assert_eq!(p["modeLine"], "Accepts all permissions");

    // Claude's Auto is per model: off, saying why, with one that can't.
    let p = picker_json(&agent, &Setting { model: Some("sonnet".into()), ..Setting::default() }, None);
    let auto = &p["modes"][0];
    assert_eq!((auto["id"].as_str(), auto["on"].as_bool()), (Some("auto"), Some(false)));
    assert_eq!(auto["why"], "Not with this model");
    assert_eq!((p["mode"].as_str(), p["modeName"].as_str()), (Some("ask"), Some("Manual")));

    let codex = codex();
    let p = picker_json(&codex, &Setting { mode: Some(Mode::Auto), ..Setting::default() }, None);
    let shown: Vec<(&str, &str)> = p["modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["name"].as_str().unwrap()))
        .collect();
    assert_eq!(
        shown,
        [("ask", "Ask for approval"), ("auto", "Approve for me"), ("full", "Full access"), ("plan", "Plan")]
    );
    let plan = &p["modes"][3];
    assert_eq!(plan["on"], false, "this Codex can't plan, and says so");
    assert_eq!(plan["why"], "Plan isn't available with this version of Codex.");
    assert_eq!(p["modes"][0]["line"], "Asks before working outside the folder or using the internet");
    assert_eq!(p["modeName"], "Approve for me");
}

#[test]
fn a_mode_the_agent_no_longer_offers_still_shows_checked_but_off() {
    // Claude in Accept edits, then the host stopped offering it.
    let mut no_edits = claude();
    no_edits.modes.retain(|m| *m != Mode::AcceptEdits);
    let p = picker_json(&no_edits, &Setting { mode: Some(Mode::AcceptEdits), ..Setting::default() }, None);
    let last = p["modes"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (last["id"].as_str(), last["on"].as_bool(), last["checked"].as_bool()),
        (Some("accept_edits"), Some(false), Some(true))
    );
    assert_eq!(last["why"], "Not available now");
    // A Codex thread planned, then Codex lost its experimental switch: one row.
    let p = picker_json(&codex(), &Setting { mode: Some(Mode::Plan), ..Setting::default() }, None);
    let plans: Vec<&Value> = p["modes"].as_array().unwrap().iter().filter(|m| m["id"] == "plan").collect();
    assert_eq!(plans.len(), 1);
    assert_eq!((plans[0]["checked"].as_bool(), plans[0]["on"].as_bool()), (Some(true), Some(false)));
    // Implement never offers Plan.
    let implement = modes_json(&claude(), &Setting::default(), Mode::Ask, false);
    let ids: Vec<&str> = implement.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["ask", "accept_edits", "full"]);
}

#[test]
fn a_new_thread_starts_in_the_mode_its_folder_remembers_for_that_agent() {
    let claude = claude_auto();
    let codex = codex();
    let folder = folder_with(&[(AgentId::Claude, Mode::Full), (AgentId::Codex, Mode::Auto)]);
    assert_eq!(remembered_mode(Some(&folder), &claude, None), Mode::Full);
    assert_eq!(remembered_mode(Some(&folder), &codex, None), Mode::Auto, "per agent");
    assert_eq!(remembered_mode(None, &claude, None), Mode::Ask, "a new folder starts ask-first");
    let only_claude = folder_with(&[(AgentId::Claude, Mode::Auto)]);
    assert_eq!(remembered_mode(Some(&only_claude), &codex, None), Mode::Ask, "Claude's mode isn't Codex's");
    assert_eq!(remembered_mode(Some(&only_claude), &claude, None), Mode::Auto);
    assert_eq!(
        remembered_mode(Some(&only_claude), &claude, Some("sonnet")),
        Mode::Ask,
        "not with this model"
    );
    let planned = folder_with(&[(AgentId::Claude, Mode::Plan)]);
    assert_eq!(remembered_mode(Some(&planned), &claude, None), Mode::Ask, "never Plan");
    let edits = folder_with(&[(AgentId::Codex, Mode::AcceptEdits)]);
    assert_eq!(remembered_mode(Some(&edits), &codex, None), Mode::Ask, "only while the agent offers it");
}
