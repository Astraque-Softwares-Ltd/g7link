// SPDX-License-Identifier: GPL-3.0-or-later
//! What was noted while it was recorded, and how it's kept in the video's file.
//!
//! ```text
//! 1 | clicks are known | number of moves, clicks, stirs (4 bytes each) | those
//! move, click: milliseconds (4) | x, y (2 each, 65535 is all the way across)
//! stir: milliseconds (4) | left, top, right, bottom (1 each) | share (2)
//! ```

use std::ops::Range;

use super::{
    Patch, Spot, plan,
    witness::{MOST_CLICKS, MOST_MOVES, MOST_STIRS},
};

/// The part of the picture that changed, and when.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stir {
    /// Milliseconds into the recording.
    pub(crate) at: u32,
    pub(crate) patch: Patch,
    /// How much of the picture it was.
    pub(crate) share: f32,
}

/// Times are milliseconds into the recording, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Track {
    /// Where the pointer went, each time it moved.
    pub(crate) pointer: Vec<(u32, Spot)>,
    pub(crate) clicks: Vec<(u32, Spot)>,
    /// Clicks could be seen: that there are none means nobody clicked.
    pub(crate) knows_clicks: bool,
    pub(crate) stirs: Vec<Stir>,
}

const VERSION: u8 = 1;
const HEAD: usize = 2 + 3 * 4;
const MOVE: usize = 8;
const STIR: usize = 10;
/// No recording is that long, and sums of times stay in range: 12 days.
const LATEST: u32 = 1 << 30;

