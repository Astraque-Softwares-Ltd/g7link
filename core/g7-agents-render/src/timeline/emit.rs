// SPDX-License-Identifier: MPL-2.0
// Parts ported from t3code (MIT); see THIRD-PARTY-T3CODE.md.
//! The rows of each unit: changes, groups, tools, plans, questions and text.

use super::input::{
    Checkpoint, CheckpointWhy, ItemKind, Mark, MarkKind, PlanState, ToolClass, ToolIn, TurnFileStatus, TurnIn,
};
use super::rows::{Acts, DetailOf, FileStat, NoteKind, Row, RowKind, RowStatus};
use super::view::{Emit, Left, Unit, View, md_blank, plain_text};
use super::{EditStat, is_ok_edit, merge_files};
use crate::bounds::{GROUP_MIN, MAX_CHANGED_FILES, PLAN_FOLD_LINES, RECORDING_AFTER_MS, clean, sat16};
use crate::label::{live_thought_line, summary, tool_label};
use crate::markdown::{Block, BlockKind};

/// The lines a block takes in a plan's card: its text's lines (a final
/// line break starts none), a table's rows with its head; at least 1.
fn block_lines(b: &Block) -> usize {
    match b.kind {
        BlockKind::Table => b.table.as_ref().map_or(1, |t| t.cells.len() / usize::from(t.columns.max(1))),
        BlockKind::Rule => 1,
        _ => b.text.lines().count(),
    }
    .max(1)
}

/// How many of a plan's blocks its closed card shows: those that end within
/// its first `PLAN_FOLD_LINES` lines, and at least the first.
fn plan_fold(blocks: &[Block]) -> usize {
    let mut lines = 0usize;
    for (k, b) in blocks.iter().enumerate() {
        lines = lines.saturating_add(block_lines(b));
        if lines > PLAN_FOLD_LINES {
            return k.max(1);
        }
    }
    blocks.len()
}

/// Whether a mark makes a row of its own (reconcile §7): an answer given here
/// by hand already shows in the tool line.
pub(super) fn mark_shown(mark: &Mark) -> bool {
    match mark.kind {
        MarkKind::Allowed | MarkKind::Denied => !mark.by.is_empty(),
        _ => true,
    }
}

impl<'c, 'a> View<'c, 'a> {
    /// A recorded turn's `Changes`: the host's counts, and the first files
    /// the client read of it; none when nothing changed.
    fn emit_recorded(&self, out: &mut Emit<'_, '_>, turn: u32, name: &str, t: &TurnIn<'_>, answer: usize) {
        if t.files == 0 {
            return;
        }
        let total = usize::try_from(t.files).unwrap_or(usize::MAX);
        let files: Vec<FileStat> = t
            .paths
            .iter()
            .filter(|f| f.status != TurnFileStatus::Unrecorded)
            .take(total.min(MAX_CHANGED_FILES))
            .map(|f| FileStat { path: plain_text(f.path), adds: f.adds, dels: f.dels, open: false })
            .collect();
        let more = sat16(total.saturating_sub(files.len()));
        let (adds, dels) = (t.adds, t.dels);
        out.push(|| {
            self.row(
                format!("c:{name}"),
                RowKind::Changes { files, adds, dels, more, recorded: true, left: Vec::new() },
                turn,
                0,
                Some(answer),
            )
        });
    }

