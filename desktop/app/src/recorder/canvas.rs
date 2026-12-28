// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture every encoder gets: always the video's size, whatever was
//! recorded. What's too large is made smaller, never stretched, and what's
//! smaller sits in the middle. A window may change its size; a video can't.

use std::ops::Range;

use crate::sys::picture::{Area, Order, Picture};

/// Pixels one thread is given at least.
const SHARE: usize = 1_500_000;
const MOST_THREADS: usize = 4;
/// Black, as video has it.
const DARK: (u8, u8) = (16, 128);

/// Where an area of a picture goes on the canvas. All of it is even.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

fn even(length: f64) -> usize {
    ((length / 2.0).round() as usize * 2).max(2)
}

/// Fits an area of `from` into `canvas`: as large as it is if that fits,
/// unless it's to be enlarged. Gives how much of the area is used as well: an
/// odd pixel at its edge is left out, rather than making all of it blurred.
fn fit(from: (usize, usize), canvas: (usize, usize), enlarge: bool) -> ((usize, usize), Place) {
    let (width, height) = canvas;
    if !enlarge && from.0 <= width + 1 && from.1 <= height + 1 && from.0 > 1 && from.1 > 1 {
        let used = ((from.0 & !1).min(width), (from.1 & !1).min(height));
        return (used, centred(used, canvas));
    }
    let scale = (width as f64 / from.0 as f64).min(height as f64 / from.1 as f64);
    let scale = if enlarge { scale } else { scale.min(1.0) };
    let size = (even(from.0 as f64 * scale).min(width), even(from.1 as f64 * scale).min(height));
    // A hair's breadth of black at an edge is only rounding.
    let size = if width - size.0 <= 4 && height - size.1 <= 4 { canvas } else { size };
    (from, centred(size, canvas))
}

fn centred((width, height): (usize, usize), canvas: (usize, usize)) -> Place {
    Place { x: (canvas.0 - width) / 4 * 2, y: (canvas.1 - height) / 4 * 2, width, height }
}

/// For each of the pixels along one side, the ones it's made of and how much
/// of each, in parts of 256.
#[derive(Debug, Default)]
struct Mix {
    from: usize,
    to: usize,
    spans: Vec<(usize, Range<usize>)>,
    parts: Vec<u16>,
}

impl Mix {
    /// Makes `to` pixels out of `from`.
    fn prepare(&mut self, from: usize, to: usize) {
        if (self.from, self.to) == (from, to) {
            return;
        }
        (self.from, self.to) = (from, to);
        self.spans.clear();
        self.parts.clear();
        if to > from {
            return self.enlarge();
        }
        for i in 0..to {
            // From here to there, in parts of `to`.
            let (begin, end) = (i * from, (i + 1) * from);
            let (first, last) = (begin / to, (end - 1) / to);
            let at = self.parts.len();
            let mut given = 0;
            for pixel in first..=last {
                // Rounded sums, so that all of them are 256 together.
                let covered = end.min((pixel + 1) * to) - begin;
                let sum = (covered * 256 + from / 2) / from;
                self.parts.push((sum - given) as u16);
                given = sum;
            }
            self.spans.push((first, at..self.parts.len()));
        }
    }

    /// Each pixel is between the two that are nearest.
    fn enlarge(&mut self) {
        let last = self.from - 1;
        for i in 0..self.to {
            // Where its middle is, in parts of 256, past the first one's.
            let at = ((2 * i + 1) * self.from * 128 / self.to).saturating_sub(128).min(last * 256);
            let (first, part) = (at / 256, (at % 256) as u16);
            let parts = self.parts.len();
            self.parts.push(256 - part);
            if part > 0 {
                self.parts.push(part);
            }
            self.spans.push((first, parts..self.parts.len()));
        }
    }

    fn of(&self, i: usize) -> (usize, &[u16]) {
        let (first, parts) = &self.spans[i];
        (*first, &self.parts[parts.clone()])
    }
}

/// What one thread works with, kept for the next picture.
#[derive(Debug, Default)]
struct Bench {
    sums: Vec<u16>,
    rows: [Vec<u8>; 2],
}

