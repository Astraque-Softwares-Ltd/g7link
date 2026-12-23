// SPDX-License-Identifier: GPL-3.0-or-later
//! The page's words for what a row shows: classes, states, marks, blocks.

use g7_agents_render::{Align, BlockKind, MarkKind, Marker, RowStatus, Summary, ToolClass};
use serde_json::{Value, json};

// ---- Words ----

pub(super) fn class_word(class: ToolClass) -> &'static str {
    match class {
        ToolClass::Command => "command",
        ToolClass::Edit => "edit",
        ToolClass::Read => "read",
        ToolClass::Search => "search",
        ToolClass::Web => "web",
        ToolClass::Mcp => "mcp",
        ToolClass::Agent => "agent",
        ToolClass::Tasks => "tasks",
        ToolClass::Other => "other",
        ToolClass::Plan => "plan",
    }
}

pub(super) fn status_word(status: RowStatus) -> &'static str {
    match status {
        RowStatus::Running => "running",
        RowStatus::Asking => "asking",
        RowStatus::Ok => "ok",
        RowStatus::Failed => "failed",
        RowStatus::Denied => "denied",
        RowStatus::Stopped => "stopped",
    }
}

pub(super) fn mark_word(kind: MarkKind) -> &'static str {
    match kind {
        MarkKind::Waiting => "waiting",
        MarkKind::Held => "held",
        MarkKind::Allowed => "allowed",
        MarkKind::Denied => "denied",
        MarkKind::Expired => "expired",
        MarkKind::Cancelled => "cancelled",
        MarkKind::Rule => "rule",
        MarkKind::Reviewed => "reviewed",
    }
}

pub(crate) fn block_word(kind: BlockKind) -> (&'static str, u8) {
    match kind {
        BlockKind::Paragraph => ("paragraph", 0),
        BlockKind::Heading(level) => ("heading", level),
        BlockKind::ListItem => ("item", 0),
        BlockKind::Code => ("code", 0),
        BlockKind::Table => ("table", 0),
        BlockKind::Rule => ("rule", 0),
        BlockKind::Alert(kind) => (
            match kind {
                g7_agents_render::AlertKind::Note => "note",
                g7_agents_render::AlertKind::Tip => "tip",
                g7_agents_render::AlertKind::Important => "important",
                g7_agents_render::AlertKind::Warning => "warning",
                g7_agents_render::AlertKind::Caution => "caution",
            },
            0,
        ),
    }
}

pub(crate) fn marker_word(marker: Marker) -> (&'static str, u32) {
    match marker {
        Marker::None => ("", 0),
        Marker::Bullet => ("bullet", 0),
        Marker::Number(n) => ("number", n),
        Marker::Todo => ("todo", 0),
        Marker::Done => ("done", 0),
    }
}

pub(super) fn align_word(align: Align) -> &'static str {
    match align {
        Align::None => "",
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}

pub(super) fn summary_json(summary: &Summary) -> Value {
    let clause = |c: &g7_agents_render::Clause| json!({ "class": class_word(c.class), "count": c.count });
    json!({
        "first": clause(&summary.first),
        "second": summary.second.as_ref().map(clause),
        "others": summary.others,
    })
}
