// SPDX-License-Identifier: MPL-2.0
//! Models, effort, limits and modes.

use super::*;

#[test]
fn a_model_is_one_argument_and_never_a_flag() {
    for good in ["opus", "claude-opus-4-5", "gpt-5.1-codex", "default", "o3[1m]"] {
        assert!(crate::messages::is_model_id(good), "{good}");
    }
    for bad in ["", "-p", "--dangerously-skip-permissions", "opus 4", "a\tb", "a\nb", "x\u{202E}"] {
        assert!(!crate::messages::is_model_id(bad), "{bad:?}");
    }
    assert!(!crate::messages::is_model_id(&"m".repeat(agent::MAX_MODEL_ID_BYTES + 1)));
    for bad in ["High", "x-high", ""] {
        assert!(!crate::messages::is_effort(bad), "{bad}");
    }
    assert!(crate::messages::is_effort("sixteen_letters_"));
    assert!(!crate::messages::is_effort("seventeen_letters"));

    let start = |model: &str| AgentStart {
        agent: "claude".into(),
        folder: "f1".into(),
        prompt: "hi".into(),
        mode: agent::mode::ASK.into(),
        model: Some(model.into()),
        ..Default::default()
    };
    assert!(start("opus").is_valid());
    assert!(!start("--model=x").is_valid());
    assert!(!start("two words").is_valid());
    let typed_without_model = AgentStart { custom_model: true, model: None, ..start("x") };
    assert!(!typed_without_model.is_valid());
    let configure = |model: Option<&str>, effort: Option<&str>| AgentConfigure {
        thread: THREAD.into(),
        model: model.map(Into::into),
        effort: effort.map(Into::into),
        ..Default::default()
    };
    assert!(!configure(None, None).is_valid(), "nothing to change");
    assert!(configure(Some(""), None).is_valid(), "back to the default");
    assert!(!configure(Some("-x"), None).is_valid());
    assert!(!configure(None, Some("HIGH")).is_valid());
    assert!(!AgentConfigure { custom_model: true, ..configure(Some(""), None) }.is_valid());
}

#[test]
fn the_catalog_keeps_its_limits() {
    let mut agent = AgentCatalogAgent {
        id: "claude".into(),
        name: "Claude".into(),
        models: (0..45).map(|i| model(&format!("m{i}"))).collect(),
        can: vec!["plan".into(), "teleport".into(), "plan".into(), "steer".into()],
        limits: vec![
            AgentLimit {
                window: "five_hour".into(),
                used_pct: Some(150),
                resets: None,
                state: "rejected".into(),
            },
            AgentLimit { window: " \u{1b}".into(), used_pct: None, resets: None, state: "ok".into() },
        ],
        ..Default::default()
    };
    agent.models[0].note = Some(format!("{}\u{202E}", "n".repeat(200)));
    agent.models[1].id = "--bare".into();
    agent.models[2].efforts = vec!["low".into(), "Max!".into()];
    agent.models[3].name = "\u{1b}".into();
    let catalog = AgentCatalog { agents: vec![agent], ..Default::default() };
    assert!(!catalog.is_valid());
    let agent = catalog.sanitized().agents.remove(0);
    assert_eq!(agent.models.len(), agent::MAX_MODELS);
    assert_eq!(agent.models[0].note.as_ref().unwrap().len(), agent::MAX_MODEL_NOTE_BYTES);
    assert!(agent.models.iter().all(|m| m.id != "--bare"), "a flag isn't a model");
    assert_eq!(agent.models[1].efforts, ["low"]);
    assert_eq!(agent.models[2].name, "m3", "a model without a name shows its id");
    assert_eq!(agent.can, ["plan", "steer"], "known words, once each");
    assert_eq!(agent.limits.len(), 1, "a window needs a name");
    assert_eq!(agent.limits[0].used_pct, Some(100));
    assert_eq!(agent.limits[0].state, agent::limit_state::OK, "a word this build doesn't know is ok");
    assert!(agent.can(agent::can::STEER) && !agent.can(agent::can::IMAGES));
}