#[derive(Debug)]
pub(crate) struct Canvas {
    width: usize,
    height: usize,
    across: Mix,
    down: Mix,
    benches: Vec<Bench>,
    most_threads: usize,
    /// What's smaller is made larger, instead of leaving black around it.
    enlarge: bool,
}

/// Rows of a picture that are drawn instead of its own.
#[derive(Debug, Default)]
pub(crate) struct Mended {
    rows: std::ops::Range<usize>,
    /// How long each is, from the left of the picture.
    length: usize,
    bytes: Vec<u8>,
}

impl Mended {
    pub(crate) fn clear(&mut self) {
        self.rows = 0..0;
        self.bytes.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Has these rows as well, as they are in the picture.
    pub(crate) fn take(&mut self, picture: &Picture<'_>, rows: std::ops::Range<usize>) {
        let all = match self.is_empty() {
            true => rows,
            false => self.rows.start.min(rows.start)..self.rows.end.max(rows.end),
        };
        let (before, kept) = (std::mem::replace(&mut self.rows, all), std::mem::take(&mut self.bytes));
        self.length = (picture.shown.x + picture.shown.width) as usize * 4;
        self.bytes.reserve(self.rows.len() * self.length);
        for row in self.rows.clone() {
            let from = match before.contains(&row) {
                true => &kept[(row - before.start) * self.length..],
                false => &picture.bytes[row * picture.stride..],
            };
            self.bytes.extend_from_slice(&from[..self.length]);
        }
    }

    pub(crate) fn row(&mut self, row: usize) -> &mut [u8] {
        &mut self.bytes[(row - self.rows.start) * self.length..][..self.length]
    }

    #[cfg(test)]
    pub(crate) fn rows(&self) -> std::ops::Range<usize> {
        self.rows.clone()
    }

    fn of(&self, row: usize) -> Option<&[u8]> {
        let index = self.rows.contains(&row).then(|| row - self.rows.start)?;
        self.bytes.get(index * self.length..(index + 1) * self.length)
    }
}

/// One area of a picture, as the threads see it.
struct Job<'a> {
    bytes: &'a [u8],
    /// Where the area begins in the picture, and what's drawn instead of it.
    corner: (usize, usize),
    mended: Option<&'a Mended>,
    stride: usize,
    used: (usize, usize),
    place: Place,
    across: &'a Mix,
    down: &'a Mix,
}

impl Canvas {
    /// Both sides are even.
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            width: width as usize,
            height: height as usize,
            across: Mix::default(),
            down: Mix::default(),
            benches: Vec::new(),
            most_threads: (cores / 2).clamp(1, MOST_THREADS),
            enlarge: false,
        }
    }

    /// One that's filled as far as the picture's shape allows.
    pub(crate) fn filled(width: u32, height: u32) -> Self {
        Self { enlarge: true, ..Self::new(width, height) }
    }

    /// Draws `area` of a picture into `nv12`. False if it isn't all there.
    pub(crate) fn draw(&mut self, picture: &Picture<'_>, area: Area, nv12: &mut Vec<u8>) -> bool {
        self.draw_mended(picture, None, area, nv12)
    }

    /// The same, with these rows instead of its own.
    pub(crate) fn draw_mended(
        &mut self,
        picture: &Picture<'_>,
        mended: Option<&Mended>,
        area: Area,
        nv12: &mut Vec<u8>,
    ) -> bool {
        if !picture.holds(area) || self.width < 2 || self.height < 2 {
            return false;
        }
        let from = (area.width as usize, area.height as usize);
        let (used, place) = fit(from, (self.width, self.height), self.enlarge);
        self.across.prepare(used.0, place.width);
        self.down.prepare(used.1, place.height);
        nv12.resize(self.width * self.height * 3 / 2, 0);

        let threads = (used.0 * used.1 / SHARE).clamp(1, self.most_threads);
        self.benches.resize_with(threads.max(self.benches.len()), Bench::default);
        let offset = area.y as usize * picture.stride + area.x as usize * 4;
        let (across, down) = (&self.across, &self.down);
        let corner = (area.x as usize * 4, area.y as usize);
        let bytes = &picture.bytes[offset..];
        let job = Job { bytes, corner, mended, stride: picture.stride, used, place, across, down };
        let draw = match picture.order {
            Order::Bgrx => draw_rows::<2, 1, 0>,
            Order::Rgbx => draw_rows::<0, 1, 2>,
            Order::Xrgb => draw_rows::<1, 2, 3>,
            Order::Xbgr => draw_rows::<3, 2, 1>,
        };

        // Two rows share their colour, so each thread gets an even number.
        let rows = (self.height / 2).div_ceil(threads) * 2;
        let (luma, chroma) = nv12.split_at_mut(self.width * self.height);
        let strips = luma.chunks_mut(rows * self.width).zip(chroma.chunks_mut(rows / 2 * self.width));
        let width = self.width;
        std::thread::scope(|scope| {
            let mut work = strips.zip(&mut self.benches).enumerate();
            let own = work.next();
            for (i, ((luma, chroma), bench)) in work {
                let job = &job;
                scope.spawn(move || draw(job, width, i * rows, luma, chroma, bench));
            }
            if let Some((_, ((luma, chroma), bench))) = own {
                draw(&job, width, 0, luma, chroma, bench);
            }
        });
        true
    }
}

