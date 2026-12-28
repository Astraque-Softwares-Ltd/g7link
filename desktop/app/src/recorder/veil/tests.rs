// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::MutexGuard;

use crate::sys::{picture::Order, x11_screen::Monitor};

use super::*;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const BAR: Area = Area { x: 14, y: 60, width: 52, height: 240 };

/// What's shown is the same for all of them.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let guard = lock(&ALONE);
    *lock(&SHOWN) = None;
    guard
}

fn desk(area: Area) -> Desk {
    Desk { monitors: vec![Monitor { name: String::new(), area }], work: None, scale: 1.0, clear: true }
}

/// A round panel with a few marks on it, `number` says how it looks.
fn drawn(number: u32) -> Arc<Image> {
    drawn_as(number, (BAR.width, BAR.height))
}

fn drawn_as(number: u32, (width, height): (u32, u32)) -> Arc<Image> {
    let mut pixels = Vec::new();
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        let half = width.min(height) as f32 / 2.0;
        let (x_at, y_at) = (x as f32 + 0.5, y as f32 + 0.5);
        let middle = (x_at.clamp(half, width as f32 - half), y_at.clamp(half, height as f32 - half));
        let far = (x_at - middle.0).hypot(y_at - middle.1);
        let solid = (half - far + 0.5).clamp(0.0, 1.0);
        let is_mark = (x / 6 + y / 6 + number).is_multiple_of(5);
        let shades = if is_mark { [240.0, 235.0, 230.0] } else { [30.0, 26.0, 24.0] };
        pixels.extend(shades.map(|shade: f32| (shade * solid).round() as u8));
        pixels.push((255.0 * solid).round() as u8);
    }
    Arc::new(made_clear(Image { width, height, pixels }))
}

/// Something with edges, large and small, and a slope.
fn desktop(width: u32, height: u32) -> Vec<u8> {
    let shade = |x: u32, y: u32| {
        let text = if (x / 3 * 7 + y / 5 * 3).is_multiple_of(11) { 60 } else { 0 };
        let slope = (x * 90 / width + y * 60 / height) as u8;
        [90 + slope - text, 80 + slope / 2, 220 - slope, 255]
    };
    (0..height).flat_map(|y| (0..width).flat_map(move |x| shade(x, y))).collect()
}

/// As a desktop puts a window in front of others.
fn put(under: &mut [u8], width: u32, image: &Image, (left, top): (u32, u32)) {
    for (y, x) in (0..image.height).flat_map(|y| (0..image.width).map(move |x| (y, x))) {
        let over = pixel(image, x, y);
        let at = (((top + y) * width + left + x) * 4) as usize;
        for channel in 0..3 {
            let through = u32::from(under[at + channel]) * (255 - u32::from(over[3]));
            under[at + channel] = over[channel].saturating_add(((through + 127) / 255) as u8);
        }
    }
}

fn picture(bytes: &[u8], width: u32, height: u32) -> Picture<'_> {
    let shown = Area::whole(width, height);
    Picture { bytes, stride: width as usize * 4, order: Order::Bgrx, shown, at_us: 0 }
}

/// How far each shade is off at most, how far on average, and in how many
/// pixels it's by more than a few.
fn off(veil: &mut Veil, seen: &[u8], is: &[u8], width: u32) -> (u8, f32, usize) {
    let mut copy = seen.to_vec();
    let rows = veil.mended.rows();
    for row in rows {
        let line = veil.mended.row(row).to_vec();
        copy[row * width as usize * 4..][..line.len()].copy_from_slice(&line);
    }
    let far = |(a, b): (&[u8; 4], &[u8; 4])| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
    let all: Vec<u8> = copy.as_chunks::<4>().0.iter().zip(is.as_chunks::<4>().0).map(far).collect();
    let changed: Vec<u8> = {
        let was = seen.as_chunks::<4>().0.iter().zip(is.as_chunks::<4>().0).map(far);
        was.zip(&all).filter(|(was, _)| *was > 0).map(|(_, now)| *now).collect()
    };
    let mean = changed.iter().map(|d| f32::from(*d)).sum::<f32>() / changed.len().max(1) as f32;
    (all.iter().copied().max().unwrap_or(0), mean, all.iter().filter(|d| **d > 6).count())
}

