// SPDX-License-Identifier: GPL-3.0-or-later
//! The zooms of a recording as the user changes them: in order, apart from
//! each other, and inside the recording.

use std::ops::Range;

use super::{Aim, LEAST_DEPTH, MOST_DEPTH, Spot, View, Zoom};
use crate::sys::fmp4::VIDEO_TIMESCALE;

/// A shorter one would go out before it's in.
pub(crate) const SHORTEST: u64 = VIDEO_TIMESCALE as u64;
/// How long one is that's added at a place.
const USUAL: u64 = 3 * VIDEO_TIMESCALE as u64;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Zooms {
    length: u64,
    all: Vec<Zoom>,
}

impl Zooms {
    /// Of a recording that's `length` long, without any.
    pub(crate) fn new(length: u64) -> Self {
        Self { length, all: Vec::new() }
    }

    pub(crate) fn all(&self) -> &[Zoom] {
        &self.all
    }

    pub(crate) fn clear(&mut self) {
        self.all.clear();
    }

    /// The room between the zoom before `n` and the one after it.
    fn room(&self, n: usize, after: usize) -> Range<u64> {
        let start = n.checked_sub(1).and_then(|n| self.all.get(n)).map_or(0, |zoom| zoom.when.end);
        start..self.all.get(after).map_or(self.length, |zoom| zoom.when.start)
    }

    /// Adds one for this part, or one of the usual length if it's empty. There
    /// may be no room.
    pub(crate) fn add(&mut self, part: Range<u64>, depth: f32, aim: Aim) -> bool {
        let n = self.all.partition_point(|zoom| zoom.when.end <= part.start);
        let room = self.room(n, n);
        let wanted = if part.end > part.start { part.end - part.start } else { USUAL };
        let from = part.start.max(room.start);
        let when = within(from..from.saturating_add(wanted.max(SHORTEST)), &room);
        let fits = room.contains(&part.start) && when.end - when.start >= SHORTEST;
        if fits {
            self.all.insert(n, Zoom { when, depth: depth.clamp(LEAST_DEPTH, MOST_DEPTH), aim });
        }
        fits
    }

    /// Adds those of `planned` that have room beside what's there.
    pub(crate) fn fill(&mut self, planned: Vec<Zoom>) {
        for zoom in planned {
            let n = self.all.partition_point(|old| old.when.end <= zoom.when.start);
            let room = self.room(n, n);
            if room.start <= zoom.when.start && zoom.when.end <= room.end {
                self.all.insert(n, zoom);
            }
        }
    }

    pub(crate) fn remove(&mut self, n: usize) {
        if n < self.all.len() {
            self.all.remove(n);
        }
    }

    /// Moves it, or its ends, as far as the others let it.
    pub(crate) fn put(&mut self, n: usize, when: Range<u64>) {
        let room = self.room(n, n + 1);
        let Some(zoom) = self.all.get_mut(n) else { return };
        let old = zoom.when.clone();
        let when = when.start.min(self.length)..when.end.min(self.length.saturating_mul(2));
        // Times that went through the window aren't exact any more.
        let same = |a: u64, b: u64| a.abs_diff(b) <= u64::from(VIDEO_TIMESCALE / 1000);
        zoom.when = if same(when.end.saturating_sub(when.start), old.end - old.start) {
            within(when.start..when.start + (old.end - old.start), &room)
        } else if same(when.start, old.start) {
            old.start..when.end.clamp((old.start + SHORTEST).min(room.end), room.end)
        } else {
            when.start.clamp(room.start, old.end.saturating_sub(SHORTEST).max(room.start))..old.end
        };
    }

    pub(crate) fn deepen(&mut self, n: usize, depth: f32) {
        if let Some(zoom) = self.all.get_mut(n).filter(|_| depth.is_finite()) {
            zoom.depth = depth.clamp(LEAST_DEPTH, MOST_DEPTH);
        }
    }

    pub(crate) fn follow(&mut self, n: usize) {
        if let Some(zoom) = self.all.get_mut(n) {
            zoom.aim = Aim::Pointer;
        }
    }

    /// Moves what it shows by a share of what's seen of the picture. `now` is
    /// what's seen when it followed the pointer until here.
    pub(crate) fn pan(&mut self, n: usize, by: Spot, now: Spot) {
        let Some(zoom) = self.all.get_mut(n).filter(|_| by.x.is_finite() && by.y.is_finite()) else { return };
        let from = if let Aim::At(spot) = zoom.aim { spot } else { now };
        let from = View::of(from, zoom.depth);
        let middle = Spot { x: from.middle.x + by.x * from.side, y: from.middle.y + by.y * from.side };
        zoom.aim = Aim::At(View::of(middle, zoom.depth).middle);
    }
}

