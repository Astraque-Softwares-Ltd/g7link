// SPDX-License-Identifier: GPL-3.0-or-later
//! Proposes zooms for a recording that's over, so that it knows what comes
//! next: to go in before a click, and not to go out for a moment.

use std::ops::Range;

use super::{Aim, LEAST_DEPTH, Patch, Spot, Track, Zoom, path::MARGIN};
use crate::sys::fmp4::VIDEO_TIMESCALE;

// All in milliseconds.

/// It begins to go in so long before the first click.
const LEAD: u32 = 550;
/// And stays so long after the last.
const HOLD: u32 = 1_500;
/// One that would have to end sooner than this after its last click isn't worth
/// it.
const LEAST: u32 = 1_000;
/// The most it stays for what still happens there, such as typing.
const LONGEST_HOLD: u32 = 12_000;
/// Two shots with less than this of all the picture between them are one: it
/// never goes out only to come in again.
const APART: u32 = 1_500;
/// All of the picture is seen this long at the beginning, and at the end.
const OPENING: u32 = 2_000;
const CLOSING: u32 = 1_000;
/// Clicks in one place that are this near to each other are one shot.
const TOGETHER: u32 = 3_000;
/// It moves from one place to another at most this often, on the whole.
const PER_MOVE: u32 = 2_500;
/// A zoom each so often, on the whole.
const PER_ZOOM: u32 = 7_500;

/// More of the picture than this changes when it's scrolled, or a page comes.
const MUCH: f32 = 0.2;
/// That often in a row it's scrolling.
const SCROLLS: usize = 4;
/// The changes of one movement are this near to each other.
const FLOWS: u32 = 250;

/// By itself it isn't deeper than this, however sharp the screen is.
const DEEP: f32 = 2.0;

/// Clicks that are seen together.
#[derive(Debug, Clone)]
struct Shot {
    first: u32,
    last: u32,
    /// Where they are, without those it has to move for.
    patches: Vec<Patch>,
}

impl Shot {
    fn all(&self) -> Patch {
        let corners = |p: &Patch| [Spot { x: p.left, y: p.top }, Spot { x: p.right, y: p.bottom }];
        let mut spots = self.patches.iter().flat_map(corners);
        let first = Patch::at(spots.next().unwrap_or(Spot::MIDDLE));
        spots.fold(first, Patch::with)
    }
}

fn ticks(millis: u32) -> u64 {
    u64::from(millis) * u64::from(VIDEO_TIMESCALE / 1000)
}

/// The zooms for a recording that's `length` milliseconds long. None is deeper
/// than `most`, which its pixels allow.
pub(crate) fn plan(track: &Track, length: u32, most: f32) -> Vec<Zoom> {
    let deep = most.min(DEEP);
    if deep < LEAST_DEPTH || length <= OPENING + CLOSING {
        return Vec::new();
    }
    let scrolling = scrolling(track);
    let counts = |(at, _): &&(u32, Spot)| {
        let next = scrolling.partition_point(|when| when.end <= *at);
        let scrolls = scrolling.get(next).is_some_and(|when| when.contains(at));
        (OPENING..length - CLOSING).contains(at) && !scrolls
    };
    let mut shots: Vec<Shot> = Vec::new();
    for (at, spot) in track.clicks.iter().filter(counts) {
        add(&mut shots, *at, *spot, deep);
    }
    let end = |shot: &Shot| hold(track, shot, &scrolling).min(length - CLOSING);
    let mut shots: Vec<(Shot, u32)> = join(shots, deep, end);
    shots.retain(|(shot, end)| !is_restless(shot) && *end >= shot.last + LEAST);
    thin(&mut shots, ((length + PER_ZOOM / 2) / PER_ZOOM).max(1) as usize);
    let zoom = |(shot, end): (Shot, u32)| Zoom {
        when: ticks(shot.first.saturating_sub(LEAD))..ticks(end),
        depth: shot.patches.iter().map(fitting).fold(deep, f32::min).max(LEAST_DEPTH),
        aim: Aim::Pointer,
    };
    shots.into_iter().map(zoom).collect()
}

/// How deep a view may be to show all of a patch, away from its edges.
fn fitting(patch: &Patch) -> f32 {
    (1.0 - 2.0 * MARGIN) / patch.side().max(0.01)
}

/// Adds a click to the last shot if it belongs there, or begins one.
fn add(shots: &mut Vec<Shot>, at: u32, spot: Spot, deep: f32) {
    if let Some(shot) = shots.last_mut().filter(|shot| at.saturating_sub(shot.last) < TOGETHER)
        && let Some(patch) = shot.patches.last_mut()
        && fitting(&patch.with(spot)) >= deep
    {
        *patch = patch.with(spot);
        shot.last = at;
        return;
    }
    shots.push(Shot { first: at, last: at, patches: vec![Patch::at(spot)] });
}

/// Until when a shot is worth looking at: as long as something still changes
/// there, and not when all of the picture moves away.
fn hold(track: &Track, shot: &Shot, scrolling: &[Range<u32>]) -> u32 {
    let mut end = shot.last + HOLD;
    let from = track.stirs.partition_point(|stir| stir.at <= shot.last);
    let near = shot.patches.last().copied().unwrap_or(Patch::at(Spot::MIDDLE));
    for stir in &track.stirs[from..] {
        if stir.at > end || stir.at > shot.last + LONGEST_HOLD {
            break;
        }
        if stir.share < MUCH && near.far_from(stir.patch.middle()) < 0.2 {
            end = end.max(stir.at + HOLD * 2 / 3);
        }
    }
    let scrolled = scrolling.get(scrolling.partition_point(|when| when.start <= shot.last));
    scrolled.map_or(end, |when| end.min(when.start))
}