fn ground() -> Option<Ground> {
    Some(Ground { area: Area::whole(WIDTH, HEIGHT), pixels: true })
}

#[test]
fn nothing_of_it_is_left_in_the_picture() {
    let _alone = alone();
    let (is, image) = (desktop(WIDTH, HEIGHT), drawn(1));
    let mut seen = is.clone();
    put(&mut seen, WIDTH, &image, (BAR.x, BAR.y));
    shows(0, Some((BAR, &image)), &desk(Area::whole(WIDTH, HEIGHT)), WIDTH as f32);

    let mut veil = Veil::new(ground());
    assert!(is_lifting());
    assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
    let (_, mean, far) = off(&mut veil, &seen, &is, WIDTH);
    // Only where it says which one it is, something is made up.
    let said = (CELL * CELLS * CELL * 2) as usize;
    assert!(mean < 2.5 && far <= said, "{mean} on average, {far} pixels far off");

    // Without the ground it's found on the monitor.
    let mut veil = Veil::new(None);
    assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
    assert!(veil.mended().is_some());
    drop(veil);
}

#[test]
fn a_flat_ground_is_as_flat_as_before() {
    let _alone = alone();
    let image = drawn(2);
    shows(0, Some((BAR, &image)), &desk(Area::whole(WIDTH, HEIGHT)), WIDTH as f32);
    for shade in [0, 17, 128, 250, 255] {
        let is = vec![shade; (WIDTH * HEIGHT * 4) as usize];
        let mut seen = is.clone();
        put(&mut seen, WIDTH, &image, (BAR.x, BAR.y));
        let mut veil = Veil::new(ground());
        assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
        let (most, ..) = off(&mut veil, &seen, &is, WIDTH);
        assert_eq!(most, 0, "on {shade}");
    }
}

#[test]
fn a_picture_from_a_moment_ago_has_the_one_from_then() {
    let _alone = alone();
    let (is, screen) = (desktop(WIDTH, HEIGHT), desk(Area::whole(WIDTH, HEIGHT)));
    let (then, now) = (drawn(3), drawn(4));
    let there = Area { x: 300, ..BAR };
    shows(0, Some((BAR, &then)), &screen, WIDTH as f32);
    shows(0, Some((there, &now)), &screen, WIDTH as f32);
    let mut veil = Veil::new(ground());
    for (image, at) in [(&then, BAR), (&now, there)] {
        let mut seen = is.clone();
        put(&mut seen, WIDTH, image, (at.x, at.y));
        assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
        let (_, mean, far) = off(&mut veil, &seen, &is, WIDTH);
        assert!(mean < 2.5 && far <= 108, "{at:?}: {mean}, {far}");
    }
    // It isn't there yet, or not any more: not in the video, that's certain.
    assert_eq!(veil.lift(&picture(&is, WIDTH, HEIGHT)), Seen::Hidden);
    assert!(veil.mended().is_none());
    shows(0, None, &screen, WIDTH as f32);
    assert_eq!(veil.lift(&picture(&is, WIDTH, HEIGHT)), Seen::Clear);
}

