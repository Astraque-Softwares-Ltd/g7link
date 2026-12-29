// SPDX-License-Identifier: MPL-2.0
//! Long turns, shortened: an agent's answer can take thousands of steps, and
//! once it's there they fold behind "Worked for …". So a client keeps, and a
//! page carries, what is read (your messages, the answers, the plans) and
//! for the steps between them only what the closed fold says: how many, from
//! when to when, and the files they changed. They're read when it's opened.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::input::{Ctx, ItemIn, ItemKind, ThreadState, ToolStatus};
use super::rows::FileStat;
use super::view::{View, makes_row};
use super::{edit_stat, is_ok_edit};
use crate::bounds::{MAX_LEFT_FILES, clean};

/// Steps of one turn left out in a row, with no kept item between them.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftOut {
    /// The first one's `seq`, which names it: reading them starts at the end.
    pub from: u64,
    /// The last one's.
    pub to: u64,
    /// The turn, as the items carry it; 0 where they don't.
    pub turn: u32,
    /// How many of them make a row (an empty thought doesn't).
    pub steps: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    /// The files their edits changed, at most `MAX_LEFT_FILES`, by path.
    pub files: Vec<FileStat>,
    /// Files not among them, and the lines added and removed in those.
    pub more: u16,
    pub adds: u32,
    pub dels: u32,
}

/// Never prints a path.
impl std::fmt::Debug for LeftOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LeftOut")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("turn", &self.turn)
            .field("steps", &self.steps)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

impl LeftOut {
    pub fn has(&self, seq: u64) -> bool {
        (self.from..=self.to).contains(&seq)
    }

    pub fn changed_files(&self) -> bool {
        !self.files.is_empty() || self.more > 0
    }

    /// The two as one: `later` follows this one with nothing kept between.
    fn joined(mut self, later: LeftOut) -> LeftOut {
        self.to = self.to.max(later.to);
        self.steps = self.steps.saturating_add(later.steps);
        self.start_ms = self.start_ms.min(later.start_ms);
        self.end_ms = self.end_ms.max(later.end_ms);
        self.more = self.more.saturating_add(later.more);
        self.adds = self.adds.saturating_add(later.adds);
        self.dels = self.dels.saturating_add(later.dels);
        for file in later.files {
            self.add_file(file);
        }
        self
    }

    fn add_file(&mut self, file: FileStat) {
        match self.files.binary_search_by(|f| f.path.cmp(&file.path)) {
            Ok(at) => {
                let known = &mut self.files[at];
                known.adds = known.adds.saturating_add(file.adds);
                known.dels = known.dels.saturating_add(file.dels);
            }
            Err(at) if self.files.len() < MAX_LEFT_FILES => self.files.insert(at, file),
            Err(_) => {
                self.more = self.more.saturating_add(1);
                self.adds = self.adds.saturating_add(file.adds);
                self.dels = self.dels.saturating_add(file.dels);
            }
        }
    }

    fn add(&mut self, item: &ItemIn<'_>) {
        if self.steps == 0 {
            if !makes_row(item) {
                return;
            }
            self.from = item.seq;
            self.start_ms = item.ts_ms;
        }
        self.to = item.seq;
        self.turn = self.turn.max(item.turn);
        self.steps = self.steps.saturating_add(u32::from(makes_row(item)));
        self.start_ms = self.start_ms.min(item.ts_ms);
        self.end_ms = self.end_ms.max(item.end_ms.unwrap_or(item.ts_ms));
        if let Some(tool) = item.tool.filter(|_| is_ok_edit(item)) {
            for (path, adds, dels) in edit_stat(&tool).files {
                if !path.is_empty() {
                    self.add_file(FileStat { path: clean(&path).into_owned(), adds, dels, open: false });
                }
            }
        }
    }
}