impl Canvas {
    pub(crate) fn size(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }

    /// Where a pixel goes when `area` is drawn, also one beside it, and how
    /// much larger things are there.
    pub(crate) fn spot(&self, area: Area, (x, y): (i32, i32)) -> ((f32, f32), f32) {
        let from = (area.width as usize, area.height as usize);
        if from.0 == 0 || from.1 == 0 {
            return ((f32::NAN, f32::NAN), 1.0);
        }
        let (used, place) = fit(from, (self.width, self.height), self.enlarge);
        let (across, down) = (place.width as f32 / used.0 as f32, place.height as f32 / used.1 as f32);
        let (x, y) = (i64::from(x) - i64::from(area.x), i64::from(y) - i64::from(area.y));
        ((place.x as f32 + x as f32 * across, place.y as f32 + y as f32 * down), across)
    }
}

/// Makes a small picture smaller or larger. Empty if it isn't all there.
pub(crate) fn resized(pixels: &[[u8; 4]], from: (usize, usize), to: (usize, usize)) -> Vec<[u8; 4]> {
    if from.0 == 0 || from.1 == 0 || pixels.len() != from.0 * from.1 {
        return Vec::new();
    }
    let (mut across, mut down) = (Mix::default(), Mix::default());
    across.prepare(from.0, to.0);
    down.prepare(from.1, to.1);
    let pixel = |x: usize, y: usize| {
        let ((left, columns), (top, rows)) = (across.of(x), down.of(y));
        let mut all = [1u32 << 15; 4];
        for (row, part) in (top..).zip(rows) {
            for (pixel, share) in pixels[row * from.0 + left..].iter().zip(columns) {
                for (all, colour) in all.iter_mut().zip(pixel) {
                    *all += u32::from(*colour) * u32::from(*share) * u32::from(*part);
                }
            }
        }
        all.map(|sum| (sum >> 16) as u8)
    };
    (0..to.1).flat_map(|y| (0..to.0).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).collect()
}

/// The rows of the canvas from `top`, as many as `luma` has.
fn draw_rows<const R: usize, const G: usize, const B: usize>(
    job: &Job<'_>,
    width: usize,
    top: usize,
    luma: &mut [u8],
    chroma: &mut [u8],
    bench: &mut Bench,
) {
    let Place { x, y, .. } = job.place;
    let inside = x..x + job.place.width;
    let Bench { sums, rows: [first, second] } = bench;
    for (i, (luma, chroma)) in luma.chunks_mut(2 * width).zip(chroma.chunks_mut(width)).enumerate() {
        let row = top + 2 * i;
        if !(y..y + job.place.height).contains(&row) {
            luma.fill(DARK.0);
            chroma.fill(DARK.1);
            continue;
        }
        let (upper, lower) = luma.split_at_mut(width);
        let above = job.row(row - y, sums, first);
        let below = job.row(row - y + 1, sums, second);
        for (luma, pixels) in [(&mut *upper, above), (&mut *lower, below)] {
            luma[..inside.start].fill(DARK.0);
            luma[inside.end..].fill(DARK.0);
            brightness::<R, G, B>(pixels, &mut luma[inside.clone()]);
        }
        chroma[..inside.start].fill(DARK.1);
        chroma[inside.end..].fill(DARK.1);
        colour::<R, G, B>(above, below, &mut chroma[inside.clone()]);
    }
}

