// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls that stay in front while something is recorded: how long it is,
//! Stop, Pause and what else there is to it. QML says what they are and which
//! colours they have, so that they look and read like the rest of the app.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    pc_mirror::monotonic_us,
    sys::{
        picture::Area,
        x11_screen::{
            Monitor,
            panel::{self, Desk, Face, Image, Panel, inside},
        },
    },
};

use super::{change_options, changed, lock, options, pen::Ground, source, state, veil};

mod outline;
mod pointed;

use pointed::Pointed;

/// How wide it is when it stands, and high when it lies.
const THICK: f32 = 52.0;
const BUTTON: f32 = 36.0;
const GAP: f32 = 2.0;
/// Before the first button, and after the last one.
const BEFORE: f32 = 9.0;
const AFTER: f32 = 12.0;
/// The time after the first button.
const TIME: f32 = 18.0;
/// The line between two groups of buttons, with the room around it.
const LINE: f32 = 13.0;
const TIP_HEIGHT: f32 = 30.0;
const TIP_BESIDE: f32 = 11.0;
/// From the edge of the screen.
const MARGIN: f32 = 14.0;
/// How many buttons there can be.
const MOST: usize = 8;
/// How long quitting waits for it to close.
const CLOSE_WAIT: Duration = Duration::from_millis(500);

/// 0xAARRGGBB
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Color(pub(crate) u32);

impl Color {
    fn faint(self, share: f32) -> Self {
        let solid = (self.0 >> 24) as f32 * share;
        Self((solid as u32) << 24 | self.0 & 0x00FF_FFFF)
    }
}

