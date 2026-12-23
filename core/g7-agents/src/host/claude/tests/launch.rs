// SPDX-License-Identifier: MPL-2.0
//! The arguments, the requests we may send, and copies of a session.

use super::*;

#[test]
fn session_ids_and_args() {
    let id = new_session_id();
    assert!(is_session_id(&id));
    assert_eq!(&id[14..15], "4");
    assert!(!is_session_id("../etc"));
    let a = args(&LaunchSettings::new(Mode::AcceptEdits), Path::new("/r/mcp.json"), &id, true);
    assert!(a.windows(2).any(|w| w == ["--permission-mode", "acceptEdits"]));
    assert!(a.windows(2).any(|w| w[0] == "--resume" && w[1] == id));
    assert!(!a.iter().any(|s| s == "--session-id" || s == "--bare"));
    let a = args(&LaunchSettings::new(Mode::Ask), Path::new("/r/mcp.json"), &id, false);
    assert!(a.windows(2).any(|w| w == ["--permission-mode", "default"]));
    assert!(a.windows(2).any(|w| w[0] == "--session-id"));
}

/// Every flag the host may pass Claude (§Q4.2, §U6.2).
const DOCUMENTED: [&str; 15] = [
    "-p",
    "--input-format",
    "--output-format",
    "--verbose",
    "--include-partial-messages",
    "--replay-user-messages",
    "--permission-mode",
    "--model",
    "--effort",
    "--strict-mcp-config",
    "--mcp-config",
    "--permission-prompt-tool",
    "--resume",
    "--session-id",
    "--fork-session",
];

#[test]
fn launch_flags_for_every_setting() {
    let id = new_session_id();
    for mode in Mode::ALL {
        for model in [None, Some("opus"), Some("claude-opus-5"), Some("-p"), Some("a b"), Some("x\ny")] {
            for effort in [None, Some("low"), Some("xhigh"), Some("--bare"), Some("High")] {
                for mcp in [true, false] {
                    for resume in [true, false] {
                        let a =
                            args(&settings(mode, model, effort, mcp), Path::new("/r/m.json"), &id, resume);
                        for flag in a.iter().filter(|a| a.starts_with('-')) {
                            assert!(DOCUMENTED.contains(&flag.as_str()), "{flag} in {a:?}");
                        }
                        let value = |flag: &str| a.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str());
                        assert_eq!(value("--permission-mode"), Some(permission_mode(mode)));
                        assert_eq!(value("--model"), model.filter(|m| catalog::valid_model_id(m)));
                        assert_eq!(value("--effort"), effort.and_then(catalog::effort_word));
                        assert_eq!(a.iter().any(|a| a == "--strict-mcp-config"), !mcp);
                        assert_eq!(value("--mcp-config"), Some("/r/m.json"), "our bridge, always");
                        assert_eq!(value("--permission-prompt-tool"), Some(PERMISSION_TOOL));
                        assert!(a.iter().any(|a| a == "--replay-user-messages"));
                        assert_eq!(
                            value(if resume { "--resume" } else { "--session-id" }),
                            Some(id.as_str())
                        );
                        for never in [
                            "--bare",
                            "--disallowedTools",
                            "--dangerously-skip-permissions",
                            "--allow-dangerously-skip-permissions",
                        ] {
                            assert!(!a.iter().any(|a| a == never), "{never}");
                        }
                        assert!(!a.iter().any(|a| a == "--fork-session"), "only a fork forks");
                        let f = fork_args(&settings(mode, model, effort, mcp), Path::new("/r/m.json"), &id);
                        for flag in f.iter().filter(|a| a.starts_with('-')) {
                            assert!(DOCUMENTED.contains(&flag.as_str()), "{flag} in {f:?}");
                        }
                        assert_eq!(
                            &f[..f.len() - 1],
                            &args(&settings(mode, model, effort, mcp), Path::new("/r/m.json"), &id, true)[..]
                        );
                        assert_eq!(f.last().map(String::as_str), Some("--fork-session"));
                        assert!(!f.iter().any(|a| a == "--session-id" || a == "--bare"));
                    }
                }
            }
        }
    }
    let flags: Vec<&str> = Mode::ALL.iter().map(|m| permission_mode(*m)).collect();
    assert_eq!(flags, ["default", "acceptEdits", "auto", "plan", "bypassPermissions"]);
}