impl Job<'_> {
    /// Row `y` of the picture at the size it's drawn at: where it already
    /// is if nothing changes, or else made in `made`.
    fn row<'a>(&'a self, y: usize, sums: &mut Vec<u16>, made: &'a mut Vec<u8>) -> &'a [u8] {
        let source = |y: usize| {
            let mended = self.mended.and_then(|mended| mended.of(self.corner.1 + y));
            let row = mended.map_or_else(|| &self.bytes[y * self.stride..], |row| &row[self.corner.0..]);
            &row[..self.used.0 * 4]
        };
        if self.used == (self.place.width, self.place.height) {
            return source(y);
        }
        let (first, parts) = self.down.of(y);
        sums.clear();
        sums.resize(self.used.0 * 4, 0);
        for (row, part) in (first..).zip(parts) {
            for (sum, byte) in sums.iter_mut().zip(source(row)) {
                *sum += u16::from(*byte) * part;
            }
        }
        made.resize(self.place.width * 4, 0);
        let sums = sums.as_chunks::<4>().0;
        for (x, pixel) in made.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (first, parts) = self.across.of(x);
            let mut all = [1u32 << 15; 4];
            for (sum, part) in sums[first..].iter().zip(parts) {
                for (all, sum) in all.iter_mut().zip(sum) {
                    *all += u32::from(*sum) * u32::from(*part);
                }
            }
            *pixel = all.map(|sum| (sum >> 16) as u8);
        }
        made
    }
}

/// BT.709, limited range, as the encoders are told.
fn brightness<const R: usize, const G: usize, const B: usize>(pixels: &[u8], luma: &mut [u8]) {
    for (luma, pixel) in luma.iter_mut().zip(pixels.as_chunks::<4>().0) {
        let [red, green, blue] = [pixel[R], pixel[G], pixel[B]].map(u16::from);
        *luma = ((47 * red + 157 * green + 16 * blue + 128) >> 8) as u8 + 16;
    }
}

