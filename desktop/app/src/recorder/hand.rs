// SPDX-License-Identifier: GPL-3.0-or-later
//! The mouse in a recording. Where the desktop tells it apart from the
//! picture, it's drawn here when a picture is encoded, so that a screen that
//! stands still needn't be read again for it. Where it goes and clicks is noted
//! for the zooms.

use std::sync::{Arc, Mutex};

use crate::sys::{
    picture::Area,
    pointer::{Arrow, Point},
};

use super::{
    canvas::{Canvas, resized},
    floating,
    sound::lock,
    timeline::Timeline,
    zoom::witness::Witness,
};

mod lay;
mod rings;

use lay::{Sheet, video};
use rings::Rings;

/// The clicks that wait at most.
const MOST_CLICKS: usize = 64;
/// How large the pointer counts for a ring around it, however large it is.
const POINTER: std::ops::RangeInclusive<usize> = 24..=128;

/// The pointer in the video.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pointing {
    at: (f32, f32),
    /// How much larger things are there than on the screen.
    scale: f32,
    arrow: Arc<Arrow>,
}

impl Pointing {
    /// Where a pointer goes that's over `area` of a picture, if it can be seen
    /// there.
    pub(crate) fn on(canvas: &Canvas, area: Area, point: &Point) -> Option<Self> {
        let (at, scale) = canvas.spot(area, point.at);
        let pointing = Self { at, scale, arrow: Arc::clone(&point.arrow) };
        let (width, height) = canvas.size();
        let ((x, y), (wide, high)) = (pointing.corner(), pointing.size());
        let seen = x + (wide as f32) > 0.0 && y + (high as f32) > 0.0 && x < width && y < height;
        seen.then_some(pointing)
    }

    fn size(&self) -> (usize, usize) {
        let scaled = |side: usize| ((side as f32 * self.scale).round() as usize).max(1);
        (scaled(self.arrow.width), scaled(self.arrow.height))
    }

    fn corner(&self) -> (f32, f32) {
        let (x, y) = self.arrow.hot;
        ((self.at.0 - x as f32 * self.scale).round(), (self.at.1 - y as f32 * self.scale).round())
    }

    /// How wide a ring around it is.
    fn radius(&self) -> f32 {
        // The desktop's own idea of what can be seen well.
        let side = self.arrow.width.max(self.arrow.height).clamp(*POINTER.start(), *POINTER.end());
        side as f32 * 0.75 * self.scale
    }
}

/// What's known of the mouse's buttons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Clicking {
    #[default]
    Unknown,
    Known,
    /// And rings are drawn where it clicks.
    Shown,
}

#[derive(Debug, Default)]
struct Told {
    now: Option<Pointing>,
    /// When something changed last.
    at_us: u64,
    clicking: Clicking,
    down: bool,
    clicks: Vec<(u64, (f32, f32))>,
}

/// What the mouse does, from the thread that captures to the one that encodes.
/// Times are the monotonic clock's, in microseconds.
#[derive(Debug, Default)]
pub(crate) struct Feed(Mutex<Told>);

impl Feed {
    pub(crate) fn knows(&self, clicking: Clicking) {
        lock(&self.0).clicking = clicking;
    }

    /// Where the pointer is now. Whether that's news.
    pub(crate) fn points(&self, at_us: u64, now: Option<Pointing>) -> bool {
        let mut told = lock(&self.0);
        let news = told.now != now;
        if news {
            (told.now, told.at_us) = (now, at_us);
        }
        news
    }

    /// Whether a button is `down` now, and whether one was pressed since the
    /// last time.
    pub(crate) fn presses(&self, at_us: u64, down: bool, pressed: bool) -> bool {
        // Stopping it, or a pause, is nothing to show or to zoom in on.
        let (down, pressed) = if floating::is_pointed(at_us) { (false, false) } else { (down, pressed) };
        let mut told = lock(&self.0);
        let news = pressed || told.down != down;
        if news {
            (told.down, told.at_us) = (down, at_us);
        }
        if let Some(at) = told.now.as_ref().filter(|_| pressed).map(|now| now.at)
            && told.clicks.len() < MOST_CLICKS
        {
            told.clicks.push((at_us, at));
        }
        news
    }
}

/// The mouse in one recording.
#[derive(Debug)]
pub(crate) struct Hand {
    now: Option<Pointing>,
    at_us: u64,
    clicking: Clicking,
    down: bool,
    clicks: Vec<(u64, (f32, f32))>,
    /// The change of the pointer that's in the video.
    drawn_us: u64,
    /// It clicked here since then.
    clicked: Option<(f32, f32)>,
    rings: Rings,
    /// The pointer as it's drawn, and what that was made from.
    look: Vec<[f32; 4]>,
    made_from: Option<(Arc<Arrow>, (usize, usize))>,
    sheets: [Sheet; 2],
    /// Nothing is noted where the pointer isn't known.
    known: bool,
    witness: Witness,
}

