// SPDX-License-Identifier: GPL-3.0-or-later
//! Recordings as they could have been, to see how good the zooms are.

use super::{path::Path, plan::plan, *};
use crate::{recorder::edit::Cuts, sys::fmp4::VIDEO_TIMESCALE};

/// A user at work. What really happened is known, whatever the track says.
struct Session {
    track: Track,
    now: u32,
    spot: Spot,
    clicked: Vec<(u32, Spot)>,
    noise: u32,
}

impl Session {
    fn new() -> Self {
        let mut session = Self {
            track: Track { knows_clicks: true, ..Track::default() },
            now: 0,
            spot: Spot { x: 0.5, y: 0.9 },
            clicked: Vec::new(),
            noise: 7,
        };
        session.track.pointer.push((0, session.spot));
        session
    }

    /// Something between 0 and 1, always the same.
    fn chance(&mut self) -> f32 {
        self.noise = self.noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.noise >> 16) as f32 / 65_536.0
    }

    fn wait(mut self, millis: u32) -> Self {
        self.now += millis;
        self
    }

    /// The pointer goes there the way a hand moves it.
    fn go(mut self, x: f32, y: f32) -> Self {
        let (from, to) = (self.spot, Spot { x, y });
        let steps = (20.0 + 45.0 * from.far_from(to)) as u32;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let part = t * t * t * (10.0 - 15.0 * t + 6.0 * t * t);
            self.now += 16;
            self.spot = Spot { x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part };
            self.track.pointer.push((self.now, self.spot));
        }
        // What it points at lights up.
        self.stir(30, 0.03, 0.02);
        self
    }

    fn stir(&mut self, after: u32, wide: f32, high: f32) {
        let Spot { x, y } = self.spot;
        let patch = Patch { left: x - wide, top: y - high, right: x + wide, bottom: y + high };
        self.track.stirs.push(Stir { at: self.now + after, patch, share: 4.0 * wide * high });
    }

    /// A click, with something small that happens there.
    fn click(mut self) -> Self {
        self.now += 220 + (self.chance() * 300.0) as u32;
        self.track.clicks.push((self.now, self.spot));
        self.clicked.push((self.now, self.spot));
        let after = 40 + (self.chance() * 120.0) as u32;
        self.stir(after, 0.05, 0.08);
        self.now += 200;
        self
    }

    fn typing(mut self, letters: u32) -> Self {
        for n in 0..letters {
            self.now += 90 + (self.chance() * 120.0) as u32;
            let at = self.spot.x + n as f32 * 0.004;
            let patch =
                Patch { left: at, top: self.spot.y - 0.01, right: at + 0.01, bottom: self.spot.y + 0.01 };
            self.track.stirs.push(Stir { at: self.now, patch, share: 0.0002 });
        }
        self
    }

    fn scroll(mut self, millis: u32) -> Self {
        for _ in 0..millis / 50 {
            self.now += 50;
            self.stir(0, 0.4, 0.45);
        }
        self
    }

    fn read(self, millis: u32) -> Self {
        // The pointer lies about, and is nudged now and then.
        let Spot { x, y } = self.spot;
        self.wait(millis / 2).go((x + 0.02).min(0.99), y).wait(millis / 2)
    }

    /// The same recording on a desktop that doesn't tell of clicks.
    fn without_clicks(mut self) -> Self {
        self.track.clicks.clear();
        self.track.knows_clicks = false;
        self.track = self.track.complete();
        self
    }

    fn zooms(&self, most: f32) -> Vec<Zoom> {
        plan(&self.track, self.now, most)
    }
}

/// What counts for whoever watches.
#[derive(Debug)]
struct Score {
    /// Of the clicks, how many are seen well.
    seen: f32,
    /// How many are seen from near.
    near: f32,
    per_minute: f32,
    /// How much of the time it's zoomed in.
    zoomed: f32,
    /// How much of that has nothing to do with a click.
    idle: f32,
    /// The most of its own width the view moves in a second, and the most it
    /// grows by.
    moves: f32,
    grows: f32,
}

fn at(millis: u32) -> u64 {
    u64::from(millis) * u64::from(VIDEO_TIMESCALE / 1000)
}

