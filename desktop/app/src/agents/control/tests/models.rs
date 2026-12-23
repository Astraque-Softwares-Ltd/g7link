// SPDX-License-Identifier: GPL-3.0-or-later
//! The model control.

use g7_agents::api::{AgentId, AgentInfo, Mode, ModelInfo};
use serde_json::Value;

use super::*;

#[test]
fn the_picker_shows_the_clis_own_list_short_names_first() {
    let agent = claude();
    let setting = Setting { model: Some("opus".into()), effort: Some("high".into()), mode: Some(Mode::Plan) };
    let p = picker_json(&agent, &setting, None);
    let ids = |key: &str| -> Vec<String> {
        p[key].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(ids("short"), ["default", "opus", "sonnet"]);
    assert_eq!(ids("more"), ["claude-opus-4-7"]);
    assert_eq!(p["short"][1]["checked"], true);
    assert_eq!(p["short"][0]["checked"], false);
    let efforts: Vec<&str> =
        p["efforts"].as_array().unwrap().iter().map(|e| e["label"].as_str().unwrap()).collect();
    assert_eq!(efforts, ["Low", "Medium", "High", "Xhigh", "Max"], "named as the CLI does, capitalised");
    assert_eq!(p["label"]["model"], "Opus");
    assert_eq!(p["label"]["effort"], "High");
    assert_eq!((p["mode"].as_str(), p["plan"].as_bool()), (Some("plan"), Some(true)));

    // Nothing set: the CLI's default is the checked row, and the label says so.
    let p = picker_json(&agent, &Setting::default(), None);
    assert_eq!(p["short"][0]["checked"], true);
    assert_eq!(p["label"]["model"], "");
    assert_eq!(p["efforts"].as_array().unwrap().len(), 3, "the default model's efforts");
}

#[test]
fn codex_marks_its_default_and_has_no_plan_without_the_switch() {
    let agent = codex();
    let p = picker_json(&agent, &Setting::default(), None);
    assert_eq!(p["short"][0]["id"], "gpt-x", "the default model comes first");
    assert_eq!(p["short"][0]["isDefault"], true);
    assert_eq!(p["more"][0]["id"], "gpt-y");
    let medium = &p["efforts"][1];
    assert_eq!((medium["isDefault"].as_bool(), medium["checked"].as_bool()), (Some(true), Some(true)));
    assert_eq!(p["plan"], false);
    assert_eq!(mode_of("plan", &agent), None);
    assert_eq!(mode_of("auto_edit", &agent), None, "Codex has no Accept edits");
    assert_eq!(mode_of("supervised", &agent), Some(Mode::Ask));
    assert_eq!(mode_of("full", &agent), Some(Mode::Full));
    assert_eq!(mode_of("full_access", &agent), None, "no other mode exists");
}

#[test]
fn before_a_list_there_is_default_and_a_typed_name() {
    let mut agent = claude();
    agent.models.clear();
    let p = picker_json(&agent, &Setting::default(), None);
    assert_eq!(p["known"], false);
    assert_eq!(p["short"].as_array().unwrap().len(), 1);
    assert_eq!((p["short"][0]["id"].as_str(), p["short"][0]["checked"].as_bool()), (Some(""), Some(true)));
    let typed = type_model(&Setting::default(), " my-model ").unwrap();
    assert_eq!(typed.model.as_deref(), Some("my-model"));
    let p = picker_json(&agent, &typed, None);
    assert_eq!(p["custom"], "my-model");
    assert_eq!(p["label"]["model"], "my-model");
    for bad in ["", "-rf", "two words", "a\u{7}", &"x".repeat(65)] {
        assert!(type_model(&Setting::default(), bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_choice_sticks_per_agent_and_folder_and_a_new_model_drops_an_effort_it_lacks() {
    let agent = claude();
    let set = Setting { model: Some("opus".into()), effort: Some("max".into()), mode: None };
    let sonnet = pick_model(&agent, &set, "sonnet");
    assert_eq!(
        (sonnet.model.as_deref(), sonnet.effort.as_deref()),
        (Some("sonnet"), None),
        "Sonnet has no max"
    );
    let back = pick_model(&agent, &set, "default");
    assert_eq!(back.model, None, "the default row is no model set");
    assert!(pick_effort(&agent, &sonnet, "max").is_none());
    assert_eq!(pick_effort(&agent, &sonnet, "high").unwrap().effort.as_deref(), Some("high"));

    let mut prefs = Prefs::default();
    let choice = |folder: &str, model: &str| Choice {
        agent: AgentId::Claude,
        folder: folder.into(),
        model: Some(model.into()),
        effort: None,
        custom: false,
    };
    assert!(prefs.remember(choice("f1", "opus")));
    assert!(!prefs.remember(choice("f1", "opus")));
    assert!(prefs.remember(choice("f2", "sonnet")));
    assert!(prefs.remember(choice("f1", "haiku")));
    assert_eq!(prefs.choice(AgentId::Claude, "f1").unwrap().model.as_deref(), Some("haiku"));
    assert_eq!(prefs.choice(AgentId::Codex, "f1"), None, "per agent");
    assert_eq!(prefs.choices.len(), 2);
    for i in 0..100 {
        prefs.remember(choice(&format!("g{i}"), "opus"));
    }
    assert_eq!(prefs.choices.len(), MAX_CHOICES);
    assert_eq!(prefs.choices.last().unwrap().folder, "g99", "the oldest go first");
    let saved: Prefs = serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
    assert_eq!(saved, prefs);
    let old: Prefs = serde_json::from_str("{}").unwrap();
    assert_eq!(old.follow_up, FollowUp::Steer, "steering is the default");
}

fn exact(mut m: ModelInfo, name: &str) -> ModelInfo {
    m.exact = Some(name.into());
    m
}

/// Claude as a CLI that says which model each alias runs.
pub(super) fn claude_exact() -> AgentInfo {
    let mut a = claude();
    a.models = vec![
        exact(model("default", "Default (recommended)", &["low", "medium", "high"], true, true), "Opus 5"),
        exact(model("opus", "Opus", &["low", "medium", "high", "max"], false, true), "Opus 5"),
        exact(model("sonnet", "Sonnet", &["low", "high"], false, true), "Sonnet 4.6"),
        exact(model("haiku", "Haiku", &[], false, true), "Haiku 4.5"),
        exact(model("fable", "Fable", &[], false, true), "Fable 1"),
        exact(model("claude-opus-5", "Opus 5", &["low", "high"], false, false), "Opus 5"),
        exact(model("claude-opus-4-7", "Opus 4.7", &[], false, false), "Opus 4.7"),
    ];
    a
}

fn names(rows: &Value) -> Vec<String> {
    rows.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn models_show_their_exact_names_and_say_plainly_when_none_is_known() {
    let opus = model("opus", "Opus", &[], false, true);
    assert_eq!(shown_name(&opus), Some("Opus".into()), "no version reported: the listed name");
    assert_eq!(shown_name(&exact(opus, "Opus 5")), Some("Opus 5".into()));
    let default = model("default", "Default (recommended)", &[], true, true);
    assert_eq!(
        shown_name(&default),
        None,
        "never 'Default (recommended)': the page says '<Agent>'s default'"
    );
    assert_eq!(shown_name(&exact(default, "Opus 5")), Some("Opus 5".into()));

    let agent = claude_exact();
    assert_eq!(setting_name(&agent, None, None).as_deref(), Some("Opus 5"), "no model set: the default's");
    assert_eq!(
        setting_name(&agent, None, Some("claude-opus-4-7")).as_deref(),
        Some("Opus 4.7"),
        "what answered"
    );
    assert_eq!(setting_name(&agent, None, Some("gone")).as_deref(), Some("Opus 5"));
    assert_eq!(setting_name(&agent, Some("sonnet"), None).as_deref(), Some("Sonnet 4.6"));
    assert_eq!(setting_name(&agent, Some("my-model"), None).as_deref(), Some("my-model"), "typed: as typed");
    assert_eq!(setting_name(&claude(), None, None), None);
    let (label, _) = model_label(&agent, &Setting::default(), None);
    assert_eq!(label, "Opus 5", "the composer's chip names the version too");
}

#[test]
fn a_name_two_rows_share_shows_once_up_front_and_with_its_id_in_the_full_list() {
    let agent = claude_exact();
    let p = picker_json(&agent, &Setting::default(), None);
    assert_eq!(
        names(&p["short"]),
        ["Opus 5", "Sonnet 4.6", "Haiku 4.5", "Fable 1"],
        "the opus alias reads like the default"
    );
    assert_eq!(p["short"][0]["isDefault"], true);
    let more = p["more"].as_array().unwrap();
    let ids: Vec<&str> = more.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["opus", "claude-opus-5", "claude-opus-4-7"]);
    assert_eq!((more[0]["note"].as_str(), more[1]["note"].as_str()), (Some("opus"), Some("claude-opus-5")));
    assert_eq!(more[2]["note"], "", "a name of its own needs no id");
    // Picking the alias still sends the alias.
    assert_eq!(pick_model(&agent, &Setting::default(), "opus").model.as_deref(), Some("opus"));
}

#[test]
fn the_form_shows_four_chips_and_the_chosen_model_always_among_them() {
    let agent = claude_exact();
    let p = picker_json(&agent, &Setting::default(), None);
    assert_eq!(names(&p["chips"]), ["Opus 5", "Sonnet 4.6", "Haiku 4.5", "Fable 1"]);
    assert_eq!(p["menu"].as_array().unwrap().len(), 3);

    let set = Setting { model: Some("claude-opus-4-7".into()), ..Setting::default() };
    let p = picker_json(&agent, &set, None);
    assert_eq!(names(&p["chips"]), ["Opus 5", "Sonnet 4.6", "Haiku 4.5", "Opus 4.7"]);
    assert_eq!(p["chips"][3]["checked"], true);
    let menu: Vec<&str> = p["menu"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(menu, ["fable", "opus", "claude-opus-5"], "nothing lost, nothing twice");

    let typed = type_model(&Setting::default(), "my-model").unwrap();
    let p = picker_json(&agent, &typed, None);
    assert_eq!(names(&p["chips"]), ["Opus 5", "Sonnet 4.6", "Haiku 4.5", "my-model"]);
    assert_eq!(p["chips"][3]["custom"], true);
    assert_eq!(p["chips"][0]["checked"], false);

    let few = codex();
    let p = picker_json(&few, &Setting { model: Some("gpt-y".into()), ..Setting::default() }, None);
    let chips: Vec<&str> = p["chips"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(chips, ["gpt-x", "gpt-y"]);
    assert!(p["menu"].as_array().unwrap().is_empty());
}

#[test]
fn claude_thinks_with_auto_first_and_codex_reasons_from_its_default() {
    let agent = claude_exact();
    let p = picker_json(&agent, &Setting::default(), None);
    assert_eq!((p["effortWord"].as_str(), p["effortAuto"].as_bool()), (Some("thinking"), Some(true)));
    let p = picker_json(&codex(), &Setting::default(), None);
    assert_eq!((p["effortWord"].as_str(), p["effortAuto"].as_bool()), (Some("reasoning"), Some(false)));
    let haiku = Setting { model: Some("haiku".into()), ..Setting::default() };
    assert_eq!(picker_json(&agent, &haiku, None)["effortAuto"], false, "no efforts: no Auto either");

    let high = pick_effort(&agent, &Setting::default(), "high").unwrap();
    assert_eq!(high.effort.as_deref(), Some("high"));
    assert_eq!(pick_effort(&agent, &high, "").unwrap().effort, None, "Auto: the model's own");
}