/// One colour for each square of four pixels.
fn colour<const R: usize, const G: usize, const B: usize>(above: &[u8], below: &[u8], chroma: &mut [u8]) {
    let squares = above.as_chunks::<8>().0.iter().zip(below.as_chunks::<8>().0);
    for ([cb, cr], (above, below)) in chroma.as_chunks_mut::<2>().0.iter_mut().zip(squares) {
        let mean = |at: usize| {
            let sum = [above[at], above[at + 4], below[at], below[at + 4]].map(i32::from).iter().sum::<i32>();
            (sum + 2) >> 2
        };
        let (red, green, blue) = (mean(R), mean(G), mean(B));
        *cb = (((-26 * red - 87 * green + 112 * blue + 128) >> 8) + 128) as u8;
        *cr = (((112 * red - 102 * green - 10 * blue + 128) >> 8) + 128) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pc_mirror::bgra_to_nv12;

    fn pixels(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect()
    }

    fn picture(bytes: &[u8], width: u32, height: u32) -> Picture<'_> {
        let shown = Area::whole(width, height);
        Picture { bytes, stride: width as usize * 4, order: Order::Bgrx, shown, at_us: 0 }
    }

    fn drawn(picture: &Picture<'_>, area: Area, width: u32, height: u32) -> Vec<u8> {
        let mut nv12 = vec![7; 3];
        assert!(Canvas::new(width, height).draw(picture, area, &mut nv12));
        assert_eq!(nv12.len(), (width * height * 3 / 2) as usize);
        nv12
    }

    fn noise(x: usize, y: usize) -> [u8; 4] {
        let n = (x * 7919 + y * 104_729) ^ (x * y);
        [n as u8, (n >> 3) as u8, (n >> 7) as u8, 9]
    }

    #[test]
    fn at_its_own_size_its_the_same_as_ever() {
        let (width, height) = (34, 18);
        let bytes = pixels(width, height, noise);
        let mut wanted = Vec::new();
        bgra_to_nv12(&bytes, width, height, &mut wanted);
        let whole = Area::whole(34, 18);
        assert_eq!(drawn(&picture(&bytes, 34, 18), whole, 34, 18), wanted);
        // The same colours in another order.
        let swapped = pixels(width, height, |x, y| {
            let [b, g, r, _] = noise(x, y);
            [r, g, b, 0]
        });
        let rgbx = Picture { order: Order::Rgbx, ..picture(&swapped, 34, 18) };
        assert_eq!(drawn(&rgbx, whole, 34, 18), wanted);
        let shifted = pixels(width, height, |x, y| {
            let [b, g, r, _] = noise(x, y);
            [0, r, g, b]
        });
        let xrgb = Picture { order: Order::Xrgb, ..picture(&shifted, 34, 18) };
        assert_eq!(drawn(&xrgb, whole, 34, 18), wanted);
    }

    #[test]
    fn many_threads_draw_the_same_as_one() {
        let bytes = pixels(3000, 1700, noise);
        let picture = picture(&bytes, 3000, 1700);
        for size in [(3000, 1700), (1270, 720), (1002, 1000)] {
            let [one, many] = [1, 4].map(|most_threads| {
                let mut nv12 = Vec::new();
                let mut canvas = Canvas { most_threads, ..Canvas::new(size.0, size.1) };
                assert!(canvas.draw(&picture, picture.shown, &mut nv12));
                assert_eq!(canvas.benches.len(), if most_threads == 1 { 1 } else { 3 });
                nv12
            });
            assert!(one == many, "{size:?}");
        }
    }

    #[test]
    fn an_area_is_cut_out() {
        let bytes = pixels(40, 30, noise);
        let area = Area { x: 7, y: 5, width: 20, height: 10 };
        let cut = pixels(20, 10, |x, y| noise(x + 7, y + 5));
        assert_eq!(
            drawn(&picture(&bytes, 40, 30), area, 20, 10),
            drawn(&picture(&cut, 20, 10), Area::whole(20, 10), 20, 10)
        );
        let mut nv12 = Vec::new();
        let outside = Area { x: 25, ..area };
        assert!(!Canvas::new(20, 10).draw(&picture(&bytes, 40, 30), outside, &mut nv12));
        assert!(!Canvas::new(20, 10).draw(&picture(&bytes[..4000], 40, 30), Area::whole(40, 30), &mut nv12));
    }

    #[test]
    fn a_smaller_picture_is_the_mean_of_the_larger() {
        // Black and white stripes, thinner than a pixel of the result.
        let stripes = pixels(64, 64, |x, _| if x % 2 == 0 { [255; 4] } else { [0; 4] });
        let nv12 = drawn(&picture(&stripes, 64, 64), Area::whole(64, 64), 32, 32);
        assert!(nv12[..32 * 32].iter().all(|y| (125..=127).contains(y)), "{:?}", &nv12[..32]);
        assert!(nv12[32 * 32..].iter().all(|c| *c == 128));
        // One colour stays exactly that at any size.
        let white = [255; 200 * 100 * 4];
        for size in [(198, 98), (150, 76), (62, 32), (2, 2)] {
            let nv12 = drawn(&picture(&white, 200, 100), Area::whole(200, 100), size.0, size.1);
            let middle = (size.1 / 2 * size.0 + size.0 / 2) as usize;
            assert_eq!(nv12[middle], 235, "{size:?}");
        }
    }

    #[test]
    fn it_fits_without_being_stretched() {
        let place = |x, y, width, height| Place { x, y, width, height };
        // The window's size when the recording began.
        assert_eq!(fit((800, 600), (800, 600), false), ((800, 600), place(0, 0, 800, 600)));
        // It got smaller: as large as it is, in the middle.
        assert_eq!(fit((400, 600), (800, 600), false), ((400, 600), place(200, 0, 400, 600)));
        assert_eq!(fit((401, 299), (800, 600), false), ((400, 298), place(200, 150, 400, 298)));
        // It got larger.
        assert_eq!(fit((1600, 600), (800, 600), false), ((1600, 600), place(0, 150, 800, 300)));
        assert_eq!(fit((800, 1200), (800, 600), false), ((800, 1200), place(200, 0, 400, 600)));
        // A screen of an odd size isn't blurred for one pixel.
        assert_eq!(fit((1367, 769), (1366, 768), false), ((1366, 768), place(0, 0, 1366, 768)));
        // Rounding leaves no thin lines at the edges.
        assert_eq!(fit((1366, 768), (1280, 720), false), ((1366, 768), place(0, 0, 1280, 720)));
        assert_eq!(fit((3440, 1440), (1720, 720), false), ((3440, 1440), place(0, 0, 1720, 720)));
        assert_eq!(fit((5000, 1), (100, 100), false), ((5000, 1), place(0, 48, 100, 2)));
        for from in 1..400 {
            let (used, place) = fit((from * 13, from * 7), (640, 360), false);
            assert!(used.0 <= from * 13 && used.1 <= from * 7);
            assert!(place.x + place.width <= 640 && place.y + place.height <= 360, "{from} {place:?}");
            assert!([place.x, place.y, place.width, place.height].iter().all(|n| n % 2 == 0), "{place:?}");
        }
        // The camera fills what it's given.
        assert_eq!(fit((400, 300), (800, 600), true), ((400, 300), place(0, 0, 800, 600)));
        assert_eq!(fit((640, 480), (1920, 1080), true), ((640, 480), place(240, 0, 1440, 1080)));
    }

    #[test]
    fn a_small_picture_becomes_a_large_one() {
        // Black on the left, white on the right.
        let bytes: Vec<u8> = (0..8 * 8).flat_map(|i| [if i % 8 < 4 { 0 } else { 255 }; 4]).collect();
        let mut nv12 = Vec::new();
        assert!(Canvas::filled(32, 32).draw(&picture(&bytes, 8, 8), Area::whole(8, 8), &mut nv12));
        for row in nv12[..32 * 32].as_chunks::<32>().0 {
            assert!(row[..14].iter().all(|y| *y == 16) && row[18..].iter().all(|y| *y == 235));
            assert!(row.is_sorted(), "a smooth edge: {row:?}");
            assert_eq!(row, &nv12[..32], "the same on every row");
        }
        assert!(nv12[32 * 32..].iter().all(|c| (127..=128).contains(c)));
    }

    #[test]
    fn the_rest_of_the_canvas_is_black() {
        let white = [255; 4 * 4 * 4];
        let nv12 = drawn(&picture(&white, 4, 4), Area::whole(4, 4), 12, 8);
        let row = |y: usize| &nv12[y * 12..(y + 1) * 12];
        assert_eq!(row(1), [16; 12]);
        assert_eq!(row(2), [16, 16, 16, 16, 235, 235, 235, 235, 16, 16, 16, 16]);
        assert_eq!(row(6), [16; 12]);
        // White is a rounding away from having no colour.
        assert!(nv12[96..].iter().all(|c| (127..=128).contains(c)));
    }

    #[test]
    fn the_parts_always_add_up() {
        for (from, to) in [
            (1920, 1280),
            (1366, 1364),
            (5120, 1),
            (3, 2),
            (7, 7),
            (3840, 1920),
            (1, 9),
            (2, 5),
            (720, 1080),
            (7, 8),
        ] {
            let mut mix = Mix::default();
            mix.prepare(from, to);
            for i in 0..to {
                let (first, parts) = mix.of(i);
                assert_eq!(parts.iter().sum::<u16>(), 256, "{from} {to} {i}");
                assert!(first + parts.len() <= from);
            }
        }
    }
}
