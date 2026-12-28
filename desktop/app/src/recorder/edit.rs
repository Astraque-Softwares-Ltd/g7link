// SPDX-License-Identifier: GPL-3.0-or-later
//! What's cut out of a recording. Nothing of the file changes before it's
//! saved, so every cut can be put back.

use std::ops::Range;

use crate::sys::fmp4::VIDEO_TIMESCALE;

pub(super) mod save;
pub(super) mod tools;

/// Shorter pieces between two cuts go with them: nobody means to keep a flash.
const LEAST: u64 = VIDEO_TIMESCALE as u64 / 10;

/// `value` in another unit: `to` of it for each `from`.
pub(super) fn scale(value: u64, to: u32, from: u32) -> u64 {
    u64::try_from(u128::from(value) * u128::from(to) / u128::from(from)).unwrap_or(u64::MAX)
}

/// The parts of a recording that are cut out, in the file's ticks: in order,
/// and apart from each other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Cuts {
    length: u64,
    gone: Vec<Range<u64>>,
}

impl Cuts {
    /// Of a recording that's `length` long, with nothing cut out.
    pub(crate) fn new(length: u64) -> Self {
        Self { length, gone: Vec::new() }
    }

    pub(crate) fn gone(&self) -> &[Range<u64>] {
        &self.gone
    }

    /// How long the recording they're of is.
    pub(crate) fn length(&self) -> u64 {
        self.length
    }

    /// What stays.
    pub(crate) fn kept(&self) -> Vec<Range<u64>> {
        let starts = std::iter::once(0).chain(self.gone.iter().map(|gone| gone.end));
        let ends = self.gone.iter().map(|gone| gone.start).chain([self.length]);
        starts.zip(ends).map(|(start, end)| start..end).filter(|kept| !kept.is_empty()).collect()
    }

    /// How long it is with them.
    pub(crate) fn kept_length(&self) -> u64 {
        self.length - self.gone.iter().map(|gone| gone.end - gone.start).sum::<u64>()
    }

    /// How much stays of what comes before `at`: where it is in the new video.
    pub(crate) fn kept_before(&self, at: u64) -> u64 {
        let gone = self.gone.iter().take_while(|gone| gone.start < at);
        at - gone.map(|gone| gone.end.min(at) - gone.start).sum::<u64>()
    }

    /// Cuts out one more part. False if that leaves nothing.
    pub(crate) fn cut(&mut self, part: Range<u64>) -> bool {
        let part = part.start.min(self.length)..part.end.min(self.length);
        if part.is_empty() {
            return true;
        }
        let mut all = self.gone.clone();
        all.push(part);
        all.sort_by_key(|gone| gone.start);
        let mut gone: Vec<Range<u64>> = Vec::with_capacity(all.len());
        for next in all {
            let before = gone.last().map_or(0, |before| before.end);
            // At the start there's nothing before it to go with.
            let near = next.start < before + LEAST;
            match gone.last_mut() {
                Some(before) if near => before.end = before.end.max(next.end),
                _ if near => gone.push(0..next.end),
                _ => gone.push(next),
            }
        }
        if let Some(last) = gone.last_mut().filter(|last| last.end + LEAST > self.length) {
            last.end = self.length;
        }
        if gone.first() == Some(&(0..self.length)) {
            return false;
        }
        self.gone = gone;
        true
    }

    /// Puts what lies in `part` back.
    pub(crate) fn put_back(&mut self, part: Range<u64>) {
        let mut gone = Vec::with_capacity(self.gone.len() + 1);
        for old in &self.gone {
            for rest in [old.start..old.end.min(part.start), old.start.max(part.end)..old.end] {
                if !rest.is_empty() && gone.last() != Some(&rest) {
                    gone.push(rest);
                }
            }
        }
        self.gone = gone;
    }

    /// Everything before `at` is cut out, and what was before is put back
    /// from there. False if that leaves nothing.
    pub(crate) fn begin_at(&mut self, at: u64) -> bool {
        self.instead_of(self.gone_at(0), 0..at)
    }

    /// The same for everything from `at` on.
    pub(crate) fn end_at(&mut self, at: u64) -> bool {
        self.instead_of(self.gone_at(self.length.saturating_sub(1)), at..self.length)
    }

    fn instead_of(&mut self, old: Option<Range<u64>>, new: Range<u64>) -> bool {
        let before = self.clone();
        if let Some(old) = old {
            self.put_back(old);
        }
        let fine = self.cut(new);
        if !fine {
            *self = before;
        }
        fine
    }