fn score(session: &Session, zooms: &[Zoom]) -> Score {
    let path = Path::new(zooms, &session.track, &Cuts::new(at(session.now)));
    let share = |count: usize| match session.clicked.len() {
        0 => 1.0,
        all => count as f32 / all as f32,
    };
    let view = |millis: u32| path.at(at(millis));
    let well = |(when, spot): &&(u32, Spot)| view(*when).shows(*spot, 0.03);
    let (mut zoomed, mut idle, mut moves, mut grows, mut steps) = (0, 0, 0.0f32, 0.0f32, 0);
    let mut before = view(0);
    for now in (0..session.now).step_by(10) {
        let seen = view(now);
        let half = seen.side / 2.0 - 0.0001;
        let inside = [seen.middle.x, seen.middle.y].iter().all(|m| (half..=1.0 - half).contains(m));
        assert!(inside, "past the edge at {now}: {seen:?}");
        steps += 1;
        if !seen.is_whole() {
            zoomed += 1;
            let near = |(when, _): &(u32, Spot)| (when.saturating_sub(1_000)..when + 3_000).contains(&now);
            idle += usize::from(!session.clicked.iter().any(near));
        }
        moves = moves.max(seen.middle.far_from(before.middle) / seen.side * 100.0);
        grows = grows.max((seen.side - before.side).abs() / seen.side * 100.0);
        before = seen;
    }
    for pair in zooms.windows(2) {
        let between = (pair[0].when.end..=pair[1].when.start).step_by(at(10) as usize);
        let whole = between.filter(|at| path.at(*at).is_whole()).count() * 10;
        assert!(whole >= 400, "all of it is seen for {whole} ms only between {pair:?}");
    }
    for Zoom { when, .. } in zooms {
        let (there, end) = (path.at(when.start + at(1_200)), path.at(when.end));
        assert!(there.middle.far_from(end.middle) < 0.005, "it moves in a zoom: {there:?} {end:?}");
    }
    Score {
        seen: share(session.clicked.iter().filter(well).count()),
        near: share(session.clicked.iter().filter(|(when, _)| view(*when).side < 0.85).count()),
        per_minute: zooms.len() as f32 * 60_000.0 / session.now as f32,
        zoomed: zoomed as f32 / steps as f32,
        idle: idle as f32 / zoomed.max(1) as f32,
        moves,
        grows,
    }
}

/// A settings page: a few things in one place, then in another.
fn settings() -> Session {
    Session::new()
        .wait(1_500)
        .go(0.2, 0.3)
        .click()
        .wait(700)
        .go(0.25, 0.4)
        .click()
        .wait(4_500)
        .go(0.8, 0.7)
        .click()
        .wait(1_000)
        .go(0.85, 0.72)
        .click()
        .wait(5_000)
        .go(0.5, 0.5)
        .wait(3_000)
}

/// A form: click, type, click, type.
fn form() -> Session {
    let mut session = Session::new().wait(2_000);
    for row in 0..5 {
        session = session.go(0.35, 0.25 + row as f32 * 0.09).click().typing(14).wait(400);
    }
    session.go(0.6, 0.72).click().wait(6_000)
}

/// A page that's read: scrolled, looked at, and one link in it.
fn reading() -> Session {
    Session::new()
        .go(0.6, 0.5)
        .read(4_000)
        .scroll(1_500)
        .read(5_000)
        .scroll(2_500)
        .read(3_000)
        .go(0.4, 0.6)
        .click()
        .wait(5_000)
        .scroll(1_000)
        .read(6_000)
}

/// From corner to corner, all the time.
fn hectic() -> Session {
    let mut session = Session::new().wait(2_000);
    for n in 0..16 {
        let (x, y) = [(0.05, 0.05), (0.95, 0.9), (0.9, 0.1), (0.1, 0.9)][n % 4];
        session = session.go(x, y).click().wait(200);
    }
    session.wait(3_000)
}