#[test]
fn while_it_slides_it_is_found_to_the_pixel() {
    let _alone = alone();
    let is = vec![240; (WIDTH * HEIGHT * 4) as usize];
    let screen = desk(Area::whole(WIDTH, HEIGHT));
    for (number, across) in [(20, true), (21, false)] {
        for size in [(BAR.width, BAR.height), (BAR.height, BAR.width)] {
            let image = drawn_as(number, size);
            let places = (0..5).map(|step| {
                let (x, y) = if across { (30 + step, 40) } else { (30, 40 + step) };
                Area { x, y, width: size.0, height: size.1 }
            });
            for area in places.clone() {
                shows(0, Some((area, &image)), &screen, WIDTH as f32);
            }
            let mut veil = Veil::new(ground());
            for area in places {
                let mut seen = is.clone();
                put(&mut seen, WIDTH, &image, (area.x, area.y));
                assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
                let (most, ..) = off(&mut veil, &seen, &is, WIDTH);
                assert_eq!(most, 0, "at {area:?}");
            }
        }
    }
}

#[test]
fn what_it_says_is_taken_out_as_well() {
    let _alone = alone();
    let (is, screen) = (desktop(WIDTH, HEIGHT), desk(Area::whole(WIDTH, HEIGHT)));
    let beside = Area { x: BAR.x + BAR.width + 8, y: 100, width: 106, height: 30 };
    let (bar, tip) = (drawn(5), drawn_as(6, (beside.width, beside.height)));
    let mut seen = is.clone();
    put(&mut seen, WIDTH, &bar, (BAR.x, BAR.y));
    put(&mut seen, WIDTH, &tip, (beside.x, beside.y));
    shows(0, Some((BAR, &bar)), &screen, WIDTH as f32);
    shows(1, Some((beside, &tip)), &screen, WIDTH as f32);
    let mut veil = Veil::new(ground());
    assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
    let (_, mean, far) = off(&mut veil, &seen, &is, WIDTH);
    assert!(mean < 2.5 && far <= 216, "{mean}, {far}");

    // It's gone, and still in the picture.
    shows(1, None, &screen, WIDTH as f32);
    assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
    let (_, _, far) = off(&mut veil, &seen, &is, WIDTH);
    assert!(far <= 216, "{far}");
}

#[test]
fn a_part_of_the_screen_or_a_larger_picture_of_it() {
    let _alone = alone();
    let image = drawn(7);
    let screen = desk(Area { x: 100, y: 0, width: WIDTH, height: HEIGHT });
    let there = Area { x: 100 + BAR.x, ..BAR };
    shows(0, Some((there, &image)), &screen, WIDTH as f32);

    // A picture that has only half of it, or a quarter.
    let is = desktop(WIDTH, HEIGHT);
    let mut seen = is.clone();
    put(&mut seen, WIDTH, &image, (BAR.x, BAR.y));
    for left in [20, 40] {
        shows(0, Some((there, &image)), &screen, WIDTH as f32);
        let shown = Area { x: left, y: 0, width: 400, height: 200 };
        let part = Picture { shown, ..picture(&seen, WIDTH, HEIGHT) };
        let mut veil = Veil::new(Some(Ground { area: Area { x: 100 + left, ..shown }, pixels: true }));
        // The cut goes through what says which one it is.
        if left == 40 {
            assert_eq!(veil.lift(&part), Seen::Hidden, "it may not be there yet");
            std::thread::sleep(SETTLED * 2);
        }
        assert_eq!(veil.lift(&part), Seen::Clear);
        let mended = veil.mended.row(100)[41 * 4..60 * 4].to_vec();
        let far =
            mended.iter().zip(&is[(100 * WIDTH as usize + 41) * 4..]).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(far <= Some(4), "{far:?}");
    }

    // Each of the window's pixels is four of the picture's, its edges soft.
    let (width, height) = (WIDTH * 2, HEIGHT * 2);
    let is = desktop(width, height);
    let mut larger = Image { width: BAR.width * 2, height: BAR.height * 2, pixels: Vec::new() };
    for (y, x) in (0..larger.height).flat_map(|y| (0..larger.width).map(move |x| (y, x))) {
        let shades = between(&image, (x as f32 + 0.5) / 2.0, (y as f32 + 0.5) / 2.0);
        larger.pixels.extend(shades.map(|shade| shade.round() as u8));
    }
    let mut seen = is.clone();
    put(&mut seen, width, &larger, (BAR.x * 2, BAR.y * 2));
    let mut veil = Veil::new(None);
    assert_eq!(veil.lift(&picture(&seen, width, height)), Seen::Clear);
    let (_, mean, far) = off(&mut veil, &seen, &is, width);
    assert!(mean < 4.0 && far < 2400, "{mean}, {far}");
}

