// SPDX-License-Identifier: MPL-2.0
//! A diff as files and rows.

use g7_agents_render as render;

// ---- Diff ----

/// An edit read as a diff: its files, their rows, and the totals.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentDiffDoc {
    pub files: Vec<AgentDiffFile>,
    pub adds: u32,
    pub dels: u32,
    /// Rows were left out.
    pub more: bool,
}

quiet_debug!(AgentDiffDoc { files, adds, dels, more });

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentDiffFile {
    /// Empty when the diff named no file.
    pub path: String,
    pub adds: u32,
    pub dels: u32,
    pub rows: Vec<AgentDiffRow>,
    /// What its rows don't show: "Binary file", or that it was cut short
    /// ("Showing the first 1 MB"). Null when they show it all.
    #[uniffi(default = None)]
    pub note: Option<AgentDiffNote>,
}

quiet_debug!(AgentDiffFile { adds, dels, rows, note });

/// What a diff file's rows don't show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentDiffNote {
    /// Git called it binary: no rows ("Binary file").
    Binary,
    /// Its text stops short ("Showing the first 1 MB").
    Truncated,
}

impl From<render::DiffNote> for AgentDiffNote {
    fn from(note: render::DiffNote) -> Self {
        match note {
            render::DiffNote::Binary => Self::Binary,
            render::DiffNote::Truncated => Self::Truncated,
        }
    }
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentDiffRow {
    pub kind: AgentDiffKind,
    /// Line numbers; 0 for none.
    pub old_no: u32,
    pub new_no: u32,
    pub text: String,
    /// The words that changed within the line.
    pub marks: Vec<AgentDiffMark>,
}

quiet_debug!(AgentDiffRow { kind, old_no, new_no, marks });

/// A changed range within a diff row's text, in UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentDiffMark {
    pub start: u32,
    pub len: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentDiffKind {
    Hunk,
    Context,
    Add,
    Del,
}

impl From<render::DiffDoc> for AgentDiffDoc {
    fn from(doc: render::DiffDoc) -> Self {
        AgentDiffDoc {
            files: doc
                .files
                .into_iter()
                .map(|file| AgentDiffFile {
                    path: file.path,
                    adds: file.adds,
                    dels: file.dels,
                    rows: file.rows.into_iter().map(Into::into).collect(),
                    note: file.note.map(Into::into),
                })
                .collect(),
            adds: doc.adds,
            dels: doc.dels,
            more: doc.more,
        }
    }
}

impl From<render::DiffRow> for AgentDiffRow {
    fn from(row: render::DiffRow) -> Self {
        AgentDiffRow {
            kind: match row.kind {
                render::DiffKind::Hunk => AgentDiffKind::Hunk,
                render::DiffKind::Context => AgentDiffKind::Context,
                render::DiffKind::Add => AgentDiffKind::Add,
                render::DiffKind::Del => AgentDiffKind::Del,
            },
            old_no: row.old_no,
            new_no: row.new_no,
            text: row.text,
            marks: row.marks.into_iter().map(|(start, len)| AgentDiffMark { start, len }).collect(),
        }
    }
}

/// An edit's text read as a diff, for the request sheet and the full-screen
/// diff: a git diff, a hunk list, or lines that start with `+`, `-` or a
/// space. Line numbers are 0 when the text has no hunk headers.
#[uniffi::export]
pub fn agent_diff(text: String) -> AgentDiffDoc {
    render::diff(&text).into()
}
