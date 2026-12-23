// SPDX-License-Identifier: GPL-3.0-or-later
//! The diff of a turn, of the whole thread or of a pull request.

use g7_agents::api::{self, FileStatus, TurnFile, TurnFilesResult};
use g7_agents_render as render;
use serde_json::{Value, json};

use crate::agents::{rows, source::QuoteRow, word};

// ---- The diff ----

/// The patch of the file the diff shows.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Patch {
    pub path: String,
    pub loading: bool,
    pub failed: bool,
    pub binary: bool,
    pub truncated: bool,
    /// The file's rows, as the page's diff view reads them (JSON).
    pub doc: String,
    /// The same rows as plain text, for a quote of the lines picked.
    pub rows: Vec<QuoteRow>,
}

/// A pull request's diff (phase 6, §X6.6): its files come from the
/// detail, each file's patch from `pr.diff`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct PrScope {
    pub repo: String,
    pub number: u32,
}

/// The diff of a turn, or of the whole thread.
#[derive(Debug, Default)]
pub(crate) struct Diff {
    pub thread_id: String,
    /// The diff's "Pull request" scope: no turn, no other scope.
    pub pr: Option<PrScope>,
    /// The turn the Changes row belongs to (0: none, for a diff of
    /// what isn't committed in a thread without turns).
    pub turn: u32,
    /// What isn't committed yet, from the folder's status (§SC3.3).
    pub uncommitted: bool,
    /// The file to show first once the list is read ("" for the first).
    pub want: String,
    /// What "Whole thread" covers, when anything is recorded.
    pub whole: Option<(u32, u32)>,
    pub scope_whole: bool,
    /// Counts reads of the file list: only the newest is shown.
    pub seq: u64,
    pub loading: bool,
    /// The host can't give it (a turn in the range isn't recorded).
    pub unavailable: bool,
    pub files: Vec<TurnFile>,
    /// Files changed in all (the list may hold fewer).
    pub total: u32,
    pub more: bool,
    pub adds: u32,
    pub dels: u32,
    pub selected: usize,
    /// Counts reads of a patch: only the newest is shown.
    pub patch_seq: u64,
    pub patch: Patch,
}

impl Diff {
    pub fn range(&self) -> api::TurnRange {
        match (self.scope_whole, self.whole) {
            (true, Some((from, to))) if from < to => api::TurnRange::Span { from, to },
            (true, Some((_, to))) => api::TurnRange::One(to),
            _ => api::TurnRange::One(self.turn),
        }
    }

    /// The list for `seq` arrived; false when a newer read replaced it.
    pub fn listed(&mut self, seq: u64, result: Option<TurnFilesResult>, total: u32) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        match result {
            Some(r) => {
                self.total = total.max(r.files.len() as u32);
                self.more = r.more;
                self.adds = r.adds;
                self.dels = r.dels;
                self.files = r.files;
                self.unavailable = false;
            }
            None => {
                self.files.clear();
                self.unavailable = true;
            }
        }
        let want = std::mem::take(&mut self.want);
        self.selected = self.files.iter().position(|f| f.path == want).unwrap_or(0);
        self.patch = Patch::default();
        true
    }

    /// The file to read next: the selected one, when it has text to show.
    pub fn wants_patch(&self) -> Option<&TurnFile> {
        self.files.get(self.selected).filter(|f| f.status != FileStatus::Unrecorded && !f.binary)
    }

    /// Moves to file `index` (wrapping with `by` when stepping); true when it moved.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.files.len() || (index == self.selected && !self.patch.path.is_empty()) {
            return false;
        }
        self.selected = index;
        self.patch = Patch::default();
        true
    }

    pub fn step(&mut self, by: i32) -> bool {
        let len = self.files.len();
        if len == 0 {
            return false;
        }
        let len_i = i64::try_from(len).unwrap_or(i64::MAX);
        let at = (i64::try_from(self.selected).unwrap_or(0) + i64::from(by)).rem_euclid(len_i);
        self.select(usize::try_from(at).unwrap_or(0))
    }

    pub fn json(&self) -> Value {
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|f| {
                json!({
                    "path": f.path,
                    "from": f.from.clone().unwrap_or_default(),
                    "status": word(&f.status),
                    "adds": f.adds,
                    "dels": f.dels,
                    "binary": f.binary,
                })
            })
            .collect();
        let selected = self.files.get(self.selected);
        let scope = if self.pr.is_some() {
            "pr"
        } else if self.uncommitted {
            "uncommitted"
        } else if self.scope_whole {
            "thread"
        } else {
            "turn"
        };
        json!({
            "turn": self.turn,
            "scope": scope,
            "canWhole": self.whole.is_some() && self.pr.is_none(),
            "canTurn": self.turn > 0 && self.pr.is_none(),
            "pr": self.pr.as_ref().map_or(0, |p| p.number),
            "loading": self.loading,
            "unavailable": self.unavailable,
            "files": files,
            "more": (self.total as usize).saturating_sub(self.files.len()),
            "adds": self.adds,
            "dels": self.dels,
            "selected": self.selected,
            "patch": {
                "path": self.patch.path,
                "loading": self.patch.loading,
                "failed": self.patch.failed,
                "binary": self.patch.binary || selected.is_some_and(|f| f.binary),
                "truncated": self.patch.truncated,
                "unrecorded": selected.is_some_and(|f| f.status == FileStatus::Unrecorded),
                "doc": self.patch.doc,
            },
        })
    }
}

/// A file's patch pages put together into the page's diff rows, on a worker.
pub(crate) fn patch_doc(text: &str, host_cut: bool, binary: bool, palette: &rows::CodePalette) -> Patch {
    let doc = render::diff(text);
    let truncated =
        host_cut || doc.more || doc.files.iter().any(|f| f.note == Some(render::DiffNote::Truncated));
    let binary = binary || doc.files.iter().any(|f| f.note == Some(render::DiffNote::Binary));
    let quote_rows = doc
        .files
        .first()
        .map(|f| {
            f.rows
                .iter()
                .take(render::bounds::MAX_DIFF_ROWS)
                .map(|r| QuoteRow {
                    old: r.old_no,
                    new: r.new_no,
                    hunk: r.kind == render::DiffKind::Hunk,
                    text: r.text.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    Patch {
        path: String::new(),
        loading: false,
        failed: false,
        binary,
        truncated,
        doc: rows::diff_json(&doc, render::bounds::MAX_DIFF_ROWS, palette).to_string(),
        rows: quote_rows,
    }
}
