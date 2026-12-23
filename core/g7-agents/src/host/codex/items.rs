// SPDX-License-Identifier: MPL-2.0
//! Codex's items read into steps: commands, files and automatic reviews.

use std::path::Path;

use serde_json::Value;

use crate::api::{self, ApprovalKind, Phase, ReviewStatus, ToolClass, ToolReview};
use crate::host::agents::{ToolSpec, display_path, file_diff};

/// Codex's `phase` of an agent message.
pub(super) fn phase_of(item: &Value) -> Option<Phase> {
    match s(item, "phase") {
        Some("commentary") => Some(Phase::Interim),
        Some("final_answer") => Some(Phase::Final),
        _ => None,
    }
}

/// A reasoning item's summary as text: its entries, each a string or an
/// object with a string `text`, a blank line between them.
pub(super) fn summary_text(item: &Value) -> String {
    let Some(entries) = item.get("summary").and_then(Value::as_array) else { return String::new() };
    entries
        .iter()
        .filter_map(|e| e.as_str().or_else(|| s(e, "text")))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(super) fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// The command shown for a `commandExecution` item or approval: `command`,
/// what runs, without the shell Codex runs it in. Its `commandActions` are
/// only Codex's summary of it, so they're never shown in its place.
pub(super) fn command_text(v: &Value) -> String {
    let command = s(v, "command").unwrap_or_default();
    shell_script(command).unwrap_or_else(|| command.to_owned())
}

/// The script of a command that is a system shell running just that
/// (`/bin/bash -lc '…'`); `None` for anything else, shown whole.
fn shell_script(command: &str) -> Option<String> {
    let words = shell_words(command)?;
    let [shell, flag, script] = words.as_slice() else { return None };
    let name = ["/usr/bin/", "/bin/"].iter().find_map(|dir| shell.strip_prefix(dir)).unwrap_or(shell);
    let wrapper = matches!(name, "bash" | "sh" | "zsh") && matches!(flag.as_str(), "-c" | "-lc");
    (wrapper && !script.trim().is_empty()).then(|| script.clone())
}

/// The words a POSIX shell reads in `line`; `None` when it would do more than
/// read words (an operator, an expansion, a comment) or a quote isn't closed.
fn shell_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '$' | '`' => return None,
                        '\\' => match chars.next()? {
                            c @ ('$' | '`' | '"' | '\\') => word.push(c),
                            '\n' => {}
                            c => word.extend(['\\', c]),
                        },
                        c => word.push(c),
                    }
                }
            }
            '\\' => match chars.next()? {
                '\n' => {}
                c => word.get_or_insert_default().push(c),
            },
            c if c.is_alphanumeric() || "-_./:,+@%=".contains(c) => word.get_or_insert_default().push(c),
            _ => return None,
        }
    }
    words.extend(word);
    Some(words)
}

/// A finished automatic review (`item/autoApprovalReview/completed`, marked
/// UNSTABLE in Codex's schema): `None` unless it has a status we know and
/// that isn't still running. The risk is kept only as a short plain word.
pub(super) fn auto_review(params: &Value) -> Option<ToolReview> {
    let review = params.get("review")?;
    let status = match s(review, "status")? {
        "approved" => ReviewStatus::Approved,
        "denied" => ReviewStatus::Denied,
        "timedOut" => ReviewStatus::TimedOut,
        "aborted" => ReviewStatus::Aborted,
        _ => return None,
    };
    let risk = s(review, "riskLevel").map(str::trim).filter(|w| {
        !w.is_empty()
            && w.len() <= api::MAX_REVIEW_WORD
            && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    let rationale = s(review, "rationale")
        .map(|r| api::clean_cut(r.trim(), api::MAX_REVIEW_RATIONALE).0)
        .filter(|r| !r.is_empty());
    Some(ToolReview { status, risk: risk.map(str::to_owned), rationale })
}

pub(super) fn command_tool(item: &Value) -> ToolSpec {
    let command = command_text(item);
    ToolSpec {
        name: "shell".into(),
        title: "Run command".into(),
        detail: Some(command.clone()),
        kind: ApprovalKind::Command,
        command: Some(command),
        diff: None,
        path: None,
        description: None,
        class: ToolClass::Command,
        group: None,
    }
}

/// A `fileChange` item as a step; whether it changes one file.
pub(super) fn file_tool(item: &Value, cwd: &Path) -> (ToolSpec, bool) {
    let changes = item.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut detail = String::new();
    let mut paths = Vec::new();
    for change in &changes {
        let path = display_path(s(change, "path").unwrap_or_default(), cwd);
        let kind = change.get("kind").and_then(|k| s(k, "type")).unwrap_or("update");
        let moved = change.get("kind").and_then(|k| s(k, "move_path")).map(|m| display_path(m, cwd));
        if !detail.is_empty() {
            detail.push('\n');
        }
        detail.push_str(&file_diff(&path, kind, moved.as_deref(), s(change, "diff").unwrap_or_default()));
        paths.push(path);
    }
    let single = paths.len() == 1;
    let spec = ToolSpec {
        name: "apply_patch".into(),
        title: "Edit files".into(),
        detail: Some(detail.clone()),
        kind: ApprovalKind::Edit,
        command: None,
        diff: Some(detail),
        path: paths.into_iter().next(),
        description: None,
        class: ToolClass::Edit,
        group: None,
    };
    (spec, single)
}
