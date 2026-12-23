// SPDX-License-Identifier: GPL-3.0-or-later
//! The follow-up key, the queue, limits, `/` commands, drafts and pasted
//! images.

use g7_agents::api::{
    self, AgentId, Command, CommandKind, ContextUse, Dispatch, Draft, FileHit, Limit, LimitState, Mode,
    Origin, Queued, ThreadInfo,
};
use g7_agents_render::trigger;
use serde_json::json;

use super::*;

#[test]
fn enter_does_the_default_follow_up_and_alt_enter_the_other() {
    assert_eq!(dispatch(FollowUp::Steer, false, true), Dispatch::Steer);
    assert_eq!(dispatch(FollowUp::Steer, true, true), Dispatch::Queue);
    assert_eq!(dispatch(FollowUp::Queue, false, true), Dispatch::Queue);
    assert_eq!(dispatch(FollowUp::Queue, true, true), Dispatch::Steer);
    assert_eq!(dispatch(FollowUp::Steer, false, false), Dispatch::Queue, "an agent that can't be steered");
}

pub(super) fn thread() -> ThreadInfo {
    ThreadInfo {
        id: "0123456789abcdef0123456789abcdef".into(),
        agent: AgentId::Codex,
        folder_id: "f0123456789ab".into(),
        folder_label: "g7linux".into(),
        title: "Check the build".into(),
        state: api::State::Working,
        mode: Mode::Ask,
        origin: Origin::launcher(),
        created_ms: 1,
        updated_ms: 2,
        last_seq: 3,
        pending: 0,
        summary: None,
        error: None,
        native_id: None,
        step: None,
        plan: None,
        state_since_ms: 0,
        subdir: None,
        continued: false,
        model: None,
        effort: None,
        answered_model: None,
        queued: Vec::new(),
        queue_held: false,
        context: None,
        mcp: None,
        asking: 0,
        pinned: false,
        archived: false,
        unread: false,
        snoozed_until_ms: None,
        turns: 0,
        forked_from: None,
        found: false,
        readonly: None,
        undo: None,
        branch: None,
        worktree: None,
        changed: None,
        wrote: None,
        ports: Vec::new(),
        runs: Vec::new(),
    }
}

#[test]
fn queued_messages_show_one_line_each_and_who_sent_them() {
    let mut info = thread();
    info.queued = vec![
        Queued {
            id: "0123456789abcdef".into(),
            text: "\n  Then bump versionCode to 115\nand tag it".into(),
            origin: Origin::launcher(),
            images: Vec::new(),
            created_ms: 5,
        },
        Queued {
            id: "fedcba9876543210".into(),
            text: "How big is the APK?".into(),
            origin: Origin::phone("d", "Pixel 8 Pro"),
            images: Vec::new(),
            created_ms: 6,
        },
    ];
    info.queue_held = true;
    let q = queue_json(&info);
    assert_eq!(q["items"][0]["text"], "Then bump versionCode to 115");
    assert_eq!(q["items"][0]["from"], "");
    assert_eq!(q["items"][1]["from"], "Pixel 8 Pro");
    assert_eq!(q["held"], true);
}

#[test]
fn context_and_limits_are_shown_as_reported() {
    let mut info = thread();
    assert_eq!(context_json(&info), json!({}), "nothing until the CLI reports it");
    info.context = Some(ContextUse { used: 104_500, max: 475_000 });
    assert_eq!(context_json(&info)["pct"], 22);
    assert_eq!(context_json(&info)["max"], "475K");
    assert_eq!(compact_tokens(1_000_000), "1M");
    assert_eq!(compact_tokens(1_500_000), "1.5M");
    assert_eq!(compact_tokens(950), "950");
    let mut agent = codex();
    assert_eq!(limit_line(Some(&agent)), json!({}));
    agent.limits = vec![
        Limit { window: "10080".into(), used_pct: Some(12), resets_ms: Some(9), state: LimitState::Ok },
        Limit { window: "300".into(), used_pct: Some(91), resets_ms: Some(7), state: LimitState::Warn },
    ];
    let line = limit_line(Some(&agent));
    assert_eq!((line["window"].as_str(), line["usedPct"].as_i64()), (Some("300"), Some(91)));
    agent.limits[0].state = LimitState::Reached;
    assert_eq!(limit_line(Some(&agent))["window"], "10080", "a reached window comes first");
    assert_eq!(limits_json(&agent.limits).as_array().unwrap().len(), 2);
}

