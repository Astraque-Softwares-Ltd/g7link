// SPDX-License-Identifier: MPL-2.0
//! Agents: exporting a thread or a session.

use serde::{Deserialize, Serialize};

use super::agent;
use super::agent_text::{clean_agent_text, is_bidi_control, is_valid_agent_id};

/// The `agent/export` stream: one thread or session as Markdown per stream
/// (`docs/protocol/agents.md` §4).
pub mod agent_export {
    pub const SERVICE: &str = "agent";
    pub const OP: &str = "export";
    pub const VERSION: u32 = 1;
}

/// Body of `agent.export`: the thread or the session to export, exactly one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentExportRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl AgentExportRequest {
    pub fn is_valid(&self) -> bool {
        match (&self.thread, &self.session) {
            (Some(id), None) | (None, Some(id)) => is_valid_agent_id(id),
            _ => false,
        }
    }

    /// It names a session (§3), which needs `agent_sessions` too.
    pub fn is_session(&self) -> bool {
        self.session.is_some()
    }
}

/// Body of `agent.export.meta`: how many bytes of Markdown follow on the
/// stream, whether items were left out to fit, and a name to save it as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentExportMeta {
    pub length: u64,
    #[serde(default)]
    pub truncated: bool,
    pub file_name: String,
}

impl AgentExportMeta {
    pub fn is_valid(&self) -> bool {
        self.length <= agent::MAX_EXPORT_BYTES as u64 && is_export_file_name(&self.file_name)
    }
}

/// Whether `name` can be an export's file name: 1 to 128 bytes of
/// `[A-Za-z0-9._-]`, not starting with a dot.
pub fn is_export_file_name(name: &str) -> bool {
    (1..=agent::MAX_EXPORT_NAME_BYTES).contains(&name.len())
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `name` made an export file name: other characters become `-`, leading
/// dots go, and it's cut to fit; `transcript.md` when nothing is left.
pub fn clean_export_file_name(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect();
    let mut name = mapped.trim_start_matches('.').to_owned();
    name.truncate(agent::MAX_EXPORT_NAME_BYTES);
    if name.is_empty() { "transcript.md".to_owned() } else { name }
}

/// An export's Markdown without control characters other than newline and
/// tab and without bidi controls, cut to [`agent::MAX_EXPORT_BYTES`]; and
/// whether it was cut.
pub fn clean_agent_export(text: String) -> (String, bool) {
    let clean = !text.chars().any(|c| is_bidi_control(c) || (c.is_control() && !matches!(c, '\n' | '\t')));
    if clean && text.len() <= agent::MAX_EXPORT_BYTES {
        return (text, false);
    }
    clean_agent_text(&text, true, agent::MAX_EXPORT_BYTES)
}
