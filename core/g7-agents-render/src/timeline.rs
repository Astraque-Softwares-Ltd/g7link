// SPDX-License-Identifier: MPL-2.0
// Parts ported from t3code (MIT); see THIRD-PARTY-T3CODE.md.
//! A thread's items into the rows a client draws: turns that fold behind
//! "Worked for …" once answered, runs of finished tools gathered into one
//! line, thoughts, requests waiting at their tool, plans, questions the
//! agent asked, and the live line. With the host's turns: what each turn
//! changed (from its restore point when there is one), and what may be done
//! from your messages and the final answers.

mod emit;
mod input;
mod rows;
mod shorten;
mod view;

use std::collections::{HashMap, HashSet};

use crate::bounds::{
    CACHE_BYTES, CACHE_ENTRIES, MAX_CHANGED_FILES, MAX_ITEMS_IN, MAX_ROWS_OUT, MAX_SRC_BYTES, clean,
    cut_bytes, sat16,
};
use crate::diff::{DiffDoc, diff};
use crate::highlight::{CodeLine, highlight};
use crate::label::{ToolLabel, tool_label};
use crate::markdown::{Block, Hints, parse};
use crate::output::output_lines;
use crate::stream::{StreamCache, blocks as stream_blocks};
use view::{Emit, Unit, View};

pub(crate) use input::is_shown_tool;
pub use input::{
    Checkpoint, CheckpointWhy, Ctx, ItemIn, ItemKind, Mark, MarkKind, Phase, PlanState, QuestionIn,
    QuestionState, ThreadState, ToolClass, ToolIn, ToolStatus, TurnFileIn, TurnFileStatus, TurnIn, Via,
};
pub use rows::{Act, Acts, DetailOf, FileStat, LiveLabel, NoteKind, NoticeKind, Row, RowKind, RowStatus};
pub use shorten::{LeftOut, meet, shorten, trim, turn_starts};

// ── Changed files ──────────────────────────────────────────────────────────

/// Lines added and removed by one edit tool, per file.
#[derive(Debug, Clone, Default)]
struct EditStat {
    files: Vec<(String, u32, u32)>,
}

/// An edit's lines per file: by the diff's own file names when it has
/// several (`path` is then only the first), else under `path`.
fn edit_stat(tool: &ToolIn<'_>) -> EditStat {
    let doc = diff(tool.detail);
    let path = clean(tool.path);
    if doc.files.len() > 1 || (path.is_empty() && !doc.files.is_empty()) {
        return EditStat { files: doc.files.iter().map(|f| (f.path.clone(), f.adds, f.dels)).collect() };
    }
    EditStat { files: vec![(path.into_owned(), doc.adds, doc.dels)] }
}

fn is_ok_edit(item: &ItemIn<'_>) -> bool {
    item.kind == ItemKind::Tool
        && item.tool.is_some_and(|t| t.class == ToolClass::Edit && t.status == ToolStatus::Ok)
}