/// A menu at the top, what it opens in the middle, and a button far below.
fn editing() -> Session {
    let mut session = Session::new().wait(2_500);
    for _ in 0..3 {
        session = session
            .go(0.05, 0.03)
            .click()
            .go(0.08, 0.15)
            .click()
            .wait(600)
            .go(0.45, 0.45)
            .click()
            .typing(25)
            .go(0.58, 0.62)
            .click()
            .wait(7_000);
    }
    session
}

/// A video plays under the pointer, tooltips come up, and pages change without
/// a click. Nothing here is worth a zoom.
fn watching() -> Session {
    let mut session = Session::new().wait(3_000).go(0.4, 0.5);
    for _ in 0..240 {
        session.now += 40;
        session.stir(0, 0.2, 0.15);
    }
    for x in [0.2, 0.3, 0.4, 0.5] {
        session = session.wait(600).go(x, 0.1);
        session.stir(600, 0.03, 0.02);
        session = session.wait(2_000);
    }
    session = session.go(0.95, 0.95).wait(1_000);
    for _ in 0..5 {
        session = session.wait(4_000);
        // Keys that turn the pages of a presentation.
        let all = Patch { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };
        session.track.stirs.push(Stir { at: session.now, patch: all, share: 0.9 });
    }
    session.wait(4_000)
}

fn all() -> [(&'static str, Session); 6] {
    [
        ("watching", watching()),
        ("settings", settings()),
        ("form", form()),
        ("reading", reading()),
        ("hectic", hectic()),
        ("editing", editing()),
    ]
}

/// What no recording may look like, wherever its zooms come from.
fn is_calm(name: &str, score: &Score) {
    assert!(score.seen > 0.99, "{name}: a click can't be seen: {score:?}");
    assert!(score.per_minute < 9.0, "{name}: too many: {score:?}");
    assert!(score.zoomed < 0.85, "{name}: it hardly ever shows all of it: {score:?}");
    assert!(score.moves < 2.2 && score.grows < 2.6, "{name}: too fast: {score:?}");
}

#[test]
fn cuts_and_neighbours_make_no_jumps() {
    let still = |from, to, x| Zoom { when: at(from)..at(to), depth: 2.0, aim: Aim::At(Spot { x, y: 0.5 }) };
    let zooms = [still(2_000, 6_000, 0.3), still(6_000, 9_000, 0.7)];
    let mut cuts = Cuts::new(at(12_000));
    assert!(cuts.cut(at(4_000)..at(5_000)));
    let path = Path::new(&zooms, &Track::default(), &cuts);
    assert_eq!((path.at(0), path.at(at(2_000))), (View::WHOLE, View::WHOLE));
    let seen = |when| path.at(at(when));
    assert!((seen(3_700).side - 0.5).abs() < 0.01 && (seen(3_700).middle.x - 0.3).abs() < 0.01);
    assert_eq!(seen(4_000), seen(5_000), "nothing happens in what's cut out");
    assert_eq!(seen(4_500), seen(5_000));
    assert!(seen(5_990).is_whole(), "all of it is seen before the next one: {:?}", seen(5_990));
    assert!((seen(8_900).middle.x - 0.7).abs() < 0.01);
    assert_eq!(seen(11_000), View::WHOLE);

    assert!(cuts.cut(0..at(6_500)));
    let path = Path::new(&zooms, &Track::default(), &cuts);
    let begins = path.at(at(6_500));
    assert!((begins.side - 0.5).abs() < 0.001 && (begins.middle.x - 0.7).abs() < 0.001, "{begins:?}");
    assert!(cuts.cut(at(6_500)..at(9_000)));
    assert_eq!(Path::new(&zooms, &Track::default(), &cuts).at(at(9_000)), View::WHOLE);
    assert!(Path::new(&[], &Track::default(), &cuts).is_still());
}

#[test]
fn a_view_never_looks_past_the_edge() {
    let corner = View::of(Spot { x: 0.0, y: 1.0 }, 2.0);
    assert_eq!(corner, View { middle: Spot { x: 0.25, y: 0.75 }, side: 0.5 });
    assert!(corner.shows(Spot { x: 0.0, y: 1.0 }, 0.1), "there's no more to see");
    assert!(!corner.shows(Spot { x: 0.48, y: 0.75 }, 0.1) && !corner.shows(Spot { x: 0.6, y: 0.75 }, 0.0));
    for broken in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
        let view = View::of(Spot { x: broken, y: broken }, broken);
        assert!(view.side > 0.0 && view.middle.x.is_finite(), "{view:?}");
    }
    assert_eq!([720, 1080, 1440, 2160].map(sharp_depth), [1.5, 1.5, 2.0, 3.0]);
}

