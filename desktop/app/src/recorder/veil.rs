// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes the recorder's own controls out of the pictures of the screen. Not
//! all desktops can leave a window out, but the controls are a little
//! see-through, and what was drawn is known to the pixel: so is what's behind
//! them, then. A few pixels in them say which of the last ones a picture has.

use std::{
    collections::VecDeque,
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use crate::sys::{
    picture::{Area, Picture},
    x11_screen::panel::{Desk, Image},
};

use super::{canvas::Mended, floating, lock, pen::Ground};

/// How solid the controls are, of 255. The rest shows what's behind, to about
/// two of its 256 shades.
const SOLID: u32 = 191;
/// More solid than this, nothing is known of what's behind.
const LOST: f32 = 205.0;
/// How far off a shade can be. As near to the one beside it, it's the same.
const NEAR: f32 = 2.0;
const NEAR_SCALED: f32 = 4.0;
/// And so far that something else is in front of the controls.
const BEYOND: f32 = 10.0;

/// The pixels that say which image it is: squares in a row, each with two bits
/// in each colour. They look like the grip that a panel is dragged by.
const CELLS: u32 = 6;
const STEP: u8 = 6;
const GRIP: u8 = 120;
/// How wide a square is at least, and how often it goes into the image's short
/// side.
const CELL: u32 = 3;
const THICKNESS: u32 = 17;
/// What every one begins with.
const SIGN: u64 = 0b1011_0010;

/// How long one that's gone may still be in a picture, and how many are kept.
const LINGERS: Duration = Duration::from_millis(1000);
const MOST: usize = 512;
/// How long a picture is waited for that has them, before it's certain that
/// they can be taken out of it, and once it is.
const UNPROVEN: Duration = Duration::from_millis(1500);
const PROVEN: Duration = Duration::from_millis(250);
/// So long after it was shown, the newest is in the pictures.
const SETTLED: Duration = Duration::from_millis(50);
/// After so many good or bad ones it's certain.
const ENOUGH: u32 = 4;
/// What's behind can't be judged in the dark.
const BRIGHT: f32 = 60.0;

/// One of the controls' windows, as it was for a while.
#[derive(Debug, Clone)]
struct Layer {
    pane: usize,
    area: Area,
    image: Arc<Image>,
    since: Instant,
    gone: Option<Instant>,
}

#[derive(Debug, Clone, Default)]
struct Shown {
    desk: Desk,
    /// How wide the desktop is to whoever says what's recorded.
    wide: f32,
    /// The newest last.
    layers: VecDeque<Layer>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
/// How many recordings have them taken out.
static LIFTING: AtomicUsize = AtomicUsize::new(0);

/// Whether the pictures that are recorded now have them taken out.
pub(super) fn is_lifting() -> bool {
    LIFTING.load(Ordering::Relaxed) > 0
}

/// Makes an image see-through, and says in it which one it is.
pub(super) fn made_clear(mut image: Image) -> Image {
    for byte in &mut image.pixels {
        *byte = ((u32::from(*byte) * SOLID + 127) / 255) as u8;
    }
    let code = code(&image);
    for sign in Sign::both((image.width, image.height)) {
        for index in 0..CELLS {
            let (left, top) = sign.cell(index);
            let bits = code >> (6 * index);
            let cell = sign.cell;
            for (x, y) in (0..cell * cell).map(|index| (left + index % cell, top + index / cell)) {
                let at = ((y * image.width + x) * 4) as usize;
                for channel in 0..3 {
                    image.pixels[at + channel] = GRIP + (bits >> (2 * channel) & 3) as u8 * STEP;
                }
                image.pixels[at + 3] = 255;
            }
        }
    }
    image
}

/// The sign, and a number that's another one for every image.
fn code(image: &Image) -> u64 {
    let hash = image.pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    SIGN | (hash >> 32 & 0x0FFF_FFFF) << 8
}

/// Where it says so: at both ends, so that one is left where something is in
/// front of it, or only a part of it is in the picture.
#[derive(Debug, Clone, Copy)]
struct Sign {
    x: u32,
    y: u32,
    cell: u32,
    down: bool,
}

impl Sign {
    /// None in one that's too small.
    fn both((width, height): (u32, u32)) -> impl Iterator<Item = Self> {
        let down = width > height;
        let (thick, long) = if down { (height, width) } else { (width, height) };
        let cell = (thick / THICKNESS).max(CELL);
        let (across, inset) = (cell * CELLS, cell + 1);
        let is_large = thick >= across + 2 && long >= 4 * (inset + cell);
        let (middle, far) = (thick.saturating_sub(across) / 2, long.saturating_sub(inset + cell));
        let at = move |end: u32| {
            let (x, y) = if down { (end, middle) } else { (middle, end) };
            Self { x, y, cell, down }
        };
        [inset, far].into_iter().filter(move |_| is_large).map(at)
    }

    fn cell(self, index: u32) -> (u32, u32) {
        let along = index * self.cell;
        if self.down { (self.x, self.y + along) } else { (self.x + along, self.y) }
    }

    /// Where it is, on an image at `area`.
    fn on(self, area: Area) -> Area {
        let (along, across) = (self.cell * CELLS, self.cell);
        let (width, height) = if self.down { (across, along) } else { (along, across) };
        Area { x: area.x + self.x, y: area.y + self.y, width, height }
    }
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * image.width + x) * 4) as usize;
    image.pixels.get(at..at + 4).and_then(|bytes| bytes.try_into().ok()).unwrap_or_default()
}

