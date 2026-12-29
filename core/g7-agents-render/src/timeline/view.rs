// SPDX-License-Identifier: MPL-2.0
// Parts ported from t3code (MIT); see THIRD-PARTY-T3CODE.md.
//! One pass over a thread: items gathered into units, and turns shown, live or folded.

use std::collections::{HashMap, HashSet};

use super::Timeline;
use super::emit::mark_shown;
use super::input::{
    Checkpoint, Ctx, ItemIn, ItemKind, Mark, MarkKind, Phase, QuestionState, ThreadState, ToolClass,
    ToolStatus, TurnIn, Via, is_shown_tool,
};
use super::rows::{Act, Acts, LiveLabel, Row, RowKind, RowStatus};
use super::shorten::LeftOut;
use crate::bounds::{MAX_DEPTH, clean, is_stripped_char, sat16};
use crate::label::live_thought_line;
use crate::markdown::Hints;

/// Where rows go: into the list, or only counted (behind a closed fold).
pub(super) struct Emit<'t, 'u> {
    pub(super) tl: &'t mut Timeline,
    pub(super) rows: Vec<Row>,
    pub(super) count: usize,
    pub(super) count_only: bool,
    pub(super) used: &'u mut HashSet<String>,
}

impl Emit<'_, '_> {
    pub(super) fn push(&mut self, make: impl FnOnce() -> Row) {
        if self.count_only {
            self.count += 1;
        } else {
            self.rows.push(make());
        }
    }
}

/// A row-producing piece of a turn, before runs are grouped.
#[derive(Debug, Clone)]
pub(super) enum Unit {
    User(usize),
    Assistant(usize),
    Notice(usize),
    Thought(Vec<usize>),
    Tool(usize),
    Plan(usize),
    Question(usize),
    /// Steps left out: an index into [`View::left`].
    LeftOut(usize),
}

/// Steps left out of a turn, and what's left of them to read.
pub(super) struct Left<'c> {
    pub(super) of: &'c LeftOut,
    pub(super) steps: u32,
    /// The last one's `seq`.
    pub(super) to: u64,
    turn: u32,
}

pub(super) struct View<'c, 'a> {
    pub(super) its: Vec<&'c ItemIn<'a>>,
    pub(super) ctx: &'c Ctx<'c>,
    pub(super) open: HashSet<&'c str>,
    pub(super) marks: HashMap<&'c str, &'c Mark>,
    /// Tools the host allowed by a rule, with no mark of their own.
    pub(super) by_rule: HashSet<&'c str>,
    /// Tools the agent's reviewer approved, with no mark or rule of their own.
    pub(super) reviewed: HashSet<&'c str>,
    /// Marks whose item is not a tool line here, in their order.
    orphans: Vec<&'c Mark>,
    pub(super) children: Vec<Vec<usize>>,
    /// Per item: the tool it's shown under.
    pub(super) parent: Vec<Option<usize>>,
    /// Top-level items split into turns: (turn, indices).
    pub(super) turns: Vec<(u32, Vec<usize>)>,
    pub(super) left: Vec<Left<'c>>,
    /// The host's turns by number; the first of a number wins.
    pub(super) turn_info: HashMap<u32, &'c TurnIn<'c>>,
    /// The user items that started their turn: the first user item of a
    /// turn, unless it denied a request or was taken into a running turn.
    pub(super) starters: HashSet<usize>,
    /// Of two or more turns, only the newest can be forked.
    latest_only: bool,
    /// Per item: the extension of the file its turn last edited or read
    /// before it, which untagged code in it is guessed with.
    pub(super) ext: Vec<Option<&'a str>>,
    /// Per item: its turn.
    turn_of: Vec<u32>,
    /// The files each turn changed, as the host recorded them.
    turn_paths: HashMap<u32, Vec<&'c str>>,
}

/// Whether Markdown text makes no block at all: only spaces, tabs and line
/// breaks (and characters the cleaning removes). Wider Unicode spaces are
/// content to Markdown.
pub(super) fn md_blank(s: &str) -> bool {
    s.chars().all(|c| matches!(c, ' ' | '\t' | '\n') || is_stripped_char(c))
}