impl<'de> Deserialize<'de> for Color {
    /// As QML writes them: `#rrggbb` or `#aarrggbb`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let number = text.strip_prefix('#').and_then(|digits| u32::from_str_radix(digits, 16).ok());
        match (number, text.len()) {
            (Some(number), 7) => Ok(Self(0xFF00_0000 | number)),
            (Some(number), 9) => Ok(Self(number)),
            _ => Err(serde::de::Error::custom("not a colour")),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub(crate) struct Font {
    pub(crate) family: String,
    pub(crate) size: f32,
    pub(crate) weight: i32,
}

/// What it shows, from QML.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct Spec {
    /// The time, and what's wrong if something is.
    says: String,
    trouble: String,
    time: Color,
    surface: Color,
    line: Color,
    text: Color,
    font: Font,
    small: Font,
    buttons: Vec<Button>,
    /// How wide the desktop is to Qt, which may count in larger pixels.
    wide: f32,
    /// Nothing is to slide.
    still: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct Button {
    act: String,
    label: String,
    color: Color,
    /// An SVG path: filled, on a grid of 16, or else a line on one of 24.
    path: String,
    filled: bool,
    /// It stands out, on a ground of its own.
    main: bool,
    /// A line is before it.
    apart: bool,
}

/// Something to draw, in the panel's own pixels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Mark {
    Box {
        at: Rect,
        radius: f32,
        fill: Color,
        line: Color,
    },
    /// Lines through these points, one after another.
    Shape {
        lines: Vec<Vec<(f32, f32)>>,
        fill: Color,
        line: Color,
        width: f32,
    },
    /// In the middle.
    Text {
        at: Rect,
        text: String,
        font: Font,
        color: Color,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// The pixels of an image of this size.
type Draw = fn(marks: &[Mark], size: (u32, u32), scale: f32) -> Vec<u8>;

/// Qt's part of it. Any thread.
#[derive(Clone, Copy)]
pub(crate) struct Brush {
    pub(crate) draw: Draw,
    pub(crate) width: fn(text: &str, font: &Font) -> f32,
}

/// What a click on it does.
type Act = fn(&str);

struct Bar {
    spec: Arc<Mutex<Spec>>,
    brush: Brush,
    act: Act,
    side: Mutex<Side>,
}

/// An edge of the screen. The controls stand at the left and the right one,
/// and lie at the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Side {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    fn stands(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// Where the user has them: at which edge, and how far along it, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Dock {
    side: Side,
    along: f32,
}

impl Default for Dock {
    fn default() -> Self {
        Self { side: Side::default(), along: 0.5 }
    }
}

/// The windows there can be: the controls, and what one of them does.
pub(super) const PANES: usize = 2;

struct Open {
    panel: Panel,
    spec: Arc<Mutex<Spec>>,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
/// The pointer is over it: what it clicks there is nobody else's business.
static POINTED: Mutex<Pointed> = Mutex::new(Pointed::new());
/// This desktop has no place for it. A window has to do.
static MISSING: AtomicBool = AtomicBool::new(false);
/// It can't be taken out of this recording, so it isn't shown.
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

pub(super) fn is_pointed(at_us: u64) -> bool {
    lock(&POINTED).is_there(at_us)
}

/// Where the pictures of the screen have the pointer, and whether that's `on`
/// the controls, if they can say.
pub(super) fn pointer_seen(at_us: u64, place: Option<(i32, i32)>, on: Option<bool>) {
    let news = lock(&POINTED).sees(at_us, place, on);
    if let Some(is_away) = news
        && let Some(open) = &*lock(&OPEN)
    {
        open.panel.pointer_is_away(is_away);
    }
}

/// Whether there can be none here, once that's known.
pub(crate) fn is_missing() -> bool {
    MISSING.load(Ordering::Relaxed)
}

/// It's going to be shown soon.
pub(super) fn prepare() {
    panel::prepare();
}

/// Shows it like this, in front of everything.
pub(crate) fn show(spec: &str, brush: Brush, act: Act) {
    let spec: Spec = match serde_json::from_str(spec) {
        Ok(spec) => spec,
        Err(error) => return tracing::warn!(%error, "can't read what the recorder's controls are"),
    };
    let mut open = lock(&OPEN);
    if GIVEN_UP.load(Ordering::Relaxed) {
        return;
    }
    if let Some(open) = &*open {
        *lock(&open.spec) = spec;
        open.panel.changed();
        return;
    }
    let spec = Arc::new(Mutex::new(spec));
    match Panel::open(Bar { spec: Arc::clone(&spec), brush, act, side: Mutex::default() }) {
        Ok(panel) => *open = Some(Open { panel, spec }),
        Err(error) => {
            tracing::warn!(%error, "can't show the recorder's controls");
            miss(true);
        }
    }
}

pub(crate) fn hide() {
    lock(&OPEN).take();
}

/// Something else is recorded from now on.
pub(super) fn begin() {
    GIVEN_UP.store(false, Ordering::Relaxed);
}

#[cfg(test)]
pub(super) fn has_given_up() -> bool {
    GIVEN_UP.load(Ordering::Relaxed)
}

/// Hides it for the rest of this recording: it would be in the video.
pub(super) fn give_up() {
    if !GIVEN_UP.swap(true, Ordering::Relaxed) {
        tracing::warn!("the recorder's controls can't be taken out of the video here: they're hidden");
        // Whoever draws them now may wait for the one who found out.
        let hide = || drop(lock(&OPEN).take());
        let _ = std::thread::Builder::new().name("panel-close".into()).spawn(hide);
    }
}

/// Hides it and waits for that, when the app quits.
pub(super) fn close() {
    let Some(thread) = lock(&OPEN).take().and_then(|open| open.panel.close()) else { return };
    let began = Instant::now();
    while !thread.is_finished() && began.elapsed() < CLOSE_WAIT {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn miss(is_missing: bool) {
    if MISSING.swap(is_missing, Ordering::Relaxed) != is_missing {
        changed();
    }
}

/// Where everything is, in the controls' own pixels.
#[derive(Debug, Clone, Default, PartialEq)]
struct Layout {
    size: (f32, f32),
    buttons: Vec<Rect>,
    time: Rect,
    lines: Vec<Rect>,
}

impl Spec {
    /// How wide the time can get, whichever digits are in it.
    fn time_width(&self, brush: Brush) -> f32 {
        let widest: String = self.says.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        (brush.width)(&widest, &self.font).ceil()
    }

    fn buttons(&self) -> &[Button] {
        &self.buttons[..self.buttons.len().min(MOST)]
    }

    fn layout(&self, brush: Brush, side: Side) -> Layout {
        let stands = side.stands();
        // `along` it, and as wide as it is.
        let rect = |along: f32, length: f32, thick: f32| {
            let across = (THICK - thick) / 2.0;
            match stands {
                true => Rect { x: across, y: along, width: thick, height: length },
                false => Rect { x: along, y: across, width: length, height: thick },
            }
        };
        let (mut at, mut layout) = (BEFORE, Layout::default());
        for (index, button) in self.buttons().iter().enumerate() {
            if button.apart {
                layout.lines.push(rect(at + (LINE - GAP) / 2.0, 1.0, 26.0));
                at += LINE;
            }
            layout.buttons.push(rect(at, BUTTON, BUTTON));
            at += BUTTON + GAP;
            if index == 0 {
                let length = if stands { TIME } else { self.time_width(brush) + 12.0 };
                layout.time = rect(at, length, if stands { THICK } else { BUTTON });
                at += length + GAP;
            }
        }
        let length = at - GAP + AFTER;
        layout.size = if stands { (THICK, length) } else { (length, THICK) };
        layout
    }

    fn marks(&self, layout: &Layout, on: Option<(usize, bool)>, clear: bool) -> Vec<Mark> {
        let mut marks = ground(layout.size, THICK / 2.0, (self.surface, self.line), clear);
        let plain =
            |at: Rect, radius: f32, fill: Color| Mark::Box { at, radius, fill, line: Color::default() };
        marks.extend(layout.lines.iter().map(|line| plain(*line, 0.0, self.line)));
        let (font, text) = (self.font.clone(), self.says.clone());
        marks.push(Mark::Text { at: layout.time, text, font, color: self.time });
        for (index, (button, at)) in self.buttons().iter().zip(&layout.buttons).enumerate() {
            let is_on = on.filter(|(part, _)| *part == index).map(|(_, pressed)| pressed);
            let share = match (is_on, button.main) {
                (Some(true), _) => 0.24,
                (Some(false), true) => 0.18,
                (Some(false), false) | (None, true) => 0.11,
                (None, false) => 0.0,
            };
            if share > 0.0 {
                marks.push(plain(*at, BUTTON / 2.0, self.text.faint(share)));
            }
            marks.push(button.mark(*at));
        }
        marks
    }

    /// What a part does; the time says what's wrong.
    fn says_of(&self, part: usize) -> Option<&str> {
        let text = self.buttons().get(part).map_or(self.trouble.as_str(), |button| button.label.as_str());
        Some(text).filter(|text| !text.is_empty())
    }
}

impl Button {
    fn mark(&self, at: Rect) -> Mark {
        const ICON: f32 = 19.0;
        let grid = if self.filled { 16.0 } else { 24.0 };
        let (scale, inset) = (ICON / grid, (BUTTON - ICON) / 2.0);
        let place = |(x, y): (f32, f32)| (at.x + inset + x * scale, at.y + inset + y * scale);
        let lines = outline::lines(&self.path);
        let lines = lines.into_iter().map(|line| line.into_iter().map(place).collect()).collect();
        match self.filled {
            true => Mark::Shape { lines, fill: self.color, line: Color::default(), width: 0.0 },
            false => Mark::Shape { lines, fill: Color::default(), line: self.color, width: 1.8 * scale },
        }
    }
}

/// What's behind it all. Where nothing shows through its corners, they're
/// filled as well.
fn ground((width, height): (f32, f32), radius: f32, (fill, line): (Color, Color), clear: bool) -> Vec<Mark> {
    let all = Rect { x: 0.0, y: 0.0, width, height };
    // In the middle of its line.
    let at = Rect { x: 0.5, y: 0.5, width: width - 1.0, height: height - 1.0 };
    let behind = (!clear).then_some(Mark::Box { at: all, radius: 0.0, fill, line: Color::default() });
    behind
        .into_iter()
        .chain([Mark::Box { at, radius: if clear { radius } else { 0.0 }, fill, line }])
        .collect()
}

impl Bar {
    fn draw(&self, marks: &[Mark], size: (f32, f32), desk: &Desk) -> Image {
        let (width, height) = pixels(size, desk);
        let image = Image { width, height, pixels: (self.brush.draw)(marks, (width, height), desk.scale) };
        if desk.clear { veil::made_clear(image) } else { image }
    }

    fn layout(&self) -> (Spec, Layout) {
        let spec = lock(&self.spec).clone();
        let layout = spec.layout(self.brush, *lock(&self.side));
        (spec, layout)
    }

    /// How large it is at each edge.
    fn sizes(&self, desk: &Desk) -> impl Fn(Side) -> (u32, u32) + use<> {
        let spec = lock(&self.spec);
        let [stands, lies] =
            [Side::Left, Side::Top].map(|side| pixels(spec.layout(self.brush, side).size, desk));
        move |side| if side.stands() { stands } else { lies }
    }
}

fn pixels((width, height): (f32, f32), desk: &Desk) -> (u32, u32) {
    ((width * desk.scale).ceil() as u32, (height * desk.scale).ceil() as u32)
}

impl Face for Bar {
    fn scale(&self, monitors: &[Monitor]) -> Option<f32> {
        // An X server tells it itself.
        source::is_wayland().then(|| larger(monitors, lock(&self.spec).wide)).flatten()
    }

    fn opened(&self, is_there: bool) {
        if !is_there {
            tracing::info!("the recorder's controls have no place here");
        }
        miss(!is_there);
    }

    fn image(&self, desk: &Desk, on: Option<(usize, bool)>) -> Image {
        let (spec, layout) = self.layout();
        self.draw(&spec.marks(&layout, on, desk.clear), layout.size, desk)
    }

    fn part(&self, desk: &Desk, (x, y): (i32, i32)) -> Option<usize> {
        let (spec, layout) = self.layout();
        let (x, y) = (x as f32 / desk.scale, y as f32 / desk.scale);
        let holds = |at: &Rect| (at.x..at.x + at.width).contains(&x) && (at.y..at.y + at.height).contains(&y);
        let time = (!spec.trouble.is_empty()).then_some(layout.time);
        layout.buttons.iter().copied().chain(time).position(|at| holds(&at))
    }

    fn tip(&self, desk: &Desk, part: usize) -> Option<(Image, (i32, i32))> {
        let (spec, layout) = self.layout();
        let text = spec.says_of(part)?.to_owned();
        let wide = (self.brush.width)(&text, &spec.small).ceil();
        let size = (wide + 2.0 * TIP_BESIDE, TIP_HEIGHT);
        let mut marks = ground(size, 9.0, (spec.surface, spec.line), desk.clear);
        let at = Rect { x: TIP_BESIDE, y: 0.0, width: wide, height: TIP_HEIGHT };
        marks.push(Mark::Text { at, text, font: spec.small.clone(), color: spec.text });
        let button = layout.buttons.get(part).copied().unwrap_or(layout.time);
        let middle = |at: f32, size: f32| ((at + size / 2.0) * desk.scale) as i32;
        Some((
            self.draw(&marks, size, desk),
            (middle(button.x, button.width), middle(button.y, button.height)),
        ))
    }

    fn place(&self, desk: &Desk) -> Option<(i32, i32)> {
        let wide = lock(&self.spec).wide;
        let taken = state().view.ground.map(|ground| on_screen(ground, desk, wide));
        let is_hidden = desk.clear && veil::is_lifting();
        let (side, at) = place(desk, taken, is_hidden, options().bar_at, self.sizes(desk))?;
        *lock(&self.side) = side;
        Some((at.x as i32, at.y as i32))
    }

    fn dropped(&self, desk: &Desk, at: Area) -> (i32, i32) {
        let room = room(desk, desk.monitor_of(at));
        let dock = nearest(at, room);
        *lock(&self.side) = dock.side;
        change_options(|options| options.bar_at = dock);
        let to = docked(dock, room, self.sizes(desk)(dock.side), margin(desk));
        (to.x as i32, to.y as i32)
    }

    fn slides(&self) -> bool {
        !lock(&self.spec).still
    }

    fn shows(&self, desk: &Desk, tip: bool, at: Option<(Area, &Arc<Image>)>) {
        if desk.clear {
            veil::shows(usize::from(tip), at, desk, lock(&self.spec).wide);
        }
    }

    fn clicked(&self, part: usize) {
        let act = lock(&self.spec).buttons().get(part).map(|button| button.act.clone());
        if let Some(act) = act {
            (self.act)(&act);
        }
    }

    fn entered(&self, is_over: bool) {
        match is_over {
            true => lock(&POINTED).hears(monotonic_us()),
            false => lock(&POINTED).leaves(),
        }
    }
}

/// What's recorded, in the X server's pixels. `wide` is how wide the desktop is
/// in those it's known in otherwise.
pub(super) fn on_screen(ground: Ground, desk: &Desk, wide: f32) -> Area {
    let scale = if ground.pixels { None } else { larger(&desk.monitors, wide) }.unwrap_or(1.0);
    let scaled = |n: u32| (n as f32 * scale).round() as u32;
    let Area { x, y, width, height } = ground.area;
    Area { x: scaled(x), y: scaled(y), width: scaled(width), height: scaled(height) }
}

/// How much larger the X server's monitors are than a desktop that's so `wide`.
fn larger(monitors: &[Monitor], wide: f32) -> Option<f32> {
    let theirs = monitors.iter().map(|monitor| monitor.area.x + monitor.area.width).max()?;
    (theirs > 0 && wide >= 1.0).then(|| theirs as f32 / wide)
}

/// Where it can be on a monitor: not over the desktop's own bars.
fn room(desk: &Desk, monitor: Area) -> Area {
    desk.work.and_then(|work| work.within(monitor)).unwrap_or(monitor)
}

fn margin(desk: &Desk) -> u32 {
    (MARGIN * desk.scale) as u32
}

/// At this edge of `room`.
fn docked(dock: Dock, room: Area, (width, height): (u32, u32), margin: u32) -> Area {
    let along = if dock.along.is_finite() { dock.along.clamp(0.0, 1.0) } else { 0.5 };
    // As far from the corners as from the edge.
    let free = |all: u32, size: u32| all.saturating_sub(size + 2 * margin) as f32;
    let along = |all: u32, size: u32| margin + (free(all, size) * along).round() as u32;
    let far = |all: u32, size: u32| all.saturating_sub(size + margin);
    let (x, y) = match dock.side {
        Side::Left => (margin, along(room.height, height)),
        Side::Right => (far(room.width, width), along(room.height, height)),
        Side::Top => (along(room.width, width), margin),
        Side::Bottom => (along(room.width, width), far(room.height, height)),
    };
    inside(Area { x: room.x + x, y: room.y + y, width, height }, room)
}

/// The edge that's nearest to where it was let go of.
fn nearest(at: Area, room: Area) -> Dock {
    let middle = |at: u32, size: u32, from: u32, all: u32| {
        ((f64::from(at) + f64::from(size) / 2.0 - f64::from(from)) as f32).clamp(0.0, all as f32)
    };
    let (x, y) = (middle(at.x, at.width, room.x, room.width), middle(at.y, at.height, room.y, room.height));
    let far = |side: Side| match side {
        Side::Left => x,
        Side::Right => room.width as f32 - x,
        Side::Top => y,
        Side::Bottom => room.height as f32 - y,
    };
    let side = Side::ALL.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or_default();
    let share = |middle: f32, size: u32, all: u32| {
        ((middle - size as f32 / 2.0) / all.saturating_sub(size).max(1) as f32).clamp(0.0, 1.0)
    };
    let along = match side.stands() {
        // It stands there, however it was before.
        true => share(y, at.height.max(at.width), room.height),
        false => share(x, at.height.max(at.width), room.width),
    };
    Dock { side, along }
}

/// Where it is at first, on the monitor that's recorded (`taken`). Where it
/// can't be taken out of the video, only beside that.
fn place(
    desk: &Desk,
    taken: Option<Area>,
    is_hidden: bool,
    last: Dock,
    size: impl Fn(Side) -> (u32, u32),
) -> Option<(Side, Area)> {
    let first = desk.monitors.first()?.area;
    let own = taken.map_or(first, |taken| desk.monitor_of(taken));
    let others = desk.monitors.iter().map(|monitor| monitor.area).filter(|area| *area != own);
    let is_free = |at: Area| is_hidden || taken.is_none_or(|taken| at.within(taken).is_none());
    let sides = [last.side].into_iter().chain(Side::ALL);
    let all = [own].into_iter().chain(others).flat_map(|monitor| {
        let (room, size) = (room(desk, monitor), &size);
        sides.clone().map(move |side| (side, docked(Dock { side, ..last }, room, size(side), margin(desk))))
    });
    all.into_iter().find(|(_, at)| is_free(*at))
}

#[cfg(test)]
mod tests;
