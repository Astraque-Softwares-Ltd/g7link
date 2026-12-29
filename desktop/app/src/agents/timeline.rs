// SPDX-License-Identifier: GPL-3.0-or-later
//! The open view's rows: when they are computed, off the GUI thread, and the
//! queue the timeline model takes them from.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use g7_agents::api::{self, SessionState, State};
use g7_agents_render as render;

use super::*;
use crate::core_host;

// ---- The timeline's rows ----

/// What the rows are computed from, taken under the bridge's lock.
#[derive(Debug, Clone)]
pub(super) struct Snapshot {
    pub(super) generation: u64,
    pub(super) entries: Vec<Arc<Entry>>,
    pub(super) left_out: Vec<render::LeftOut>,
    /// Runs of them being read.
    pub(super) reading: Vec<u64>,
    pub(super) state: render::ThreadState,
    pub(super) since_ms: u64,
    pub(super) marks: Vec<render::Mark>,
    pub(super) open: Vec<String>,
    pub(super) wraps: Vec<String>,
    pub(super) turns: Arc<Vec<api::TurnInfo>>,
    pub(super) turn_paths: Arc<HashMap<u32, Vec<api::TurnFile>>>,
    /// The thread's last rewind can be undone.
    pub(super) undo: bool,
    pub(super) left: Vec<(String, String)>,
}

pub(super) fn thread_state(state: State) -> render::ThreadState {
    match state {
        State::Working => render::ThreadState::Working,
        State::Waiting => render::ThreadState::Waiting,
        State::Done => render::ThreadState::Done,
        State::Failed => render::ThreadState::Failed,
        State::Interrupted => render::ThreadState::Interrupted,
    }
}

/// A session as a thread's state: what it does now, for the live line and
/// the folds.
pub(super) fn session_state(state: SessionState) -> render::ThreadState {
    match state {
        SessionState::Working => render::ThreadState::Working,
        SessionState::NeedsYou | SessionState::NeedsYouGuess => render::ThreadState::Waiting,
        SessionState::Idle | SessionState::Ended => render::ThreadState::Done,
    }
}

/// What the open thread or session does, and since when.
fn state_of(s: &BridgeState, open: &OpenView) -> (render::ThreadState, u64) {
    match open.kind {
        OpenKind::Thread => s
            .threads
            .get(&open.id)
            .map_or((render::ThreadState::Done, 0), |t| (thread_state(t.state), t.state_since_ms)),
        OpenKind::Session => s
            .sessions
            .iter()
            .find(|x| x.id == open.id)
            .map_or((render::ThreadState::Done, 0), |x| (session_state(x.state), x.state_since_ms)),
        OpenKind::Preview => (render::ThreadState::Done, 0),
    }
}

pub(super) fn snapshot(s: &BridgeState) -> Option<Snapshot> {
    let open = s.open.as_ref()?;
    let (state, since_ms) = state_of(s, open);
    let now = now_ms();
    let undo = open.kind == OpenKind::Thread
        && s.threads.get(&open.id).and_then(|t| t.undo).is_some_and(|u| u.until_ms > now);
    Some(Snapshot {
        generation: open.generation,
        entries: open.entries.clone(),
        left_out: open.left_out.clone(),
        reading: open.reading.clone(),
        state,
        since_ms,
        marks: open.marks(),
        open: open.open_keys.clone(),
        wraps: open.wraps.clone(),
        turns: open.turns.clone(),
        turn_paths: open.turn_paths.clone(),
        undo,
        left: open.left.clone(),
    })
}

/// The rows on screen for the open view, and the timeline that makes them.
#[derive(Default)]
pub(super) struct Render {
    generation: u64,
    timeline: render::Timeline,
    pub(super) shown: Vec<Arc<ModelRow>>,
    /// Each row on screen with what it was built from, to reuse it unchanged.
    pub(super) built: HashMap<String, (render::Row, rows::Extra, Arc<ModelRow>)>,
    pub(super) palette: CodePalette,
    /// When a turn still recording its changes is drawn again (one timer at a time).
    recording_at: Option<u64>,
}

impl std::fmt::Debug for Render {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Render")
            .field("generation", &self.generation)
            .field("shown", &self.shown.len())
            .finish_non_exhaustive()
    }
}