    /// The part that's gone at `at`.
    pub(crate) fn gone_at(&self, at: u64) -> Option<Range<u64>> {
        self.gone.iter().find(|gone| gone.contains(&at)).cloned()
    }

    /// Where it goes on from `at`: there, or behind what's gone. `None` when
    /// nothing comes any more.
    pub(crate) fn next_kept(&self, at: u64) -> Option<u64> {
        let next = self.gone_at(at).map_or(at, |gone| gone.end);
        (next < self.length).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tenths of a second.
    const T: u64 = LEAST;

    #[test]
    fn cuts_run_together_and_can_be_put_back() {
        let mut cuts = Cuts::new(100 * T);
        assert_eq!(cuts.kept(), [Range { start: 0, end: 100 * T }]);
        assert_eq!(cuts.kept_length(), 100 * T);
        assert!(cuts.cut(20 * T..30 * T) && cuts.cut(50 * T..60 * T));
        assert_eq!(cuts.kept(), [0..20 * T, 30 * T..50 * T, 60 * T..100 * T]);
        assert_eq!(cuts.kept_length(), 80 * T);
        assert!(cuts.cut(25 * T..50 * T));
        assert_eq!(cuts.gone(), [Range { start: 20 * T, end: 60 * T }], "they touch");

        cuts.put_back(30 * T..40 * T);
        assert_eq!(cuts.gone(), [20 * T..30 * T, 40 * T..60 * T]);
        cuts.put_back(cuts.gone_at(25 * T).expect("gone"));
        assert_eq!(cuts.gone(), [Range { start: 40 * T, end: 60 * T }]);
        assert_eq!(cuts.gone_at(60 * T), None, "the end isn't part of it");
        cuts.put_back(0..100 * T);
        assert_eq!(cuts, Cuts::new(100 * T));
    }

    #[test]
    fn the_ends_can_be_moved_both_ways() {
        let mut cuts = Cuts::new(100 * T);
        assert!(cuts.cut(40 * T..50 * T));
        assert!(cuts.begin_at(20 * T) && cuts.end_at(70 * T));
        assert_eq!(cuts.kept(), [20 * T..40 * T, 50 * T..70 * T]);
        assert!(cuts.begin_at(10 * T) && cuts.end_at(90 * T), "further out");
        assert_eq!(cuts.kept(), [10 * T..40 * T, 50 * T..90 * T]);
        assert!(!cuts.begin_at(90 * T), "nothing would be left");
        assert_eq!(cuts.kept(), [10 * T..40 * T, 50 * T..90 * T]);
        assert!(cuts.begin_at(0) && cuts.end_at(100 * T));
        assert_eq!(cuts.gone(), [Range { start: 40 * T, end: 50 * T }]);
    }

    #[test]
    fn slivers_go_with_the_cuts_beside_them() {
        let mut cuts = Cuts::new(100 * T);
        assert!(cuts.cut(T / 2..10 * T), "one at the start");
        assert!(cuts.cut(90 * T..100 * T - 1), "one at the end");
        assert_eq!(cuts.kept(), [Range { start: 10 * T, end: 90 * T }]);
        assert!(cuts.cut(20 * T..30 * T) && cuts.cut(30 * T + T / 2..40 * T));
        assert_eq!(cuts.kept(), [10 * T..20 * T, 40 * T..90 * T]);
    }

    #[test]
    fn something_always_stays() {
        let mut cuts = Cuts::new(100 * T);
        assert!(cuts.cut(0..60 * T));
        let before = cuts.clone();
        assert!(!cuts.cut(60 * T..500 * T));
        assert!(!cuts.cut(0..u64::MAX));
        assert_eq!(cuts, before);
        assert!(cuts.cut(700 * T..800 * T), "there's nothing there");
        assert_eq!(cuts, before);
    }

    #[test]
    fn playing_goes_on_behind_what_is_gone() {
        let mut cuts = Cuts::new(100 * T);
        assert!(cuts.cut(20 * T..30 * T) && cuts.cut(90 * T..100 * T));
        assert_eq!(cuts.next_kept(5 * T), Some(5 * T));
        assert_eq!(cuts.next_kept(20 * T), Some(30 * T));
        assert_eq!(cuts.next_kept(95 * T), None);
        assert_eq!(cuts.next_kept(100 * T), None);
        let before = [0, 20, 25, 30, 50, 95, 100].map(|at| cuts.kept_before(at * T) / T);
        assert_eq!(before, [0, 20, 20, 20, 40, 80, 80]);
    }
}
