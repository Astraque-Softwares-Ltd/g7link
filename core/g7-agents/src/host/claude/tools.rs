// SPDX-License-Identifier: MPL-2.0
//! Claude's tool calls as steps.

use std::path::Path;

use serde_json::Value;

use crate::api::{self, ApprovalKind, ToolClass};
use crate::host::agents::{ToolSpec, display_path, plan_of, prefixed_lines};

/// What kind of step a Claude tool is.
pub fn tool_class(name: &str) -> ToolClass {
    match name {
        "Bash" => ToolClass::Command,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => ToolClass::Edit,
        "Read" => ToolClass::Read,
        "Grep" | "Glob" | "LS" => ToolClass::Search,
        "WebSearch" | "WebFetch" => ToolClass::Web,
        "Task" | "Agent" => ToolClass::Agent,
        "TodoWrite" => ToolClass::Tasks,
        _ if name.starts_with("mcp__") => ToolClass::Mcp,
        _ => ToolClass::Other,
    }
}

/// `mcp__<server>__<tool>` → `("<server>", "<tool>")`.
pub fn mcp_parts(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

/// How a Claude tool call is shown and asked about.
pub fn tool_spec(name: &str, input: &Value, cwd: &Path) -> ToolSpec {
    let s = |key: &str| input.get(key).and_then(Value::as_str);
    let path_of = |key: &str| s(key).map(|p| display_path(p, cwd));
    match name {
        "Bash" => {
            let command = s("command").unwrap_or_default().to_owned();
            ToolSpec {
                name: name.into(),
                title: "Run command".into(),
                detail: Some(command.clone()),
                kind: ApprovalKind::Command,
                command: Some(command),
                diff: None,
                path: None,
                description: s("description").map(str::to_owned),
                class: ToolClass::Command,
                group: None,
            }
        }
        "Write" => {
            let path = path_of("file_path").unwrap_or_default();
            let diff = prefixed_lines(s("content").unwrap_or_default(), '+');
            edit_spec(name, path, diff)
        }
        "Edit" | "MultiEdit" => {
            let path = path_of("file_path").unwrap_or_default();
            let mut pairs: Vec<(&str, &str)> = Vec::new();
            if let Some(edits) = input.get("edits").and_then(Value::as_array) {
                for e in edits {
                    pairs.push((
                        e.get("old_string").and_then(Value::as_str).unwrap_or_default(),
                        e.get("new_string").and_then(Value::as_str).unwrap_or_default(),
                    ));
                }
            } else {
                pairs.push((s("old_string").unwrap_or_default(), s("new_string").unwrap_or_default()));
            }
            let diff = pairs
                .iter()
                .map(|(old, new)| {
                    let mut part = prefixed_lines(old, '-');
                    let added = prefixed_lines(new, '+');
                    if !part.is_empty() && !added.is_empty() {
                        part.push('\n');
                    }
                    part.push_str(&added);
                    part
                })
                .collect::<Vec<_>>()
                .join("\n");
            edit_spec(name, path, diff)
        }
        "NotebookEdit" => {
            let path = path_of("notebook_path").unwrap_or_default();
            edit_spec(name, path, prefixed_lines(s("new_source").unwrap_or_default(), '+'))
        }
        _ => {
            let detail = input.to_string();
            let title = match mcp_parts(name) {
                Some((server, tool)) => crate::host::phone_use::mcp_title(server, tool, input),
                None => name.to_owned(),
            };
            ToolSpec {
                detail: Some(api::cut(&detail, api::MAX_TOOL_DETAIL).to_owned()),
                path: if name == "Read" { path_of("file_path") } else { None },
                ..ToolSpec::other(name, &title, tool_class(name))
            }
        }
    }
}

/// The plan in a `TodoWrite` call's input.
pub fn todo_plan(name: &str, input: &Value) -> Option<Vec<api::PlanStep>> {
    if name != "TodoWrite" {
        return None;
    }
    let todos = input.get("todos")?.as_array()?;
    Some(plan_of(todos.iter().map(|t| {
        (
            t.get("content").and_then(Value::as_str).unwrap_or_default(),
            t.get("status").and_then(Value::as_str).unwrap_or_default(),
        )
    })))
}

fn edit_spec(name: &str, path: String, diff: String) -> ToolSpec {
    let verb = if name == "Write" { "Write" } else { "Edit" };
    ToolSpec {
        name: name.into(),
        title: format!("{verb} {path}"),
        detail: Some(diff.clone()),
        kind: ApprovalKind::Edit,
        command: None,
        diff: Some(diff),
        path: Some(path),
        description: None,
        class: ToolClass::Edit,
        group: None,
    }
}
