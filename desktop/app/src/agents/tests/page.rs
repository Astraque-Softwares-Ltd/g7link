// SPDX-License-Identifier: GPL-3.0-or-later
//! The page around the transcript: panels, paths, folders, exports and an
//! older host.

use g7_agents::{
    api::{
        self, AgentId, AgentInfo, ErrorCode, Origin, SessionSource, SessionState, ThreadExportResult,
        UiViewingParams,
    },
    client::ClientError,
};
use g7link_core::{AgentExport, AgentFailure};
use serde_json::Value;

use super::*;

#[test]
fn the_host_hears_what_the_page_shows_only_while_its_window_is_active() {
    let mut s = BridgeState { page_open: true, window_active: true, ..BridgeState::default() };
    assert_eq!(wanted_viewing(&s), UiViewingParams::default(), "nothing open");
    s.open = Some(OpenView::new(1, OpenKind::Thread, "t1".into()));
    assert_eq!(wanted_viewing(&s), UiViewingParams { thread_id: Some("t1".into()), session_id: None });
    s.window_active = false;
    assert_eq!(wanted_viewing(&s), UiViewingParams::default(), "another window has focus, or it's hidden");
    s.window_active = true;
    s.page_open = false;
    assert_eq!(wanted_viewing(&s), UiViewingParams::default(), "another page is shown");
    s.page_open = true;
    s.open = Some(OpenView::new(2, OpenKind::Session, "s1".into()));
    assert_eq!(wanted_viewing(&s), UiViewingParams { thread_id: None, session_id: Some("s1".into()) });
}

#[test]
fn an_older_host_says_so_instead_of_coming_back_empty() {
    use g7_agents::api::{RpcError, UNKNOWN_METHOD};
    let old = ClientError::Remote(RpcError::new(ErrorCode::BadRequest, UNKNOWN_METHOD));
    assert_eq!(request_error(&old, Request::Export), outdated_host());
    assert_eq!(
        request_error(&old, Request::Continue(SessionSource::Terminal, AgentId::Codex)),
        outdated_host()
    );
    assert_eq!(failure(&old), AgentFailure::Unsupported, "phones hear it can't be done yet");
}

#[test]
fn an_export_is_saved_under_a_plain_file_name() {
    let folder = std::path::Path::new("/home/me/Documents");
    assert_eq!(
        export_path(folder, "claude-fix-it-2026-11-19.md"),
        folder.join("claude-fix-it-2026-11-19.md")
    );
    assert_eq!(export_path(folder, "../../etc/passwd"), folder.join("passwd"));
    assert_eq!(export_path(folder, ".bashrc"), folder.join("transcript.md"));
    assert_eq!(export_path(folder, ""), folder.join("transcript.md"));

    let reply =
        export_reply(ThreadExportResult { text: "# Hi\n".into(), truncated: true, file_name: "a.md".into() });
    assert_eq!(reply, AgentExport { text: "# Hi\n".into(), truncated: true, file_name: "a.md".into() });
}

#[test]
fn commands_are_quoted_for_a_shell() {
    assert_eq!(terminal::quote("claude"), "claude");
    assert_eq!(terminal::quote("/home/me/My Code"), "'/home/me/My Code'");
    assert_eq!(terminal::quote("it's"), r"'it'\''s'");
    assert_eq!(terminal::quote(""), "''");
}

#[test]
fn the_panels_are_remembered_as_the_user_left_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(PANELS_FILE);
    assert_eq!(crate::atomic_file::read_json::<Panels>(&path), Panels::default(), "all shown at first");
    let panels = Panels { list_hidden: true, inspector_hidden: false, nav_hidden: true };
    crate::atomic_file::write_json(&path, &panels).unwrap();
    assert_eq!(crate::atomic_file::read_json::<Panels>(&path), panels);
    std::fs::write(&path, br#"{"inspector_hidden":true}"#).unwrap();
    let read = crate::atomic_file::read_json::<Panels>(&path);
    let shown = Panels { inspector_hidden: true, ..Panels::default() };
    assert_eq!(read, shown, "a missing field is shown");
}

