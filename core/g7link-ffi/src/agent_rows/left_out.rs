// SPDX-License-Identifier: MPL-2.0
//! The steps a thread is shown without until they're read: what a page left
//! out, and keeping it so as pages, steps and time come in.

use g7_agents_render as render;
use g7link_core as core;

use super::rows_from_render::thread_state;
use super::timeline::inputs;
use super::{signed_ms, unix_ms};
use crate::{AgentItem, AgentThreadState};

/// A file the steps left out changed.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentLeftFile {
    pub path: String,
    pub adds: u32,
    pub dels: u32,
}

quiet_debug!(AgentLeftFile { adds, dels });

/// Steps of one turn left out in a row (`AgentPage.left_out`). They're read
/// with `agent_read`, `before` one past `to`, those from `from` on; keep this
/// as it came while any of them is held.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentLeftOut {
    pub from: u64,
    pub to: u64,
    /// 0 where items have none.
    pub turn: u32,
    pub steps: u32,
    pub start_ms: i64,
    pub end_ms: i64,
    pub files: Vec<AgentLeftFile>,
    /// Files not named, with their lines.
    pub more: u32,
    pub adds: u32,
    pub dels: u32,
}

quiet_debug!(AgentLeftOut { from, to, turn, steps });

impl From<core::AgentLeftOut> for AgentLeftOut {
    fn from(l: core::AgentLeftOut) -> Self {
        AgentLeftOut {
            from: l.from,
            to: l.to,
            turn: l.turn.unwrap_or(0),
            steps: l.steps,
            start_ms: signed_ms(l.start),
            end_ms: signed_ms(l.end),
            files: l
                .files
                .into_iter()
                .map(|f| AgentLeftFile { path: f.path, adds: f.adds, dels: f.dels })
                .collect(),
            more: l.more,
            adds: l.adds,
            dels: l.dels,
        }
    }
}

impl From<render::LeftOut> for AgentLeftOut {
    fn from(l: render::LeftOut) -> Self {
        AgentLeftOut {
            from: l.from,
            to: l.to,
            turn: l.turn,
            steps: l.steps,
            start_ms: signed_ms(l.start_ms),
            end_ms: signed_ms(l.end_ms),
            files: l
                .files
                .into_iter()
                .map(|f| AgentLeftFile { path: f.path, adds: f.adds, dels: f.dels })
                .collect(),
            more: l.more.into(),
            adds: l.adds,
            dels: l.dels,
        }
    }
}

pub(super) fn render_left(left: &[AgentLeftOut]) -> Vec<render::LeftOut> {
    left.iter()
        .map(|l| render::LeftOut {
            from: l.from,
            to: l.to,
            turn: l.turn,
            steps: l.steps,
            start_ms: unix_ms(l.start_ms),
            end_ms: unix_ms(l.end_ms),
            files: l
                .files
                .iter()
                .map(|f| render::FileStat { path: f.path.clone(), adds: f.adds, dels: f.dels, open: false })
                .collect(),
            more: u16::try_from(l.more).unwrap_or(u16::MAX),
            adds: l.adds,
            dels: l.dels,
        })
        .collect()
}

/// What to hold of a thread after [`agent_items_meet`] or
/// [`agent_items_shorten`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentKept {
    /// The `seq`s of the items to let go, ascending.
    pub drop: Vec<u64>,
    pub left_out: Vec<AgentLeftOut>,
}

fn kept(items: &[render::ItemIn<'_>], (keep, left): (Vec<bool>, Vec<render::LeftOut>)) -> AgentKept {
    AgentKept {
        drop: items.iter().zip(keep).filter(|(_, keep)| !keep).map(|(i, _)| i.seq).collect(),
        left_out: left.into_iter().map(Into::into).collect(),
    }
}

/// A page was read (what it left out, and `from`, the `seq` it starts at):
/// what of the items held and what was left out of them stays beside it.
/// Steps read earlier stay when none is missing among them.
#[uniffi::export]
pub fn agent_items_meet(
    items: Vec<AgentItem>,
    left_out: Vec<AgentLeftOut>,
    page: Vec<AgentLeftOut>,
    from: u64,
) -> AgentKept {
    let items = inputs(&items, &[]);
    let met = render::meet(&items, &render_left(&left_out), &render_left(&page), from);
    kept(&items, met)
}

/// Leaves the steps out of a thread that got long, as a page does: `newest`
/// of the last turn's stay, and all of the turns the user opened (`open`, as
/// in `AgentTimeline.rows`).
#[uniffi::export]
pub fn agent_items_shorten(
    items: Vec<AgentItem>,
    left_out: Vec<AgentLeftOut>,
    state: AgentThreadState,
    newest: u32,
    open: Vec<String>,
) -> AgentKept {
    let items = inputs(&items, &[]);
    let newest = usize::try_from(newest).unwrap_or(usize::MAX);
    let left = render_left(&left_out);
    kept(&items, render::trim(&items, &left, Some(thread_state(state)), newest, &open))
}
