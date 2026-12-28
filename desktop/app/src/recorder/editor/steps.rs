// SPDX-License-Identifier: GPL-3.0-or-later
//! What was done to the recording that's open, step by step, so that every step
//! can be taken back.

use std::path::{Path, PathBuf};

use crate::recorder::{
    edit::Cuts,
    zoom::{Track, blocks::Zooms, path},
};

/// Steps that can be taken back.
const MOST_STEPS: usize = 200;

/// Recordings whose steps are kept after they're closed.
const MOST_LEFT: usize = 20;

/// What the new video will be.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Edits {
    pub(super) cuts: Cuts,
    pub(super) zooms: Zooms,
    /// Zooms come by themselves where it was clicked.
    pub(super) auto: bool,
}

impl Edits {
    pub(super) fn new(length: u64) -> Self {
        Self { cuts: Cuts::new(length), zooms: Zooms::new(length), auto: false }
    }

    /// What's seen of its pictures.
    pub(super) fn path(&self, track: &Track) -> path::Path {
        path::Path::new(self.zooms.all(), track, &self.cuts)
    }

    /// The video would look the same.
    pub(super) fn is_like(&self, other: &Edits) -> bool {
        (&self.cuts, &self.zooms) == (&other.cuts, &other.zooms)
    }

    /// The video would be the recording as it is.
    pub(super) fn is_nothing(&self) -> bool {
        self.cuts.gone().is_empty() && self.zooms.all().is_empty()
    }
}

/// What it is now, and what it was before each step.
#[derive(Debug, Default)]
pub(super) struct Steps {
    pub(super) now: Edits,
    past: Vec<Edits>,
    undone: Vec<Edits>,
    /// The zoom that's being changed little by little: that's one step.
    held: Option<usize>,
}

impl Steps {
    pub(super) fn of(now: Edits) -> Self {
        Self { now, ..Self::default() }
    }

    /// Takes a step. False if it can't be, and nothing changed.
    pub(super) fn step(&mut self, change: impl FnOnce(&mut Edits) -> bool) -> bool {
        self.held = None;
        self.take(change)
    }

    /// Changes zoom `n` a little. All of these are one step, until another one
    /// is taken or it's let go.
    pub(super) fn nudge(&mut self, n: usize, change: impl FnOnce(&mut Edits)) {
        if self.held == Some(n) {
            change(&mut self.now);
            return;
        }
        let before = self.past.len();
        self.take(|edits| {
            change(edits);
            true
        });
        self.held = (self.past.len() > before || before == MOST_STEPS).then_some(n);
    }

    pub(super) fn let_go(&mut self) {
        self.held = None;
    }

    fn take(&mut self, change: impl FnOnce(&mut Edits) -> bool) -> bool {
        let before = self.now.clone();
        if !change(&mut self.now) {
            self.now = before;
            return false;
        }
        if self.now != before {
            self.undone.clear();
            self.past.push(before);
            if self.past.len() > MOST_STEPS {
                self.past.remove(0);
            }
        }
        true
    }

    pub(super) fn undo(&mut self) {
        self.held = None;
        if let Some(before) = self.past.pop() {
            self.undone.push(std::mem::replace(&mut self.now, before));
        }
    }

    pub(super) fn redo(&mut self) {
        self.held = None;
        if let Some(after) = self.undone.pop() {
            self.past.push(std::mem::replace(&mut self.now, after));
        }
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }
}

/// Steps that weren't saved when their recording was closed: they're there
/// again when it's opened.
#[derive(Debug, Default)]
pub(super) struct Left(Vec<(PathBuf, Steps)>);

impl Left {
    pub(super) const fn new() -> Self {
        Self(Vec::new())
    }

    pub(super) fn keep(&mut self, path: PathBuf, steps: Steps) {
        if steps.past.is_empty() && steps.undone.is_empty() {
            return;
        }
        if self.0.len() >= MOST_LEFT {
            self.0.remove(0);
        }
        self.0.push((path, steps));
    }

    /// Those of this recording, unless it's another one by now.
    pub(super) fn take(&mut self, path: &Path, length: u64) -> Option<Steps> {
        let n = self.0.iter().position(|(left, _)| left == path)?;
        let (_, steps) = self.0.remove(n);
        (steps.now.cuts.length() == length).then_some(steps)
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::*;
    use crate::{
        recorder::zoom::{Aim, Spot},
        sys::fmp4::VIDEO_TIMESCALE,
    };

    const S: u64 = VIDEO_TIMESCALE as u64;

    fn steps(seconds: u64) -> Steps {
        Steps::of(Edits::new(seconds * S))
    }

    #[test]
    fn every_step_can_be_taken_back_and_again() {
        let mut steps = steps(100);
        assert!(steps.step(|edits| edits.cuts.cut(10 * S..20 * S)));
        assert!(steps.step(|edits| edits.cuts.begin_at(5 * S)));
        assert!(!steps.step(|edits| edits.cuts.cut(0..u64::MAX)));
        assert!(steps.step(|edits| edits.cuts.cut(12 * S..13 * S)), "it's gone already");
        assert_eq!((steps.now.cuts.gone().len(), steps.past.len()), (2, 2));
        steps.undo();
        assert_eq!(steps.now.cuts.gone(), [Range { start: 10 * S, end: 20 * S }]);
        steps.undo();
        steps.undo();
        assert_eq!(steps.now, Edits::new(100 * S));
        assert!(steps.now.is_nothing() && !steps.can_undo() && steps.can_redo());
        steps.redo();
        assert_eq!(steps.now.cuts.gone().len(), 1);
        assert!(steps.step(|edits| edits.cuts.end_at(90 * S)));
        assert!(!steps.can_redo(), "another way was taken");
    }

    #[test]
    fn a_zoom_that_is_dragged_about_is_one_step() {
        let mut steps = steps(100);
        assert!(steps.step(|edits| edits.zooms.add(10 * S..20 * S, 2.0, Aim::Pointer)));
        let pan = |steps: &mut Steps, x: f32| {
            steps.nudge(0, |edits| edits.zooms.pan(0, Spot { x, y: 0.0 }, Spot::MIDDLE));
        };
        for _ in 0..10 {
            pan(&mut steps, 0.01);
        }
        assert_eq!(steps.past.len(), 2);
        steps.let_go();
        pan(&mut steps, -0.01);
        assert_eq!(steps.past.len(), 3);
        steps.undo();
        steps.undo();
        assert_eq!(steps.now.zooms.all()[0].aim, Aim::Pointer);
        pan(&mut steps, 0.01);
        assert!(!steps.can_redo());
        steps.undo();
        steps.undo();
        assert!(steps.now.is_nothing());
    }

    #[test]
    fn steps_that_were_not_saved_wait_for_their_recording() {
        let mut left = Left::default();
        left.keep("/a.mp4".into(), steps(9));
        assert!(left.0.is_empty(), "nothing was done");
        let cut = || {
            let mut steps = steps(9);
            assert!(steps.step(|edits| edits.cuts.begin_at(2 * S)));
            steps
        };
        left.keep("/a.mp4".into(), cut());
        assert_eq!(left.take(Path::new("/a.mp4"), 9 * S).expect("kept").now, cut().now);
        assert!(left.take(Path::new("/a.mp4"), 9 * S).is_none(), "only once");
        left.keep("/a.mp4".into(), cut());
        assert!(left.take(Path::new("/a.mp4"), 8 * S).is_none(), "it's another recording now");
        for n in 0..2 * MOST_LEFT {
            left.keep(format!("/{n}.mp4").into(), cut());
        }
        assert_eq!(left.0.len(), MOST_LEFT);
    }
}