#[test]
fn a_panels_file_from_before_the_sidebar_could_hide_keeps_the_sidebar() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(PANELS_FILE);
    std::fs::write(&path, br#"{"list_hidden":false,"inspector_hidden":true}"#).unwrap();
    let read = crate::atomic_file::read_json::<Panels>(&path);
    assert_eq!(read, Panels { inspector_hidden: true, ..Panels::default() });
    assert!(!read.nav_hidden, "the sidebar shows");
    std::fs::write(&path, br#"{"list_hidden":false,"inspector_hidden":false,"nav_hidden":true}"#).unwrap();
    assert!(crate::atomic_file::read_json::<Panels>(&path).nav_hidden);
}

#[test]
fn the_thread_list_shows_at_every_start_and_the_details_and_sidebar_stay_as_left() {
    let saved = Panels { list_hidden: true, inspector_hidden: true, nav_hidden: true };
    assert_eq!(
        Panels::at_start(saved),
        Panels { list_hidden: false, inspector_hidden: true, nav_hidden: true }
    );
    let saved = Panels { list_hidden: true, ..Panels::default() };
    assert_eq!(Panels::at_start(saved), Panels::default());
}

#[test]
fn hiding_one_panel_leaves_the_others_as_they_are() {
    let all = Panels { list_hidden: true, inspector_hidden: true, nav_hidden: false };
    assert_eq!(all.with(None, None, Some(true)), Panels { nav_hidden: true, ..all });
    assert_eq!(all.with(Some(false), None, None), Panels { list_hidden: false, ..all });
    assert_eq!(all.with(None, Some(false), None), Panels { inspector_hidden: false, ..all });
    assert_eq!(all.with(None, None, None), all);
}

#[test]
fn paths_under_home_show_with_a_tilde() {
    let home = std::path::Path::new("/home/me");
    assert_eq!(shown_path("/home/me/Code/g7linux", Some(home)), "~/Code/g7linux");
    assert_eq!(shown_path("/home/me", Some(home)), "~");
    assert_eq!(shown_path("/home/meg/x", Some(home)), "/home/meg/x");
    assert_eq!(shown_path("/srv/x", None), "/srv/x");
}

#[test]
fn setup_lists_folders_by_last_use_with_their_newest_thread() {
    let mut claude = AgentInfo::missing(AgentId::Claude);
    claude.models = vec![api::ModelInfo {
        id: "default".into(),
        name: "Default (recommended)".into(),
        note: None,
        default: true,
        efforts: vec!["high".into()],
        default_effort: None,
        images: true,
        short: true,
        exact: Some("Opus 5".into()),
        auto: true,
    }];
    let mut old = folder("f000000000001", true);
    old.used_ms = 10;
    let mut new = folder("f000000000002", true);
    new.used_ms = 30;
    new.repo = true;
    let mut middle = folder("f000000000003", true);
    middle.used_ms = 20;
    let mut s =
        BridgeState { agents: vec![claude], folders: vec![old, new, middle], ..BridgeState::default() };
    let mut t = info(Origin::launcher());
    t.folder_id = "f000000000002".into();
    t.agent = AgentId::Claude;
    t.effort = Some("high".into());
    t.branch = Some("main".into());
    s.threads.insert(t.id.clone(), t);
    let json: Value = serde_json::from_str(&setup_json(&s, None)).unwrap();
    let ids: Vec<&str> =
        json["folders"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["f000000000002", "f000000000003", "f000000000001"], "the most recently used first");
    let top = &json["folders"][0];
    assert_eq!((top["usedMs"].as_u64(), top["repo"].as_bool()), (Some(30), Some(true)));
    assert_eq!(
        (top["last"]["agent"].as_str(), top["last"]["model"].as_str(), top["last"]["effort"].as_str()),
        (Some("claude"), Some("Opus 5"), Some("High")),
        "what it ran, by its exact name"
    );
    assert_eq!(
        (top["last"]["title"].as_str(), top["last"]["branch"].as_str()),
        (Some("Fix the build"), Some("main"))
    );
    assert!(json["folders"][1]["last"].is_null(), "no thread there yet");
    assert_eq!(json["folders"][1]["repo"], false);
}

#[test]
fn the_page_shows_paths_and_plans_but_phones_never_do() {
    let mut s = BridgeState::default();
    let mut claude = AgentInfo::missing(AgentId::Claude);
    claude.plan = Some("max".into());
    s.agents = vec![claude];
    s.folders = vec![folder("f1", true)];
    s.following = Some(true);
    let json: Value = serde_json::from_str(&setup_json(&s, None)).unwrap();
    assert_eq!(json["agents"][0]["plan"], "max");
    assert_eq!(json["folders"][0]["path"], "/home/me/Code/g7linux");
    assert_eq!(json["status"], "idle");
    assert_eq!(json["following"], true);
    let row = session_row(&a_session(SessionState::Idle, false), Some(std::path::Path::new("/home/me")));
    assert_eq!(row["shown_cwd"], "~/code/app");
    let guess = session_row(&a_session(SessionState::NeedsYouGuess, false), None);
    assert_eq!((guess["state"].as_str(), guess["guess"].as_bool()), (Some("needs_you"), Some(true)));
    assert!(row.get("cwd").is_none(), "only the open session carries its folder's path");
}