/// Puts an image into a picture that has `scale` pixels for each of its own,
/// the way a graphics card does.
fn put_scaled(under: &mut [u8], width: u32, image: &Image, area: Area, scale: f32) {
    let pixels = |x: usize, y: usize| image.pixels[(y * image.width as usize + x) * 4..][..4].to_vec();
    for (index, under) in under.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let on = |at: usize, from: u32| (at as f32 + 0.5) / scale - from as f32;
        let (x, y) = (on(index % width as usize, area.x), on(index / width as usize, area.y));
        if x < 0.0 || y < 0.0 || x >= area.width as f32 || y >= area.height as f32 {
            continue;
        }
        let two = |at: f32, all: u32| {
            let at = (at - 0.5).clamp(0.0, all as f32 - 1.0);
            [(at as usize, 1.0 - at.fract()), ((at as usize + 1).min(all as usize - 1), at.fract())]
        };
        let mut over = [0.0; 4];
        for (y, down) in two(y, image.height) {
            for (x, across) in two(x, image.width) {
                let pixel = pixels(x, y);
                over = std::array::from_fn(|i| over[i] + f32::from(pixel[i]) * down * across);
            }
        }
        for channel in 0..3 {
            let shade = over[channel] + f32::from(under[channel]) * (255.0 - over[3]) / 255.0;
            under[channel] = shade.round().min(255.0) as u8;
        }
    }
}

#[test]
fn its_edges_are_gone_on_a_screen_that_is_a_quarter_larger() {
    let _alone = alone();
    let is = vec![240; (WIDTH * HEIGHT * 4) as usize];
    let image = drawn(31);
    // The X server's pixels may be the desktop's, or half of them.
    for scale in [1.25, 0.625] {
        let there = |at: u32| (at as f32 / scale).ceil() as u32;
        let screen = desk(Area::whole(there(WIDTH), there(HEIGHT)));
        for (x, y) in [(14, 60), (17, 61), (30, 62), (32, 64)] {
            let area = Area { x, y, ..BAR };
            shows(0, None, &screen, WIDTH as f32);
            shows(0, Some((area, &image)), &screen, WIDTH as f32);
            let mut seen = is.clone();
            put_scaled(&mut seen, WIDTH, &image, area, scale);
            let mut veil = Veil::new(Some(Ground { area: Area::whole(WIDTH, HEIGHT), pixels: false }));
            assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Clear);
            let (most, ..) = off(&mut veil, &seen, &is, WIDTH);
            assert!(most <= 4, "{most} at {x}, {y} and {scale}");
        }
    }
}

#[test]
fn where_windows_are_put_together_otherwise_it_gives_up() {
    let _alone = alone();
    let (is, image) = (vec![200; (WIDTH * HEIGHT * 4) as usize], drawn(8));
    shows(0, Some((BAR, &image)), &desk(Area::whole(WIDTH, HEIGHT)), WIDTH as f32);
    // As if it were solid.
    let mut seen = is.clone();
    let solid = |byte: usize| if byte % 4 == 3 { 255 } else { image.pixels[byte] };
    let pixels = (0..image.pixels.len()).map(solid).collect();
    put(&mut seen, WIDTH, &Image { pixels, width: image.width, height: image.height }, (BAR.x, BAR.y));
    let mut veil = Veil::new(ground());
    for _ in 0..ENOUGH {
        assert_eq!(veil.lift(&picture(&seen, WIDTH, HEIGHT)), Seen::Hidden);
        assert!(veil.mended().is_none());
    }
    assert!(floating::has_given_up());
}
