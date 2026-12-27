// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows where the mouse is clicked: a ring around the pointer for as long as
//! a button is down, which grows and fades once it's let go.

use super::Order;

/// How long a ring stays after the button.
const FADES_US: u64 = 400_000;
/// Amber: seen on light and on dark.
const COLOR: [f32; 3] = [255.0, 176.0, 0.0];
/// How much of the picture shows through the ring, and through what's in it.
const LINE: f32 = 0.9;
const INSIDE: f32 = 0.25;
/// So much larger is it when it's gone.
const GROWS: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Ring {
    /// Its middle, on the screen.
    at: (i32, i32),
    /// Since when no button is down.
    free_us: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Clicks(Option<Ring>);

/// A picture to draw into.
pub(super) struct Canvas<'a> {
    pub(super) bytes: &'a mut [u8],
    pub(super) stride: usize,
    pub(super) order: Order,
    /// Pixels in a row.
    pub(super) across: usize,
}

impl Clicks {
    /// The mouse is `at` this place now, with a button `down` or none.
    pub(super) fn seen(&mut self, at: (i32, i32), down: bool, now_us: u64) {
        self.0 = match self.0 {
            // A ring that's held goes with the pointer.
            _ if down => Some(Ring { at, free_us: None }),
            Some(ring) => {
                let free_us = ring.free_us.unwrap_or(now_us);
                (now_us.saturating_sub(free_us) < FADES_US).then_some(Ring { free_us: Some(free_us), ..ring })
            }
            None => None,
        };
    }

    /// Draws the ring, `radius` wide, on a picture whose corner is at `origin`.
    pub(super) fn draw(&self, canvas: Canvas<'_>, origin: (i32, i32), radius: f32, now_us: u64) {
        let Some(Ring { at, free_us }) = self.0 else { return };
        let gone = free_us.map_or(0.0, |free| now_us.saturating_sub(free) as f32 / FADES_US as f32).min(1.0);
        let radius = radius * (1.0 + GROWS * gone);
        let line = (radius / 7.0).max(2.0);
        let Canvas { bytes, stride, order, across } = canvas;
        let (x, y) = ((at.0 - origin.0) as f32 + 0.5, (at.1 - origin.1) as f32 + 0.5);
        let range = |middle: f32, end: usize| {
            let edge = |n: f32| (n.max(0.0) as usize).min(end);
            edge(middle - radius - 1.0)..edge(middle + radius + 2.0)
        };
        let places = order.places();
        for row in range(y, bytes.len() / stride) {
            for column in range(x, across) {
                let far = (column as f32 + 0.5 - x).hypot(row as f32 + 0.5 - y);
                let disc = (radius - far + 0.5).clamp(0.0, 1.0);
                let ring = (line / 2.0 - (far - radius + line / 2.0).abs() + 0.5).clamp(0.0, 1.0);
                let cover = (disc * INSIDE).max(ring * LINE) * (1.0 - gone);
                if cover > 0.0 {
                    let pixel = &mut bytes[row * stride + column * 4..][..4];
                    for (place, color) in places.into_iter().zip(COLOR) {
                        let below = f32::from(pixel[place]);
                        pixel[place] = (below + (color - below) * cover).round() as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 100;

    /// How far each pixel of a row through the middle is from black.
    fn row(clicks: &Clicks, now_us: u64) -> Vec<u8> {
        let mut bytes = vec![0; SIDE * SIDE * 4];
        let canvas = Canvas { bytes: &mut bytes, stride: SIDE * 4, order: Order::Bgrx, across: SIDE };
        clicks.draw(canvas, (1000, 500), 20.0, now_us);
        // Red comes third.
        (0..SIDE).map(|x| bytes[(50 * SIDE + x) * 4 + 2]).collect()
    }

    #[test]
    fn a_click_is_a_ring_that_fades() {
        let mut clicks = Clicks::default();
        clicks.seen((1050, 550), false, 0);
        assert!(row(&clicks, 0).iter().all(|n| *n == 0), "nothing is clicked");
        clicks.seen((1050, 550), true, 1_000);
        let held = row(&clicks, 1_000);
        assert!(held[31] > 200 && held[69] > 200, "a line on both sides: {held:?}");
        assert!((40..90).contains(&held[50]), "the picture shows through: {}", held[50]);
        assert_eq!((held[28], held[72]), (0, 0), "nothing outside");
        // Held for long it stays, and goes where the pointer goes.
        clicks.seen((1040, 550), true, 9_000_000);
        let moved = row(&clicks, 9_000_000);
        assert_eq!(moved[21..60], held[31..70]);
        // Let go, it stays there, grows and fades.
        clicks.seen((1090, 550), false, 9_010_000);
        clicks.seen((1090, 550), false, 9_210_000);
        let half = row(&clicks, 9_210_000);
        assert!(half[59] < 80, "the line went outwards: {half:?}");
        assert!(half[14..18].iter().any(|n| (80..150).contains(n)), "{half:?}");
        clicks.seen((1090, 550), false, 9_420_000);
        assert!(row(&clicks, 9_420_000).iter().all(|n| *n == 0));
    }

    #[test]
    fn a_ring_past_the_edge_is_cut_off() {
        for at in [(1000, 500), (1099, 599), (900, 400), (-5_000, 70_000)] {
            let mut clicks = Clicks::default();
            clicks.seen(at, true, 0);
            row(&clicks, 0);
        }
    }
}
