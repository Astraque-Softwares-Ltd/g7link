// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes a part of a picture as large as all of it, for a zoom that's saved
//! into the video. The part may begin between two pixels, or a slow movement
//! would jerk from one to the next.

use super::View;

/// Pixels one thread is given at least.
const SHARE: usize = 500_000;
const MOST_THREADS: usize = 4;
/// Weights add up to this.
const WHOLE: f32 = 64.0;

/// The four pixels a new one is made of, along one side: the first, which may
/// lie before the picture, and how much of each.
#[derive(Debug, Clone, Copy, Default)]
struct Taps {
    first: isize,
    parts: [i16; 4],
}

/// Between the middle two of four pixels, `at` of the way (Catmull-Rom): sharper
/// than a straight line, and exact where a pixel is hit.
fn weights(at: f32) -> [i16; 4] {
    let (at2, at3) = (at * at, at * at * at);
    let exact = [
        0.5 * (-at3 + 2.0 * at2 - at),
        0.5 * (3.0 * at3 - 5.0 * at2 + 2.0),
        0.5 * (-3.0 * at3 + 4.0 * at2 + at),
        0.5 * (at3 - at2),
    ];
    let mut parts = exact.map(|part| (part * WHOLE).round() as i16);
    // Rounded they may not add up, which would be seen as stripes.
    let largest = if at < 0.5 { 1 } else { 2 };
    parts[largest] += WHOLE as i16 - parts.iter().sum::<i16>();
    parts
}

/// `count` pixels made of the part that begins at `from` and is `side` long,
/// both as shares of `count`.
fn taps(count: usize, from: f32, side: f32, taps: &mut Vec<Taps>) {
    taps.clear();
    taps.extend((0..count).map(|n| {
        let at = from * count as f32 + (n as f32 + 0.5) * side - 0.5;
        let before = at.floor();
        Taps { first: before as isize - 1, parts: weights(at - before) }
    }));
}

/// One plane of a picture: `STEP` bytes belong together.
struct Plane<'a> {
    bytes: &'a [u8],
    /// Bytes in a row.
    row: usize,
    across: &'a [Taps],
    down: &'a [Taps],
}

fn byte(sum: i32) -> u8 {
    ((sum + 2048) >> 12).clamp(0, 255) as u8
}

impl Plane<'_> {
    /// The rows from `top`, as many as `out` has.
    fn draw<const STEP: usize>(&self, top: usize, out: &mut [u8], sums: &mut Vec<i16>) {
        let last = (self.bytes.len() / self.row) as isize - 1;
        let columns = self.across.len() as isize - 1;
        // What's needed of a row, and nothing beside it.
        let edge = |taps: Option<&Taps>, more: isize| {
            taps.map_or(0, |t| (t.first + more).clamp(0, columns)) as usize
        };
        let (left, right) = (edge(self.across.first(), 0), edge(self.across.last(), 3) + 1);
        for (row, out) in self.down[top..].iter().zip(out.chunks_mut(self.row)) {
            let rows = [0, 1, 2, 3].map(|n| {
                let y = (row.first + n).clamp(0, last) as usize;
                &self.bytes[y * self.row..][left * STEP..right * STEP]
            });
            sums.clear();
            let [a, b, c, d] = row.parts;
            let four = rows[0].iter().zip(rows[1]).zip(rows[2]).zip(rows[3]);
            sums.extend(four.map(|(((p, q), r), s)| {
                i16::from(*p) * a + i16::from(*q) * b + i16::from(*r) * c + i16::from(*s) * d
            }));
            for (taps, out) in self.across.iter().zip(out.as_chunks_mut::<STEP>().0) {
                let first = taps.first - left as isize;
                let inside =
                    usize::try_from(first).ok().and_then(|first| sums.get(first * STEP..(first + 4) * STEP));
                for (n, out) in out.iter_mut().enumerate() {
                    let sum: i32 = match inside {
                        Some(near) => {
                            (0..4).map(|k| i32::from(near[k * STEP + n]) * i32::from(taps.parts[k])).sum()
                        }
                        None => (0..4)
                            .map(|k| {
                                let at = (taps.first + k as isize).clamp(0, columns) as usize - left;
                                i32::from(sums[at * STEP + n]) * i32::from(taps.parts[k])
                            })
                            .sum(),
                    };
                    *out = byte(sum);
                }
            }
        }
    }
}

/// Makes pictures of one size, NV12 without padding.
#[derive(Debug)]
pub(crate) struct Lens {
    width: usize,
    height: usize,
    across: [Vec<Taps>; 2],
    down: [Vec<Taps>; 2],
    /// What each thread works with.
    sums: Vec<Vec<i16>>,
    made: Vec<u8>,
}

