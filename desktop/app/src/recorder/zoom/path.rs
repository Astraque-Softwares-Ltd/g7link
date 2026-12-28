// SPDX-License-Identifier: GPL-3.0-or-later
//! Which part of the picture is seen when: how zooms look as they move.
//!
//! The view is on a spring that's damped just enough never to swing past where
//! it goes. Each new goal is a [`Leg`] that starts with the place and the speed
//! the one before had, so nothing ever jerks, and any moment can be worked out
//! by itself.

use std::ops::Range;

use super::{Aim, Spot, Track, View, Zoom};
use crate::{recorder::edit::Cuts, sys::fmp4::VIDEO_TIMESCALE};

/// How tight the spring is when it zooms, and when it follows the pointer. A
/// goal is nine tenths reached after 3.9 divided by this, in seconds.
const ZOOMS: f64 = 8.0;
const FOLLOWS: f64 = 5.0;
/// Before the next zoom it goes out in so many seconds: all of the picture is
/// seen in between, however near they are.
const OUT: f64 = 1.2;
/// The view stands still while what matters is this far from its edges.
pub(super) const MARGIN: f32 = 0.12;
/// How closely the pointer is looked at, in milliseconds.
const STEP: u32 = 100;
/// So long before a click the view begins to go there.
const BEFORE_CLICK: u32 = 700;
/// The pointer has to be away this long before the view goes after it.
const AWAY: u32 = 400;
/// It looks this far ahead for a place from which it needn't move again.
const AHEAD: u32 = 3_000;
/// The least time between two moves.
const REST: u32 = 600;

/// Side and middle, on the spring.
type State = [f64; 3];

#[derive(Debug, Clone, Copy)]
struct Leg {
    /// In seconds of the new video.
    since: f64,
    from: State,
    speed: State,
    goal: State,
    tight: f64,
}

fn state(view: View) -> State {
    [view.side, view.middle.x, view.middle.y].map(f64::from)
}

impl Leg {
    /// Where it is and how fast, at `at`.
    fn at(&self, at: f64) -> (State, State) {
        let (time, w) = ((at - self.since).max(0.0), self.tight);
        let left = (-w * time).exp();
        let mut both = (self.goal, [0.0; 3]);
        for n in 0..3 {
            let a = self.from[n] - self.goal[n];
            let b = self.speed[n] + w * a;
            both.0[n] += (a + b * time) * left;
            both.1[n] = (b - w * (a + b * time)) * left;
        }
        both
    }
}

/// The view through all of a video. Times that are asked for are the
/// recording's; what's cut out doesn't count as time, so a zoom goes on
/// smoothly over a cut.
#[derive(Debug, Clone, Default)]
pub(crate) struct Path {
    legs: Vec<Leg>,
    cuts: Cuts,
}

fn secs(ticks: u64) -> f64 {
    ticks as f64 / f64::from(VIDEO_TIMESCALE)
}

fn millis(ticks: u64) -> u32 {
    u32::try_from(ticks / u64::from(VIDEO_TIMESCALE / 1000)).unwrap_or(u32::MAX)
}

fn ticks(millis: u32) -> u64 {
    u64::from(millis) * u64::from(VIDEO_TIMESCALE / 1000)
}

impl Path {
    pub(crate) fn new(zooms: &[Zoom], track: &Track, cuts: &Cuts) -> Self {
        let mut path = Self { legs: Vec::new(), cuts: cuts.clone() };
        let since = |at: u64| secs(cuts.kept_before(at));
        for (n, zoom) in zooms.iter().enumerate() {
            let goals = match zoom.aim {
                Aim::At(spot) => vec![(zoom.when.start, View::of(spot, zoom.depth))],
                Aim::Pointer => follow(zoom, track),
            };
            let (start, end) = (since(zoom.when.start), since(zoom.when.end));
            let next = zooms.get(n + 1).map_or(f64::INFINITY, |next| since(next.when.start));
            // A short one is at least half as long as it was to be.
            let out = end.min((next - OUT).max((start + end) / 2.0));
            for (n, (at, view)) in goals.into_iter().enumerate() {
                let at = since(at);
                if n == 0 || at < out {
                    path.go(at, view, if n == 0 { ZOOMS } else { FOLLOWS });
                }
            }
            path.go(out, View::WHOLE, ZOOMS);
        }
        path
    }