impl Render {
    /// Starts over for the view `generation` (none shown yet).
    pub(super) fn reset(&mut self, generation: u64) {
        self.generation = generation;
        self.timeline = render::Timeline::new();
        self.shown.clear();
        self.built.clear();
        self.recording_at = None;
    }

    /// The rows for `snap`, and what changed from the ones shown; `None`
    /// when `snap` is of another view than this one.
    pub(super) fn update(&mut self, snap: &Snapshot) -> Option<Vec<RowOp>> {
        if snap.generation != self.generation {
            return None;
        }
        let items: Vec<render::ItemIn<'_>> = snap.entries.iter().filter_map(|e| e.item_in()).collect();
        let by_id: HashMap<&str, &Entry> = snap.entries.iter().map(|e| (e.item.id.as_str(), &**e)).collect();
        let paths: Vec<Vec<render::TurnFileIn<'_>>> = snap
            .turns
            .iter()
            .map(|t| {
                snap.turn_paths
                    .get(&t.turn)
                    .map_or_else(Vec::new, |f| f.iter().map(history::file_in).collect())
            })
            .collect();
        let turns: Vec<render::TurnIn<'_>> =
            snap.turns.iter().zip(&paths).map(|(t, p)| history::turn_in(t, p)).collect();
        let ctx = render::Ctx {
            state: snap.state,
            state_since_ms: snap.since_ms,
            now_ms: now_ms(),
            marks: &snap.marks,
            open: &snap.open,
            turns: &turns,
            left_out: &snap.left_out,
        };
        let rows = self.timeline.rows(&items, &ctx);
        // Undo goes on the newest rewind's notice, while the thread can undo it.
        let undo_key = rows
            .iter()
            .rev()
            .find(
                |r| matches!(r.kind, render::RowKind::Notice { notice: Some(n), .. } if rows::is_undoable(n)),
            )
            .map(|r| r.key.clone());
        let mut built = HashMap::with_capacity(rows.len());
        let mut shown = Vec::with_capacity(rows.len() + 1);
        // The plan whose blocks follow: its card ends with a foot after them.
        let mut plan: Option<PlanCard> = None;
        for row in rows {
            let in_plan = plan.as_ref().is_some_and(|p| p.item_id == row.item_id)
                && matches!(row.kind, render::RowKind::Block { .. });
            if !in_plan && let Some(card) = plan.take() {
                shown.push(Arc::new(card.foot()));
            }
            if let render::RowKind::Plan { state, more, open, .. } = &row.kind {
                plan = Some(PlanCard {
                    item_id: row.item_id.clone(),
                    state: *state,
                    more: *more,
                    open: *open,
                    turn: row.turn,
                    depth: row.depth,
                });
            }
            let entry = by_id.get(row.item_id.as_str());
            let extra = rows::Extra {
                when_ms: entry.map_or(0, |e| e.item.end_ms.unwrap_or(e.item.ts_ms)),
                truncated: entry.is_some_and(|e| e.item.truncated),
                wrapped: snap.wraps.contains(&row.key),
                in_plan,
                images: entry.map_or(0, |e| u8::try_from(e.item.images.len()).unwrap_or(u8::MAX)),
                undo: snap.undo && undo_key.as_deref() == Some(row.key.as_str()),
                loading: matches!(row.kind, render::RowKind::LeftOut { from, .. } if snap.reading.contains(&from)),
            };
            let left = (!snap.left.is_empty() && undo_key.as_deref() == Some(row.key.as_str()))
                .then(|| rows::left_row(&row.item_id, row.turn, row.depth, &snap.left));
            let model = match self.built.remove(&row.key) {
                Some((old, old_extra, model)) if old == row && old_extra == extra => model,
                _ => {
                    let source = entry
                        .and_then(|e| e.item.tool.as_ref())
                        .and_then(|t| t.detail.as_deref())
                        .unwrap_or_default();
                    Arc::new(rows::model_row(&row, extra, source, &self.palette))
                }
            };
            shown.push(model.clone());
            built.insert(row.key.clone(), (row, extra, model));
            if let Some(left) = left {
                shown.push(Arc::new(left));
            }
        }
        if let Some(card) = plan.take() {
            shown.push(Arc::new(card.foot()));
        }
        let ops = rows::row_ops(&self.shown, &shown);
        self.shown = shown;
        self.built = built;
        Some(ops)
    }

    pub(super) fn row(&self, key: &str) -> Option<&Arc<ModelRow>> {
        self.shown.iter().find(|r| r.key() == key)
    }
}