#[test]
fn modes_keep_their_limits_and_old_words_read_as_new() {
    // An agent's modes: old words as new, a later word kept as is, a bad one
    // and a repeat dropped, at most `MAX_MODES`.
    let mut words: Vec<String> = ["supervised", "auto", "Bad Word", "ask", "later_mode", "auto_edit", "full"]
        .map(str::to_owned)
        .to_vec();
    words.extend((0..10).map(|i| format!("m{i}")));
    let agent = AgentCatalogAgent { id: "claude".into(), modes: words, ..Default::default() };
    let catalog = AgentCatalog { agents: vec![agent], ..Default::default() };
    assert!(!catalog.is_valid());
    let agent = catalog.sanitized().agents.remove(0);
    assert_eq!(agent.modes.len(), agent::MAX_MODES);
    assert_eq!(agent.modes[..5], ["ask", "auto", "later_mode", "accept_edits", "full"]);
    assert!(agent.offers(agent::mode::FULL) && !agent.offers(agent::mode::PLAN));

    // A folder's modes: a bad entry or plan is dropped, not the folder; one per agent.
    let folder = AgentCatalogFolder {
        id: "f0123456789ab".into(),
        label: "app".into(),
        modes: vec![
            AgentFolderMode { agent: "claude".into(), mode: "supervised".into() },
            AgentFolderMode { agent: "claude".into(), mode: agent::mode::FULL.into() },
            AgentFolderMode { agent: "codex".into(), mode: agent::mode::PLAN.into() },
            AgentFolderMode { agent: "BAD ID".into(), mode: agent::mode::ASK.into() },
            AgentFolderMode { agent: "codex".into(), mode: "Not A Word".into() },
            AgentFolderMode { agent: "codex".into(), mode: agent::mode::AUTO.into() },
        ],
        ..Default::default()
    };
    let catalog = AgentCatalog { folders: vec![folder], ..Default::default() };
    assert!(!catalog.is_valid());
    let folders = catalog.sanitized().folders;
    assert_eq!(folders.len(), 1);
    assert_eq!(
        folders[0].modes,
        [
            AgentFolderMode { agent: "claude".into(), mode: agent::mode::ASK.into() },
            AgentFolderMode { agent: "codex".into(), mode: agent::mode::AUTO.into() },
        ]
    );
    let many = AgentCatalogFolder {
        id: "f0123456789ab".into(),
        modes: (0..agent::MAX_AGENTS + 3)
            .map(|i| AgentFolderMode { agent: format!("a{i}"), mode: agent::mode::ASK.into() })
            .collect(),
        ..Default::default()
    };
    let catalog = AgentCatalog { folders: vec![many], ..Default::default() };
    assert!(!catalog.is_valid());
    assert_eq!(catalog.sanitized().folders[0].modes.len(), agent::MAX_AGENTS);

    // A thread in the old words (a PC's form for a phone without control,
    // or an older PC): well formed, and read as today's.
    for (old, new) in [("supervised", "ask"), ("auto_edit", "accept_edits")] {
        let thread = AgentThread { mode: old.into(), ..full_thread() };
        assert!(thread.is_valid(), "{old}");
        assert_eq!(thread.sanitized().unwrap().mode, new);
    }
    assert!(!AgentThread { mode: "later_mode".into(), ..full_thread() }.is_valid());
    for word in agent::mode::ALL {
        let thread = AgentThread { mode: (*word).into(), ..full_thread() };
        assert!(thread.is_valid());
        assert_eq!(thread.clone().sanitized(), Some(thread));
    }
    assert_eq!(AgentThread { mode: "later_mode".into(), ..full_thread() }.sanitized(), None);
    assert_eq!(agent::mode::canonical("later_mode"), "later_mode");

    // Every mode may be started from a phone; only `ask` needs no control.
    let start = |mode: &str| AgentStart {
        agent: "claude".into(),
        folder: "f1".into(),
        prompt: "hi".into(),
        mode: mode.into(),
        ..Default::default()
    };
    assert!(!start(agent::mode::ASK).uses_control() && !start("supervised").uses_control());
    for word in [agent::mode::ACCEPT_EDITS, agent::mode::AUTO, agent::mode::PLAN, agent::mode::FULL] {
        assert!(start(word).is_valid() && start(word).uses_control(), "{word}");
    }
}