#[test]
fn clicks_are_seen_from_near_and_the_rest_is_calm() {
    for most in [1.5, 3.0] {
        for (name, session) in all() {
            let zooms = session.zooms(most);
            let score = score(&session, &zooms);
            println!("{name} {most}: {score:.2?} {:?}", shown(&zooms));
            is_calm(name, &score);
            assert!(score.idle < 0.25, "{name}: zoomed in for nothing: {score:?}");
            match name {
                "hectic" | "watching" => assert!(zooms.is_empty(), "{zooms:?}"),
                _ => assert!(score.near > 0.8, "{name}: {score:?}"),
            }
        }
    }
}

#[test]
fn it_goes_out_between_two_places() {
    let begin = || Session::new().wait(3_000).go(0.1, 0.1).click();
    let end = |session: Session| session.go(0.9, 0.9).click().typing(20).wait(5_000);
    let far = end(begin().typing(20).wait(3_000));
    let zooms = far.zooms(2.0);
    assert_eq!(zooms.len(), 2, "{:?}", shown(&zooms));
    assert!(score(&far, &zooms).near > 0.99);
    // It goes out sooner than it would by itself.
    let soon = end(begin().typing(20));
    let zooms = soon.zooms(2.0);
    assert_eq!(zooms.len(), 2, "{:?}", shown(&zooms));
    assert!(score(&soon, &zooms).near > 0.99);
    // No time to go out and in again: all of it is seen, and then where more happens.
    let hurried = end(begin());
    let zooms = hurried.zooms(2.0);
    assert_eq!(zooms.len(), 1, "{:?}", shown(&zooms));
    assert!(zooms[0].when.contains(&at(hurried.clicked[1].0)), "{:?}", shown(&zooms));
    assert!(score(&hurried, &zooms).seen > 0.99);
    // Something short between two that are long: they don't come too near to each other either.
    let crowded = begin().typing(30).go(0.9, 0.1).click().go(0.1, 0.9).click().typing(30).wait(5_000);
    let zooms = crowded.zooms(2.0);
    assert!(!zooms.is_empty(), "{:?}", shown(&zooms));
    assert!(score(&crowded, &zooms).seen > 0.99);
}

#[test]
fn clicks_that_were_seen_stay_when_no_more_are_told() {
    let whole = settings();
    let seen = 2;
    let lost_at = whole.track.clicks[seen].0;
    let mut track = whole.track.clone();
    track.knows_clicks = false;
    track.clicks.truncate(seen);
    let clicks = track.complete().clicks;
    assert_eq!(clicks[..seen], whole.track.clicks[..seen]);
    assert!(clicks.iter().any(|(at, _)| *at + 200 > lost_at), "the rest is guessed: {clicks:?}");
    assert!(clicks.is_sorted_by_key(|(at, _)| *at));
}

#[test]
fn without_clicks_most_are_found() {
    for (name, session) in all() {
        let session = session.without_clicks();
        let zooms = session.zooms(3.0);
        let score = score(&session, &zooms);
        println!("{name}: {score:.2?} {:?}", shown(&zooms));
        is_calm(name, &score);
        assert!(score.idle < 0.3, "{name}: zoomed in for nothing: {score:?}");
        match name {
            "hectic" | "watching" => assert!(zooms.is_empty(), "{zooms:?}"),
            _ => assert!(score.near > 0.7, "{name}: {score:?}"),
        }
    }
}

fn shown(zooms: &[Zoom]) -> Vec<String> {
    let secs = |ticks: u64| ticks as f64 / f64::from(VIDEO_TIMESCALE);
    zooms
        .iter()
        .map(|z| format!("{:.1}-{:.1} x{:.2}", secs(z.when.start), secs(z.when.end), z.depth))
        .collect()
}
