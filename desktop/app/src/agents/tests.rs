// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of the bridge: what the page shows, what phones get, and the
//! connection to a fake host.

use g7_agents::api::{
    self, AgentId, Approval, ApprovalKind, Folder, Item, ItemKind, Mode, Origin, Question, Session,
    SessionSource, SessionState, State, ThreadError, ThreadInfo, Tool, ToolStatus,
};

use super::*;

mod asks;
mod host;
mod page;
mod phones;
mod timeline;
mod whole_chats;

fn folder(id: &str, exists: bool) -> Folder {
    Folder {
        id: id.into(),
        label: "g7linux".into(),
        path: "/home/me/Code/g7linux".into(),
        exists,
        added_ms: 1,
        used_ms: 0,
        repo: false,
        mcp: true,
        mcp_seen: vec![api::FolderMcp { agent: AgentId::Claude, names: vec!["github".into()] }],
        checkpoints: true,
        follow_remote: false,
        scripts: Vec::new(),
        phone_scripts: false,
        last_modes: Vec::new(),
    }
}

fn info(origin: Origin) -> ThreadInfo {
    ThreadInfo {
        id: "0123456789abcdef0123456789abcdef".into(),
        agent: AgentId::Codex,
        folder_id: "f0123456789ab".into(),
        folder_label: "g7linux".into(),
        title: "Fix the build".into(),
        state: State::Waiting,
        mode: Mode::Ask,
        origin,
        created_ms: 1,
        updated_ms: 2,
        last_seq: 3,
        pending: 1,
        summary: None,
        error: Some(ThreadError { code: "usage_limit".into(), message: "Usage limit reached".into() }),
        native_id: Some("native".into()),
        step: Some("Run command".into()),
        plan: Some(vec![api::PlanStep { text: "Reproduce it".into(), status: api::PlanStatus::InProgress }]),
        state_since_ms: 5,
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

fn a_session(state: SessionState, guess: bool) -> Session {
    Session {
        id: format!("sc{}", "ab".repeat(16)),
        agent: AgentId::Claude,
        title: "Fix the login test".into(),
        cwd: "/home/me/code/app".into(),
        folder_id: Some("f0123456789ab".into()),
        folder_label: "app".into(),
        state,
        state_guess: guess,
        state_since_ms: 7,
        waiting_for: Some("permission prompt".into()),
        source: SessionSource::Terminal,
        open: true,
        updated_ms: 9,
        last_seq: 64,
        step: Some("Run command".into()),
        summary: None,
        can_continue: false,
        blocked: Some(api::ContinueBlock::Open),
        limit: None,
    }
}

fn text_item(seq: u64, rev: u32, text: &str) -> Item {
    Item { rev, text: Some(text.into()), ..Item::new(seq, format!("i{seq}"), ItemKind::Assistant, 1) }
}

fn a_tool(name: &str, title: &str, detail: &str, status: ToolStatus) -> Tool {
    Tool {
        name: name.into(),
        title: title.into(),
        detail: Some(detail.into()),
        status,
        output: None,
        class: None,
        path: None,
        by_rule: false,
        review: None,
    }
}

fn tool_item(seq: u64, name: &str, title: &str, detail: &str) -> Item {
    Item {
        rev: 1,
        tool: Some(a_tool(name, title, detail, ToolStatus::Ok)),
        ..Item::new(seq, format!("t{seq}"), ItemKind::Tool, seq)
    }
}

fn entry(item: &Item) -> Entry {
    Entry::from_item(item)
}

fn command_ask(token: &str, command: &str, created_ms: u64) -> Approval {
    Approval {
        token: token.into(),
        thread_id: "0123456789abcdef0123456789abcdef".into(),
        kind: ApprovalKind::Command,
        title: "Run command".into(),
        command: Some(command.into()),
        diff: None,
        path: None,
        reason: Some("To check the types.".into()),
        truncated: false,
        can_allow_thread: true,
        created_ms,
        expires_ms: created_ms + 7_200_000,
        item_id: Some(format!("toolu_{token}")),
        deny_stops: false,
        phone: None,
    }
}

fn a_question(token: &str, created_ms: u64, other: bool) -> Question {
    Question {
        token: token.into(),
        thread_id: "0123456789abcdef0123456789abcdef".into(),
        item_id: format!("q{token}"),
        secret: false,
        asks: vec![api::Ask {
            id: "0".into(),
            header: "Test runner".into(),
            text: "Which `cargo` command?".into(),
            multi: false,
            other,
            secret: false,
            options: vec![
                api::AskOption { label: "`cargo test`".into(), note: None },
                api::AskOption { label: "nextest".into(), note: Some("Faster".into()) },
            ],
        }],
        created_ms,
        expires_ms: created_ms + api::QUESTION_LIFETIME_MS,
    }
}
