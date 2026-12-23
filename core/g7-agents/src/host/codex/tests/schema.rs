// SPDX-License-Identifier: MPL-2.0
//! What we send is in Codex's own schema.

use super::*;

/// Every file that writes to Codex.
const SOURCES: [&str; 10] = [
    include_str!("../../codex.rs"),
    include_str!("../items.rs"),
    include_str!("../mapper.rs"),
    include_str!("../requests.rs"),
    include_str!("../../catalog.rs"),
    include_str!("../../catalog/claude.rs"),
    include_str!("../../catalog/codex.rs"),
    include_str!("../../fork.rs"),
    include_str!("../../fork/app_server.rs"),
    include_str!("../../fork/cut.rs"),
];

/// The fields and values we send are ones the 0.170.0 schema has.
#[test]
fn our_requests_match_the_schema() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-schema");
    let read = |name: &str| {
        serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    };
    let v2 = read("v2-subset.json");
    let props = |name: &str| -> Vec<String> {
        v2["definitions"][name]["properties"].as_object().unwrap().keys().cloned().collect()
    };
    for (name, fields) in [
        ("ThreadStartParams", &["cwd", "approvalPolicy", "sandbox", "approvalsReviewer"][..]),
        (
            "ThreadResumeParams",
            &["threadId", "cwd", "approvalPolicy", "sandbox", "approvalsReviewer", "excludeTurns"][..],
        ),
        (
            "ThreadForkParams",
            &[
                "threadId",
                "lastTurnId",
                "cwd",
                "approvalPolicy",
                "sandbox",
                "approvalsReviewer",
                "excludeTurns",
            ][..],
        ),
        ("TurnStartParams", &["threadId", "input", "summary"][..]),
        ("TurnInterruptParams", &["threadId", "turnId"][..]),
        ("InitializeParams", &["clientInfo", "capabilities"][..]),
    ] {
        let have = props(name);
        for field in fields {
            assert!(have.iter().any(|h| h == field), "{name}.{field}");
        }
    }
    // What we read from `turn/plan/updated`.
    assert!(props("TurnPlanUpdatedNotification").iter().any(|h| h == "plan"));
    for field in ["step", "status"] {
        assert!(props("TurnPlanStep").iter().any(|h| h == field), "{field}");
    }
    assert_eq!(
        v2["definitions"]["TurnPlanStepStatus"]["enum"],
        json!(["pending", "inProgress", "completed"])
    );
    let summaries = v2["definitions"]["ReasoningSummary"].to_string();
    assert!(summaries.contains(&format!("\"{REASONING_SUMMARY}\"")), "{summaries}");
    for mode in Mode::ALL {
        let p = permissions(mode);
        let def = |name: &str| v2["definitions"][name].to_string();
        assert!(def("AskForApproval").contains(&format!("\"{}\"", p.policy)), "{mode:?}");
        assert!(def("SandboxMode").contains(&format!("\"{}\"", p.sandbox)), "{mode:?}");
        assert!(def("ApprovalsReviewer").contains(&format!("\"{}\"", p.reviewer)), "{mode:?}");
    }
    for file in ["CommandExecutionRequestApprovalResponse.json", "FileChangeRequestApprovalResponse.json"] {
        let text = read(file).to_string();
        for decision in ["accept", "decline", "cancel"] {
            assert!(text.contains(&format!("\"{decision}\"")), "{file}: {decision}");
        }
    }
}

#[test]
fn the_methods_we_send_are_stable_ones() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-schema");
    let stable: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("client-methods.json")).unwrap()).unwrap();
    let stable: Vec<&str> = stable["methods"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for method in METHODS {
        assert!(stable.contains(&method), "{method}");
    }
    // Never: what rewrites or hides a thread (§U6.2), the usage methods.
    for never in [
        "account/rateLimitResetCredit/consume",
        "account/usage/read",
        "thread/queue/add",
        "collaborationMode/list",
        "thread/revert",
        "thread/archive",
        "thread/rollback",
        "thread/delete",
        "thread/inject_items",
    ] {
        assert!(!METHODS.contains(&never), "{never}");
        for file in SOURCES {
            let code = &file[..file.find("#[cfg(test)]").unwrap_or(file.len())];
            assert!(!code.contains(never), "{never}");
        }
    }
    // Every method the code names in a request is on the list.
    for file in SOURCES {
        let code = &file[..file.find("#[cfg(test)]").unwrap_or(file.len())];
        for (i, _) in code.match_indices("\"method\": ") {
            let rest = &code[i + 10..];
            if let Some(name) = rest.strip_prefix('"').and_then(|r| r.split('"').next())
                && name.contains('/')
            {
                assert!(METHODS.contains(&name) || name == "initialized", "{name}");
            }
        }
    }
    // The fields we send are stable ones, but `turn/start.collaborationMode`.
    let v2: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("v2-subset.json")).unwrap()).unwrap();
    let props = |name: &str| -> Vec<String> {
        v2["definitions"][name]["properties"].as_object().unwrap().keys().cloned().collect()
    };
    for (name, fields) in [
        ("TurnStartParams", &["threadId", "input", "summary", "model", "effort"][..]),
        ("TurnSteerParams", &["threadId", "expectedTurnId", "input"][..]),
        ("ModelListParams", &["cursor"][..]),
        ("SkillsListParams", &["cwds"][..]),
        ("ThreadCompactStartParams", &["threadId"][..]),
        (
            "ThreadForkParams",
            &["threadId", "lastTurnId", "cwd", "approvalPolicy", "sandbox", "excludeTurns"][..],
        ),
        ("ToolRequestUserInputResponse", &["answers"][..]),
        ("McpServerElicitationRequestResponse", &["action"][..]),
        ("InitializeCapabilities", &["experimentalApi"][..]),
    ] {
        let have = props(name);
        for field in fields {
            assert!(have.iter().any(|h| h == field), "{name}.{field}");
        }
    }
    assert!(!props("TurnStartParams").iter().any(|p| p == "collaborationMode"), "the named exception");
    let input = v2["definitions"]["UserInput"].to_string();
    for kind in ["\"localImage\"", "\"skill\"", "\"text\""] {
        assert!(input.contains(kind), "{kind}");
    }
    assert!(v2["definitions"]["McpServerElicitationAction"].to_string().contains("\"decline\""));
}