/// `when` moved into `room`, and as long as that lets it be.
fn within(when: Range<u64>, room: &Range<u64>) -> Range<u64> {
    let length = (when.end - when.start).min(room.end.saturating_sub(room.start));
    let start = when.start.clamp(room.start, (room.end.saturating_sub(length)).max(room.start));
    start..start + length
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = VIDEO_TIMESCALE as u64;

    fn times(zooms: &Zooms) -> Vec<(u64, u64)> {
        zooms.all().iter().map(|zoom| (zoom.when.start / S, zoom.when.end / S)).collect()
    }

    fn some() -> Zooms {
        let mut zooms = Zooms::new(30 * S);
        assert!(zooms.add(10 * S..14 * S, 2.0, Aim::Pointer) && zooms.add(20 * S..20 * S, 9.0, Aim::Pointer));
        zooms
    }

    #[test]
    fn they_are_added_where_there_is_room() {
        let mut zooms = some();
        assert_eq!(times(&zooms), [(10, 14), (20, 23)]);
        assert_eq!(zooms.all()[1].depth, MOST_DEPTH);
        assert!(!zooms.add(12 * S..12 * S, 2.0, Aim::Pointer), "there's one");
        assert!(zooms.add(18 * S..18 * S, 2.0, Aim::Pointer), "a little earlier");
        assert!(zooms.add(0..9 * S, 2.0, Aim::Pointer));
        assert!(zooms.add(29 * S..29 * S, 2.0, Aim::Pointer));
        assert_eq!(times(&zooms), [(0, 9), (10, 14), (17, 20), (20, 23), (27, 30)]);
        assert!(zooms.add(9 * S + S / 2..9 * S + S / 2, 2.0, Aim::Pointer), "just enough");
        assert_eq!(times(&zooms)[1], (9, 10));
        assert!(!zooms.add(30 * S..30 * S, 2.0, Aim::Pointer), "the end");
        let mut short = Zooms::new(S / 2);
        assert!(!short.add(0..0, 2.0, Aim::Pointer), "all of it is too short");
    }

    #[test]
    fn moved_and_stretched_they_stay_apart() {
        let mut zooms = some();
        zooms.put(0, 18 * S..22 * S);
        assert_eq!(times(&zooms), [(16, 20), (20, 23)], "moved against the next one");
        zooms.put(0, 8 * S - 1..12 * S);
        zooms.put(0, 8 * S - 2..14 * S);
        assert_eq!(zooms.all()[0].when, 8 * S - 1..14 * S, "a rounded time is the same one");
        zooms.put(0, 10 * S..14 * S);
        zooms.put(0, 0..4 * S);
        zooms.put(0, 0..25 * S);
        assert_eq!(times(&zooms), [(0, 20), (20, 23)], "stretched against it");
        let (from, to) = (30 * S, 20 * S);
        zooms.put(0, from..to);
        assert_eq!(times(&zooms), [(19, 20), (20, 23)], "never shorter than this");
        zooms.put(1, 27 * S + S / 2..30 * S + S / 2);
        assert_eq!(times(&zooms), [(19, 20), (27, 30)]);
        zooms.put(1, 27 * S..u64::MAX);
        zooms.put(7, 0..S);
        zooms.remove(7);
        zooms.remove(0);
        assert_eq!(times(&zooms), [(27, 30)]);
    }

    #[test]
    fn those_by_hand_stay_when_others_come() {
        let mut zooms = some();
        let zoom = |from: u64, to: u64| Zoom { when: from * S..to * S, depth: 1.5, aim: Aim::Pointer };
        zooms.fill(vec![zoom(1, 5), zoom(9, 11), zoom(14, 20), zoom(22, 28)]);
        assert_eq!(times(&zooms), [(1, 5), (10, 14), (14, 20), (20, 23)]);
    }

    #[test]
    fn what_one_shows_can_be_moved() {
        let mut zooms = some();
        zooms.pan(0, Spot { x: 0.5, y: -0.25 }, Spot { x: 0.4, y: 0.5 });
        assert_eq!(zooms.all()[0].aim, Aim::At(Spot { x: 0.65, y: 0.375 }));
        zooms.pan(0, Spot { x: 5.0, y: -5.0 }, Spot::MIDDLE);
        assert_eq!(zooms.all()[0].aim, Aim::At(Spot { x: 0.75, y: 0.25 }), "not past the edges");
        zooms.pan(0, Spot { x: f32::NAN, y: 0.0 }, Spot::MIDDLE);
        zooms.deepen(0, f32::NAN);
        zooms.deepen(0, 0.5);
        assert_eq!(zooms.all()[0].depth, LEAST_DEPTH);
        zooms.follow(0);
        assert_eq!(zooms.all()[0].aim, Aim::Pointer);
    }
}