impl Lens {
    /// Both sides are even.
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width as usize & !1, height as usize & !1);
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = (width * height / SHARE).clamp(1, (cores / 2).clamp(1, MOST_THREADS));
        let made = vec![0; width * height * 3 / 2];
        Self {
            width,
            height,
            across: Default::default(),
            down: Default::default(),
            sums: vec![Vec::new(); threads],
            made,
        }
    }

    /// What `view` shows of a picture; the picture itself when that's all of it.
    pub(crate) fn look<'a>(&'a mut self, nv12: &'a [u8], view: View) -> &'a [u8] {
        let (width, height) = (self.width, self.height);
        if view.is_whole() || width == 0 || height == 0 || nv12.len() != self.made.len() {
            return nv12;
        }
        let View { middle, side } = view.inside();
        for (n, shrunk) in [1, 2].into_iter().enumerate() {
            taps(width / shrunk, middle.x - side / 2.0, side, &mut self.across[n]);
            taps(height / shrunk, middle.y - side / 2.0, side, &mut self.down[n]);
        }
        let (luma, chroma) = nv12.split_at(width * height);
        let bright = Plane { bytes: luma, row: width, across: &self.across[0], down: &self.down[0] };
        let colour = Plane { bytes: chroma, row: width, across: &self.across[1], down: &self.down[1] };
        let (luma, chroma) = self.made.split_at_mut(width * height);
        let rows = (height / 2).div_ceil(self.sums.len()) * 2;
        let strips = luma.chunks_mut(rows * width).zip(chroma.chunks_mut(rows / 2 * width));
        std::thread::scope(|scope| {
            for (n, ((luma, chroma), sums)) in strips.zip(&mut self.sums).enumerate() {
                let (bright, colour) = (&bright, &colour);
                scope.spawn(move || {
                    bright.draw::<1>(n * rows, luma, sums);
                    colour.draw::<2>(n * rows / 2, chroma, sums);
                });
            }
        });
        &self.made
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Spot, *};

    const WIDTH: usize = 160;
    const HEIGHT: usize = 90;

    fn picture(luma: impl Fn(usize, usize) -> u8, chroma: impl Fn(usize, usize) -> [u8; 2]) -> Vec<u8> {
        let all =
            |width: usize, height: usize| (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)));
        let bright = all(WIDTH, HEIGHT).map(|(x, y)| luma(x, y));
        bright.chain(all(WIDTH / 2, HEIGHT / 2).flat_map(|(x, y)| chroma(x, y))).collect()
    }

    #[test]
    fn all_of_it_is_the_picture_itself() {
        let nv12 = picture(|x, y| (x * y) as u8, |x, _| [x as u8, 9]);
        let mut lens = Lens::new(WIDTH as u32, HEIGHT as u32);
        assert!(std::ptr::eq(lens.look(&nv12, View::WHOLE), nv12.as_slice()));
        assert_eq!(lens.look(&[1, 2, 3], View::of(Spot::MIDDLE, 2.0)), [1, 2, 3], "of another size");
    }

    #[test]
    fn it_shows_the_part_and_nothing_else() {
        // A slope is still one, only half as steep.
        let nv12 = picture(|x, y| (40 + x / 2 + y) as u8, |x, y| [100 + x as u8, 200 - y as u8]);
        let mut lens = Lens::new(WIDTH as u32, HEIGHT as u32);
        for (middle, depth) in [((0.5, 0.5), 2.0), ((0.25, 0.7), 2.0), ((0.0, 1.0), 3.0), ((0.43, 0.61), 1.3)]
        {
            let view = View::of(Spot { x: middle.0, y: middle.1 }, depth);
            let seen = lens.look(&nv12, view).to_vec();
            let at = |part: f32, middle: f32, all: usize| {
                (middle - view.side / 2.0 + (part + 0.5) / all as f32 * view.side) * all as f32 - 0.5
            };
            for (x, y) in [(3, 3), (80, 45), (150, 80), (0, 89), (159, 0)] {
                let from = (at(x as f32, view.middle.x, WIDTH), at(y as f32, view.middle.y, HEIGHT));
                let from = (from.0.clamp(0.0, 159.0), from.1.clamp(0.0, 89.0));
                let expected = 40.0 + from.0 / 2.0 + from.1;
                let given = f32::from(seen[y * WIDTH + x]);
                assert!((given - expected).abs() < 1.6, "{x} {y} of {view:?}: {given} {expected}");
                let (x, y) = (x / 2, y / 2);
                let from = at(x as f32, view.middle.x, WIDTH / 2).clamp(0.0, 79.0);
                let given = f32::from(seen[WIDTH * HEIGHT + y * WIDTH + x * 2]);
                assert!((given - 100.0 - from).abs() < 1.6, "{given} {from}");
                let from = at(y as f32, view.middle.y, HEIGHT / 2).clamp(0.0, 44.0);
                let given = f32::from(seen[WIDTH * HEIGHT + y * WIDTH + x * 2 + 1]);
                assert!((given - 200.0 + from).abs() < 1.6, "{given} {from}");
            }
        }
    }

    #[test]
    fn an_even_picture_stays_even() {
        let nv12 = picture(|_, _| 235, |_, _| [16, 240]);
        let mut lens = Lens::new(WIDTH as u32, HEIGHT as u32);
        for step in 0..200 {
            let step = step as f32 / 200.0;
            let seen = lens.look(&nv12, View::of(Spot { x: step, y: 1.0 - step }, 1.01 + 3.0 * step));
            assert!(seen == nv12, "{step}");
        }
        for step in 0..=1000 {
            assert_eq!(weights(step as f32 / 1000.0).iter().sum::<i16>(), 64);
        }
    }

    #[test]
    #[ignore = "measures"]
    fn how_fast_it_is() {
        for (width, height) in [(1920, 1080), (3840, 2160)] {
            let mut lens = Lens::new(width, height);
            let nv12 = vec![77; (width * height * 3 / 2) as usize];
            let began = std::time::Instant::now();
            for _ in 0..50 {
                lens.look(&nv12, View::of(Spot::MIDDLE, 1.5));
            }
            println!("{width} x {height}: {:?} a picture", began.elapsed() / 50);
        }
    }
}
