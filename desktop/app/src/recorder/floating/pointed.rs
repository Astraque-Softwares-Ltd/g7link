// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether the pointer is on the controls. They hear of each of its moves
//! there, but not on every desktop that it left them.

/// The pictures of the screen are so far behind at most.
const BEHIND_US: u64 = 150_000;
/// So long after a move they didn't hear of, it's somewhere else.
const UNHEARD_US: u64 = 60_000;

/// Times are the monotonic clock's, in microseconds.
#[derive(Debug, Default)]
pub(super) struct Pointed {
    /// When they heard of it last, unless they heard that it left.
    heard: Option<u64>,
    /// Its first move since then that they didn't hear of.
    unheard: Option<u64>,
    /// Where it was in the last picture, and whether that's on them, where
    /// that's known.
    place: Option<(i32, i32)>,
    on: Option<bool>,
    is_away: bool,
}

impl Pointed {
    pub(super) const fn new() -> Self {
        Self { heard: None, unheard: None, place: None, on: None, is_away: false }
    }

    pub(super) fn hears(&mut self, at_us: u64) {
        (self.heard, self.unheard) = (Some(at_us), None);
    }

    pub(super) fn leaves(&mut self) {
        self.heard = None;
    }

    pub(super) fn is_there(&self, at_us: u64) -> bool {
        let is_heard = || self.unheard.is_none_or(|first| at_us.saturating_sub(first) < UNHEARD_US);
        self.heard.is_some() && self.on.unwrap_or_else(is_heard)
    }

    /// Where a picture has it. Whether it's somewhere else than they think, if
    /// that's news.
    pub(super) fn sees(&mut self, at_us: u64, place: Option<(i32, i32)>, on: Option<bool>) -> Option<bool> {
        let moved = std::mem::replace(&mut self.place, place) != place;
        self.on = on;
        if moved && self.heard.is_some_and(|heard| at_us > heard + BEHIND_US) {
            self.unheard.get_or_insert(at_us);
        }
        let is_away = self.heard.is_some() && !self.is_there(at_us);
        (std::mem::replace(&mut self.is_away, is_away) != is_away).then_some(is_away)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_has_them_says_whether_it_is_there() {
        let mut pointed = Pointed::new();
        assert_eq!(pointed.sees(500, Some((1, 1)), Some(false)), None);
        assert!(!pointed.is_there(500));
        // The picture is a little behind.
        pointed.hears(1_000);
        assert_eq!(pointed.sees(1_500, Some((2, 1)), Some(false)), Some(true));
        assert_eq!(pointed.sees(2_000, Some((9, 1)), Some(true)), Some(false));
        assert!(pointed.is_there(90_000_000), "it rests there");
        assert_eq!(pointed.sees(90_000_000, Some((20, 1)), Some(false)), Some(true));
        assert!(!pointed.is_there(90_000_001), "they never heard that it left");
        pointed.leaves();
        assert_eq!(pointed.sees(90_100_000, Some((21, 1)), Some(false)), Some(false));
        assert!(!pointed.is_there(90_100_000));
    }

    #[test]
    fn where_nobody_knows_it_left_when_it_moves_and_they_do_not_hear_of_it() {
        let mut pointed = Pointed::new();
        pointed.hears(1_000_000);
        let sees = |pointed: &mut Pointed, at_us, x| pointed.sees(at_us, Some((x, 0)), None);
        // The last picture of its way there, and then it rests.
        assert_eq!(sees(&mut pointed, 1_100_000, 1), None);
        assert_eq!(sees(&mut pointed, 2_000_000, 1), None);
        assert!(pointed.is_there(90_000_000));
        // The picture may be there a little before they hear of it.
        assert_eq!(sees(&mut pointed, 90_000_000, 2), None);
        pointed.hears(90_010_000);
        assert_eq!(sees(&mut pointed, 90_100_000, 3), None);
        assert!(pointed.is_there(90_100_000));

        assert_eq!(sees(&mut pointed, 91_000_000, 4), None);
        assert!(pointed.is_there(91_030_000) && !pointed.is_there(91_100_000), "one move is enough");
        assert_eq!(sees(&mut pointed, 91_066_000, 5), Some(true));
        pointed.hears(92_000_000);
        assert!(pointed.is_there(92_000_000), "it's back");
        assert_eq!(sees(&mut pointed, 92_010_000, 6), Some(false));
    }
}