    /// The turn's changes: from its restore point when the host recorded
    /// one, a line when it is being made, missing or pruned, and from its
    /// edit tools otherwise.
    ///
    /// `name` is the turn's in its rows' keys, `left` its steps left out.
    pub(super) fn emit_changes(
        &self,
        out: &mut Emit<'_, '_>,
        (turn, name): (u32, &str),
        all: &[usize],
        left: &[&Left<'_>],
        answer: usize,
    ) {
        let edits: Vec<usize> = all.iter().copied().filter(|&n| is_ok_edit(self.its[n])).collect();
        let left: Vec<&Left<'_>> = left.iter().copied().filter(|l| l.of.changed_files()).collect();
        let changed = !edits.is_empty() || !left.is_empty();
        let note = |out: &mut Emit<'_, '_>, note: NoteKind, why: Option<CheckpointWhy>, count: u32| {
            out.push(|| {
                self.row(
                    format!("n:{name}"),
                    RowKind::ChangesNote { note, why, count },
                    turn,
                    0,
                    Some(answer),
                )
            });
        };
        if let Some(t) = self.turn_info.get(&turn).copied() {
            match t.checkpoint {
                Checkpoint::Ready => {
                    self.emit_recorded(out, turn, name, t, answer);
                    if t.skipped > 0 {
                        note(out, NoteKind::Unrecorded, None, t.skipped);
                    }
                    return;
                }
                Checkpoint::Pending => {
                    let ended = t
                        .ended_ms
                        .is_some_and(|end| self.ctx.now_ms.saturating_sub(end) >= RECORDING_AFTER_MS);
                    if ended {
                        note(out, NoteKind::Recording, None, 0);
                    }
                    return;
                }
                // A turn from before restore points (an older thread, one
                // brought in, a fork's copies) shows what its edit tools did.
                Checkpoint::Missing if t.why == Some(CheckpointWhy::Before) => {}
                // A line only where the edit tools show that files changed.
                Checkpoint::Missing => {
                    if changed {
                        note(out, NoteKind::Missing, t.why, 0);
                    }
                    return;
                }
                Checkpoint::Expired => {
                    if changed {
                        note(out, NoteKind::Expired, None, 0);
                    }
                    return;
                }
                Checkpoint::NotGit => {}
            }
        }
        if !changed {
            return;
        }
        let mut stats = Vec::with_capacity(edits.len());
        for &n in &edits {
            let it = self.its[n];
            if let Some(tool) = it.tool {
                stats.push((n, out.tl.edit_stat(it, &tool)));
            }
        }
        // Steps that were left out say what they changed; those of them read
        // since are in that already.
        let told: Vec<EditStat> = left
            .iter()
            .map(|l| EditStat {
                files: l.of.files.iter().map(|f| (f.path.clone(), f.adds, f.dels)).collect(),
            })
            .collect();
        let refs: Vec<&EditStat> = stats
            .iter()
            .filter(|(n, _)| !left.iter().any(|l| l.of.has(self.its[*n].seq)))
            .map(|(_, s)| s)
            .chain(&told)
            .collect();
        let (mut files, mut adds, mut dels, mut more) = merge_files(&refs);
        for l in &left {
            more = more.saturating_add(l.of.more);
            adds = adds.saturating_add(l.of.adds);
            dels = dels.saturating_add(l.of.dels);
        }
        for (index, file) in files.iter_mut().enumerate() {
            file.open = self.is_open(&format!("c:{name}:{index}"));
        }
        let shown: Vec<(usize, FileStat)> =
            files.iter().cloned().enumerate().filter(|(_, f)| f.open).collect();
        out.push(|| {
            self.row(
                format!("c:{name}"),
                RowKind::Changes {
                    files,
                    adds,
                    dels,
                    more,
                    recorded: false,
                    left: left.iter().filter(|l| l.steps > 0).map(|l| l.of.from).collect(),
                },
                turn,
                0,
                Some(answer),
            )
        });
        for (index, file) in shown {
            let of_file: Vec<usize> = stats
                .iter()
                .filter(|(_, s)| s.files.iter().any(|(p, _, _)| *p == file.path))
                .map(|(n, _)| *n)
                .collect();
            let edits = sat16(of_file.len());
            for (k, &n) in of_file.iter().enumerate() {
                let it = self.its[n];
                let Some(tool) = it.tool else { continue };
                if out.count_only {
                    out.count += 1;
                    continue;
                }
                out.used.insert(it.id.to_owned());
                let mut doc = out.tl.diff_doc(it, &tool);
                if clean(tool.path).as_ref() != file.path && doc.files.len() > 1 {
                    doc.files.retain(|f| f.path == file.path);
                    doc.adds = doc.files.iter().fold(0u32, |n, f| n.saturating_add(f.adds));
                    doc.dels = doc.files.iter().fold(0u32, |n, f| n.saturating_add(f.dels));
                }
                let key = format!("d:{}:e{index}", it.id);
                let edit = sat16(k + 1);
                out.push(|| {
                    self.row(
                        key,
                        RowKind::Detail { of: DetailOf::Diff { doc, edit, edits } },
                        turn,
                        1,
                        Some(n),
                    )
                });
            }
            for l in left.iter().filter(|l| l.steps > 0 && l.of.files.iter().any(|f| f.path == file.path)) {
                self.emit_left_out(out, l, Some(index), 1, turn);
            }
        }
    }

    /// Units at one level, with runs of finished tools and thoughts grouped.
    pub(super) fn emit_units(
        &self,
        out: &mut Emit<'_, '_>,
        units: &[Unit],
        depth: u8,
        turn: u32,
        settled: bool,
    ) {
        let mut i = 0;
        while i < units.len() {
            if !self.groupable(&units[i], settled) {
                self.emit_unit(out, &units[i], depth, turn, settled);
                i += 1;
                continue;
            }
            let mut j = i;
            while j < units.len() && self.groupable(&units[j], settled) {
                let ends = self.ends_run(&units[j]);
                j += 1;
                if ends {
                    break;
                }
            }
            let run = &units[i..j];
            let tools = run.iter().filter(|u| matches!(u, Unit::Tool(_))).count();
            if run.len() >= GROUP_MIN && tools > 0 {
                self.emit_group(out, run, depth, turn, settled);
            } else {
                for u in run {
                    self.emit_unit(out, u, depth, turn, settled);
                }
            }
            i = j;
        }
    }

    fn groupable(&self, unit: &Unit, settled: bool) -> bool {
        match unit {
            Unit::Thought(_) => true,
            Unit::Tool(n) => !matches!(self.status(*n, settled), RowStatus::Running | RowStatus::Asking),
            _ => false,
        }
    }

    /// The mark row a tool has, if any: (kind, by).
    fn shown_mark(&self, n: usize) -> Option<(MarkKind, &'c str)> {
        let id = self.its[n].id;
        match self.marks.get(id) {
            Some(m) => mark_shown(m).then_some((m.kind, m.by.as_str())),
            None if self.by_rule.contains(id) => Some((MarkKind::Rule, "")),
            None => self.reviewed.contains(id).then_some((MarkKind::Reviewed, "")),
        }
    }

    /// A tool whose mark makes a row ends the run after it; a reviewer's
    /// approval doesn't (it shows when the step does).
    fn ends_run(&self, unit: &Unit) -> bool {
        matches!(unit, Unit::Tool(n) if self.shown_mark(*n).is_some_and(|(kind, _)| kind != MarkKind::Reviewed))
    }

    fn emit_group(&self, out: &mut Emit<'_, '_>, run: &[Unit], depth: u8, turn: u32, settled: bool) {
        let first = run[0].first();
        let key = format!("g:{}", self.its[first].id);
        let open = self.is_open(&key);
        let tools: Vec<ToolIn<'_>> =
            run.iter().filter_map(|u| if let Unit::Tool(n) = u { self.its[*n].tool } else { None }).collect();
        let failed = run.iter().any(|u| {
            matches!(u, Unit::Tool(n) if matches!(self.status(*n, settled), RowStatus::Failed | RowStatus::Denied))
        });
        let count = sat16(run.len());
        let summary = summary(&tools);
        out.push(|| self.row(key, RowKind::Group { summary, count, failed, open }, turn, depth, Some(first)));
        if open {
            for u in run {
                self.emit_unit(out, u, depth.saturating_add(1), turn, settled);
            }
        } else if let Some(Unit::Tool(n)) = run.last()
            && self.shown_mark(*n).is_some_and(|(kind, _)| kind != MarkKind::Reviewed)
        {
            self.emit_mark(out, *n, depth, turn);
        }
    }

    fn emit_mark(&self, out: &mut Emit<'_, '_>, n: usize, depth: u8, turn: u32) {
        let id = self.its[n].id;
        if let Some((kind, by)) = self.shown_mark(n) {
            out.push(|| {
                self.row(format!("m:{id}"), RowKind::Mark { kind, by: plain_text(by) }, turn, depth, Some(n))
            });
        }
    }

    pub(super) fn emit_unit(&self, out: &mut Emit<'_, '_>, unit: &Unit, depth: u8, turn: u32, settled: bool) {
        match unit {
            Unit::User(n) => {
                let it = self.its[*n];
                out.push(|| {
                    let mut row = self.row(
                        format!("i:{}", it.id),
                        RowKind::User {
                            text: plain_text(it.text),
                            from: plain_text(it.from),
                            deny_of: it.deny_of.is_some(),
                            via: it.via,
                        },
                        turn,
                        depth,
                        Some(*n),
                    );
                    if self.starters.contains(n) {
                        row.acts = self.acts(turn, true);
                    }
                    row
                });
            }
            Unit::Notice(n) => {
                let it = self.its[*n];
                out.push(|| {
                    self.row(
                        format!("i:{}", it.id),
                        RowKind::Notice { text: plain_text(it.text), notice: it.notice },
                        turn,
                        depth,
                        Some(*n),
                    )
                });
            }
            Unit::Assistant(n) => self.emit_blocks(out, *n, depth, turn),
            Unit::Thought(ids) => {
                let first = ids[0];
                let key = format!("t:{}", self.its[first].id);
                let open = self.is_open(&key);
                let count = sat16(ids.len());
                out.push(|| {
                    let preview = live_thought_line(self.its[first].text);
                    self.row(
                        key,
                        RowKind::Thought { preview, count, has_text: true, open },
                        turn,
                        depth,
                        Some(first),
                    )
                });
                if open {
                    for &n in ids {
                        self.emit_blocks(out, n, depth.saturating_add(1), turn);
                    }
                }
            }
            Unit::Tool(n) => self.emit_tool(out, *n, depth, turn, settled),
            Unit::Plan(n) => self.emit_plan(out, *n, depth, turn),
            Unit::Question(n) => self.emit_question(out, *n, depth, turn, settled),
            Unit::LeftOut(k) => {
                let left = &self.left[*k];
                if out.count_only {
                    out.count = out.count.saturating_add(left.steps as usize);
                } else {
                    self.emit_left_out(out, left, None, depth, turn);
                }
            }
        }
    }

    /// `file`: under that one of the turn's changed files.
    fn emit_left_out(
        &self,
        out: &mut Emit<'_, '_>,
        left: &Left<'_>,
        file: Option<usize>,
        depth: u8,
        turn: u32,
    ) {
        let from = left.of.from;
        out.push(|| Row {
            key: file.map_or_else(|| format!("l:{from}"), |index| format!("l:{from}:{index}")),
            kind: RowKind::LeftOut { from, steps: left.steps },
            turn,
            depth,
            item_id: String::new(),
            seq: left.to,
            acts: Acts::default(),
        });
    }

    fn emit_plan(&self, out: &mut Emit<'_, '_>, n: usize, depth: u8, turn: u32) {
        let it = self.its[n];
        if it.streaming {
            out.used.insert(it.id.to_owned());
        }
        let key = format!("p:{}", it.id);
        let open = self.is_open(&key);
        let state = it.plan_state.unwrap_or_default();
        let blocks = out.tl.blocks(it, self.hints(n));
        let total = blocks.len();
        let shown = if open {
            total
        } else if state == PlanState::Replaced {
            0
        } else {
            plan_fold(&blocks)
        };
        let more = sat16(total - shown);
        out.push(|| {
            self.row(key, RowKind::Plan { state, shown: sat16(shown), more, open }, turn, depth, Some(n))
        });
        for (index, block) in blocks.into_iter().take(shown).enumerate() {
            let key = format!("b:{}:{index}", it.id);
            let kind = RowKind::Block { block, index: sat16(index), last: index + 1 == total, phase: None };
            out.push(|| self.row(key, kind, turn, depth, Some(n)));
        }
    }

    fn emit_question(&self, out: &mut Emit<'_, '_>, n: usize, depth: u8, turn: u32, settled: bool) {
        let it = self.its[n];
        let key = format!("q:{}", it.id);
        let open = self.is_open(&key);
        let (state, count, by) = self.question(n, settled);
        let has_text = !md_blank(it.text);
        out.push(|| {
            self.row(
                key,
                RowKind::Question { state, count, by: plain_text(by), has_text, open },
                turn,
                depth,
                Some(n),
            )
        });
        if open && has_text {
            self.emit_blocks(out, n, depth.saturating_add(1), turn);
        }
    }

    pub(super) fn emit_blocks(&self, out: &mut Emit<'_, '_>, n: usize, depth: u8, turn: u32) {
        let it = self.its[n];
        if it.streaming {
            out.used.insert(it.id.to_owned());
        }
        if out.count_only {
            out.count += out.tl.block_count(it);
            return;
        }
        let blocks = out.tl.blocks(it, self.hints(n));
        let last = blocks.len().saturating_sub(1);
        let phase = if it.kind == ItemKind::Assistant { it.phase } else { None };
        for (index, block) in blocks.into_iter().enumerate() {
            let key = format!("b:{}:{index}", it.id);
            let kind = RowKind::Block { block, index: sat16(index), last: index == last, phase };
            out.push(|| self.row(key, kind, turn, depth, Some(n)));
        }
    }

    fn emit_tool(&self, out: &mut Emit<'_, '_>, n: usize, depth: u8, turn: u32, settled: bool) {
        let it = self.its[n];
        let Some(tool) = it.tool else { return };
        let key = format!("i:{}", it.id);
        let open = self.is_open(&key);
        let status = self.status(n, settled);
        let command = tool.class == ToolClass::Command && !tool.detail.trim().is_empty();
        let edit = tool.class == ToolClass::Edit && !tool.detail.trim().is_empty();
        let has_output = !tool.output.trim().is_empty();
        let (adds, dels) = if tool.class == ToolClass::Edit && !out.count_only {
            let stat = out.tl.edit_stat(it, &tool);
            stat.files
                .iter()
                .fold((0u32, 0u32), |(a, d), (_, fa, fd)| (a.saturating_add(*fa), d.saturating_add(*fd)))
        } else {
            (0, 0)
        };
        let ms = it.end_ms.map_or(0, |end| end.saturating_sub(it.ts_ms));
        let label = (!out.count_only).then(|| out.tl.label(it, &tool));
        out.push(|| {
            let label = label.unwrap_or_else(|| tool_label(&tool));
            self.row(
                key,
                RowKind::Tool {
                    label,
                    status,
                    has_detail: command || edit,
                    has_output,
                    open,
                    adds,
                    dels,
                    ms,
                },
                turn,
                depth,
                Some(n),
            )
        });
        let inner = depth.saturating_add(1);
        if open {
            if command {
                if out.count_only {
                    out.count += 1;
                } else {
                    out.used.insert(it.id.to_owned());
                    let text = plain_text(tool.detail);
                    let lines = out.tl.command_lines(it, &text);
                    out.push(|| {
                        self.row(
                            format!("d:{}:c", it.id),
                            RowKind::Detail { of: DetailOf::Command { text, lines } },
                            turn,
                            inner,
                            Some(n),
                        )
                    });
                }
            }
            if edit {
                if out.count_only {
                    out.count += 1;
                } else {
                    out.used.insert(it.id.to_owned());
                    let doc = out.tl.diff_doc(it, &tool);
                    out.push(|| {
                        self.row(
                            format!("d:{}:f", it.id),
                            RowKind::Detail { of: DetailOf::Diff { doc, edit: 0, edits: 0 } },
                            turn,
                            inner,
                            Some(n),
                        )
                    });
                }
            }
            if has_output {
                if out.count_only {
                    out.count += 1;
                } else {
                    out.used.insert(it.id.to_owned());
                    let text = plain_text(tool.output);
                    let lines = out.tl.output_marks(it, &text);
                    out.push(|| {
                        self.row(
                            format!("d:{}:o", it.id),
                            RowKind::Detail { of: DetailOf::Output { text, cut: it.truncated, lines } },
                            turn,
                            inner,
                            Some(n),
                        )
                    });
                }
            }
        }
        self.emit_mark(out, n, depth, turn);
        if open && !self.children[n].is_empty() {
            let units = self.units(&self.children[n]);
            self.emit_units(out, &units, inner, turn, settled);
        }
    }
}