/// The files the `Ok` edit tools among `items` changed: per distinct path,
/// lines added and removed, sorted by path and cut to `MAX_CHANGED_FILES`;
/// with the totals over every file and how many files were left out.
pub fn changed_files(items: &[ItemIn<'_>]) -> (Vec<FileStat>, u32, u32, u16) {
    let stats: Vec<EditStat> =
        items.iter().filter(|i| is_ok_edit(i)).filter_map(|i| i.tool.map(|t| edit_stat(&t))).collect();
    let refs: Vec<&EditStat> = stats.iter().collect();
    merge_files(&refs)
}

fn merge_files(stats: &[&EditStat]) -> (Vec<FileStat>, u32, u32, u16) {
    let mut by_path: HashMap<&str, (u32, u32)> = HashMap::new();
    for stat in stats {
        for (path, adds, dels) in &stat.files {
            let e = by_path.entry(path.as_str()).or_default();
            e.0 = e.0.saturating_add(*adds);
            e.1 = e.1.saturating_add(*dels);
        }
    }
    let mut files: Vec<FileStat> = by_path
        .into_iter()
        .map(|(path, (adds, dels))| FileStat { path: path.to_owned(), adds, dels, open: false })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let adds = files.iter().fold(0u32, |n, f| n.saturating_add(f.adds));
    let dels = files.iter().fold(0u32, |n, f| n.saturating_add(f.dels));
    let more = sat16(files.len().saturating_sub(MAX_CHANGED_FILES));
    files.truncate(MAX_CHANGED_FILES);
    (files, adds, dels, more)
}

// ── The timeline ───────────────────────────────────────────────────────────

struct DocEntry {
    rev: u32,
    len: usize,
    streaming: bool,
    /// The hints it was finished with: the extension its untagged code was
    /// guessed with, and the paths its inline code was matched against.
    ext: Option<String>,
    paths: Vec<String>,
    seq: u64,
    bytes: usize,
    blocks: Vec<Block>,
}

/// What a tool's label is made from: (rev, class, title, detail and path
/// lengths).
type LabelKey = (u32, ToolClass, usize, usize, usize);

/// Keeps parsed Markdown and diff counts between calls for one thread.
#[derive(Default)]
pub struct Timeline {
    docs: HashMap<String, DocEntry>,
    doc_bytes: usize,
    streams: HashMap<String, StreamCache>,
    /// Block counts of texts behind a closed fold: (rev, len, count).
    counts: HashMap<String, (u32, usize, usize)>,
    /// Edit tools' line counts: (rev, detail len, stat).
    edits: HashMap<String, (u32, usize, EditStat)>,
    /// Diffs of opened edit tools: (rev, detail len, doc).
    diffs: HashMap<String, (u32, usize, DiffDoc)>,
    /// Tool lines' labels, with their shell or path runs.
    labels: HashMap<String, (LabelKey, ToolLabel)>,
    /// Opened commands' and outputs' lines: (rev, text len, lines).
    commands: HashMap<String, (u32, usize, Vec<CodeLine>)>,
    outputs: HashMap<String, (u32, usize, Vec<CodeLine>)>,
}

impl std::fmt::Debug for Timeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timeline")
            .field("docs", &self.docs.len())
            .field("doc_bytes", &self.doc_bytes)
            .field("streams", &self.streams.len())
            .finish_non_exhaustive()
    }
}