impl Hand {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            now: None,
            at_us: 0,
            clicking: Clicking::Unknown,
            down: false,
            clicks: Vec::new(),
            drawn_us: 0,
            clicked: None,
            rings: Rings::default(),
            look: Vec::new(),
            made_from: None,
            sheets: [Sheet::new(width, height), Sheet::new(width, height)],
            known: false,
            witness: Witness::new(width, height),
        }
    }

    /// Hears what's new.
    pub(crate) fn follow(&mut self, feed: &Feed) {
        let mut told = lock(&feed.0);
        (self.at_us, self.down) = (told.at_us, told.down);
        if self.now != told.now {
            self.now.clone_from(&told.now);
        }
        self.known |= self.now.is_some();
        self.clicks.append(&mut told.clicks);
        if self.clicking != told.clicking {
            self.clicking = told.clicking;
            // One that's there would never fade.
            self.rings = Rings::default();
            self.witness.knows_clicks(self.clicking != Clicking::Unknown);
        }
    }

    /// When it did something that isn't in the video yet.
    pub(crate) fn news(&self, now_us: u64) -> Option<u64> {
        if self.rings.moves() {
            return Some(now_us);
        }
        (self.at_us > self.drawn_us).then_some(self.at_us)
    }

    /// Gives the clicks their time in the recording.
    pub(crate) fn note(&mut self, timeline: &Timeline) {
        for (at_us, at) in self.clicks.drain(..) {
            if let Some(time_us) = timeline.time_of(at_us) {
                self.witness.clicks(time_us, at);
                self.clicked = Some(at);
            }
        }
    }

    /// The recording is paused, or over: the last click was likely for that.
    pub(crate) fn rests(&mut self, last_us: u64) {
        self.witness.forgets_clicks(last_us);
    }

    /// A new picture of the screen is recorded.
    pub(crate) fn sees(&mut self, time_us: u64, nv12: &[u8]) {
        if self.known {
            self.witness.sees(time_us, nv12);
        }
    }

    /// Lets `encode` have the picture with the mouse in it. `nv12` is as it was
    /// when this returns.
    pub(crate) fn play<T>(
        &mut self,
        nv12: &mut [u8],
        time_us: u64,
        encode: impl FnOnce(&mut [u8]) -> T,
    ) -> T {
        self.drawn_us = self.at_us;
        let clicked = self.clicked.take();
        let Some(now) = &self.now else {
            self.rings = Rings::default();
            return encode(nv12);
        };
        self.witness.points(time_us, now.at);
        let [ring, pointer] = &mut self.sheets;
        if self.clicking == Clicking::Shown {
            let pressed = self.down || clicked.is_some();
            self.rings.seen(clicked.unwrap_or(now.at), now.radius(), pressed, time_us);
            self.rings.draw(nv12, ring, time_us);
        }
        let (size, corner) = (now.size(), now.corner());
        let from = (Arc::clone(&now.arrow), size);
        if self.made_from.as_ref() != Some(&from) {
            let made = resized(&now.arrow.pixels, (now.arrow.width, now.arrow.height), size);
            self.look = made.into_iter().map(|pixel| video(pixel.map(f32::from))).collect();
            self.made_from = Some(from);
        }
        if self.look.len() == size.0 * size.1 {
            let look = &self.look;
            pointer.lay(nv12, corner, (size.0 as f32, size.1 as f32), |x, y| {
                let (x, y) = (x as f32 - corner.0, y as f32 - corner.1);
                let inside = x >= 0.0 && y >= 0.0 && x < size.0 as f32 && y < size.1 as f32;
                if inside { look[y as usize * size.0 + x as usize] } else { [0.0; 4] }
            });
        }
        let encoded = encode(nv12);
        pointer.put_back(nv12);
        ring.put_back(nv12);
        encoded
    }

    /// What was noted, for the file.
    pub(crate) fn report(&self) -> Option<Vec<u8>> {
        self.witness.report()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::zoom::Track, *};

    const SIDE: usize = 16;

    fn arrow(pixels: &[[u8; 4]], width: usize, hot: (i32, i32)) -> Arc<Arrow> {
        Arc::new(Arrow { width, height: pixels.len() / width, hot, pixels: pixels.to_vec() })
    }

    fn picture() -> Vec<u8> {
        let mut nv12 = vec![200; SIDE * SIDE * 3 / 2];
        nv12[SIDE * SIDE..].fill(128);
        nv12
    }

    fn shown(hand: &mut Hand, time_us: u64) -> Vec<u8> {
        let mut nv12 = picture();
        let seen = hand.play(&mut nv12, time_us, |nv12| nv12.to_vec());
        assert!(nv12 == picture(), "it's as it was");
        seen
    }

    #[test]
    fn the_pointer_is_drawn_where_it_is() {
        // Solid red, half black, nothing; then solid white.
        let pixels = [[255, 0, 0, 255], [0, 0, 0, 128], [0; 4], [255; 4], [255; 4], [255; 4]];
        let arrow = arrow(&pixels, 3, (1, 1));
        let (feed, mut hand) = (Feed::default(), Hand::new(SIDE as u32, SIDE as u32));
        assert_eq!(hand.news(9), None);
        assert!(shown(&mut hand, 0) == picture());
        let now = Pointing { at: (5.0, 5.0), scale: 1.0, arrow: Arc::clone(&arrow) };
        assert!(feed.points(7, Some(now.clone())) && !feed.points(8, Some(now.clone())));
        hand.follow(&feed);
        assert_eq!(hand.news(9), Some(7));
        let seen = shown(&mut hand, 10);
        assert_eq!(hand.news(9), None);
        let bright = |seen: &[u8], x: usize, y: usize| seen[y * SIDE + x];
        assert_eq!([4, 5, 6, 3].map(|x| bright(&seen, x, 4)), [63, 108, 200, 200]);
        assert_eq!([4, 5, 6, 7].map(|x| bright(&seen, x, 5)), [235, 235, 235, 200]);
        let colour = |seen: &[u8], x: usize, y: usize| seen[SIDE * SIDE + y / 2 * SIDE + (x & !1) + 1];
        assert!(colour(&seen, 4, 4) > 150, "red: {}", colour(&seen, 4, 4));
        assert_eq!(colour(&seen, 8, 4), 128);

        // Twice as large, and over each edge.
        for at in [(0.0, 0.0), (15.5, 15.5), (-3.0, 7.0), (7.0, 17.0)] {
            feed.points(20, Some(Pointing { at, scale: 2.0, ..now.clone() }));
            hand.follow(&feed);
            assert!(shown(&mut hand, 30) != picture(), "{at:?}");
        }
        feed.points(40, Some(Pointing { arrow: Arc::default(), ..now }));
        hand.follow(&feed);
        assert!(shown(&mut hand, 50) == picture(), "an app hides it");
        feed.points(60, None);
        hand.follow(&feed);
        assert_eq!(hand.news(61), Some(60));
        assert!(shown(&mut hand, 70) == picture());
    }

    #[test]
    fn it_goes_where_the_picture_goes() {
        let canvas = Canvas::new(960, 540);
        let arrow = arrow(&[[255; 4]; 64], 8, (2, 0));
        let on = |area: Area, at: (i32, i32)| {
            Pointing::on(&canvas, area, &Point { at, arrow: Arc::clone(&arrow) }).map(|p| (p.at, p.size()))
        };
        let screen = Area::whole(1920, 1080);
        assert_eq!(on(screen, (960, 540)), Some(((480.0, 270.0), (4, 4))));
        let part = Area { x: 100, y: 200, width: 960, height: 540 };
        assert_eq!(on(part, (110, 220)), Some(((10.0, 20.0), (8, 8))));
        assert_eq!(on(part, (99, 220)), Some(((-1.0, 20.0), (8, 8))), "half of it is still there");
        assert_eq!(on(part, (80, 220)), None);
        assert_eq!(on(part, (110, 900)), None);
        // A small window sits in the middle.
        let window = Area::whole(480, 270);
        assert_eq!(on(window, (0, 0)), Some(((240.0, 134.0), (8, 8))));
    }

    #[test]
    fn clicks_get_a_ring_and_are_noted() {
        let mut timeline = Timeline::default();
        timeline.start(1_000_000);
        let (feed, mut hand) = (Feed::default(), Hand::new(SIDE as u32, SIDE as u32));
        feed.knows(Clicking::Shown);
        assert!(feed.presses(1_100_000, false, true), "nobody knows where");
        let arrow = arrow(&[[0, 0, 0, 255]], 1, (0, 0));
        feed.points(1_200_000, Some(Pointing { at: (8.0, 8.0), scale: 0.2, arrow }));
        // A tap is over before anyone looks.
        assert!(feed.presses(1_500_000, false, true) && !feed.presses(1_510_000, false, false));
        hand.follow(&feed);
        hand.note(&timeline);
        let ringed = shown(&mut hand, 500_000);
        assert_ne!(ringed[8 * SIDE + 10], 200, "around it");
        assert_eq!(hand.news(1_600_000), Some(1_600_000), "it fades");
        shown(&mut hand, 600_000);
        shown(&mut hand, 1_100_000);
        assert_eq!(hand.news(2_100_000), None, "and is gone");
        // The one that pauses the recording isn't part of it.
        feed.presses(2_900_000, true, true);
        hand.follow(&feed);
        hand.note(&timeline);
        shown(&mut hand, 1_900_000);
        hand.rests(2_000_000);
        let track = Track::from_bytes(&hand.report().expect("it was there")).expect("a track");
        assert!(track.knows_clicks);
        assert_eq!(track.clicks.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [500]);
        assert_eq!(track.pointer.len(), 1);
        // The button is still down when whoever told of it is gone.
        assert!(hand.news(3_000_000).is_some());
        feed.knows(Clicking::Unknown);
        hand.follow(&feed);
        shown(&mut hand, 2_000_000);
        assert_eq!(hand.news(3_100_000), None, "nothing is left of the ring");
        assert!(!Track::from_bytes(&hand.report().expect("still")).expect("a track").knows_clicks);
    }
}