#[test]
fn the_only_control_requests_are_interrupt_and_initialize() {
    let source = include_str!("../../claude.rs");
    let code = [
        &source[..source.find("#[cfg(test)]").unwrap()],
        include_str!("../launch.rs"),
        include_str!("../mapper.rs"),
        include_str!("../tools.rs"),
    ]
    .concat();
    let pattern = "\"request\": {\"subtype\": \"";
    let found: Vec<&str> = code
        .match_indices(pattern)
        .map(|(i, _)| {
            let rest = &code[i + pattern.len()..];
            &rest[..rest.find('"').unwrap()]
        })
        .collect();
    assert_eq!(found, CONTROL_SUBTYPES);
    for word in
        ["set_model", "set_permission_mode", "apply_flag_settings", "set_max_thinking_tokens", "mcp_status"]
    {
        assert!(!code.contains(word), "{word}");
    }
    for line in [interrupt_line("a"), initialize_line("b"), crate::host::catalog::initialize_line()] {
        let v: Value = serde_json::from_str(&line).unwrap();
        assert!(CONTROL_SUBTYPES.contains(&v["request"]["subtype"].as_str().unwrap()));
    }
    let catalog = include_str!("../../catalog.rs");
    let catalog_code = [
        &catalog[..catalog.find("#[cfg(test)]").unwrap()],
        include_str!("../../catalog/claude.rs"),
        include_str!("../../catalog/codex.rs"),
    ]
    .concat();
    assert!(!catalog_code.contains("\"subtype\": "), "the probe's request is built here only");
}

#[test]
fn a_copy_resumes_by_id_or_by_the_cuts_path() {
    let cut = "/run/user/1000/g7-agents/cut/0123456789abcdef.jsonl";
    let a = fork_args(&LaunchSettings::new(Mode::Ask), Path::new("/r/m.json"), cut);
    assert!(a.windows(2).any(|w| w == ["--resume", cut]));
    assert_eq!(a.iter().filter(|a| *a == "--resume").count(), 1);
    // The check: the probe's flags, the copy, nothing that writes or asks.
    let c = check_args(Path::new("/r/empty.json"), cut);
    assert_eq!(c[c.len() - 3..], ["--resume", cut, "--fork-session"]);
    assert!(c.windows(2).any(|w| w == ["--mcp-config", "/r/empty.json"]));
    assert!(c.iter().any(|a| a == "--strict-mcp-config"));
    for flag in c.iter().filter(|a| a.starts_with('-')) {
        assert!(DOCUMENTED.contains(&flag.as_str()), "{flag} in {c:?}");
    }
    for never in ["--bare", "--session-id", "--permission-prompt-tool", "--no-session-persistence", "--model"]
    {
        assert!(!c.iter().any(|a| a == never), "{never}");
    }
}

#[test]
fn a_copy_is_started_only_by_spawn_session() {
    let launch = Launch {
        bin: PathBuf::from("/nonexistent/claude"),
        cwd: PathBuf::from("/w"),
        mode: Mode::Ask,
        session_id: new_session_id(),
        resume: false,
        mcp_config: PathBuf::from("/nonexistent/mcp.json"),
        bridge_exe: PathBuf::from("/nonexistent/g7-agents"),
        socket: PathBuf::from("/nonexistent/host.sock"),
        bridge_token: "t".into(),
        env: Vec::new(),
        first_text: "Hi".into(),
        fork: Some(ForkFrom {
            hint: "{}".into(),
            claude_home: PathBuf::from("/nonexistent"),
            cut_dir: PathBuf::from("/nonexistent/cut"),
        }),
    };
    let e = spawn_with(&launch, &LaunchSettings::new(Mode::Ask)).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    // A hint that isn't one starts nothing.
    let e = spawn_session(&launch, &LaunchSettings::new(Mode::Ask), UserInput::text("Hi")).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn the_checks_answer() {
    let answer = |subtype: &str, id: &str| json!({"type": "control_response", "response": {"subtype": subtype, "request_id": id, "response": {}}});
    assert_eq!(check_answer(&answer("success", "c1"), "c1"), Some(true));
    assert_eq!(check_answer(&answer("error", "c1"), "c1"), Some(false));
    assert_eq!(check_answer(&answer("success", "other"), "c1"), None);
    // A copy Claude can't read [spike S-3.8, 3.9].
    let failed = json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
        "num_turns": 0, "errors": ["No conversation found"], "session_id": new_session_id()});
    assert_eq!(check_answer(&failed, "c1"), Some(false));
    assert_eq!(check_answer(&json!({"type": "system", "subtype": "hook_started"}), "c1"), None);
    assert_eq!(check_answer(&json!({"type": "control_response"}), "c1"), None);
}

#[test]
fn a_cut_file_is_private_and_goes_when_dropped() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (cut, mut file) = CutFile::create(dir.path()).unwrap();
    file.write_all(b"{}\n").unwrap();
    let name = cut.path().file_name().unwrap().to_str().unwrap().to_owned();
    assert!(is_cut_name(&name), "{name}");
    assert_eq!(std::fs::metadata(cut.path()).unwrap().permissions().mode() & 0o777, 0o600);
    let path = cut.path().to_owned();
    drop(cut);
    assert!(!path.exists());
    assert!(is_cut_name("0123456789abcdef.jsonl"));
    for name in [
        "0123456789ABCDEF.jsonl",
        "0123456789abcde.jsonl",
        "../0123456789abcdef.jsonl",
        "x.jsonl",
        "0123456789abcdef.json",
    ] {
        assert!(!is_cut_name(name), "{name}");
    }
}
