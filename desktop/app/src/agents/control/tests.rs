// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of what the Agents page controls: models, modes, quick picks,
//! questions, drafts and images.

use g7_agents::api::{self, AgentId, AgentInfo, Can, Mode, ModelInfo};

use super::*;

mod answering;
mod composer;
mod models;
mod modes;
mod picks;

use composer::thread;
use models::claude_exact;

fn model(id: &str, name: &str, efforts: &[&str], default: bool, short: bool) -> ModelInfo {
    ModelInfo {
        id: id.into(),
        name: name.into(),
        note: None,
        default,
        efforts: efforts.iter().map(|e| (*e).to_owned()).collect(),
        default_effort: None,
        images: true,
        short,
        exact: None,
        auto: false,
    }
}

fn claude() -> AgentInfo {
    let mut a = AgentInfo::missing(AgentId::Claude);
    a.installed = true;
    a.signed_in = true;
    a.can = vec![Can::Plan, Can::Questions, Can::Steer, Can::Images, Can::Commands];
    a.models = vec![
        model("default", "Default", &["low", "medium", "high"], true, true),
        model("opus", "Opus", &["low", "medium", "high", "xhigh", "max"], false, true),
        model("sonnet", "Sonnet", &["low", "high"], false, true),
        model("claude-opus-4-7", "Opus 4.7", &[], false, false),
    ];
    a.modes = vec![Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Full];
    a
}

fn codex() -> AgentInfo {
    let mut a = AgentInfo::missing(AgentId::Codex);
    a.can = vec![Can::Questions, Can::Steer, Can::Images];
    let mut first = model("gpt-x", "GPT X", &["low", "medium", "high"], true, false);
    first.default_effort = Some("medium".into());
    a.models = vec![first, model("gpt-y", "GPT Y", &["low"], false, false)];
    // An older Codex: no plan.
    a.modes = vec![Mode::Ask, Mode::Auto, Mode::Full];
    a
}

/// Claude with a model that runs Auto (the default) and one that doesn't.
fn claude_auto() -> AgentInfo {
    let mut a = claude();
    a.models[0].auto = true;
    a.modes = vec![Mode::Auto, Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Full];
    a
}

fn folder_with(modes: &[(AgentId, Mode)]) -> api::Folder {
    api::Folder {
        id: "f000000000001".into(),
        label: "app".into(),
        path: "/home/me/app".into(),
        exists: true,
        added_ms: 1,
        used_ms: 2,
        repo: false,
        mcp: true,
        mcp_seen: Vec::new(),
        checkpoints: true,
        follow_remote: false,
        scripts: Vec::new(),
        phone_scripts: false,
        last_modes: modes
            .iter()
            .map(|(agent, mode)| api::FolderMode { agent: *agent, mode: *mode })
            .collect(),
    }
}
