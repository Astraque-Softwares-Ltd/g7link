// SPDX-License-Identifier: MPL-2.0

use super::probe::version_text;
use super::process::read_tail;
use super::*;
use crate::api::AuthKind;

#[tokio::test]
async fn an_odd_byte_doesnt_end_an_agents_errors() {
    let mut said = b"caf\xe9 is closed\n".to_vec();
    said.extend(b"then it failed\n");
    assert_eq!(read_tail(said.as_slice()).await, "caf\u{fffd} is closed\nthen it failed\n");

    let mut long = vec![b'a'; STDERR_TAIL * 3];
    long.extend(b"the end");
    let tail = read_tail(long.as_slice()).await;
    assert_eq!(tail.len(), STDERR_TAIL);
    assert!(tail.ends_with("the end"));
}

#[test]
fn file_changes_as_git_diffs() {
    assert_eq!(
        file_diff("notes.txt", "add", None, "a\nb\n"),
        "diff --git a/notes.txt b/notes.txt\n--- /dev/null\n+++ b/notes.txt\n@@ -0,0 +1,2 @@\n+a\n+b"
    );
    assert_eq!(
        file_diff("gone.txt", "delete", None, "bye\n"),
        "diff --git a/gone.txt b/gone.txt\n--- a/gone.txt\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-bye"
    );
    assert_eq!(
        file_diff("src/a.rs", "update", None, "@@ -1 +1 @@\n-old\n+new\n"),
        "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-old\n+new"
    );
    assert_eq!(
        file_diff("a.rs", "update", Some("b.rs"), "--- a/a.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-x\n+y"),
        "diff --git a/a.rs b/b.rs\n--- a/a.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-x\n+y"
    );
    let whole = "diff --git a/x b/x\n--- a/x\n+++ b/x";
    assert_eq!(file_diff("x", "update", None, whole), whole);
    assert_eq!(file_diff("e.txt", "add", None, ""), "diff --git a/e.txt b/e.txt\n--- /dev/null\n+++ b/e.txt");
}

#[test]
fn versions_parse() {
    assert_eq!(parse_version("2.1.310 (Claude Code)"), Some([2, 1, 310]));
    assert_eq!(parse_version("codex-cli 0.170.0"), Some([0, 170, 0]));
    assert_eq!(version_text("codex-cli 0.170.0").as_deref(), Some("0.170.0"));
    assert!(parse_version("2.1.206").unwrap() < CLAUDE_MIN_VERSION);
    assert!(parse_version("2.1.207").unwrap() >= CLAUDE_MIN_VERSION);
    assert_eq!(parse_version("nothing"), None);
}

#[test]
fn the_plan_takes_the_clis_own_name() {
    let text =
        "Login method: Claude Ultra account\nOrganization: Example Org\nEmail: someone@example.invalid\n";
    assert_eq!(claude_plan_label(text).as_deref(), Some("Ultra"));
    assert_eq!(claude_plan_label("  Login method: Claude Max account").as_deref(), Some("Max"));
    assert_eq!(claude_plan_label("Login method: Team Plus account").as_deref(), Some("Team Plus"));
    assert_eq!(claude_plan_label("Email: someone@example.invalid"), None, "no login line, no label");
    assert_eq!(claude_plan_label("Login method: Claude Ultra"), None, "not the expected shape");
    assert_eq!(claude_plan_label("Login method:  account"), None, "empty");
    let long = format!("Login method: {} account", "x".repeat(200));
    assert!(claude_plan_label(&long).is_some_and(|l| l.len() <= api::MAX_PLAN));
}