#[test]
fn g7s_own_command_leaves_nothing_behind() {
    let t = trigger("/pl", 3).unwrap();
    assert_eq!(remove_run("/pl", &t, 3), (String::new(), 0));
    let t = trigger("/plan the rest", 2).unwrap();
    assert_eq!(remove_run("/plan the rest", &t, 2), ("the rest".to_owned(), 0), "the whole first word");
    let t = trigger("look at @src", 12).unwrap();
    assert_eq!(remove_run("look at @src", &t, 12), ("look at ".to_owned(), 8));
}

#[test]
fn g7s_commands_come_first_and_a_command_shows_its_hint() {
    let commands = vec![
        Command {
            name: "compact".into(),
            note: Some("Clear".into()),
            hint: Some("[instructions]".into()),
            kind: CommandKind::Command,
        },
        Command { name: "review".into(), note: None, hint: None, kind: CommandKind::Command },
        Command { name: "fix-ci".into(), note: None, hint: Some("[job]".into()), kind: CommandKind::Skill },
        Command { name: "plan".into(), note: None, hint: None, kind: CommandKind::Command },
    ];
    let names = |rows: Vec<CommandRow>| rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
    assert_eq!(
        names(command_rows(&commands, "", true)),
        ["model", "effort", "plan", "compact", "review", "fix-ci"]
    );
    assert_eq!(names(command_rows(&commands, "", false)), ["model", "effort", "compact", "review", "fix-ci"]);
    assert_eq!(names(command_rows(&commands, "c", true)), ["compact", "fix-ci"], "prefix, then substring");
    assert_eq!(names(command_rows(&commands, "E", true)), ["effort", "model", "review"]);
    assert_eq!(command_hint("/compact ", &commands), Some("[instructions]"));
    assert_eq!(command_hint("/compact now", &commands), None);
    assert_eq!(command_hint("/review ", &commands), None);
    let files = file_rows(&[
        FileHit { path: "core/ble/src/reconnect.rs".into(), dir: false },
        FileHit { path: "docs".into(), dir: true },
    ]);
    assert_eq!(
        (files[0]["name"].as_str(), files[0]["parent"].as_str()),
        (Some("reconnect.rs"), Some("core/ble/src/"))
    );
    assert_eq!((files[1]["name"].as_str(), files[1]["parent"].as_str()), (Some("docs/"), Some("")));
}

#[test]
fn a_draft_from_elsewhere_replaces_an_idle_composer_and_is_offered_to_a_busy_one() {
    let draft = Draft {
        key: "t".into(),
        text: "Make the log say which side".into(),
        images: Vec::new(),
        rev: 3,
        by: Some(Origin::phone("d", "Pixel 8 Pro")),
    };
    assert_eq!(remote_draft(false, "old", &draft, "guchu"), DraftAction::Replace(draft.text.clone()));
    assert_eq!(remote_draft(true, "old", &draft, "guchu"), DraftAction::Offer { by: "Pixel 8 Pro".into() });
    assert_eq!(remote_draft(true, &draft.text, &draft, "guchu"), DraftAction::Keep);
    let from_launcher = Draft { by: Some(Origin::launcher()), ..draft.clone() };
    assert_eq!(remote_draft(true, "", &from_launcher, "guchu"), DraftAction::Offer { by: "guchu".into() });
    // Sent from the phone: the draft is emptied, and nothing is offered.
    let sent = Draft { text: String::new(), rev: 4, ..draft };
    assert_eq!(remote_draft(true, "mine", &sent, "guchu"), DraftAction::Keep);
    assert_eq!(remote_draft(false, "old", &sent, "guchu"), DraftAction::Replace(String::new()));
}

#[test]
fn a_pasted_image_passes_through_a_private_file_that_is_removed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("g7link");
    let pasted = PastedImage::write(&folder, b"\x89PNG pixels").unwrap();
    let path = pasted.path().to_owned();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG pixels");
    drop(pasted);
    assert!(!path.exists(), "removed once it's added (or not)");
    // A folder others can read isn't used.
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(PastedImage::write(&folder, b"x").is_err());
}

#[test]
fn a_phones_photo_passes_through_a_private_file_of_its_own_type() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("g7link");
    let photo = PastedImage::write_as(&folder, "agent-photo", "jpg", b"\xff\xd8 jpeg").unwrap();
    let path = photo.path().to_owned();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("agent-photo-") && name.ends_with(".jpg"), "{name}");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    drop(photo);
    assert!(!path.exists());
}