fn small(share: f32) -> u16 {
    (share.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16
}

fn large(small: [u8; 2]) -> f32 {
    f32::from(u16::from_le_bytes(small)) / f32::from(u16::MAX)
}

/// Takes `N` bytes off the front.
fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (first, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(*first)
}

impl Track {
    /// Nothing is known of the pointer, so there's nothing to zoom in on.
    pub(crate) fn is_empty(&self) -> bool {
        self.pointer.is_empty()
    }

    /// With the clicks there likely were since they couldn't be seen.
    pub(crate) fn complete(mut self) -> Self {
        if !self.knows_clicks {
            let seen = self.clicks.last().map_or(0, |(at, _)| at + 1);
            let likely = plan::likely_clicks(&self).into_iter().filter(|(at, _)| *at >= seen);
            self.clicks.extend(likely);
        }
        self
    }

    /// Where the pointer was, if it was seen by then.
    pub(crate) fn pointer_at(&self, at: u32) -> Option<Spot> {
        let next = self.pointer.partition_point(|(when, _)| *when <= at);
        let spot = |n: usize| self.pointer.get(n).map(|(_, spot)| *spot);
        next.checked_sub(1).and_then(spot).or_else(|| spot(0))
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let all = HEAD + (self.pointer.len() + self.clicks.len()) * MOVE + self.stirs.len() * STIR;
        let mut bytes = Vec::with_capacity(all);
        bytes.extend([VERSION, u8::from(self.knows_clicks)]);
        for count in [self.pointer.len(), self.clicks.len(), self.stirs.len()] {
            bytes.extend((count as u32).to_le_bytes());
        }
        for (at, spot) in self.pointer.iter().chain(&self.clicks) {
            bytes.extend(at.to_le_bytes());
            bytes.extend([spot.x, spot.y].map(small).map(u16::to_le_bytes).as_flattened());
        }
        for Stir { at, patch, share } in &self.stirs {
            bytes.extend(at.to_le_bytes());
            let edge = |share: f32| (share.clamp(0.0, 1.0) * 255.0).round() as u8;
            bytes.extend([patch.left, patch.top, patch.right, patch.bottom].map(edge));
            bytes.extend(small(*share).to_le_bytes());
        }
        bytes
    }

    /// `None` for what isn't one, whoever wrote it.
    pub(crate) fn from_bytes(mut bytes: &[u8]) -> Option<Self> {
        let bytes = &mut bytes;
        let [version, knows_clicks] = take(bytes)?;
        let mut count = || take(bytes).map(|count| u32::from_le_bytes(count) as usize);
        let (moves, clicks, stirs) = (count()?, count()?, count()?);
        let wanted = moves.checked_add(clicks)?.checked_mul(MOVE)?.checked_add(stirs.checked_mul(STIR)?)?;
        let fits = moves <= MOST_MOVES && clicks <= MOST_CLICKS && stirs <= MOST_STIRS;
        if version != VERSION || !fits || bytes.len() != wanted {
            return None;
        }
        let spots = |bytes: &mut &[u8], count: usize| {
            let one = |bytes: &mut &[u8]| {
                let at = u32::from_le_bytes(take(bytes)?);
                Some((at, Spot { x: large(take(bytes)?), y: large(take(bytes)?) }))
            };
            (0..count).map(|_| one(bytes)).collect::<Option<Vec<_>>>()
        };
        let pointer = spots(bytes, moves)?;
        let clicks = spots(bytes, clicks)?;
        let one = |_| {
            let at = u32::from_le_bytes(take(bytes)?);
            let [left, top, right, bottom] = take::<4>(bytes)?.map(|edge| f32::from(edge) / 255.0);
            Some(Stir { at, patch: Patch { left, top, right, bottom }, share: large(take(bytes)?) })
        };
        let stirs = (0..stirs).map(one).collect::<Option<Vec<_>>>()?;
        let track = Self { pointer, clicks, knows_clicks: knows_clicks != 0, stirs };
        track.is_in_order().then_some(track)
    }

    fn is_in_order(&self) -> bool {
        fn fine(mut times: impl Iterator<Item = u32>) -> bool {
            let mut last = 0;
            times.all(|at| at >= std::mem::replace(&mut last, at) && at < LATEST)
        }
        fine(self.pointer.iter().map(|(at, _)| *at))
            && fine(self.clicks.iter().map(|(at, _)| *at))
            && fine(self.stirs.iter().map(|stir| stir.at))
    }

    /// Adds what of `other` lies in `kept`, which begins at `from` here: the
    /// track of a video that's made of parts.
    pub(crate) fn add(&mut self, other: &Track, kept: &Range<u32>, from: u32) {
        let time = |at: u32| from + (at - kept.start);
        let of = |spots: &[(u32, Spot)]| {
            let in_it = spots.iter().filter(|(at, _)| kept.contains(at));
            in_it.map(|(at, spot)| (time(*at), *spot)).collect::<Vec<_>>()
        };
        // It may lie still from here on.
        let first = other.pointer_at(kept.start).filter(|_| !kept.is_empty());
        self.pointer.extend(first.map(|spot| (from, spot)));
        self.pointer.extend(of(&other.pointer));
        self.clicks.extend(of(&other.clicks));
        let stirs = other.stirs.iter().filter(|stir| kept.contains(&stir.at));
        self.stirs.extend(stirs.map(|stir| Stir { at: time(stir.at), ..*stir }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        let spot = |x, y| Spot { x, y };
        let patch = Patch { left: 0.2, top: 0.0, right: 1.0, bottom: 0.6 };
        Track {
            pointer: vec![(0, spot(0.0, 1.0)), (1_000, spot(0.6, 0.2)), (5_000, spot(1.0, 0.0))],
            clicks: vec![(4_000, spot(0.6, 0.2))],
            knows_clicks: true,
            stirs: vec![Stir { at: 4_100, patch, share: 0.4 }],
        }
    }

    #[test]
    fn it_comes_back_from_the_file() {
        let track = track();
        let bytes = track.to_bytes();
        let back = Track::from_bytes(&bytes).expect("a track");
        assert_eq!(back, track);
        assert_eq!(Track::from_bytes(&Track::default().to_bytes()), Some(Track::default()));
        for cut in 0..bytes.len() {
            assert_eq!(Track::from_bytes(&bytes[..cut]), None);
        }
        let with = |at: usize, value: u8| {
            let mut bytes = bytes.clone();
            bytes[at] = value;
            Track::from_bytes(&bytes)
        };
        assert_eq!(with(0, 2), None, "of a later app");
        assert_eq!(with(5, 255), None, "more than there is");
        assert_eq!(with(HEAD + 3, 1), None, "back in time");
        assert_eq!(with(HEAD + 2 * MOVE + 3, 255), None, "a month long");
        let clicks = vec![(4_000, Spot { x: 0.5, y: 0.5 }); MOST_CLICKS + 1];
        assert_eq!(Track::from_bytes(&Track { clicks, ..track }.to_bytes()), None, "nobody clicks so much");
    }

    #[test]
    fn parts_of_it_make_a_new_one() {
        let mut new = Track { knows_clicks: true, ..Track::default() };
        new.add(&track(), &(2_000..4_050), 0);
        new.add(&track(), &(4_050..9_000), 2_050);
        let spot = |x, y| Spot { x, y };
        assert_eq!(new.pointer, [(0, spot(0.6, 0.2)), (2_050, spot(0.6, 0.2)), (3_000, spot(1.0, 0.0))]);
        assert_eq!(new.clicks, [(2_000, spot(0.6, 0.2))]);
        assert_eq!(new.stirs.iter().map(|stir| stir.at).collect::<Vec<_>>(), [2_100]);
        assert!(new.is_in_order());
        assert_eq!(
            (track().pointer_at(999), track().pointer_at(9_999)),
            (Some(spot(0.0, 1.0)), Some(spot(1.0, 0.0)))
        );
    }
}