/// Where each turn starts: indexes into `items`, ascending. The first is
/// where they begin, which may be in the middle of a turn.
pub fn turn_starts(items: &[ItemIn<'_>]) -> Vec<usize> {
    let ids: HashSet<&str> = items.iter().map(|i| i.id).collect();
    let mut starts = Vec::new();
    let mut turn = 0;
    for (n, item) in items.iter().enumerate() {
        // A sub-agent's work is part of the turn it was started in.
        if item.group.is_some_and(|g| ids.contains(g)) {
            continue;
        }
        let starts_one = if item.turn > 0 {
            item.turn > turn
        } else {
            item.kind == ItemKind::User && item.deny_of.is_none()
        };
        if starts_one || starts.is_empty() {
            starts.push(n);
        }
        turn = turn.max(item.turn);
    }
    starts
}

/// Which of `items` to keep (one per item), and what was left out between
/// them. `state` is the thread's; `None` when another turn follows these. A
/// turn that folds keeps none of its steps, any other its `newest`; the
/// thread's last one keeps its `newest` either way. The turns the reader
/// opened (`open`, row keys) stay whole.
pub fn shorten(
    items: &[ItemIn<'_>],
    state: Option<ThreadState>,
    newest: usize,
    open: &[String],
) -> (Vec<bool>, Vec<LeftOut>) {
    trim(items, &[], state, newest, open)
}

/// [`shorten`] for a thread's items of which some were left out before
/// (`left`), and some of those read since: these go again, and what was left
/// out then and now is one.
pub fn trim(
    items: &[ItemIn<'_>],
    left: &[LeftOut],
    state: Option<ThreadState>,
    newest: usize,
    open: &[String],
) -> (Vec<bool>, Vec<LeftOut>) {
    let ctx = Ctx {
        state: state.unwrap_or(ThreadState::Done),
        state_since_ms: 0,
        now_ms: 0,
        marks: &[],
        open,
        turns: &[],
        left_out: left,
    };
    let steps = View::new(items, &ctx).left_steps(state.is_some(), newest);
    let mut keep = Vec::with_capacity(items.len());
    let mut out: Vec<LeftOut> = left.to_vec();
    let mut run = LeftOut::default();
    let mut turn = 0;
    for item in items {
        let leave = steps.contains(item.id);
        keep.push(!leave);
        let told = left.iter().any(|l| l.has(item.seq));
        let between = left.iter().any(|l| run.to < l.from && l.to < item.seq);
        // A new turn ends a run: its steps are told apart from the last one's.
        if run.steps > 0 && (!leave || told || between || (item.turn > 0 && item.turn != turn)) {
            out.push(std::mem::take(&mut run));
        }
        turn = item.turn;
        if leave && !told {
            run.add(item);
        }
    }
    if run.steps > 0 {
        out.push(run);
    }
    let kept: Vec<u64> = items.iter().zip(&keep).filter(|(_, keep)| **keep).map(|(i, _)| i.seq).collect();
    (keep, join(out, &kept))
}

/// `left` in order, those of one turn with none of the kept items (`seqs`,
/// ascending) between them as one.
fn join(mut left: Vec<LeftOut>, seqs: &[u64]) -> Vec<LeftOut> {
    left.sort_by_key(|l| l.from);
    let mut out: Vec<LeftOut> = Vec::with_capacity(left.len());
    for next in left {
        let between = |last: &LeftOut| {
            let at = seqs.partition_point(|&seq| seq <= last.to);
            seqs.get(at).is_some_and(|&seq| seq < next.from)
        };
        match out.pop() {
            Some(last) if last.turn == next.turn && !between(&last) => out.push(last.joined(next)),
            Some(last) => out.extend([last, next]),
            None => out.push(next),
        }
    }
    out
}

/// A page that was read (`page`, the runs it left out; `from`, where it
/// starts) meets the thread as it was held: which of `items` stay (one word
/// per item), and what's left out of it all. Steps read from a run stay in
/// it when they're all of its newest ones, else they'd hide a hole.
pub fn meet(
    items: &[ItemIn<'_>],
    left: &[LeftOut],
    page: &[LeftOut],
    from: u64,
) -> (Vec<bool>, Vec<LeftOut>) {
    let mut keep = vec![true; items.len()];
    let mut out: Vec<LeftOut> = Vec::with_capacity(left.len() + page.len());
    out.extend(left.iter().filter(|l| l.to < from).cloned());
    for run in page {
        let (mut run, mut known) = (run.clone(), 0u32);
        let was: Vec<&LeftOut> = left.iter().filter(|l| l.to >= run.from && l.from <= run.to).collect();
        for l in &was {
            if l.from < run.from {
                // It goes further back than the page: more than either says.
                run.steps = run.steps.saturating_add(l.steps);
                run.from = l.from;
                run.start_ms = run.start_ms.min(l.start_ms);
            }
            known = known.saturating_add(l.steps);
        }
        for item in items.iter().filter(|i| run.has(i.seq) && makes_row(i)) {
            known = known.saturating_add(u32::from(!was.iter().any(|l| l.has(item.seq))));
        }
        if known != run.steps {
            for (item, keep) in items.iter().zip(&mut keep) {
                *keep &= !run.has(item.seq);
            }
        }
        out.push(run);
    }
    (keep, out)
}

impl<'a> View<'_, 'a> {
    /// The ids of the steps [`trim`] leaves out; `whole`: these are the
    /// thread's newest items, its last turn among them.
    fn left_steps(&self, whole: bool, newest: usize) -> HashSet<&'a str> {
        let mut left = HashSet::new();
        for (k, (turn, members)) in self.turns.iter().enumerate() {
            let last = whole && k + 1 == self.turns.len();
            let (settled, folds) = self.folds(k);
            let name = self.turn_name(*turn, members);
            let file = format!("c:{name}:");
            if self.is_open(&format!("f:{name}")) || self.ctx.open.iter().any(|key| key.starts_with(&file)) {
                continue;
            }
            let units = self.units(members);
            let end = if folds { self.fold_end(members, &units, settled) } else { None };
            let all = self.with_children(members);
            let mut steps: Vec<usize> = all
                .iter()
                .copied()
                .filter(|&n| {
                    let it = self.its[n];
                    match it.kind {
                        // What the reader wrote and what they were asked or offered.
                        ItemKind::User | ItemKind::Plan | ItemKind::Question => false,
                        // Notices after the end are about the turn as a whole.
                        ItemKind::Notice => end.is_none_or(|end| n < end),
                        ItemKind::Assistant => Some(n) != end,
                        // One that runs changes yet.
                        ItemKind::Tool => settled || it.tool.is_none_or(|t| t.status != ToolStatus::Running),
                        ItemKind::Reasoning => true,
                    }
                })
                .collect();
            steps.sort_unstable();
            if end.is_none() || last {
                let mut kept: HashSet<usize> =
                    steps.split_off(steps.len().saturating_sub(newest)).into_iter().collect();
                // A sub-agent's step shows under the tool that started it.
                let mut up: Vec<usize> = kept.iter().copied().collect();
                while let Some(n) = up.pop() {
                    if let Some(parent) = self.parent[n]
                        && kept.insert(parent)
                    {
                        up.push(parent);
                    }
                }
                steps.retain(|n| !kept.contains(n));
            }
            left.extend(steps.into_iter().map(|n| self.its[n].id));
        }
        left
    }
}