    /// From `since` on, in seconds of the new video, it goes to `view`.
    fn go(&mut self, since: f64, view: View, tight: f64) {
        let goal = state(view);
        if since <= 0.0 {
            // A video that begins zoomed in doesn't zoom first.
            self.legs.clear();
        }
        let start = if since <= 0.0 { goal } else { state(View::WHOLE) };
        let (from, speed) = self.legs.last().map_or((start, [0.0; 3]), |leg| leg.at(since));
        // What was to happen in a part that's cut out never does.
        while self.legs.last().is_some_and(|leg| leg.since >= since) {
            self.legs.pop();
        }
        self.legs.push(Leg { since, from, speed, goal, tight });
    }

    /// What's seen at `at` ticks of the recording.
    pub(crate) fn at(&self, at: u64) -> View {
        let at = secs(self.cuts.kept_before(at));
        let next = self.legs.partition_point(|leg| leg.since <= at);
        let Some(leg) = next.checked_sub(1).and_then(|n| self.legs.get(n)) else { return View::WHOLE };
        let ([side, x, y], _) = leg.at(at);
        let view = View { middle: Spot { x: x as f32, y: y as f32 }, side: side as f32 }.inside();
        if view.is_whole() { View::WHOLE } else { view }
    }

    /// It never shows anything but all of the picture.
    pub(crate) fn is_still(&self) -> bool {
        self.legs.is_empty()
    }

    /// Whether all of the picture is seen all the time from `when.start` on,
    /// looked at every `step`.
    pub(crate) fn is_whole(&self, when: Range<u64>, step: u64) -> bool {
        let mut times = when.step_by(usize::try_from(step).unwrap_or(1).max(1));
        self.is_still() || times.all(|at| self.at(at).is_whole())
    }
}

/// Where the view goes in a zoom that follows the pointer, and when. It stands
/// still as long as it can.
fn follow(zoom: &Zoom, track: &Track) -> Vec<(u64, View)> {
    let (from, to) = (millis(zoom.when.start), millis(zoom.when.end));
    let clicks: Vec<(u32, Spot)> =
        track.clicks.iter().copied().filter(|(at, _)| (from..=to).contains(at)).collect();
    let Some(start) = clicks.first().map(|(at, _)| *at).or(Some(from)) else { return Vec::new() };
    // Until the first click it's on its way there.
    let first = View::of(
        settle(track, &clicks, start.min(from + 2 * BEFORE_CLICK).max(from), to, zoom.depth),
        zoom.depth,
    );
    let mut goals = vec![(zoom.when.start, first)];
    let mut now = first;
    let mut moved = from;
    let mut click = clicks.iter().peekable();
    let mut at = from + STEP;
    let mut away = 0;
    while at < to {
        while click.next_if(|(when, _)| *when < at).is_some() {}
        // A click that would be too near to the edge is what matters most.
        let next = click.peek().copied();
        let due = next.filter(|(when, spot)| *when <= at + BEFORE_CLICK && !now.shows(*spot, MARGIN));
        let pointer = track.pointer_at(at).filter(|_| start <= at);
        away = if pointer.is_some_and(|spot| !now.shows(spot, MARGIN / 2.0)) { away + STEP } else { 0 };
        let coming = next.is_some_and(|(when, _)| *when <= at + 2 * BEFORE_CLICK);
        let looks = match due {
            Some((when, _)) => Some(*when),
            None if away >= AWAY && !coming => Some(at),
            None => None,
        };
        if let Some(looks) = looks.filter(|_| at >= moved + REST) {
            let view = View::of(settle(track, &clicks, looks, to, zoom.depth), zoom.depth);
            if view.middle.far_from(now.middle) > 0.01 {
                goals.push((ticks(at), view));
                (now, moved) = (view, at);
            }
            away = 0;
        }
        at += STEP;
    }
    goals
}

/// The middle of the view that shows what's at `from`, and as much as fits of
/// what comes after it.
fn settle(track: &Track, clicks: &[(u32, Spot)], from: u32, to: u32, depth: f32) -> Spot {
    let room = (1.0 - 2.0 * MARGIN) / depth;
    let until = to.min(from.saturating_add(AHEAD));
    let mut all: Option<super::Patch> = None;
    let mut add = |spot: Spot| {
        let more = all.map_or(super::Patch::at(spot), |all| all.with(spot));
        let fits = more.side() <= room;
        if fits {
            all = Some(more);
        }
        fits
    };
    // Clicks first: the pointer may go anywhere between them.
    let near = clicks.iter().filter(|(at, _)| (from..=until).contains(at));
    let clicked = near.map(|(_, spot)| *spot).take_while(|spot| add(*spot)).count();
    if clicked == 0 {
        let steps = (from..until.max(from + 1)).step_by(STEP as usize);
        let _ = steps.filter_map(|at| track.pointer_at(at)).take_while(|spot| add(*spot)).count();
    }
    all.map_or(Spot::MIDDLE, |all| all.middle())
}
