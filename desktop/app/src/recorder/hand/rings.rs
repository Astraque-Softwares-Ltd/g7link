// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows where the mouse is clicked: a ring around the pointer for as long as
//! a button is down, which grows and fades once it's let go.

use super::lay::{Sheet, video};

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
    /// Its middle, in the video.
    at: (f32, f32),
    radius: f32,
    /// Since when no button is down.
    free_us: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Rings(Option<Ring>);

impl Rings {
    /// The mouse is `at` this place now, with a button `down` or none.
    /// `radius` is how wide a ring is.
    pub(super) fn seen(&mut self, at: (f32, f32), radius: f32, down: bool, now_us: u64) {
        self.0 = match self.0 {
            // A ring that's held goes with the pointer.
            _ if down => Some(Ring { at, radius, free_us: None }),
            Some(ring) => {
                let free_us = ring.free_us.unwrap_or(now_us);
                (now_us.saturating_sub(free_us) < FADES_US).then_some(Ring { free_us: Some(free_us), ..ring })
            }
            None => None,
        };
    }

    /// One is there, and changes.
    pub(super) fn moves(&self) -> bool {
        self.0.is_some()
    }

    /// Draws it into a picture. What was there is in `sheet`.
    pub(super) fn draw(&self, nv12: &mut [u8], sheet: &mut Sheet, now_us: u64) {
        let Some(Ring { at: (x, y), radius, free_us }) = self.0 else { return };
        let gone = free_us.map_or(0.0, |free| now_us.saturating_sub(free) as f32 / FADES_US as f32).min(1.0);
        let radius = radius * (1.0 + GROWS * gone);
        let line = (radius / 7.0).max(2.0);
        let [red, green, blue] = COLOR;
        let color = video([red, green, blue, 255.0]);
        let side = 2.0 * radius + 2.0;
        sheet.lay(nv12, (x - radius - 1.0, y - radius - 1.0), (side, side), |column, row| {
            let far = (column as f32 + 0.5 - x).hypot(row as f32 + 0.5 - y);
            let disc = (radius - far + 0.5).clamp(0.0, 1.0);
            let ring = (line / 2.0 - (far - radius + line / 2.0).abs() + 0.5).clamp(0.0, 1.0);
            let cover = (disc * INSIDE).max(ring * LINE) * (1.0 - gone);
            color.map(|part| part * cover)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 100;

    /// How bright each pixel of a row through the middle is.
    fn row(rings: &Rings, now_us: u64) -> Vec<u8> {
        let mut nv12 = vec![16; SIDE * SIDE * 3 / 2];
        nv12[SIDE * SIDE..].fill(128);
        let before = nv12.clone();
        let mut sheet = Sheet::new(SIDE as u32, SIDE as u32);
        rings.draw(&mut nv12, &mut sheet, now_us);
        let row = nv12[50 * SIDE..51 * SIDE].to_vec();
        sheet.put_back(&mut nv12);
        assert!(nv12 == before, "the picture is as it was");
        row
    }

    #[test]
    fn a_click_is_a_ring_that_fades() {
        let mut rings = Rings::default();
        rings.seen((50.0, 50.0), 20.0, false, 0);
        assert!(row(&rings, 0).iter().all(|n| *n == 16) && !rings.moves(), "nothing is clicked");
        rings.seen((50.0, 50.0), 20.0, true, 1_000);
        let held = row(&rings, 1_000);
        assert!(held[31] > 130 && held[68] > 130, "a line on both sides: {held:?}");
        assert!((40..80).contains(&held[50]), "the picture shows through: {}", held[50]);
        assert_eq!((held[28], held[71]), (16, 16), "nothing outside");
        // Held for long it stays, and goes where the pointer goes.
        rings.seen((40.0, 50.0), 20.0, true, 9_000_000);
        assert_eq!(row(&rings, 9_000_000)[21..60], held[31..70]);
        // Let go, it stays there, grows and fades.
        rings.seen((90.0, 50.0), 20.0, false, 9_010_000);
        rings.seen((90.0, 50.0), 20.0, false, 9_210_000);
        let half = row(&rings, 9_210_000);
        assert!(half[59] < 60, "the line went outwards: {half:?}");
        assert!(half[14..18].iter().any(|n| (60..110).contains(n)), "{half:?}");
        rings.seen((90.0, 50.0), 20.0, false, 9_420_000);
        assert!(row(&rings, 9_420_000).iter().all(|n| *n == 16) && !rings.moves());
    }

    #[test]
    fn a_ring_past_the_edge_is_cut_off() {
        for at in [(0.0, 0.0), (99.0, 99.0), (-100.0, -100.0), (-5_000.0, 70_000.0), (f32::NAN, 0.0)] {
            let mut rings = Rings::default();
            rings.seen(at, 20.0, true, 0);
            row(&rings, 0);
        }
    }
}