/// A plan's card in the rows: its head (the render crate's `Plan` row),
/// its blocks, then a foot this adds.
struct PlanCard {
    item_id: String,
    state: render::PlanState,
    more: u16,
    open: bool,
    turn: u32,
    depth: u8,
}

impl PlanCard {
    fn foot(&self) -> ModelRow {
        rows::plan_foot(&self.item_id, self.state, self.more, self.open, self.turn, self.depth)
    }
}

#[derive(Debug, Default)]
pub(super) struct RenderGate {
    running: bool,
    again: bool,
}

/// The rows of the open view are computed again, off the GUI thread: one
/// run at a time, and once more after it when something changed meanwhile.
pub(super) fn rerender() {
    {
        let mut gate = bridge().render_gate();
        if gate.running {
            gate.again = true;
            return;
        }
        gate.running = true;
    }
    if core_host::try_host().is_none() {
        bridge().render_gate().running = false;
        return;
    }
    core_host::spawn(async {
        let _ = tokio::task::spawn_blocking(|| render_until_settled(bridge())).await;
    });
}

fn render_until_settled(bridge: &Bridge) {
    /// A run that ends by panicking lets the next one start.
    struct Running<'a>(&'a Bridge);
    impl Drop for Running<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                self.0.render_gate().running = false;
            }
        }
    }
    let _running = Running(bridge);
    loop {
        let snap = {
            let mut s = bridge.lock();
            if let Some(state) = s.open.as_ref().map(|open| state_of(&s, open).0)
                && let Some(open) = s.open.as_mut()
            {
                open.fit(state);
            }
            snapshot(&s)
        };
        if let Some(snap) = snap {
            render_once(bridge, &snap);
        }
        let mut gate = bridge.render_gate();
        if !gate.again {
            gate.running = false;
            return;
        }
        gate.again = false;
    }
}

fn render_once(bridge: &Bridge, snap: &Snapshot) {
    let mut render = bridge.render();
    let Some(ops) = render.update(snap) else { return };
    if !ops.is_empty() {
        bridge.send_ui(UiUpdate::Ops(ops), &render.shown);
    }
    // A turn still recording its changes says so a second after it ended.
    let due = history::recording_due(&snap.turns, now_ms());
    if due.is_some() && due != render.recording_at && core_host::try_host().is_some() {
        render.recording_at = due;
        let (generation, at) = (snap.generation, due.unwrap_or_default());
        core_host::spawn(async move {
            tokio::time::sleep(Duration::from_millis(at.saturating_sub(now_ms()))).await;
            let mut render = super::bridge().render();
            if render.generation == generation && render.recording_at == Some(at) {
                render.recording_at = None;
                drop(render);
                rerender();
            }
        });
    }
}

/// The view `generation` starts with no rows (opened, closed, or its host
/// went away); the model is told at once.
pub(super) fn reset_rows(bridge: &Bridge, generation: u64) {
    let mut render = bridge.render();
    render.reset(generation);
    bridge.send_ui(UiUpdate::Reset(Vec::new()), &[]);
}

// ---- The timeline model's queue ----

pub(super) type Waker = Arc<dyn Fn() -> bool + Send + Sync>;

/// Updates for `AgentTimeline`, applied on the GUI thread in order. When the
/// GUI falls behind, what's queued gives way to one `Reset`.
#[derive(Default)]
pub(super) struct Feed {
    pub(super) queue: VecDeque<UiUpdate>,
    pub(super) scheduled: bool,
    pub(super) waker: Option<Waker>,
}

impl std::fmt::Debug for Feed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Feed")
            .field("queued", &self.queue.len())
            .field("scheduled", &self.scheduled)
            .field("attached", &self.waker.is_some())
            .finish()
    }
}

impl Feed {
    /// Queues `update`, after which the rows are `after`; true when the GUI
    /// must be woken to take it.
    pub(super) fn push(&mut self, update: UiUpdate, after: &[Arc<ModelRow>]) -> bool {
        if self.queue.len() >= UI_QUEUE {
            self.queue.clear();
            self.queue.push_back(UiUpdate::Reset(after.to_vec()));
        } else {
            self.queue.push_back(update);
        }
        !std::mem::replace(&mut self.scheduled, true)
    }

    pub(super) fn take(&mut self) -> Vec<UiUpdate> {
        self.scheduled = false;
        self.queue.drain(..).collect()
    }
}