fn doc_bytes(text_len: usize, blocks: &[Block]) -> usize {
    let mut n = text_len + 64;
    for b in blocks {
        n += 96 + b.text.len() + b.spans.len() * 48 + b.spans.iter().map(|s| s.href.len()).sum::<usize>();
        n += b.lines.iter().map(|l| 32 + l.text.len() + l.toks.len() * 8).sum::<usize>();
        if let Some(t) = &b.table {
            n += t.cells.iter().map(|c| 32 + c.text.len() + c.spans.len() * 48).sum::<usize>();
        }
    }
    n
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// The rows for `items` (ascending `seq`) in the state `ctx` describes.
    pub fn rows(&mut self, items: &[ItemIn<'_>], ctx: &Ctx<'_>) -> Vec<Row> {
        let window = &items[items.len().saturating_sub(MAX_ITEMS_IN)..];
        let view = View::new(window, ctx);
        let mut used = HashSet::new();
        let mut out = Emit { tl: self, rows: Vec::new(), count: 0, count_only: false, used: &mut used };
        view.emit_all(&mut out);
        let mut rows = std::mem::take(&mut out.rows);
        if rows.len() > MAX_ROWS_OUT {
            rows.drain(..rows.len() - MAX_ROWS_OUT);
        }
        let present: HashSet<&str> = view.its.iter().map(|i| i.id).collect();
        self.docs.retain(|id, _| present.contains(id.as_str()));
        self.doc_bytes = self.docs.values().map(|e| e.bytes).sum();
        self.streams.retain(|id, _| used.contains(id.as_str()));
        self.counts.retain(|id, _| present.contains(id.as_str()));
        self.edits.retain(|id, _| present.contains(id.as_str()));
        self.diffs.retain(|id, _| used.contains(id.as_str()));
        self.labels.retain(|id, _| present.contains(id.as_str()));
        self.commands.retain(|id, _| used.contains(id.as_str()));
        self.outputs.retain(|id, _| used.contains(id.as_str()));
        rows
    }

    /// Entries and estimated bytes in the parsed-Markdown cache (for tests).
    #[doc(hidden)]
    pub fn cached(&self) -> (usize, usize) {
        (self.docs.len(), self.doc_bytes)
    }

    /// An item's blocks, finished with what its turn says (`hints`).
    fn blocks(&mut self, it: &ItemIn<'_>, hints: Hints<'_>) -> Vec<Block> {
        if let Some(e) = self.docs.get_mut(it.id)
            && e.rev == it.rev
            && e.len == it.text.len()
            && e.streaming == it.streaming
            && e.ext.as_deref() == hints.ext
            && e.paths.iter().map(String::as_str).eq(hints.paths.iter().copied())
        {
            e.seq = it.seq;
            return e.blocks.clone();
        }
        let mut cache = self.streams.remove(it.id).unwrap_or_default();
        let (blocks, _) = stream_blocks(it.text, it.streaming, hints, &mut cache);
        if it.streaming {
            self.streams.insert(it.id.to_owned(), cache);
        }
        let bytes = doc_bytes(it.text.len(), &blocks);
        if let Some(old) = self.docs.insert(
            it.id.to_owned(),
            DocEntry {
                rev: it.rev,
                len: it.text.len(),
                streaming: it.streaming,
                ext: hints.ext.map(str::to_owned),
                paths: hints.paths.iter().map(|p| (*p).to_owned()).collect(),
                seq: it.seq,
                bytes,
                blocks: blocks.clone(),
            },
        ) {
            self.doc_bytes = self.doc_bytes.saturating_sub(old.bytes);
        }
        self.doc_bytes += bytes;
        while self.docs.len() > CACHE_ENTRIES || self.doc_bytes > CACHE_BYTES {
            let Some(oldest) = self.docs.iter().min_by_key(|(_, e)| e.seq).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some(e) = self.docs.remove(&oldest) {
                self.doc_bytes = self.doc_bytes.saturating_sub(e.bytes);
            }
        }
        blocks
    }

    fn block_count(&mut self, it: &ItemIn<'_>) -> usize {
        if let Some(e) = self.docs.get(it.id)
            && e.rev == it.rev
            && e.len == it.text.len()
            && e.streaming == it.streaming
        {
            return e.blocks.len();
        }
        if let Some(&(rev, len, n)) = self.counts.get(it.id)
            && rev == it.rev
            && len == it.text.len()
        {
            return n;
        }
        let text = clean(cut_bytes(it.text, MAX_SRC_BYTES));
        let parsed = parse(&text);
        let n = parsed.blocks.len();
        self.counts.insert(it.id.to_owned(), (it.rev, it.text.len(), n));
        n
    }

    fn edit_stat(&mut self, it: &ItemIn<'_>, tool: &ToolIn<'_>) -> EditStat {
        if let Some((rev, len, stat)) = self.edits.get(it.id)
            && *rev == it.rev
            && *len == tool.detail.len()
        {
            return stat.clone();
        }
        let stat = edit_stat(tool);
        self.edits.insert(it.id.to_owned(), (it.rev, tool.detail.len(), stat.clone()));
        stat
    }

    fn label(&mut self, it: &ItemIn<'_>, tool: &ToolIn<'_>) -> ToolLabel {
        let key = (it.rev, tool.class, tool.title.len(), tool.detail.len(), tool.path.len());
        if let Some((k, label)) = self.labels.get(it.id)
            && *k == key
        {
            return label.clone();
        }
        let label = tool_label(tool);
        self.labels.insert(it.id.to_owned(), (key, label.clone()));
        label
    }

    /// An opened command's shell colours.
    fn command_lines(&mut self, it: &ItemIn<'_>, text: &str) -> Vec<CodeLine> {
        if let Some((rev, len, lines)) = self.commands.get(it.id)
            && *rev == it.rev
            && *len == text.len()
        {
            return lines.clone();
        }
        let lines = highlight("bash", text);
        self.commands.insert(it.id.to_owned(), (it.rev, text.len(), lines.clone()));
        lines
    }

    /// An opened output's marked lines.
    fn output_marks(&mut self, it: &ItemIn<'_>, text: &str) -> Vec<CodeLine> {
        if let Some((rev, len, lines)) = self.outputs.get(it.id)
            && *rev == it.rev
            && *len == text.len()
        {
            return lines.clone();
        }
        let lines = output_lines(text);
        self.outputs.insert(it.id.to_owned(), (it.rev, text.len(), lines.clone()));
        lines
    }

    fn diff_doc(&mut self, it: &ItemIn<'_>, tool: &ToolIn<'_>) -> DiffDoc {
        if let Some((rev, len, doc)) = self.diffs.get(it.id)
            && *rev == it.rev
            && *len == tool.detail.len()
        {
            return doc.clone();
        }
        let doc = diff(tool.detail);
        self.diffs.insert(it.id.to_owned(), (it.rev, tool.detail.len(), doc.clone()));
        doc
    }
}

impl Unit {
    /// Its first item; past them all for steps that were left out.
    fn first(&self) -> usize {
        match self {
            Unit::User(i)
            | Unit::Assistant(i)
            | Unit::Notice(i)
            | Unit::Tool(i)
            | Unit::Plan(i)
            | Unit::Question(i) => *i,
            Unit::LeftOut(_) => usize::MAX,
            Unit::Thought(ids) => ids.first().copied().unwrap_or_default(),
        }
    }
}