/// Makes shots that would hardly be apart into one, and gives each its end.
fn join(shots: Vec<Shot>, deep: f32, end: impl Fn(&Shot) -> u32) -> Vec<(Shot, u32)> {
    let mut joined: Vec<(Shot, u32)> = Vec::with_capacity(shots.len());
    for shot in shots {
        let ends = end(&shot);
        match joined.last_mut() {
            Some((before, until)) if shot.first < *until + LEAD + APART => {
                before.last = shot.last;
                before.patches.extend(shot.patches);
                *until = ends;
                // A little less deep, and it needn't move.
                let all = before.all();
                if fitting(&all) >= LEAST_DEPTH.max(deep * 0.7) {
                    before.patches = vec![all];
                }
            }
            _ => joined.push((shot, ends)),
        }
    }
    joined
}

/// It would have to move about all the time.
fn is_restless(shot: &Shot) -> bool {
    let moves = shot.patches.len() - 1;
    moves > 1 && (shot.last - shot.first) / (moves as u32) < PER_MOVE
}

/// Leaves this many: those that show the most.
fn thin(shots: &mut Vec<(Shot, u32)>, most: usize) {
    let mut shortest: Vec<usize> = (0..shots.len()).collect();
    shortest.sort_by_key(|n| shots[*n].1 - shots[*n].0.first);
    shortest.truncate(shots.len().saturating_sub(most));
    let mut stays = vec![true; shots.len()];
    shortest.into_iter().for_each(|n| stays[n] = false);
    let mut stays = stays.into_iter();
    shots.retain(|_| stays.next().unwrap_or(true));
}

/// When it was scrolled: much of the picture changed again and again.
fn scrolling(track: &Track) -> Vec<Range<u32>> {
    let mut found: Vec<Range<u32>> = Vec::new();
    let mut run: Option<(Range<u32>, usize)> = None;
    let mut done = |run: Option<(Range<u32>, usize)>| {
        found.extend(run.filter(|(_, count)| *count >= SCROLLS).map(|(when, _)| when));
    };
    for stir in track.stirs.iter().filter(|stir| stir.share >= MUCH) {
        run = match run {
            Some((when, count)) if stir.at < when.end + FLOWS => Some((when.start..stir.at + 1, count + 1)),
            before => {
                done(before);
                Some((stir.at..stir.at + 1, 1))
            }
        };
    }
    done(run);
    found
}

// ---- Without clicks ----

/// The pointer stands still when it moves less than this.
const STILL: f32 = 0.006;
/// It has to for this long before what changes is taken for a click's work:
/// what changes as it comes to rest only shows that it's there.
const SETTLED: u32 = 180;
/// Something changes this near to a click.
const NEAR: f32 = 0.12;
/// Who goes somewhere to click does it within this time.
const ARRIVED: u32 = 1_500;
/// A tooltip comes about so long after the pointer rests, and is small.
const TOOLTIP: Range<u32> = 450..1_100;
const TOOLTIP_SHARE: f32 = 0.012;

/// Where it was likely clicked, by what the pointer did and what changed. For
/// desktops that don't tell.
pub(super) fn likely_clicks(track: &Track) -> Vec<(u32, Spot)> {
    let scrolling = scrolling(track);
    let mut clicks = Vec::new();
    for (when, spot) in rests(track) {
        let from = track.stirs.partition_point(|stir| stir.at < when.start);
        let mut before = None;
        for stir in track.stirs[from..].iter().take_while(|stir| stir.at < when.end.saturating_add(SETTLED)) {
            // It begins now, and hasn't gone on all the time.
            let begins = before.is_none_or(|before| stir.at > before + FLOWS);
            before = Some(stir.at);
            let since = stir.at - when.start;
            let tooltip = TOOLTIP.contains(&since) && stir.share < TOOLTIP_SHARE;
            // A key turns pages too, but then the pointer has lain there for long.
            let page = stir.share >= MUCH;
            let near = if page { since < ARRIVED } else { stir.patch.far_from(spot) < NEAR };
            let scrolls = scrolling.iter().any(|when| when.contains(&stir.at));
            if begins && near && since >= SETTLED && !tooltip && !scrolls {
                // The change comes a moment after the click.
                clicks.push((stir.at.saturating_sub(80), spot));
                break;
            }
        }
    }
    clicks
}

/// When the pointer stood still, and where.
fn rests(track: &Track) -> Vec<(Range<u32>, Spot)> {
    let mut rests: Vec<(Range<u32>, Spot)> = Vec::new();
    let nexts = track.pointer.iter().skip(1).map(|(at, _)| *at).chain([u32::MAX]);
    for (&(at, spot), until) in track.pointer.iter().zip(nexts) {
        match rests.last_mut() {
            Some((when, rest)) if when.end == at && spot.far_from(*rest) < STILL => when.end = until,
            _ => rests.push((at..until, spot)),
        }
    }
    rests.retain(|(when, _)| when.end - when.start >= SETTLED);
    rests
}
