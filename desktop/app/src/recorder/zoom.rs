// SPDX-License-Identifier: GPL-3.0-or-later
//! Zooming in on what matters in a recording: where the pointer clicks.
//!
//! While it records, a [`Track`] notes where the pointer was, when it clicked
//! and which part of the picture changed. From that [`plan`] proposes zooms
//! once the recording is over. The user can change them; [`path`] says which
//! part of the picture is seen at any moment.

use std::ops::Range;

pub(crate) mod blocks;
pub(crate) mod lens;
pub(crate) mod path;
pub(crate) mod plan;
mod track;
pub(crate) mod witness;

pub(crate) use track::{Stir, Track};

/// The least that's worth a zoom.
pub(crate) const LEAST_DEPTH: f32 = 1.25;
/// The most anybody can ask for.
pub(crate) const MOST_DEPTH: f32 = 4.0;
/// How deep it may be by itself in a video that's 1080 pixels high. Deeper looks
/// soft; a larger one has more to show.
const SHARP: f32 = 1.5;

/// A place in the picture, as a share of its width and height.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Spot {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl Spot {
    pub(crate) const MIDDLE: Spot = Spot { x: 0.5, y: 0.5 };

    pub(crate) fn far_from(self, other: Spot) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// A part of the picture, as shares of its width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Patch {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
}

impl Patch {
    pub(crate) fn at(spot: Spot) -> Self {
        Self { left: spot.x, top: spot.y, right: spot.x, bottom: spot.y }
    }

    pub(crate) fn with(self, spot: Spot) -> Self {
        Self {
            left: self.left.min(spot.x),
            top: self.top.min(spot.y),
            right: self.right.max(spot.x),
            bottom: self.bottom.max(spot.y),
        }
    }

    pub(crate) fn middle(&self) -> Spot {
        Spot { x: (self.left + self.right) / 2.0, y: (self.top + self.bottom) / 2.0 }
    }

    pub(crate) fn corners(&self) -> [Spot; 2] {
        [Spot { x: self.left, y: self.top }, Spot { x: self.right, y: self.bottom }]
    }

    /// The longer of its sides.
    pub(crate) fn side(&self) -> f32 {
        (self.right - self.left).max(self.bottom - self.top)
    }

    /// How far a place is from it; nothing inside.
    pub(crate) fn far_from(&self, spot: Spot) -> f32 {
        let x = (self.left - spot.x).max(spot.x - self.right).max(0.0);
        let y = (self.top - spot.y).max(spot.y - self.bottom).max(0.0);
        x.hypot(y)
    }
}

/// The part of the picture that's seen. It has the picture's own shape, so one
/// side says how large it is: 1 is all of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub(crate) middle: Spot,
    pub(crate) side: f32,
}

impl View {
    pub(crate) const WHOLE: View = View { middle: Spot::MIDDLE, side: 1.0 };

    /// This near to all of it, it's all of it.
    const NEARLY: f32 = 0.002;

    /// `depth` times as large around `middle`, as far as the picture goes.
    pub(crate) fn of(middle: Spot, depth: f32) -> Self {
        Self { middle, side: 1.0 / depth.clamp(1.0, MOST_DEPTH) }.inside()
    }

    /// Moved so that it doesn't look past the picture's edges.
    pub(crate) fn inside(self) -> Self {
        let side = if self.side.is_finite() { self.side.clamp(1.0 / MOST_DEPTH, 1.0) } else { 1.0 };
        let along = |at: f32| if at.is_finite() { at.clamp(side / 2.0, 1.0 - side / 2.0) } else { 0.5 };
        Self { middle: Spot { x: along(self.middle.x), y: along(self.middle.y) }, side }
    }

    pub(crate) fn is_whole(&self) -> bool {
        self.side > 1.0 - Self::NEARLY
    }

    /// Nobody could tell them apart.
    pub(crate) fn is_like(&self, other: &View) -> bool {
        const HARDLY: f32 = 0.0002;
        (self.side - other.side).abs() < HARDLY && self.middle.far_from(other.middle) < HARDLY
    }

    /// Whether a place is in it, and at least `margin` of its side from its
    /// edges. Where the picture ends there's no more to see, and no margin.
    pub(crate) fn shows(&self, spot: Spot, margin: f32) -> bool {
        let along = |at: f32, middle: f32| {
            let (from, to) = (middle - self.side / 2.0, middle + self.side / 2.0);
            let from = if from <= 0.001 { -1.0 } else { from + margin * self.side };
            let to = if to >= 0.999 { 2.0 } else { to - margin * self.side };
            (from..=to).contains(&at)
        };
        along(spot.x, self.middle.x) && along(spot.y, self.middle.y)
    }
}

/// What a zoom looks at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Aim {
    /// The pointer, wherever it goes.
    Pointer,
    /// This place.
    At(Spot),
}

/// One zoom, in the recording's ticks: it begins to go in at the start, and to
/// go out at the end.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Zoom {
    pub(crate) when: Range<u64>,
    pub(crate) depth: f32,
    pub(crate) aim: Aim,
}

/// How deep a zoom may be by itself in a video whose shorter side is this long.
pub(crate) fn sharp_depth(side: u32) -> f32 {
    (SHARP * side as f32 / 1080.0).clamp(SHARP, MOST_DEPTH)
}

#[cfg(test)]
mod tests;
