// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera in the video: a bubble over what's recorded, or all of the
//! picture. It's drawn when a picture is encoded, so a face moves over a
//! screen that stands still, and what's under it is put back afterwards.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::sys::picture::{Area, Still};

use super::{camera::Eye, canvas::Canvas, sound::lock};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Form {
    #[default]
    Circle,
    Square,
    /// As wide as a film.
    Wide,
    /// As high as a phone.
    Tall,
}

impl Form {
    const ALL: [Form; 4] = [Form::Circle, Form::Square, Form::Wide, Form::Tall];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Form::Circle => "circle",
            Form::Square => "square",
            Form::Wide => "wide",
            Form::Tall => "tall",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|form| form.name() == name)
    }

    /// Its width and height, where the square's side is 1, and how round its
    /// corners are.
    fn shape(self) -> (f32, f32, f32) {
        match self {
            Form::Circle => (1.0, 1.0, 0.5),
            Form::Square => (1.0, 1.0, 0.14),
            Form::Wide => (4.0 / 3.0, 0.75, 0.1),
            Form::Tall => (0.75, 4.0 / 3.0, 0.1),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

impl Size {
    const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Medium => "medium",
            Size::Large => "large",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.name() == name)
    }

    /// Of the video's shorter side.
    fn share(self) -> f32 {
        match self {
            Size::Small => 0.18,
            Size::Medium => 0.27,
            Size::Large => 0.4,
        }
    }
}

/// How the bubble looks and where it is, whatever the video's size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Bubble {
    pub(crate) form: Form,
    pub(crate) size: Size,
    /// From 0, all the way to the left or the top, to 1.
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl Default for Bubble {
    fn default() -> Self {
        Self { form: Form::default(), size: Size::default(), x: 0.0, y: 1.0 }
    }
}

/// The room between the bubble and the edge, of the video's shorter side.
const MARGIN: f32 = 0.03;
/// This near to an edge, of the way across, is at the edge.
const SNAP: f32 = 0.08;

fn even(length: f32) -> u32 {
    (length / 2.0).round() as u32 * 2
}

impl Bubble {
    /// Where it is in a video of this size. Everything is even.
    pub(crate) fn place(&self, width: u32, height: u32) -> Area {
        let side = width.min(height) as f32;
        let (wide, high, _) = self.form.shape();
        let own = side * self.size.share();
        let size = (even(own * wide).clamp(2, width & !1), even(own * high).clamp(2, height & !1));
        let along = |at: f32, all: u32, own: u32| {
            let free = (all - own) as f32;
            let margin = (side * MARGIN).min(free / 2.0);
            let at = if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.0 };
            even(margin + at * (free - 2.0 * margin)).min((all - own) & !1)
        };
        let (x, y) = (along(self.x, width, size.0), along(self.y, height, size.1));
        Area { x, y, width: size.0, height: size.1 }
    }

    /// The same one with its middle at `x` and `y`, from 0 to 1 across the
    /// video. Near an edge or the middle it's all the way there.
    pub(crate) fn moved_to(self, x: f32, y: f32, width: u32, height: u32) -> Self {
        let (first, last) = (Self { x: 0.0, y: 0.0, ..self }, Self { x: 1.0, y: 1.0, ..self });
        let (first, last) = (first.place(width, height), last.place(width, height));
        let along = |to: f32, all: u32, own: u32, from: u32, until: u32| {
            let at = (to * all as f32 - own as f32 / 2.0 - from as f32) / (until - from).max(1) as f32;
            let near = [0.0, 0.5, 1.0].into_iter().find(|edge: &f32| (at - edge).abs() < SNAP);
            near.unwrap_or(if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.0 })
        };
        let x = along(x, width, first.width, first.x, last.x);
        Self { x, y: along(y, height, first.height, first.y, last.y), ..self }
    }

    /// The radius of its corners, of its shorter side.
    pub(crate) fn roundness(&self) -> f32 {
        self.form.shape().2
    }
}

/// What of the camera is in the video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Shown {
    #[default]
    Bubble,
    /// Nothing but the camera.
    Whole,
    Nothing,
}

impl Shown {
    pub(crate) const ALL: [Shown; 3] = [Shown::Bubble, Shown::Whole, Shown::Nothing];

