// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes down, while it's recorded, where the pointer is, when it clicks and
//! what changes. It costs next to nothing: one pixel of sixteen is looked at.

use super::{Patch, Spot, Stir, Track};

/// Every so many pixels one is looked at, along and down.
const APART: usize = 4;
/// Its brightness has to change by more than this. Encoders and fades make
/// small changes everywhere.
const DIFFERENT: u8 = 10;
/// Changes that are nearer to each other, in milliseconds, are one.
const NEXT: u32 = 50;
/// Moves likewise.
const MOVES: u32 = 15;
/// Who clicks to stop the recording does it so long before.
const STOPPING: u32 = 600;
/// More than this is no recording anybody makes; about 8 MB together.
pub(super) const MOST_MOVES: usize = 500_000;
pub(super) const MOST_CLICKS: usize = 50_000;
pub(super) const MOST_STIRS: usize = 350_000;

/// Of one recording.
#[derive(Debug)]
pub(crate) struct Witness {
    track: Track,
    width: usize,
    height: usize,
    /// The pixels of the picture before.
    before: Vec<u8>,
}

fn millis(us: u64) -> u32 {
    u32::try_from(us / 1000).unwrap_or(u32::MAX)
}

impl Witness {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self { track: Track::default(), width: width as usize, height: height as usize, before: Vec::new() }
    }

    /// Whether clicks are told from now on.
    pub(crate) fn knows_clicks(&mut self, are_told: bool) {
        self.track.knows_clicks = are_told;
    }

    /// The place of a pixel in the video, if it's in it.
    fn spot(&self, (x, y): (f32, f32)) -> Option<Spot> {
        let spot = Spot { x: x / self.width as f32, y: y / self.height as f32 };
        let inside = |at: f32| (0.0..=1.0).contains(&at);
        (inside(spot.x) && inside(spot.y)).then_some(spot)
    }

    /// The pointer is at this pixel. Times are the recording's.
    pub(crate) fn points(&mut self, at_us: u64, pixel: (f32, f32)) {
        let (at, Some(spot)) = (millis(at_us), self.spot(pixel)) else { return };
        let moves = &mut self.track.pointer;
        let has_room = moves.len() < MOST_MOVES;
        match moves.last_mut() {
            Some((_, last)) if *last == spot => {}
            Some((when, last)) if at < when.saturating_add(MOVES) => *last = spot,
            _ if has_room => moves.push((at, spot)),
            _ => {}
        }
    }

    pub(crate) fn clicks(&mut self, at_us: u64, pixel: (f32, f32)) {
        let at = millis(at_us).max(self.track.clicks.last().map_or(0, |(at, _)| *at));
        if let Some(spot) = self.spot(pixel).filter(|_| self.track.clicks.len() < MOST_CLICKS) {
            self.track.clicks.push((at, spot));
        }
    }

    /// The recording stops here for now: a click just before was for that.
    pub(crate) fn forgets_clicks(&mut self, at_us: u64) {
        let from = millis(at_us).saturating_sub(STOPPING);
        self.track.clicks.retain(|(at, _)| *at < from);
    }

    /// Looks at a new picture. The pointer had better not be in it.
    pub(crate) fn sees(&mut self, at_us: u64, nv12: &[u8]) {
        let Some(luma) = nv12.get(..self.width * self.height) else { return };
        let (across, down) = (self.width.div_ceil(APART), self.height.div_ceil(APART));
        let first = self.before.len() != across * down;
        self.before.resize(across * down, 0);
        let (mut left, mut top, mut right, mut bottom) = (across, down, 0, 0);
        let mut count = 0;
        // Not on the same column in every row, or a thin line could be missed.
        let rows = luma.chunks(self.width).step_by(APART).zip(self.before.chunks_mut(across));
        for (y, (row, before)) in rows.enumerate() {
            let pixels = row[y % APART..].iter().step_by(APART);
            for (x, (new, old)) in pixels.zip(before).enumerate() {
                if new.abs_diff(*old) > DIFFERENT {
                    count += 1;
                    (left, right) = (left.min(x), right.max(x + 1));
                    (top, bottom) = (top.min(y), y + 1);
                }
                *old = *new;
            }
        }
        if first || count == 0 {
            return;
        }
        let share = |part: usize, all: usize| part as f32 / all as f32;
        let stir = Stir {
            at: millis(at_us),
            patch: Patch {
                left: share(left, across),
                top: share(top, down),
                right: share(right, across),
                bottom: share(bottom, down),
            },
            share: share(count, across * down),
        };
        let stirs = &mut self.track.stirs;
        let has_room = stirs.len() < MOST_STIRS;
        match stirs.last_mut() {
            Some(last) if stir.at < last.at.saturating_add(NEXT) => {
                last.patch = Patch {
                    left: last.patch.left.min(stir.patch.left),
                    top: last.patch.top.min(stir.patch.top),
                    right: last.patch.right.max(stir.patch.right),
                    bottom: last.patch.bottom.max(stir.patch.bottom),
                };
                last.share = last.share.max(stir.share);
            }
            _ if has_room => stirs.push(stir),
            _ => {}
        }
    }

    /// What there is to keep; nothing without a pointer.
    pub(crate) fn report(&self) -> Option<Vec<u8>> {
        (!self.track.is_empty()).then(|| self.track.to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 160;

    fn picture(paint: impl Fn(usize, usize) -> bool) -> Vec<u8> {
        let mut nv12 = vec![128; SIDE * SIDE * 3 / 2];
        for (n, pixel) in nv12[..SIDE * SIDE].iter_mut().enumerate() {
            *pixel = if paint(n % SIDE, n / SIDE) { 200 } else { 50 };
        }
        nv12
    }

    #[test]
    fn it_notes_what_changes_and_where() {
        let mut witness = Witness::new(SIDE as u32, SIDE as u32);
        assert_eq!(witness.report(), None);
        let nothing = picture(|_, _| false);
        let letter = picture(|x, y| (80..88).contains(&x) && (40..52).contains(&y));
        witness.sees(0, &nothing);
        witness.sees(100_000, &nothing);
        assert!(witness.track.stirs.is_empty(), "the first picture isn't a change");
        witness.sees(200_000, &letter);
        let [stir] = witness.track.stirs[..] else { panic!("one change") };
        assert_eq!(stir.at, 200);
        assert!((stir.patch.middle().x - 0.525).abs() < 0.03 && (stir.patch.middle().y - 0.29).abs() < 0.03);
        assert!(stir.share < 0.01, "{stir:?}");
        witness.sees(230_000, &picture(|_, _| true));
        assert_eq!(witness.track.stirs.len(), 1, "it's the same one");
        assert!(witness.track.stirs[0].share > 0.9);
        // A line as thin as a pixel, wherever it is.
        for x in 80..84 {
            let mut witness = Witness::new(SIDE as u32, SIDE as u32);
            witness.sees(0, &nothing);
            witness.sees(100_000, &picture(|at, y| at == x && y < 100));
            assert_eq!(witness.track.stirs.len(), 1, "{x}");
        }
        witness.sees(1, &[1, 2, 3]);
    }

    #[test]
    fn it_notes_the_pointer_when_it_moves() {
        let mut witness = Witness::new(SIDE as u32, SIDE as u32);
        let all = [(0, 16.0), (40, 16.0), (80, 32.0), (90, 48.0), (120, 64.0), (160, -3.0), (200, 161.0)];
        for (at, x) in all {
            witness.points(at * 1000, (x, 80.0));
        }
        let moves: Vec<_> = witness.track.pointer.iter().map(|(at, spot)| (*at, spot.x)).collect();
        assert_eq!(moves, [(0, 0.1), (80, 0.3), (120, 0.4)]);
        witness.knows_clicks(true);
        witness.clicks(150_000, (64.0, 80.0));
        witness.clicks(140_000, (64.0, 80.0));
        witness.clicks(170_000, (f32::NAN, 80.0));
        let track = Track::from_bytes(&witness.report().expect("a track")).expect("a track");
        assert_eq!(track.clicks.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [150, 150]);
        assert!(track.knows_clicks);
    }
}