/// A window of the controls is about to be there, or `None` once it's gone.
pub(super) fn shows(pane: usize, at: Option<(Area, &Arc<Image>)>, desk: &Desk, wide: f32) {
    let now = Instant::now();
    let mut shown = lock(&SHOWN);
    let shown = shown.get_or_insert_default();
    if shown.desk != *desk {
        shown.desk = desk.clone();
    }
    shown.wide = wide;
    for layer in shown.layers.iter_mut().filter(|layer| layer.pane == pane) {
        layer.gone.get_or_insert(now);
    }
    if let Some((area, image)) = at {
        shown.layers.push_back(Layer { pane, area, image: Arc::clone(image), since: now, gone: None });
    }
    let is_old = |layer: &Layer| layer.gone.is_some_and(|gone| now.duration_since(gone) > LINGERS);
    shown.layers.retain(|layer| !is_old(layer));
    while shown.layers.len() > MOST {
        shown.layers.pop_front();
    }
}

/// What a picture has of the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    /// Nothing, as it is or with what `Veil::mended` has.
    Clear,
    /// They're in it, and nobody knows how. It's left out.
    Hidden,
}

/// Of one recording.
#[derive(Debug)]
pub(super) struct Veil {
    /// Where the whole picture is on the desktop, if that's known.
    ground: Option<Ground>,
    /// How the last picture came from the screen, if that's known.
    map: Option<Map>,
    mended: Mended,
    /// They should have been in the pictures since then, and weren't found.
    missed: Option<Instant>,
    good: u32,
    bad: u32,
}