/// A path's extension: what follows the last dot of its file name, when
/// that is not the name's first character; at most 10 letters or digits.
fn ext_of(path: &str) -> Option<&str> {
    let name = path.rsplit(['/', '\\']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty() && ext.len() <= 10 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .then_some(ext)
}

pub(super) fn plain_text(s: &str) -> String {
    clean(s).into_owned()
}

/// Whether an item makes a row of its own: empty texts and task lists don't.
pub(super) fn makes_row(it: &ItemIn<'_>) -> bool {
    match it.kind {
        ItemKind::User | ItemKind::Notice | ItemKind::Plan | ItemKind::Question => true,
        ItemKind::Assistant | ItemKind::Reasoning => !md_blank(it.text),
        ItemKind::Tool => it.tool.is_some_and(|t| is_shown_tool(&t)),
    }
}

impl<'c, 'a> View<'c, 'a> {
    pub(super) fn new(window: &'c [ItemIn<'a>], ctx: &'c Ctx<'c>) -> Self {
        let mut seen = HashSet::new();
        let its: Vec<&ItemIn<'a>> = window.iter().filter(|i| seen.insert(i.id)).collect();
        let index: HashMap<&str, usize> = its.iter().enumerate().map(|(n, i)| (i.id, n)).collect();
        let is_tool_line =
            |i: &ItemIn<'_>| i.kind == ItemKind::Tool && i.tool.is_some_and(|t| is_shown_tool(&t));
        // A question's mark is its state, not a row of its own.
        let takes_mark = |i: &ItemIn<'_>| is_tool_line(i) || i.kind == ItemKind::Question;
        let mut marks = HashMap::new();
        let mut orphans = Vec::new();
        for mark in ctx.marks {
            if marks.contains_key(mark.item_id.as_str())
                || orphans.iter().any(|m: &&Mark| m.item_id == mark.item_id)
            {
                continue;
            }
            match index.get(mark.item_id.as_str()) {
                Some(&n) if takes_mark(its[n]) => {
                    marks.insert(mark.item_id.as_str(), mark);
                }
                _ => orphans.push(mark),
            }
        }
        let by_rule: HashSet<&str> = its
            .iter()
            .filter(|i| is_tool_line(i) && i.tool.is_some_and(|t| t.by_rule) && !marks.contains_key(i.id))
            .map(|i| i.id)
            .collect();
        let reviewed = its
            .iter()
            .filter(|i| {
                is_tool_line(i)
                    && i.tool.is_some_and(|t| t.reviewed)
                    && !marks.contains_key(i.id)
                    && !by_rule.contains(i.id)
            })
            .map(|i| i.id)
            .collect();
        // Sub-agent work goes under the tool it ran in, when that tool came
        // first; the nesting is bounded.
        let mut parent: Vec<Option<usize>> = vec![None; its.len()];
        let mut level: Vec<u8> = vec![0; its.len()];
        for (n, it) in its.iter().enumerate() {
            let Some(group) = it.group else { continue };
            if let Some(&p) = index.get(group)
                && p < n
                && is_tool_line(its[p])
                && level[p] < MAX_DEPTH
            {
                parent[n] = Some(p);
                level[n] = level[p] + 1;
            }
        }
        let mut children = vec![Vec::new(); its.len()];
        let mut turns: Vec<(u32, Vec<usize>)> = Vec::new();
        let mut turn_of = vec![0u32; its.len()];
        let mut prev = 0u32;
        for (n, it) in its.iter().enumerate() {
            if let Some(p) = parent[n] {
                children[p].push(n);
                turn_of[n] = turn_of[p];
                continue;
            }
            let t = if it.turn > 0 {
                prev.max(it.turn)
            } else if it.kind == ItemKind::User && it.deny_of.is_none() {
                prev.saturating_add(1)
            } else {
                prev.max(1)
            };
            prev = t;
            turn_of[n] = t;
            match turns.last_mut() {
                Some((last, members)) if *last == t => members.push(n),
                _ => turns.push((t, vec![n])),
            }
        }
        let left = ctx
            .left_out
            .iter()
            .map(|of| {
                let first = its.partition_point(|i| i.seq < of.from);
                let inside = || its[first..].iter().take_while(|i| i.seq <= of.to);
                let read = inside().filter(|i| makes_row(i)).count();
                // Where the items don't say their turn, one starts with your
                // message, and that is kept.
                let turn = if of.turn > 0 {
                    of.turn
                } else {
                    turn_of.get(first.saturating_sub(1)).copied().unwrap_or_default()
                };
                let oldest = inside().next().map(|i| i.seq);
                let to = oldest.map_or(of.to, |seq| seq.saturating_sub(1));
                let steps = if oldest == Some(of.from) {
                    0
                } else {
                    of.steps.saturating_sub(u32::try_from(read).unwrap_or(u32::MAX))
                };
                Left { of, steps, to, turn }
            })
            .collect();
        let mut last_ext: HashMap<u32, &'a str> = HashMap::new();
        let mut ext = Vec::with_capacity(its.len());
        for (n, it) in its.iter().enumerate() {
            ext.push(last_ext.get(&turn_of[n]).copied());
            if let Some(tool) = it.tool.filter(|t| matches!(t.class, ToolClass::Edit | ToolClass::Read))
                && let Some(e) = ext_of(tool.path)
            {
                last_ext.insert(turn_of[n], e);
            }
        }
        let starters = turns
            .iter()
            .filter_map(|(_, members)| members.iter().copied().find(|&n| its[n].kind == ItemKind::User))
            .filter(|&n| its[n].deny_of.is_none() && its[n].via != Via::Steer)
            .collect();
        let mut turn_info: HashMap<u32, &TurnIn<'_>> = HashMap::new();
        for t in ctx.turns {
            turn_info.entry(t.turn).or_insert(t);
        }
        let turn_paths = turn_info
            .iter()
            .filter(|(_, t)| !t.paths.is_empty())
            .map(|(turn, t)| (*turn, t.paths.iter().map(|f| f.path).collect()))
            .collect();
        let newest = turn_info.keys().copied().max();
        let latest_only =
            turn_info.len() >= 2 && turn_info.values().all(|t| t.can_fork == (Some(t.turn) == newest));
        View {
            its,
            ctx,
            open: ctx.open.iter().map(String::as_str).collect(),
            marks,
            by_rule,
            reviewed,
            orphans,
            children,
            parent,
            turns,
            left,
            turn_info,
            starters,
            latest_only,
            ext,
            turn_of,
            turn_paths,
        }
    }

    /// What item `n`'s text is finished with: the extension of the file its
    /// turn last touched, and the files its turn changed.
    pub(super) fn hints(&self, n: usize) -> Hints<'_> {
        let paths = self.turn_paths.get(&self.turn_of[n]).map_or(&[][..], Vec::as_slice);
        Hints { ext: self.ext[n], paths }
    }

    /// What may be done from a turn's starting message (`user`) or its final
    /// answer. Nothing while the thread works or waits, or without the
    /// host's word on the turn.
    pub(super) fn acts(&self, turn: u32, user: bool) -> Acts {
        if matches!(self.ctx.state, ThreadState::Working | ThreadState::Waiting) {
            return Acts::default();
        }
        let Some(t) = self.turn_info.get(&turn) else { return Acts::default() };
        let or_latest = |can: bool| match (can, self.latest_only) {
            (true, _) => Act::On,
            (false, true) => Act::LatestOnly,
            (false, false) => Act::Hidden,
        };
        let fork = or_latest(t.can_fork);
        if !user {
            return Acts { fork, ..Acts::default() };
        }
        let restore = if t.can_restore {
            Act::On
        } else {
            match t.checkpoint {
                Checkpoint::NotGit => Act::NotGit,
                Checkpoint::Pending | Checkpoint::Missing | Checkpoint::Expired => Act::NoRestorePoint,
                // Ready, and still not: the host's reason shows in the rewind
                // dialog (another thread, git busy, a phone).
                Checkpoint::Ready => Act::Hidden,
            }
        };
        let edit = or_latest(t.can_rewind);
        let rewind = if t.can_restore { Act::On } else { edit };
        Acts { fork, rewind, edit, restore }
    }

    pub(super) fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    fn waiting(&self, n: usize) -> bool {
        self.marks.get(self.its[n].id).is_some_and(|m| matches!(m.kind, MarkKind::Waiting | MarkKind::Held))
    }

    /// A question's state, count and who answered: its mark decides when it
    /// has one, else what the client knows; still asked once its turn has
    /// ended, it reads as expired.
    pub(super) fn question(&self, n: usize, settled: bool) -> (QuestionState, u8, &str) {
        let it = self.its[n];
        let known = it.question.unwrap_or_default();
        let from_mark = self.marks.get(it.id).and_then(|m| match m.kind {
            MarkKind::Waiting | MarkKind::Held => Some((QuestionState::Asked, "")),
            MarkKind::Allowed => Some((QuestionState::Answered, m.by.as_str())),
            MarkKind::Denied => Some((QuestionState::Dismissed, "")),
            MarkKind::Expired | MarkKind::Cancelled => Some((QuestionState::Expired, "")),
            MarkKind::Rule | MarkKind::Reviewed => None,
        });
        let (state, by) = match from_mark {
            Some(marked) => marked,
            None if known.state == QuestionState::Asked && settled => (QuestionState::Expired, ""),
            None => (known.state, if known.state == QuestionState::Answered { known.by } else { "" }),
        };
        (state, known.count, by)
    }

    pub(super) fn status(&self, n: usize, settled: bool) -> RowStatus {
        if self.waiting(n) {
            return RowStatus::Asking;
        }
        match self.its[n].tool.map(|t| t.status) {
            Some(ToolStatus::Running) | None => {
                if settled {
                    RowStatus::Stopped
                } else {
                    RowStatus::Running
                }
            }
            Some(ToolStatus::Ok) => RowStatus::Ok,
            Some(ToolStatus::Error) => RowStatus::Failed,
            Some(ToolStatus::Denied) => RowStatus::Denied,
        }
    }

    /// Items into units: empty texts and task lists make none, consecutive
    /// thoughts make one.
    pub(super) fn units(&self, members: &[usize]) -> Vec<Unit> {
        let mut units: Vec<Unit> = Vec::new();
        for &n in members {
            let it = self.its[n];
            if !makes_row(it) {
                continue;
            }
            match it.kind {
                ItemKind::User => units.push(Unit::User(n)),
                ItemKind::Notice => units.push(Unit::Notice(n)),
                ItemKind::Assistant => units.push(Unit::Assistant(n)),
                ItemKind::Reasoning => match units.last_mut() {
                    Some(Unit::Thought(ids)) => ids.push(n),
                    _ => units.push(Unit::Thought(vec![n])),
                },
                ItemKind::Tool => units.push(Unit::Tool(n)),
                ItemKind::Plan => units.push(Unit::Plan(n)),
                ItemKind::Question => units.push(Unit::Question(n)),
            }
        }
        units
    }

    pub(super) fn row(&self, key: String, kind: RowKind, turn: u32, depth: u8, n: Option<usize>) -> Row {
        let (item_id, seq) = n.map_or((String::new(), 0), |n| (self.its[n].id.to_owned(), self.its[n].seq));
        Row { key, kind, turn, depth, item_id, seq, acts: Acts::default() }
    }

    /// Whether turn `k` (an index into `turns`) has ended, and whether its
    /// steps fold once it's answered.
    pub(super) fn folds(&self, k: usize) -> (bool, bool) {
        if k + 1 != self.turns.len() {
            return (true, true);
        }
        let ended =
            matches!(self.ctx.state, ThreadState::Done | ThreadState::Failed | ThreadState::Interrupted);
        (ended, self.ctx.state == ThreadState::Done)
    }

    /// A turn's name in its rows' keys: its number, or where the items don't
    /// say it, its first message, which stays when earlier turns come in.
    pub(super) fn turn_name(&self, turn: u32, members: &[usize]) -> String {
        let user = members.iter().copied().find(|&n| self.its[n].kind == ItemKind::User);
        match user.or(members.first().copied()) {
            Some(n) if self.its[n].turn == 0 => format!("i:{}", self.its[n].id),
            _ => turn.to_string(),
        }
    }

    /// A turn's units, with the steps left out where they were.
    fn units_with(&self, members: &[usize], left: &[usize]) -> Vec<Unit> {
        let mut units = Vec::new();
        let mut rest = members;
        for &k in left.iter().filter(|&&k| self.left[k].steps > 0) {
            let at = rest.partition_point(|&n| self.its[n].seq < self.left[k].of.from);
            units.extend(self.units(&rest[..at]));
            units.push(Unit::LeftOut(k));
            rest = &rest[at..];
        }
        units.extend(self.units(rest));
        units
    }

    pub(super) fn emit_all(&self, out: &mut Emit<'_, '_>) {
        for (k, (turn, members)) in self.turns.iter().enumerate() {
            let (settled, folds_here) = self.folds(k);
            self.emit_turn(out, *turn, members, settled, folds_here);
        }
        let last = self.turns.last();
        let last_turn_no = last.map_or(0, |(t, _)| *t);
        for mark in &self.orphans {
            // One that ended, whose step was left out.
            let gone = !self.left.is_empty() && !matches!(mark.kind, MarkKind::Waiting | MarkKind::Held);
            if mark_shown(mark) && !gone {
                let key = format!("m:{}", mark.item_id);
                out.push(|| Row {
                    key,
                    kind: RowKind::Mark { kind: mark.kind, by: plain_text(&mark.by) },
                    turn: last_turn_no,
                    depth: 0,
                    item_id: mark.item_id.clone(),
                    seq: 0,
                    acts: Acts::default(),
                });
            }
        }
        if self.ctx.state == ThreadState::Working {
            self.emit_live(out, last);
        }
    }

    fn emit_live(&self, out: &mut Emit<'_, '_>, last: Option<&(u32, Vec<usize>)>) {
        let (turn, members) = match last {
            Some((t, m)) => (*t, m.as_slice()),
            None => (0, &[][..]),
        };
        let mut all: Vec<usize> = Vec::new();
        let mut stack: Vec<usize> = members.to_vec();
        while let Some(n) = stack.pop() {
            all.push(n);
            stack.extend(self.children[n].iter().copied());
        }
        let busy = all.iter().any(|&n| {
            let it = self.its[n];
            match it.kind {
                ItemKind::Assistant | ItemKind::Plan => it.streaming,
                ItemKind::Tool => {
                    it.tool.is_some_and(|t| is_shown_tool(&t))
                        && matches!(self.status(n, false), RowStatus::Running | RowStatus::Asking)
                }
                ItemKind::Question => self.question(n, false).0 == QuestionState::Asked,
                ItemKind::User | ItemKind::Notice | ItemKind::Reasoning => false,
            }
        });
        if busy {
            return;
        }
        let anchor = members.iter().position(|&n| self.its[n].kind == ItemKind::User);
        let label = match anchor {
            Some(a) if a + 1 >= members.len() => LiveLabel::Starting,
            None if members.is_empty() => LiveLabel::Starting,
            _ => LiveLabel::Thinking,
        };
        let thought = members
            .iter()
            .rev()
            .map(|&n| self.its[n])
            .find(|it| it.kind == ItemKind::Reasoning)
            .filter(|it| it.end_ms.is_none() && !md_blank(it.text))
            .map(|it| live_thought_line(it.text))
            .unwrap_or_default();
        let since_ms = self.ctx.state_since_ms;
        out.push(|| Row {
            key: "live".to_owned(),
            kind: RowKind::Live { label, thought, since_ms },
            turn,
            depth: 0,
            item_id: String::new(),
            seq: 0,
            acts: Acts::default(),
        });
    }

    fn answer(&self, members: &[usize], settled: bool) -> Option<usize> {
        let assistants: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&n| self.its[n].kind == ItemKind::Assistant && !md_blank(self.its[n].text))
            .collect();
        if let Some(&n) = assistants.iter().rev().find(|&&n| self.its[n].phase == Some(Phase::Final)) {
            return Some(n);
        }
        let no_phase = members.iter().all(|&n| self.its[n].phase.is_none());
        if settled && no_phase { assistants.last().copied() } else { None }
    }

    /// A turn that ended with a plan and no answer folds behind its plan.
    fn last_plan(units: &[Unit]) -> Option<usize> {
        units.iter().rev().find_map(|u| if let Unit::Plan(n) = u { Some(*n) } else { None })
    }

    /// The item an ended turn folds behind: its answer, or its plan.
    pub(super) fn fold_end(&self, members: &[usize], units: &[Unit], settled: bool) -> Option<usize> {
        self.answer(members, settled).or_else(|| Self::last_plan(units))
    }

    /// Every item of a turn, sub-agent work included.
    pub(super) fn with_children(&self, members: &[usize]) -> Vec<usize> {
        let mut all = Vec::new();
        let mut stack: Vec<usize> = members.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            all.push(n);
            stack.extend(self.children[n].iter().rev().copied());
        }
        all
    }

    fn emit_turn(
        &self,
        out: &mut Emit<'_, '_>,
        turn: u32,
        members: &[usize],
        settled: bool,
        folds_here: bool,
    ) {
        let all = self.with_children(members);
        let pending = all.iter().any(|&n| self.waiting(n));
        let lefts: Vec<usize> = (0..self.left.len()).filter(|&k| self.left[k].turn == turn).collect();
        let units = self.units_with(members, &lefts);
        let folds = settled && folds_here && !pending;
        let answer = if folds { self.answer(members, settled) } else { None };
        let Some(end) = answer.or_else(|| Self::last_plan(&units).filter(|_| folds)) else {
            self.emit_units(out, &units, 0, turn, settled);
            return;
        };
        let anchor = units.iter().position(|u| matches!(u, Unit::User(_)));
        // Notices after the answer or plan (a rewind's, a fork's) are about
        // the turn as a whole: they follow it, out of the fold.
        let end_at = units.iter().position(|u| matches!(u, Unit::Assistant(n) | Unit::Plan(n) if *n == end));
        let after: Vec<usize> = end_at
            .map(|e| (e + 1..units.len()).filter(|&k| matches!(units[k], Unit::Notice(_))).collect())
            .unwrap_or_default();
        // After the anchor and without the answer, in order; plans and
        // messages sent while it worked stay out of the fold.
        let rest: Vec<(bool, &Unit)> = units
            .iter()
            .enumerate()
            .filter(|(k, u)| {
                Some(*k) != anchor
                    && !after.contains(k)
                    && !matches!(u, Unit::Assistant(n) if Some(*n) == answer)
            })
            .map(|(_, u)| (self.stays_out(u), u))
            .collect();
        if let Some(a) = anchor {
            self.emit_unit(out, &units[a], 0, turn, settled);
        }
        // Count what the fold hides, then show it if it is open.
        let was = (out.count_only, out.count);
        out.count_only = true;
        out.count = 0;
        self.emit_rest(out, &rest, turn, settled, true);
        let hidden_rows = out.count;
        (out.count_only, out.count) = was;
        let mut open = false;
        let name = self.turn_name(turn, members);
        let left: Vec<&Left<'_>> = lefts.iter().map(|&k| &self.left[k]).collect();
        if hidden_rows > 0 {
            let key = format!("f:{name}");
            open = self.is_open(&key);
            let start = anchor.map_or(members.first().copied(), |a| Some(units[a].first()));
            let since = left
                .iter()
                .map(|l| l.of.start_ms)
                .chain(start.map(|n| self.its[n].ts_ms))
                .min()
                .unwrap_or_default();
            let end = all
                .iter()
                .filter(|&&n| !after.iter().any(|&k| units[k].first() == n))
                .map(|&n| self.its[n].end_ms.unwrap_or(self.its[n].ts_ms))
                .chain(left.iter().map(|l| l.of.end_ms))
                .max()
                .unwrap_or(since);
            let worked_ms = end.saturating_sub(since);
            let count = sat16(hidden_rows);
            let unread = left.iter().filter(|l| l.steps > 0).map(|l| l.of.from).collect();
            let fold = RowKind::Fold { worked_ms, hidden: count, open, left: unread };
            out.push(|| self.row(key, fold, turn, 0, start));
        }
        self.emit_rest(out, &rest, turn, settled, open);
        if let Some(answer) = answer {
            let first = out.rows.len();
            self.emit_blocks(out, answer, 0, turn);
            if let Some(last) = out.rows[first..].last_mut() {
                last.acts = self.acts(turn, false);
            }
        }
        self.emit_changes(out, (turn, &name), &all, &left, end);
        for &k in &after {
            self.emit_unit(out, &units[k], 0, turn, settled);
        }
    }

    /// A unit a fold never hides: a plan, a message sent while it worked.
    fn stays_out(&self, unit: &Unit) -> bool {
        match unit {
            Unit::Plan(_) => true,
            Unit::User(n) => !self.its[*n].via.is_turn(),
            _ => false,
        }
    }

    /// A folded turn's units after its anchor: those that stay out at depth
    /// 0, and, when `hidden` (the fold is open, or rows are being counted),
    /// the runs between them at depth 1.
    fn emit_rest(
        &self,
        out: &mut Emit<'_, '_>,
        rest: &[(bool, &Unit)],
        turn: u32,
        settled: bool,
        hidden: bool,
    ) {
        let mut run: Vec<Unit> = Vec::new();
        for (out_of_fold, unit) in rest {
            if !*out_of_fold {
                run.push((*unit).clone());
                continue;
            }
            if hidden {
                self.emit_units(out, &run, 1, turn, settled);
            }
            run.clear();
            if !out.count_only {
                self.emit_unit(out, unit, 0, turn, settled);
            }
        }
        if hidden {
            self.emit_units(out, &run, 1, turn, settled);
        }
    }
}