#[test]
fn claude_auth_status_keeps_only_what_we_need() {
    let fixture = include_str!("../../../tests/fixtures/claude-auth-status.json");
    let auth = parse_claude_auth(true, fixture);
    assert_eq!(
        auth,
        ClaudeAuth { signed_in: true, auth: Some(AuthKind::Subscription), plan: Some("max".into()) }
    );
    assert!(!parse_claude_auth(false, fixture).signed_in);
    assert!(!parse_claude_auth(true, "Not logged in").signed_in);
    assert!(!parse_claude_auth(true, r#"{"loggedIn":false}"#).signed_in);
    let key =
        parse_claude_auth(true, r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty"}"#);
    assert_eq!(key.auth, Some(AuthKind::ApiKey));
}

#[test]
fn codex_account_read() {
    let result = serde_json::json!({"account":{"type":"chatgpt","email":"x","planType":"plus"},"requiresOpenaiAuth":true});
    assert_eq!(
        parse_codex_account(&result),
        ClaudeAuth { signed_in: true, auth: Some(AuthKind::Subscription), plan: Some("plus".into()) }
    );
    assert!(!parse_codex_account(&serde_json::json!({"account":null,"requiresOpenaiAuth":true})).signed_in);
    assert!(parse_codex_account(&serde_json::json!({"account":null,"requiresOpenaiAuth":false})).signed_in);
    let key =
        parse_codex_account(&serde_json::json!({"account":{"type":"apiKey"},"requiresOpenaiAuth":true}));
    assert_eq!(key.auth, Some(AuthKind::ApiKey));
}

#[test]
fn plans_are_bounded_and_cleaned() {
    let long = "x".repeat(300);
    let entries: Vec<(&str, &str)> =
        [("Read\u{1b}[0m it", "completed"), ("  ", "pending"), (long.as_str(), "inProgress")]
            .into_iter()
            .chain(std::iter::repeat_n(("more", "odd"), 30))
            .collect();
    let plan = plan_of(entries);
    assert_eq!(plan.len(), api::MAX_PLAN_STEPS);
    assert_eq!(plan[0], api::PlanStep { text: "Read[0m it".into(), status: api::PlanStatus::Completed });
    assert_eq!(plan[1].text.len(), api::MAX_PLAN_TEXT);
    assert_eq!(plan[1].status, api::PlanStatus::InProgress);
    assert_eq!(plan[2].status, api::PlanStatus::Pending);
}

#[test]
fn a_step_is_the_description_else_the_title() {
    let mut spec = ToolSpec {
        name: "Bash".into(),
        title: "Run command".into(),
        detail: None,
        kind: ApprovalKind::Command,
        command: None,
        diff: None,
        path: None,
        description: Some("List the files\nand more".into()),
        class: ToolClass::Command,
        group: None,
    };
    assert_eq!(spec.step(), "List the files");
    spec.description = Some("  ".into());
    assert_eq!(spec.step(), "Run command");
    spec.description = Some("d".repeat(500));
    assert_eq!(spec.step().len(), api::MAX_STEP);
}

#[test]
fn an_approval_takes_the_path_of_an_edit_only() {
    let read = ToolSpec { path: Some("a.rs".into()), ..ToolSpec::other("Read", "Read", ToolClass::Read) };
    assert_eq!(ApprovalSpec::from_tool(&read, None).path, None);
    let edit = ToolSpec { kind: ApprovalKind::Edit, ..read };
    assert_eq!(ApprovalSpec::from_tool(&edit, None).path.as_deref(), Some("a.rs"));
    assert_eq!(
        Answer::DenySaying("Use a temp dir".into()).deny_message().as_deref(),
        Some("The user denied this and said: Use a temp dir")
    );
    assert_eq!(Answer::Deny(DenyReason::User).deny_message().as_deref(), Some("The user denied this."));
    assert_eq!(Answer::Allow.deny_message(), None);
}

#[test]
fn paths_and_diffs() {
    assert_eq!(display_path("/work/a/b.txt", Path::new("/work")), "a/b.txt");
    assert_eq!(display_path("/other/b.txt", Path::new("/work")), "/other/b.txt");
    assert_eq!(prefixed_lines("a\nb\n", '+'), "+a\n+b");
    assert_eq!(prefixed_lines("", '+'), "");
}