impl Drop for Veil {
    fn drop(&mut self) {
        LIFTING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// How what's on the screen gets into the picture.
#[derive(Debug, Clone, Copy)]
struct Map {
    screen: Area,
    shown: Area,
    scale: (f32, f32),
}

impl Veil {
    pub(super) fn new(ground: Option<Ground>) -> Self {
        LIFTING.fetch_add(1, Ordering::Relaxed);
        Self { ground, map: None, mended: Mended::default(), missed: None, good: 0, bad: 0 }
    }

    /// The rows of the last picture that had them in it.
    pub(super) fn mended(&self) -> Option<&Mended> {
        Some(&self.mended).filter(|mended| !mended.is_empty())
    }

    /// Whether they're at this pixel of the last picture, if that's known.
    pub(super) fn is_on_controls(&self, (x, y): (i32, i32)) -> Option<bool> {
        let map = self.map?;
        let along = |at: i32, first: u32, scale: f32, from: u32| {
            (at as f32 + 0.5 - first as f32) / scale + from as f32
        };
        let x = along(x, map.shown.x, map.scale.0, map.screen.x);
        let y = along(y, map.shown.y, map.scale.1, map.screen.y);
        let holds = |area: &Area| {
            (area.x as f32..(area.x + area.width) as f32).contains(&x)
                && (area.y as f32..(area.y + area.height) as f32).contains(&y)
        };
        let shown = lock(&SHOWN);
        let mut layers = shown.iter().flat_map(|shown| &shown.layers);
        Some(layers.any(|layer| layer.pane == 0 && layer.gone.is_none() && holds(&layer.area)))
    }

    /// Takes them out of a picture.
    pub(super) fn lift(&mut self, picture: &Picture<'_>) -> Seen {
        self.mended.clear();
        // The controls don't wait for a picture to be done.
        let shown = lock(&SHOWN).as_ref().filter(|shown| !shown.layers.is_empty()).cloned();
        let Some(shown) = shown else {
            self.missed = None;
            return Seen::Clear;
        };
        if !picture.holds(picture.shown) {
            return Seen::Clear;
        }
        let on = self.ground.map(|ground| floating::on_screen(ground, &shown.desk, shown.wide));
        let monitors = shown.desk.monitors.iter().map(|monitor| monitor.area);
        let maps: Vec<Map> = match on {
            Some(on) => vec![Map::new(on, picture.shown)],
            None => monitors.map(|monitor| Map::new(monitor, picture.shown)).collect(),
        };
        if on.is_some() {
            self.map = maps.first().copied();
        }
        let mut is_missed = false;
        let mut verdict = None;
        for pane in 0..floating::PANES {
            let layers = || shown.layers.iter().rev().filter(move |layer| layer.pane == pane);
            let places = || layers().flat_map(|layer| maps.iter().map(move |map| (layer, map)));
            // Too little of it is in the picture to tell which one it is.
            let is_cut = |(layer, map): &(&Layer, &Map)| {
                layer.since.elapsed() > SETTLED && on.is_some() && map.is_cut(layer)
            };
            // While it slides the same one was in many places, a pixel apart.
            let found = places().filter_map(|(layer, map)| Some((map.finds(layer, picture)?, (layer, map))));
            let found = found.min_by(|(a, _), (b, _)| a.total_cmp(b)).map(|(_, place)| place);
            if let Some((layer, map)) = found.or_else(|| places().find(|place| is_cut(place))) {
                self.map = Some(*map);
                let judged = map.lift(layer, picture, &mut self.mended);
                verdict = verdict.or(judged);
            } else {
                let is_there = |layer: &Layer| {
                    layer.gone.is_none() && on.is_some_and(|on| layer.area.within(on).is_some())
                };
                is_missed |= layers().any(is_there);
            }
        }
        self.judge(verdict);
        if self.bad > 0 && !self.is_proven() {
            self.mended.clear();
            if self.bad >= ENOUGH {
                floating::give_up();
            }
            return Seen::Hidden;
        }
        if !is_missed {
            self.missed = None;
            return Seen::Clear;
        }
        let missed = self.missed.get_or_insert_with(Instant::now).elapsed();
        match self.is_proven() {
            // Something else is in front of them.
            true if missed > PROVEN => Seen::Clear,
            false if missed > UNPROVEN => {
                floating::give_up();
                Seen::Hidden
            }
            _ => Seen::Hidden,
        }
    }

    fn is_proven(&self) -> bool {
        self.good >= ENOUGH
    }

    /// Whether what's behind them goes on as it is beside them. Not all
    /// desktops put windows together the same way.
    fn judge(&mut self, verdict: Option<bool>) {
        match verdict {
            Some(true) => (self.good, self.bad) = (self.good.saturating_add(1), 0),
            Some(false) => self.bad = self.bad.saturating_add(1),
            None => {}
        }
    }
}

impl Map {
    fn new(screen: Area, shown: Area) -> Self {
        let scale = |to: u32, from: u32| to as f32 / from.max(1) as f32;
        Self { screen, shown, scale: (scale(shown.width, screen.width), scale(shown.height, screen.height)) }
    }

    fn is_exact(&self) -> bool {
        (self.shown.width, self.shown.height) == (self.screen.width, self.screen.height)
    }

    /// The pixel of the picture that has this place of the screen, if one has.
    fn to_picture(self, (x, y): (f32, f32)) -> Option<(usize, usize)> {
        let along = |at: f32, from: u32, scale: f32, first: u32, all: u32| {
            let at = ((at - from as f32) * scale).floor();
            (at >= 0.0 && at < all as f32).then_some(first as usize + at as usize)
        };
        Some((
            along(x, self.screen.x, self.scale.0, self.shown.x, self.shown.width)?,
            along(y, self.screen.y, self.scale.1, self.shown.y, self.shown.height)?,
        ))
    }

    /// Whether the picture has this one, by what it says, and how far that's
    /// off.
    fn finds(&self, layer: &Layer, picture: &Picture<'_>) -> Option<f32> {
        let [red, green, blue] = picture.order.places();
        let mut signs = Sign::both((layer.image.width, layer.image.height)).filter(|sign| {
            (0..CELLS).all(|cell| {
                let Some(at) = self.of_sign(layer, *sign, cell) else { return false };
                let is = &picture.bytes[at.1 * picture.stride + at.0 * 4..];
                let (x, y) = sign.cell(cell);
                let drawn = pixel(&layer.image, x + 1, y + 1);
                let near = |is: u8, drawn: u8| is.abs_diff(drawn) < STEP / 2;
                near(is[blue], drawn[0]) && near(is[green], drawn[1]) && near(is[red], drawn[2])
            })
        });
        let (columns, rows) = self.span(signs.next()?.on(layer.area));
        let (mut off, mut all) = (0.0, 0.0);
        for (x, y) in rows.flat_map(|y| columns.clone().map(move |x| (x, y))) {
            let drawn = self.drawn(layer, (x, y));
            // Not where something shows through its edges.
            if drawn[3] > 250.0 {
                let at = (self.shown.y as usize + y) * picture.stride + (self.shown.x as usize + x) * 4;
                let is = [blue, green, red].map(|channel| f32::from(picture.bytes[at + channel]));
                off += (0..3).map(|channel| (is[channel] - drawn[channel]).abs()).sum::<f32>();
                all += 1.0;
            }
        }
        Some(off / f32::max(all, 1.0))
    }

    /// What was drawn there, at a pixel of what's shown.
    fn drawn(&self, layer: &Layer, (x, y): (usize, usize)) -> [f32; 4] {
        let along =
            |at: usize, scale: f32, on: u32, from: u32| (at as f32 + 0.5) / scale + on as f32 - from as f32;
        let left = along(x, self.scale.0, self.screen.x, layer.area.x);
        let top = along(y, self.scale.1, self.screen.y, layer.area.y);
        match self.is_exact() {
            true => pixel(&layer.image, left as u32, top as u32).map(f32::from),
            false => between(&layer.image, left, top),
        }
    }

    /// The middle of a cell in the picture.
    fn of_sign(&self, layer: &Layer, sign: Sign, cell: u32) -> Option<(usize, usize)> {
        let ((x, y), middle) = (sign.cell(cell), sign.cell as f32 / 2.0);
        self.to_picture(((layer.area.x + x) as f32 + middle, (layer.area.y + y) as f32 + middle))
    }

    /// Whether some of it is in the picture, but nothing that says what it is.
    fn is_cut(&self, layer: &Layer) -> bool {
        let is_in = |sign: Sign| (0..CELLS).all(|cell| self.of_sign(layer, sign, cell).is_some());
        let mut signs = Sign::both((layer.image.width, layer.image.height));
        layer.gone.is_none() && layer.area.within(self.screen).is_some() && !signs.any(is_in)
    }

    /// The columns and rows of what's shown that have some of `area`.
    fn span(&self, area: Area) -> (Range<usize>, Range<usize>) {
        let along = |at: u32, size: u32, from: u32, scale: f32, all: u32| {
            let first = ((at as f32 - from as f32) * scale).floor().max(0.0) as usize;
            let end = ((at as f32 + size as f32 - from as f32) * scale).ceil().max(0.0) as usize;
            first..end.min(all as usize)
        };
        (
            along(area.x, area.width, self.screen.x, self.scale.0, self.shown.width),
            along(area.y, area.height, self.screen.y, self.scale.1, self.shown.height),
        )
    }

    /// Puts what's behind into `mended`. Whether it goes on there as it is
    /// beside it, if that can be told.
    fn lift(&self, layer: &Layer, picture: &Picture<'_>, mended: &mut Mended) -> Option<bool> {
        let (columns, rows) = self.span(layer.area);
        if columns.is_empty() || rows.is_empty() {
            return None;
        }
        let first = self.shown.y as usize;
        mended.take(picture, first + rows.start..first + rows.end);
        let places = picture.order.places();
        let mut edge = Edge::default();
        for y in rows.clone() {
            let line = mended.row(first + y);
            let line = line.as_chunks_mut::<4>().0;
            let line = &mut line[self.shown.x as usize..][..self.shown.width as usize];
            let drawn = |x: usize| self.drawn(layer, (x, y));
            let near = if self.is_exact() { NEAR } else { NEAR_SCALED };
            edge.see(line, columns.clone(), places, |line| {
                lift_row(line, columns.clone(), places, near, drawn)
            });
        }
        for sign in Sign::both((layer.image.width, layer.image.height)).filter(|sign| !sign.down) {
            self.bridge_down(sign.on(layer.area), &rows, mended);
        }
        edge.verdict()
    }

    /// Nothing is known of what's behind a sign. What's above and below is
    /// nearer than what's beside it.
    fn bridge_down(&self, area: Area, within: &Range<usize>, mended: &mut Mended) {
        let (columns, rows) = self.span(area);
        // Its edges are soft in a picture of another size.
        let soft = usize::from(!self.is_exact());
        let (Some(above), below) = (rows.start.checked_sub(1 + soft), rows.end + soft) else { return };
        if !(within.contains(&above) && within.contains(&below)) || columns.is_empty() {
            return;
        }
        let (left, top) = (self.shown.x as usize, self.shown.y as usize);
        let bytes = (left + columns.start) * 4..(left + columns.end) * 4;
        let [a, b] = [above, below].map(|row| mended.row(top + row)[bytes.clone()].to_vec());
        for row in above + 1..below {
            let share = (row - above) as f32 / (below - above) as f32;
            let line = &mut mended.row(top + row)[bytes.clone()];
            for ((to, a), b) in line.iter_mut().zip(&a).zip(&b) {
                *to = (f32::from(*a) + (f32::from(*b) - f32::from(*a)) * share).round() as u8;
            }
        }
    }
}

/// An image's shade at a place in it, as the desktop makes it larger or
/// smaller: mixed from the nearest pixels, and those at the edge go on as they
/// are.
fn between(image: &Image, x: f32, y: f32) -> [f32; 4] {
    let (width, height) = (image.width as f32, image.height as f32);
    if !((0.0..width).contains(&x) && (0.0..height).contains(&y)) {
        return [0.0; 4];
    }
    let at = |x: f32, y: f32| {
        pixel(image, x.clamp(0.0, width - 1.0) as u32, y.clamp(0.0, height - 1.0) as u32).map(f32::from)
    };
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (x - left, y - top);
    let corners = [
        (at(left, top), (1.0 - across) * (1.0 - down)),
        (at(left + 1.0, top), across * (1.0 - down)),
        (at(left, top + 1.0), (1.0 - across) * down),
        (at(left + 1.0, top + 1.0), across * down),
    ];
    std::array::from_fn(|channel| corners.iter().map(|(pixel, share)| pixel[channel] * share).sum())
}

/// Takes what was `drawn` out of a row's columns.
fn lift_row(
    line: &mut [[u8; 4]],
    columns: Range<usize>,
    [red, green, blue]: [usize; 3],
    near: f32,
    drawn: impl Fn(usize) -> [f32; 4],
) {
    let channels = [blue, green, red];
    // The last pixel that's known, and those since then that aren't.
    let mut before = columns.start.checked_sub(1).map(|x| (x, line[x]));
    let mut lost = false;
    for x in columns.clone() {
        let drawn = drawn(x);
        let solid = drawn[3];
        if solid > LOST {
            lost = true;
            continue;
        }
        let mut pixel = line[x];
        if solid >= 0.5 {
            let behind = |channel: usize| {
                (f32::from(line[x][channels[channel]]) - drawn[channel]) * 255.0 / (255.0 - solid)
            };
            let behind = [behind(0), behind(1), behind(2)];
            if behind.iter().all(|shade| (-BEYOND..=255.0 + BEYOND).contains(shade)) {
                for (channel, shade) in channels.into_iter().zip(behind) {
                    let beside = before.map(|(_, pixel)| pixel[channel]);
                    let same = beside.filter(|beside| (f32::from(*beside) - shade).abs() <= near);
                    pixel[channel] = same.unwrap_or(shade.round().clamp(0.0, 255.0) as u8);
                }
            }
        }
        line[x] = pixel;
        if std::mem::take(&mut lost) {
            bridge(line, before, (x, pixel), columns.start);
        }
        before = Some((x, pixel));
    }
    let after = line.get(columns.end).copied().or(before.map(|(_, pixel)| pixel));
    if let Some(after) = after.filter(|_| lost) {
        bridge(line, before, (columns.end, after), columns.start);
    }
}

/// Fills in what's between two pixels; from `start` on, if there's none before.
fn bridge(line: &mut [[u8; 4]], from: Option<(usize, [u8; 4])>, (end, b): (usize, [u8; 4]), start: usize) {
    let (first, a) = from.map_or((start, b), |(x, a)| (x + 1, a));
    let all = (end.saturating_sub(first) + 1) as f32;
    for (step, pixel) in line[first.min(end)..end].iter_mut().enumerate() {
        let share = (step + 1) as f32 / all;
        *pixel = std::array::from_fn(|i| {
            (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * share).round() as u8
        });
    }
}

/// How far what's behind is from what's beside it, and how far that is from
/// what's beside it in turn.
#[derive(Debug, Default)]
struct Edge {
    across: f32,
    beside: f32,
    bright: f32,
    rows: u32,
}

impl Edge {
    fn see(
        &mut self,
        line: &mut [[u8; 4]],
        columns: Range<usize>,
        places: [usize; 3],
        lift: impl FnOnce(&mut [[u8; 4]]),
    ) {
        let [_, green, _] = places;
        let shade = |line: &[[u8; 4]], x: usize| line.get(x).map(|pixel| f32::from(pixel[green]));
        lift(line);
        let outside = columns.start.checked_sub(2);
        let (Some(far), Some(near)) =
            (outside.and_then(|x| shade(line, x.checked_sub(4)?)), outside.and_then(|x| shade(line, x)))
        else {
            return;
        };
        // Past its line and its round corners there's only the ground.
        let Some(inside) = shade(line, columns.start + (columns.len() / 6).max(4)) else { return };
        self.across += (inside - near).abs();
        self.beside += (near - far).abs();
        self.bright += near;
        self.rows += 1;
    }

    /// `None` where it can't be told.
    fn verdict(&self) -> Option<bool> {
        let rows = self.rows as f32;
        let is_told = self.rows >= 16 && self.bright / rows >= BRIGHT && self.beside / rows < 8.0;
        is_told.then_some(self.across / rows < 16.0 + 2.0 * self.beside / rows)
    }
}

#[cfg(test)]
mod tests;