    /// What comes after it, round and round.
    pub(super) fn next(self) -> Self {
        match self {
            Shown::Bubble => Shown::Whole,
            Shown::Whole => Shown::Nothing,
            Shown::Nothing => Shown::Bubble,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Shown::Bubble => "bubble",
            Shown::Whole => "whole",
            Shown::Nothing => "nothing",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shown| shown.name() == name)
    }
}

/// What the recording is told while it runs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Scene {
    pub(crate) shown: Shown,
    pub(crate) bubble: Bubble,
}

/// The part in the middle of a `from` picture that has the shape of `to`.
fn middle(from: (u32, u32), to: (u32, u32)) -> Area {
    let (width, height) = (u64::from(from.0), u64::from(from.1));
    let across = (height * u64::from(to.0) / u64::from(to.1.max(1))).clamp(1, width) as u32;
    let down = (width * u64::from(to.1) / u64::from(to.0.max(1))).clamp(1, height) as u32;
    Area { x: (from.0 - across) / 2, y: (from.1 - down) / 2, width: across, height: down }
}

/// How much of each pixel of a rounded rectangle is inside, from 0 to 256.
fn coverage(width: u32, height: u32, radius: f32) -> Vec<u16> {
    let (half_w, half_h) = (width as f32 / 2.0, height as f32 / 2.0);
    let inside = |x: u32, y: u32| {
        // How far the pixel's middle is from the edge.
        let dx = (x as f32 + 0.5 - half_w).abs() - (half_w - radius);
        let dy = (y as f32 + 0.5 - half_h).abs() - (half_h - radius);
        let away = radius - dx.max(0.0).hypot(dy.max(0.0)) - dx.max(dy).min(0.0);
        ((away + 0.5).clamp(0.0, 1.0) * 256.0).round() as u16
    };
    (0..height).flat_map(|y| (0..width).map(move |x| inside(x, y))).collect()
}

fn mixed(below: u8, above: u8, part: u16) -> u8 {
    let part = u32::from(part);
    ((u32::from(below) * (256 - part) + u32::from(above) * part + 128) >> 8) as u8
}

/// The bubble as it was drawn last, ready to be laid over a picture.
struct Drawn {
    form: Form,
    place: Area,
    canvas: Canvas,
    nv12: Vec<u8>,
    /// How much of each of its bytes is seen.
    parts: Vec<u16>,
}

impl Drawn {
    fn new(bubble: &Bubble, place: Area) -> Self {
        let (width, height) = (place.width, place.height);
        let mut parts = coverage(width, height, width.min(height) as f32 * bubble.roundness());
        let across = width as usize;
        // Two bytes of colour are for four pixels.
        let four =
            |at: usize| (parts[at] + parts[at + 1] + parts[at + across] + parts[at + across + 1] + 2) / 4;
        let rows = (0..height as usize).step_by(2);
        let colour: Vec<u16> =
            rows.flat_map(|y| (0..across).map(move |x| y * across + (x & !1))).map(four).collect();
        parts.extend(colour);
        Self { form: bubble.form, place, canvas: Canvas::filled(width, height), nv12: Vec::new(), parts }
    }
}

/// Draws the camera into a recording's pictures.
pub(crate) struct Stage {
    eye: Arc<Eye>,
    scene: Arc<Mutex<Scene>>,
    size: (u32, u32),
    /// The number of the camera's picture that was drawn last.
    seen: u64,
    newest: Option<Arc<Still>>,
    drawn: Option<Drawn>,
    /// What's under the bubble.
    under: Vec<u8>,
    whole: Canvas,
    /// The camera alone, as large as the video.
    alone: Vec<u8>,
    /// The scene of the last picture.
    last: Scene,
}

impl Stage {
    pub(crate) fn new(eye: Arc<Eye>, scene: Arc<Mutex<Scene>>, (width, height): (u32, u32)) -> Self {
        let last = *lock(&scene);
        Self {
            eye,
            scene,
            size: (width, height),
            seen: 0,
            newest: None,
            drawn: None,
            under: Vec::new(),
            whole: Canvas::filled(width, height),
            alone: Vec::new(),
            last,
        }
    }

