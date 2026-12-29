// SPDX-License-Identifier: GPL-3.0-or-later
//! The model's row for each row the render crate makes.

use g7_agents_render::{
    Act, Acts, BlockKind, CheckpointWhy, DetailOf, LiveLabel, NoteKind, NoticeKind, Phase, PlanState,
    QuestionState, Row, RowKind, Via,
};
use serde_json::{Value, json};

use super::*;

// ---- Rows ----

/// What a row needs from outside the render crate's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Extra {
    /// The item ended (or was written) then, for "14:36" under an answer.
    pub when_ms: u64,
    /// The host cut the item's text.
    pub truncated: bool,
    /// A code block the user set to wrap.
    pub wrapped: bool,
    /// A block of a plan: drawn inside the plan's card.
    pub in_plan: bool,
    /// The images a user message carries.
    pub images: u8,
    /// A notice that carries Undo (the newest rewind's, while it can be undone).
    pub undo: bool,
    /// Steps left out that are being read.
    pub loading: bool,
}

fn act_word(act: Act) -> &'static str {
    match act {
        Act::Hidden => "",
        Act::On => "on",
        Act::LatestOnly => "latest_only",
        Act::NoRestorePoint => "no_restore_point",
        Act::NotGit => "not_git",
    }
}

/// A notice's wire word, as `Item.notice` carries it.
pub(crate) fn notice_word(notice: NoticeKind) -> &'static str {
    match notice {
        NoticeKind::Rewound => "rewound",
        NoticeKind::EditFromHere => "edit_from_here",
        NoticeKind::FilesRestored => "files_restored",
        NoticeKind::Forked => "forked",
    }
}

/// A notice of a rewind: the one Undo goes on.
pub(crate) fn is_undoable(notice: NoticeKind) -> bool {
    matches!(notice, NoticeKind::Rewound | NoticeKind::EditFromHere | NoticeKind::FilesRestored)
}

fn note_word(note: NoteKind) -> &'static str {
    match note {
        NoteKind::Recording => "recording",
        NoteKind::Missing => "missing",
        NoteKind::Expired => "expired",
        NoteKind::Unrecorded => "unrecorded",
    }
}

fn why_word(why: CheckpointWhy) -> &'static str {
    match why {
        CheckpointWhy::Busy => "busy",
        CheckpointWhy::Slow => "slow",
        CheckpointWhy::Large => "large",
        CheckpointWhy::Refused => "refused",
        CheckpointWhy::Off => "off",
        CheckpointWhy::Before => "before",
    }
}

fn set_acts(m: &mut ModelRow, acts: &Acts) {
    m.set_text(Role::ActFork, act_word(acts.fork));
    m.set_text(Role::ActRewind, act_word(acts.rewind));
    m.set_text(Role::ActEdit, act_word(acts.edit));
    m.set_text(Role::ActRestore, act_word(acts.restore));
}

/// The files a rewind left as they were, under its notice (`left:<item
/// id>`): each path with the reason in the app's words.
pub(crate) fn left_row(item_id: &str, turn: u32, depth: u8, left: &[(String, String)]) -> ModelRow {
    let mut m = ModelRow::new();
    m.set_text(Role::Key, format!("left:{item_id}"));
    m.set_text(Role::Kind, "left");
    m.set_text(Role::View, "left");
    m.set_int(Role::Turn, turn);
    m.set_int(Role::Depth, depth);
    m.set_text(Role::ItemId, item_id);
    let files: Vec<Value> = left.iter().map(|(path, why)| json!({ "path": path, "why": why })).collect();
    m.set_text(Role::Files, Value::Array(files).to_string());
    m.set_int(Role::Count, left.len());
    m
}

fn plan_state_word(state: PlanState) -> &'static str {
    match state {
        PlanState::Proposed => "proposed",
        PlanState::Implemented => "implemented",
        PlanState::Replaced => "replaced",
    }
}

fn question_state_word(state: QuestionState) -> &'static str {
    match state {
        QuestionState::Asked => "asked",
        QuestionState::Answered => "answered",
        QuestionState::Dismissed => "dismissed",
        QuestionState::Expired => "expired",
    }
}

/// The foot of a plan's card (`pf:<item id>`), after its last block shown:
/// "Show the whole plan", Change the plan and Implement. The page decides
/// which of them it offers.
pub(crate) fn plan_foot(
    item_id: &str,
    state: PlanState,
    more: u16,
    open: bool,
    turn: u32,
    depth: u8,
) -> ModelRow {
    let mut m = ModelRow::new();
    m.set_text(Role::Key, format!("pf:{item_id}"));
    m.set_text(Role::Kind, "plan_foot");
    m.set_text(Role::View, "plan_foot");
    m.set_int(Role::Turn, turn);
    m.set_int(Role::Depth, depth);
    m.set_text(Role::ItemId, item_id);
    m.set_text(Role::Status, plan_state_word(state));
    m.set_text(Role::PlanPart, "foot");
    m.set_int(Role::More, more);
    m.set_flag(Role::IsOpen, open);
    m
}

