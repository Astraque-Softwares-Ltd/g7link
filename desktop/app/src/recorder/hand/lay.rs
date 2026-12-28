// SPDX-License-Identifier: GPL-3.0-or-later
//! Lays something small over a picture that's about to be encoded, and takes it
//! off again.

use std::ops::Range;

/// A colour as the video has it (BT.709, limited range): brightness, two
/// colours, and how solid it is from 0 to 1, by which the others are
/// multiplied already, as those that come in are.
pub(super) fn video([red, green, blue, solid]: [f32; 4]) -> [f32; 4] {
    let solid = solid / 255.0;
    [
        16.0 * solid + (47.0 * red + 157.0 * green + 16.0 * blue) / 256.0,
        128.0 * solid + (-26.0 * red - 87.0 * green + 112.0 * blue) / 256.0,
        128.0 * solid + (112.0 * red - 102.0 * green - 10.0 * blue) / 256.0,
        solid,
    ]
}

fn over(below: u8, above: f32, solid: f32) -> u8 {
    (f32::from(below) * (1.0 - solid) + above + 0.5) as u8
}

/// The part of a picture something was laid over.
#[derive(Debug)]
pub(super) struct Sheet {
    /// The picture's size.
    width: usize,
    height: usize,
    across: Range<usize>,
    down: Range<usize>,
    /// What was there.
    under: Vec<u8>,
}

impl Sheet {
    pub(super) fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width as usize, height as usize);
        Self { width, height, across: 0..0, down: 0..0, under: Vec::new() }
    }

    /// Where each row begins and ends that's in the part, brightness first.
    fn rows(&self) -> impl Iterator<Item = Range<usize>> + use<> {
        let (width, across, down) = (self.width, self.across.clone(), self.down.clone());
        let colour = down.start / 2..down.end / 2;
        let first = width * self.height;
        let luma = down.map(move |y| y * width);
        let rows = luma.chain(colour.map(move |y| first + y * width));
        rows.map(move |row| row + across.start..row + across.end)
    }

    /// Lays `above` over the part of `nv12` that begins `at` a place and is
    /// this large. It gives what [`video`] gives, for a pixel of the picture.
    pub(super) fn lay(
        &mut self,
        nv12: &mut [u8],
        at: (f32, f32),
        size: (f32, f32),
        above: impl Fn(usize, usize) -> [f32; 4],
    ) {
        // Four pixels share a colour, so the part is even.
        let range = |at: f32, size: f32, all: usize| {
            let first = (at.max(0.0) as usize & !1).min(all & !1);
            let last = ((at + size).ceil().max(0.0) as usize).next_multiple_of(2).min(all & !1);
            first..last.max(first)
        };
        (self.across, self.down) = (range(at.0, size.0, self.width), range(at.1, size.1, self.height));
        self.under.clear();
        if nv12.len() != self.width * self.height * 3 / 2 {
            (self.across, self.down) = (0..0, 0..0);
            return;
        }
        for row in self.rows() {
            self.under.extend_from_slice(&nv12[row]);
        }
        let (luma, chroma) = nv12.split_at_mut(self.width * self.height);
        for y in self.down.clone().step_by(2) {
            for x in self.across.clone().step_by(2) {
                let mut colour = [0.0; 3];
                for (x, y) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                    let [bright, first, second, solid] = above(x, y);
                    if solid > 0.0 {
                        let pixel = &mut luma[y * self.width + x];
                        *pixel = over(*pixel, bright, solid);
                        for (all, part) in colour.iter_mut().zip([first, second, solid]) {
                            *all += part / 4.0;
                        }
                    }
                }
                let [first, second, solid] = colour;
                if solid > 0.0 {
                    let at = y / 2 * self.width + x;
                    chroma[at] = over(chroma[at], first, solid);
                    chroma[at + 1] = over(chroma[at + 1], second, solid);
                }
            }
        }
    }

    /// Takes it off again.
    pub(super) fn put_back(&mut self, nv12: &mut [u8]) {
        let mut under = self.under.as_slice();
        for row in self.rows() {
            let Some((first, rest)) = under.split_at_checked(row.len()) else { return };
            nv12[row].copy_from_slice(first);
            under = rest;
        }
        (self.across, self.down) = (0..0, 0..0);
    }
}