    pub(crate) fn eye(&self) -> &Eye {
        &self.eye
    }

    /// When the camera took a picture that isn't in the video yet; now if
    /// something else about it changed.
    pub(crate) fn news(&self, now_us: u64) -> Option<u64> {
        let scene = *lock(&self.scene);
        if scene != self.last {
            return Some(now_us);
        }
        if scene.shown == Shown::Nothing { None } else { self.eye.newer_than(self.seen) }
    }

    /// Lets `encode` have the picture as it's to be in the video. `nv12` is
    /// as it was when this returns.
    pub(crate) fn play<T>(&mut self, nv12: &mut [u8], encode: impl FnOnce(&[u8]) -> T) -> T {
        self.last = *lock(&self.scene);
        let mut fresh = false;
        if let Some((number, picture)) = self.eye.newest() {
            fresh = number != self.seen;
            (self.seen, self.newest) = (number, Some(picture));
        } else {
            // It was unplugged: the last picture would stay for good.
            self.newest = None;
        }
        let Some(picture) = self.newest.clone() else { return encode(nv12) };
        match self.last.shown {
            Shown::Nothing => encode(nv12),
            Shown::Whole => {
                if fresh || self.alone.is_empty() {
                    self.draw_alone(&picture);
                }
                self.drawn = None;
                encode(if self.alone.is_empty() { nv12 } else { &self.alone })
            }
            Shown::Bubble => {
                self.alone.clear();
                let bubble = self.last.bubble;
                if !self.draw(&picture, &bubble, fresh) {
                    return encode(nv12);
                }
                self.lay_over(nv12);
                let encoded = encode(nv12);
                self.put_back(nv12);
                encoded
            }
        }
    }

    fn draw_alone(&mut self, picture: &Still) {
        let own = (picture.width, picture.height);
        // A little may be cut off, rather than leaving thin black bars.
        let cut = middle(own, self.size);
        let kept = u64::from(cut.width) * u64::from(cut.height) * 4;
        let most = u64::from(own.0) * u64::from(own.1) * 3;
        let area = if kept >= most { cut } else { Area::whole(own.0, own.1) };
        if !self.whole.draw(&picture.picture(), area, &mut self.alone) {
            self.alone.clear();
        }
    }

    /// Draws the bubble as it's laid over the next picture, if it's another
    /// one than before.
    fn draw(&mut self, picture: &Still, bubble: &Bubble, fresh: bool) -> bool {
        let place = bubble.place(self.size.0, self.size.1);
        let same = |d: &Drawn| {
            d.form == bubble.form && (d.place.width, d.place.height) == (place.width, place.height)
        };
        let kept = self.drawn.take().filter(same);
        let again = fresh || kept.is_none();
        let mut drawn = kept.unwrap_or_else(|| Drawn::new(bubble, place));
        drawn.place = place;
        let area = middle((picture.width, picture.height), (place.width, place.height));
        let fine = !again || drawn.canvas.draw(&picture.picture(), area, &mut drawn.nv12);
        self.drawn = fine.then_some(drawn);
        fine
    }