/// A row of the render crate as the model shows it. `source` is what Copy
/// takes from a tool line: its whole command. (A whole message is copied by
/// its item, not by a row.)
pub(crate) fn model_row(row: &Row, extra: Extra, source: &str, palette: &CodePalette) -> ModelRow {
    let mut m = ModelRow::new();
    let kind = row.kind.name();
    m.set_text(Role::Key, row.key.clone());
    m.set_text(Role::Kind, kind);
    m.set_text(Role::View, kind);
    m.set_int(Role::Turn, row.turn);
    m.set_int(Role::Depth, row.depth);
    m.set_text(Role::ItemId, row.item_id.clone());
    match &row.kind {
        RowKind::User { text, from, deny_of, via } => {
            m.set_text(Role::Text, text.clone());
            m.set_text(Role::From, from.clone());
            m.set_flag(Role::DenyOf, *deny_of);
            m.set_text(
                Role::Via,
                match via {
                    Via::Turn => "",
                    Via::Steer => "steer",
                    Via::Queue => "queue",
                },
            );
            m.set_int(Role::Images, extra.images);
            m.copy = text.clone();
        }
        RowKind::Block { block, index: _, last, phase } => {
            if extra.in_plan {
                m.set_text(Role::PlanPart, "body");
            }
            let (word, level) = block_word(block.kind);
            let (marker, number) = marker_word(block.marker);
            m.set_text(Role::BlockKind, word);
            // A heading's level; a list item's nesting.
            m.set_int(Role::Level, if block.kind == BlockKind::ListItem { block.depth } else { level });
            m.set_int(Role::Quote, block.quote);
            m.set_text(Role::Marker, marker);
            m.set_int(Role::MarkerNumber, number);
            m.set_flag(Role::Open, block.open);
            m.set_flag(Role::Streaming, block.open);
            m.set_flag(Role::Last, *last);
            m.set_text(
                Role::Phase,
                match phase {
                    Some(Phase::Interim) => "interim",
                    Some(Phase::Final) => "final",
                    None => "",
                },
            );
            if *last {
                m.set_real(Role::WhenMs, extra.when_ms);
                m.set_flag(Role::Truncated, extra.truncated);
            }
            match block.kind {
                BlockKind::Code => {
                    m.set_text(Role::View, "code");
                    m.set_text(Role::Text, block.text.strip_suffix('\n').unwrap_or(&block.text));
                    m.set_text(Role::Styled, code_markup(block, palette));
                    m.set_text(Role::Lang, block.lang.clone());
                    m.set_flag(Role::Wrapped, extra.wrapped);
                    let lines = if block.lines.is_empty() {
                        block.text.trim_end_matches('\n').split('\n').count()
                    } else {
                        block.lines.len()
                    };
                    m.set_int(Role::Lines, lines);
                    m.copy = m.text(Role::Text).to_owned();
                }
                BlockKind::Table => {
                    m.set_text(Role::View, "table");
                    if let Some(table) = &block.table {
                        let mut links = Vec::new();
                        let cells: Vec<Value> = table
                            .cells
                            .iter()
                            .map(|cell| {
                                json!({
                                    "styled": styled(&cell.text, &cell.spans, &mut links, palette),
                                    "header": cell.header,
                                })
                            })
                            .collect();
                        let align: Vec<&str> = table.align.iter().map(|a| align_word(*a)).collect();
                        let json = json!({
                            "columns": table.columns,
                            "align": align,
                            "more": table.more_rows,
                            "cells": cells,
                        });
                        m.set_text(Role::Table, json.to_string());
                        m.links = links;
                    }
                }
                _ => {
                    m.set_text(Role::Text, block.text.clone());
                    let mut links = Vec::new();
                    m.set_text(Role::Styled, styled(&block.text, &block.spans, &mut links, palette));
                    m.links = links;
                }
            }
            if m.copy.is_empty() {
                m.copy = block.text.clone();
            }
        }
        RowKind::Tool { label, status, has_detail, has_output, open, adds, dels, ms } => {
            let json =
                json!({ "class": class_word(label.class), "object": label.object, "more": label.more });
            m.set_text(Role::Label, json.to_string());
            m.set_text(Role::Text, label.object.clone());
            // The target as the crate tokenized it: a command as shell, a path as folder and name.
            let mut styled = String::new();
            code_text(&label.object, &label.toks, palette, &mut styled);
            m.set_text(Role::Styled, styled);
            m.set_text(Role::Status, status_word(*status));
            m.set_flag(Role::HasDetail, *has_detail);
            m.set_flag(Role::HasOutput, *has_output);
            m.set_flag(Role::IsOpen, *open);
            m.set_int(Role::Adds, *adds);
            m.set_int(Role::Dels, *dels);
            m.set_real(Role::Ms, *ms);
            m.copy = source.to_owned();
        }
        RowKind::Detail { of } => match of {
            DetailOf::Command { text, lines } => {
                m.set_text(Role::DetailKind, "command");
                m.set_text(Role::Text, text.clone());
                m.set_text(Role::Styled, lines_markup(lines, palette));
                m.copy = text.clone();
            }
            DetailOf::Diff { doc, edit, edits } => {
                m.set_text(Role::DetailKind, "diff");
                m.set_text(Role::Diff, diff_json(doc, INLINE_DIFF_ROWS, palette).to_string());
                m.set_int(Role::Edit, *edit);
                m.set_int(Role::Edits, *edits);
                m.set_int(Role::Adds, doc.adds);
                m.set_int(Role::Dels, doc.dels);
            }
            DetailOf::Output { text, cut, lines } => {
                m.set_text(Role::DetailKind, "output");
                m.set_text(Role::Text, text.clone());
                // Error, warning and pass lines marked; none marked: plain.
                m.set_text(Role::Styled, lines_markup(lines, palette));
                m.set_flag(Role::Cut, *cut);
                m.copy = text.clone();
            }
        },
        RowKind::Group { summary, count, failed, open } => {
            m.set_text(Role::Summary, summary_json(summary).to_string());
            m.set_int(Role::Count, *count);
            m.set_flag(Role::Failed, *failed);
            m.set_flag(Role::IsOpen, *open);
        }
        RowKind::Thought { preview, count, has_text, open } => {
            m.set_text(Role::Text, preview.clone());
            m.set_int(Role::Count, *count);
            m.set_flag(Role::HasText, *has_text);
            m.set_flag(Role::IsOpen, *open);
        }
        RowKind::Fold { worked_ms, hidden, open, left: _ } => {
            m.set_real(Role::WorkedMs, *worked_ms);
            m.set_int(Role::Hidden, *hidden);
            m.set_flag(Role::IsOpen, *open);
        }
        RowKind::LeftOut { steps, from: _ } => {
            m.set_int(Role::Count, *steps);
            m.set_flag(Role::Loading, extra.loading);
        }
        RowKind::Changes { files, adds, dels, more, recorded, left: _ } => {
            let files: Vec<Value> = files
                .iter()
                .map(|f| json!({ "path": f.path, "adds": f.adds, "dels": f.dels, "open": f.open }))
                .collect();
            m.set_text(Role::Files, Value::Array(files).to_string());
            m.set_int(Role::Adds, *adds);
            m.set_int(Role::Dels, *dels);
            m.set_int(Role::More, *more);
            m.set_flag(Role::Recorded, *recorded);
        }
        RowKind::ChangesNote { note, why, count } => {
            m.set_text(Role::Note, note_word(*note));
            m.set_text(Role::Why, why.map_or("", why_word));
            m.set_int(Role::Count, *count);
        }
        RowKind::Mark { kind, by } => {
            m.set_text(Role::MarkKind, mark_word(*kind));
            m.set_text(Role::By, by.clone());
        }
        RowKind::Notice { text, notice } => {
            m.set_text(Role::Text, text.clone());
            m.set_text(Role::Notice, notice.map_or("", notice_word));
            m.set_flag(Role::Undo, extra.undo && notice.is_some_and(is_undoable));
            m.copy = text.clone();
        }
        RowKind::Plan { state, shown, more, open } => {
            m.set_text(Role::Status, plan_state_word(*state));
            m.set_text(Role::PlanPart, "head");
            m.set_int(Role::Count, *shown);
            m.set_int(Role::More, *more);
            m.set_flag(Role::IsOpen, *open);
        }
        RowKind::Question { state, count, by, has_text, open } => {
            m.set_text(Role::Status, question_state_word(*state));
            m.set_int(Role::Count, *count);
            m.set_text(Role::By, by.clone());
            m.set_flag(Role::HasText, *has_text);
            m.set_flag(Role::IsOpen, *open);
        }
        RowKind::Live { label, thought, since_ms } => {
            m.set_text(
                Role::LiveLabel,
                match label {
                    LiveLabel::Starting => "starting",
                    LiveLabel::Thinking => "thinking",
                },
            );
            m.set_text(Role::Text, thought.clone());
            m.set_real(Role::SinceMs, *since_ms);
        }
    }
    set_acts(&mut m, &row.acts);
    m
}
