// SPDX-License-Identifier: MPL-2.0

use super::*;

fn agent() -> AgentInfo {
    let model = |id: &str, efforts: &[&str], default: bool, images: bool| ModelInfo {
        id: id.into(),
        name: id.into(),
        note: None,
        default,
        efforts: efforts.iter().map(|e| (*e).to_owned()).collect(),
        default_effort: None,
        images,
        short: false,
        exact: None,
        // Claude's Auto: the default may run it, Haiku may not.
        auto: default,
    };
    let mut info = AgentInfo {
        installed: true,
        signed_in: true,
        models: vec![
            model("default", &["low", "medium", "high"], true, true),
            model("haiku", &[], false, false),
        ],
        can: vec![Can::Plan, Can::Steer],
        ..AgentInfo::missing(AgentId::Claude)
    };
    info.modes = catalog::modes(&info);
    info
}

#[test]
fn settings_are_checked_against_the_agents_own_list() {
    let info = agent();
    let ok = |model: Option<&str>, effort: Option<&str>, custom: bool| {
        check_settings(&info, None, model, effort, custom, None, None)
    };
    assert_eq!(ok(Some("default"), Some("high"), false).unwrap().effort, Some(Some("high".into())));
    assert_eq!(ok(Some("opus-9"), None, false).unwrap_err().code, ErrorCode::BadRequest, "not listed");
    assert_eq!(ok(Some("opus-9"), Some("max"), true).unwrap().model, Some(Some("opus-9".into())));
    for bad in ["-p", "--model", "a b", "x\u{202e}y", &"m".repeat(65)] {
        assert_eq!(ok(Some(bad), None, true).unwrap_err().code, ErrorCode::BadRequest, "{bad:?}");
    }
    assert_eq!(ok(None, Some("ultra"), false).unwrap_err().code, ErrorCode::BadRequest, "default lacks it");
    assert_eq!(ok(Some("haiku"), Some("low"), false).unwrap_err().code, ErrorCode::BadRequest);
    assert_eq!(ok(None, Some("High"), false).unwrap_err().code, ErrorCode::BadRequest, "words are fixed");
    assert_eq!(
        ok(Some(""), Some(""), false).unwrap(),
        Wanted { model: Some(None), effort: Some(None), mode: None }
    );
    // An effort for the thread's own model.
    assert!(check_settings(&info, Some("haiku"), None, Some("low"), false, None, None).is_err());
    // Modes: any the agent offers, whoever asks.
    let mode = |mode, info: &AgentInfo| check_settings(info, None, None, None, false, Some(mode), None);
    for offered in Mode::ALL {
        assert!(mode(offered, &info).is_ok(), "{offered:?}");
    }
    let mut codex = AgentInfo { installed: true, can: vec![], ..AgentInfo::missing(AgentId::Codex) };
    codex.modes = catalog::modes(&codex);
    assert_eq!(mode(Mode::Plan, &codex).unwrap_err().code, ErrorCode::Unavailable, "no experimental API");
    assert_eq!(mode(Mode::AcceptEdits, &codex).unwrap_err().code, ErrorCode::Unavailable, "not Codex's");
    for offered in [Mode::Ask, Mode::Auto, Mode::Full] {
        assert!(mode(offered, &codex).is_ok(), "{offered:?}");
    }
    let unprobed = AgentInfo { installed: true, ..AgentInfo::missing(AgentId::Claude) };
    assert_eq!(mode(Mode::Ask, &unprobed).unwrap_err().code, ErrorCode::Unavailable);
    // Claude's Auto only with a model that takes it, as the thread would run.
    let auto = |current_model, model, mode, current_mode| {
        check_settings(&info, current_model, model, None, false, mode, current_mode).map(|w| w.mode)
    };
    assert_eq!(auto(None, None, Some(Mode::Auto), None), Ok(Some(Mode::Auto)), "the default may");
    assert_eq!(auto(Some("haiku"), None, Some(Mode::Auto), None).unwrap_err().code, ErrorCode::BadRequest);
    assert_eq!(auto(None, Some("haiku"), Some(Mode::Auto), None).unwrap_err().code, ErrorCode::BadRequest);
    assert_eq!(
        auto(None, Some("haiku"), None, Some(Mode::Auto)).unwrap_err().code,
        ErrorCode::BadRequest,
        "a thread in Auto can't move to a model without it"
    );
    assert!(auto(Some("haiku"), Some("default"), Some(Mode::Auto), None).is_ok());
    assert!(auto(Some("haiku"), None, None, Some(Mode::Auto)).is_ok(), "an effort alone changes neither");
    assert!(auto(Some("custom-one"), None, Some(Mode::Auto), None).is_ok(), "unknown: the CLI says");
    assert!(auto(Some("haiku"), None, Some(Mode::Full), None).is_ok());
    let codex_auto = check_settings(&codex, None, None, None, false, Some(Mode::Auto), None);
    assert!(codex_auto.is_ok(), "Codex's Approve for me isn't per model");
}

#[test]
fn a_new_model_drops_an_effort_it_doesnt_take() {
    let info = agent();
    let mut thread = ThreadInfo {
        model: Some("default".into()),
        effort: Some("high".into()),
        ..crate::host::threads::test_info(AgentId::Claude)
    };
    let to_haiku =
        check_settings(&info, thread.model.as_deref(), Some("haiku"), None, false, None, None).unwrap();
    assert!(to_haiku.apply(&mut thread, &info));
    assert_eq!((thread.model.as_deref(), thread.effort.as_deref()), (Some("haiku"), None));
    assert!(!to_haiku.apply(&mut thread, &info), "nothing changed the second time");
    assert!(model_takes_images(&info, None) && !model_takes_images(&info, Some("haiku")));
    assert!(model_takes_images(&info, Some("custom-one")), "unknown: let the CLI say");
}