    /// Each row of the picture that's under the bubble, brightness first:
    /// where it begins, and how long it is.
    fn rows(&self) -> impl Iterator<Item = std::ops::Range<usize>> + use<> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let place = self.drawn.as_ref().map_or(Area::whole(0, 0), |drawn| drawn.place);
        let (x, y, across) = (place.x as usize, place.y as usize, place.width as usize);
        let down = place.height as usize;
        let row = move |row: usize| row * width + x..row * width + x + across;
        (y..y + down).chain(height + y / 2..height + (y + down) / 2).map(row)
    }

    fn lay_over(&mut self, nv12: &mut [u8]) {
        let rows = self.rows();
        let Some(drawn) = &self.drawn else { return };
        let across = drawn.place.width as usize;
        self.under.clear();
        let bubble = drawn.nv12.chunks_exact(across).zip(drawn.parts.chunks_exact(across));
        for (range, (bubble, parts)) in rows.zip(bubble) {
            let under = &mut nv12[range];
            self.under.extend_from_slice(under);
            for ((under, bubble), part) in under.iter_mut().zip(bubble).zip(parts) {
                *under = mixed(*under, *bubble, *part);
            }
        }
    }

    fn put_back(&self, nv12: &mut [u8]) {
        let Some(drawn) = &self.drawn else { return };
        let kept = self.under.chunks_exact(drawn.place.width as usize);
        for (range, kept) in self.rows().zip(kept) {
            nv12[range].copy_from_slice(kept);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::fakes::plain_picture;
    use super::*;

    /// A camera's picture of one colour: blue, green, red.
    fn plain(width: u32, height: u32, colour: [u8; 3]) -> Still {
        plain_picture((width, height), colour, 5)
    }

    fn stage(scene: Scene, (width, height): (u32, u32)) -> (Stage, Arc<Eye>, Arc<Mutex<Scene>>) {
        let eye = Eye::for_tests();
        let scene = Arc::new(Mutex::new(scene));
        (Stage::new(Arc::clone(&eye), Arc::clone(&scene), (width, height)), eye, scene)
    }

    /// The brightness at a place of the video.
    fn at(nv12: &[u8], width: u32, x: u32, y: u32) -> u8 {
        nv12[(y * width + x) as usize]
    }

    #[test]
    fn the_bubble_is_where_its_put_in_a_video_of_any_size() {
        for (width, height) in [(1280, 720), (1920, 1080), (3440, 1440), (1080, 1920), (64, 64), (5120, 1440)]
        {
            for form in Form::ALL {
                for size in Size::ALL {
                    let place = |x: f32, y: f32| Bubble { form, size, x, y }.place(width, height);
                    let whole = Area::whole(width, height);
                    for (x, y) in
                        [(0.0, 0.0), (1.0, 1.0), (0.37, 0.81), (-3.0, 9.0), (f32::NAN, f32::INFINITY)]
                    {
                        let place = place(x, y);
                        assert_eq!(
                            place.within(whole),
                            Some(place),
                            "{width}x{height} {form:?} {size:?} {x} {y}"
                        );
                        assert!([place.x, place.y, place.width, place.height].iter().all(|n| n % 2 == 0));
                    }
                    let (first, last) = (place(0.0, 0.0), place(1.0, 1.0));
                    let right = width - last.x - last.width;
                    assert!(first.x.abs_diff(right) <= 2 && first.x > 0, "as far from both edges");
                    assert_eq!((first.width, first.height), (last.width, last.height));
                }
            }
        }
        // It's the same share of a small video as of a large one.
        let small = Bubble::default().place(1280, 720);
        let large = Bubble::default().place(2560, 1440);
        assert!((small.width * 2).abs_diff(large.width) <= 2 && (small.y * 2).abs_diff(large.y) <= 4);
    }

    #[test]
    fn its_put_where_its_dropped() {
        let (width, height) = (1920, 1080);
        let moved = |x, y| Bubble::default().moved_to(x, y, width, height);
        for (x, y, to) in [
            (0.05, 0.9, (0.0, 1.0)),
            (-4.0, 7.0, (0.0, 1.0)),
            (0.98, 0.0, (1.0, 0.0)),
            (0.5, 0.52, (0.5, 0.5)),
        ] {
            let bubble = moved(x, y);
            assert_eq!((bubble.x, bubble.y), to, "{x} {y}");
        }
        let place = moved(0.3, 0.7).place(width, height);
        assert!(
            (place.x + place.width / 2).abs_diff(576) <= 2 && (place.y + place.height / 2).abs_diff(756) <= 2
        );
        let nowhere = Bubble::default().moved_to(f32::NAN, 0.5, width, height);
        assert_eq!((nowhere.x, nowhere.y), (0.0, 0.5));
        // One as large as the video has nowhere to go.
        assert!(Bubble::default().moved_to(0.5, 0.5, 2, 2).x.is_finite());
    }

    #[test]
    fn its_edge_is_smooth_and_round() {
        let circle = coverage(100, 100, 50.0);
        let part = |x: usize, y: usize| circle[y * 100 + x];
        assert_eq!((part(50, 50), part(0, 0), part(99, 0), part(50, 1)), (256, 0, 0, 256));
        let area = circle.iter().map(|p| f64::from(*p) / 256.0).sum::<f64>();
        assert!((area - std::f64::consts::PI * 2500.0).abs() < 20.0, "{area}");
        assert!(circle.iter().any(|p| (1..256).contains(p)));
        assert!((0..100).all(|i| part(i, 30) == part(99 - i, 30) && part(30, i) == part(30, 99 - i)));
        let square = coverage(100, 60, 0.0);
        assert!(square.iter().all(|p| *p == 256));
    }

    #[test]
    fn the_camera_is_laid_over_and_the_screen_put_back() {
        let (mut stage, eye, _) = stage(Scene::default(), (320, 180));
        let mut screen: Vec<u8> = (0..320 * 180 * 3 / 2).map(|i| (i % 199) as u8).collect();
        let before = screen.clone();
        assert_eq!(stage.news(9), None);
        stage.play(&mut screen, |shown| assert!(shown == before, "the camera sent nothing yet"));

        eye.show_for_tests(plain(640, 480, [255; 3]));
        assert_eq!(stage.news(9), Some(5), "when it was taken");
        let place = Bubble::default().place(320, 180);
        stage.play(&mut screen, |shown| {
            assert_eq!(at(shown, 320, place.x + place.width / 2, place.y + place.height / 2), 235);
            for (x, y) in [(place.x, place.y), (place.x + place.width - 1, place.y), (0, 0), (319, 179)] {
                assert_eq!(at(shown, 320, x, y), at(&before, 320, x, y), "{x} {y}");
            }
            let colours = &shown[320 * 180..];
            let middle = (place.y + place.height / 2) / 2 * 320 + place.x + place.width / 2;
            assert!((127..=128).contains(&colours[middle as usize & !1]), "white has no colour");
        });
        assert!(screen == before);
        assert_eq!(stage.news(9), None);

        eye.end_for_tests();
        stage.play(&mut screen, |shown| assert!(shown == before, "unplugged"));
    }

    #[test]
    fn it_can_be_all_of_the_picture_for_a_while() {
        let (mut stage, eye, scene) = stage(Scene::default(), (320, 180));
        eye.show_for_tests(plain(640, 360, [0, 0, 255]));
        let mut screen = vec![16; 320 * 180 * 3 / 2];
        let show = |shown| lock(&scene).shown = shown;
        stage.play(&mut screen, |shown| assert_eq!(at(shown, 320, 160, 20), 16));
        show(Shown::Whole);
        assert_eq!(stage.news(9), Some(9), "at once, not with the next picture");
        for _ in 0..2 {
            stage.play(&mut screen, |shown| {
                assert_eq!(shown.len(), 320 * 180 * 3 / 2);
                assert!(shown[..320 * 180].iter().all(|y| *y == shown[0] && *y > 50), "red everywhere");
            });
            assert_eq!(stage.news(9), None);
        }
        show(Shown::Nothing);
        stage.play(&mut screen, |shown| assert!(shown.iter().all(|y| *y == 16)));
        eye.show_for_tests(plain(640, 360, [0, 0, 255]));
        assert_eq!(stage.news(9), None, "nobody sees it");
        show(Shown::Bubble);
        stage.play(&mut screen, |shown| assert!(shown[..320 * 180].iter().any(|y| *y > 50)));
        assert!(screen.iter().all(|y| *y == 16));
    }

    #[test]
    fn little_is_cut_off_but_never_much() {
        assert_eq!(middle((1280, 720), (100, 100)), Area { x: 280, y: 0, width: 720, height: 720 });
        assert_eq!(middle((720, 1280), (100, 100)), Area { x: 0, y: 280, width: 720, height: 720 });
        assert_eq!(middle((640, 480), (640, 480)), Area::whole(640, 480));
        // A 16:9 camera on a 16:10 screen fills it; on a very wide one it doesn't.
        for (size, filled) in [((1920, 1200), true), ((3440, 1440), false), ((1080, 1920), false)] {
            let (mut stage, _, _) = stage(Scene::default(), size);
            stage.draw_alone(&plain(1280, 720, [255; 3]));
            assert_eq!(at(&stage.alone, size.0, 0, 0) == 235, filled, "{size:?}");
            assert_eq!(at(&stage.alone, size.0, size.0 / 2, size.1 / 2), 235);
        }
    }
}
