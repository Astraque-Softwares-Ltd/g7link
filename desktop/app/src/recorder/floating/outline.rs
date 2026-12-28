// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines of an icon, from its SVG path.

use std::f32::consts::{PI, TAU};

type Point = (f32, f32);

/// So many lines are a curve at least, and a full circle.
const CURVE: usize = 12;
const CIRCLE: f32 = 48.0;

/// Each line's points. What isn't a path is left out from where it goes wrong.
pub(super) fn lines(path: &str) -> Vec<Vec<Point>> {
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let mut numbers = Numbers(path.as_bytes());
    let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
    // The last curve's second handle, which `S` goes on from.
    let mut handle = None;
    let mut command = b' ';
    while let Some(next) = numbers.command(command) {
        command = next;
        let from = if command.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        let last = handle.take();
        let done = (|| {
            match command.to_ascii_uppercase() {
                b'M' => {
                    at = numbers.point(from)?;
                    start = at;
                    lines.push(vec![at]);
                    // More of them are lines.
                    command = if command == b'm' { b'l' } else { b'L' };
                    return Some(());
                }
                b'Z' => at = start,
                b'L' => at = numbers.point(from)?,
                b'H' => at.0 = from.0 + numbers.number()?,
                b'V' => at.1 = from.1 + numbers.number()?,
                letter @ (b'C' | b'S') => {
                    let mirrored = last.map_or(at, |(x, y): Point| (2.0 * at.0 - x, 2.0 * at.1 - y));
                    let one = if letter == b'C' { numbers.point(from)? } else { mirrored };
                    let (two, to) = (numbers.point(from)?, numbers.point(from)?);
                    let line = lines.last_mut()?;
                    line.extend((1..CURVE).map(|step| curve([at, one, two, to], step as f32 / CURVE as f32)));
                    (at, handle) = (to, Some(two));
                }
                b'A' => {
                    let (rx, ry, turned) = (numbers.number()?, numbers.number()?, numbers.number()?);
                    let (large, right) = (numbers.flag()?, numbers.flag()?);
                    let to = numbers.point(from)?;
                    // None of the app's icons has one.
                    if turned != 0.0 {
                        return None;
                    }
                    arc(lines.last_mut()?, (at, to), (rx.abs(), ry.abs()), large, right);
                    at = to;
                }
                _ => return None,
            }
            lines.last_mut()?.push(at);
            Some(())
        })();
        if done.is_none() {
            break;
        }
    }
    lines
}

fn curve(points: [Point; 4], t: f32) -> Point {
    let u = 1.0 - t;
    let shares = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    let all = points.iter().zip(shares);
    all.fold((0.0, 0.0), |(x, y), (point, share)| (x + point.0 * share, y + point.1 * share))
}

/// The points of an arc between two others, as SVG has it: B.2.4 of its
/// appendix on arcs, for one that isn't turned.
fn arc(line: &mut Vec<Point>, (from, to): (Point, Point), (rx, ry): (f32, f32), large: bool, right: bool) {
    let half = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    if rx <= 0.0 || ry <= 0.0 || half == (0.0, 0.0) {
        return;
    }
    // One that's too small for them is made larger.
    let reach = (half.0 / rx).powi(2) + (half.1 / ry).powi(2);
    let grow = reach.max(1.0).sqrt();
    let (rx, ry) = (rx * grow, ry * grow);
    let off =
        ((1.0 - reach.min(1.0)) / reach.min(1.0)).max(0.0).sqrt() * if large == right { -1.0 } else { 1.0 };
    let off = (off * rx * half.1 / ry, -off * ry * half.0 / rx);
    let middle = (off.0 + (from.0 + to.0) / 2.0, off.1 + (from.1 + to.1) / 2.0);
    let angle = |(x, y): Point| ((y - middle.1) / ry).atan2((x - middle.0) / rx);
    let first = angle(from);
    let mut turn = angle(to) - first;
    if right && turn < 0.0 {
        turn += TAU;
    } else if !right && turn > 0.0 {
        turn -= TAU;
    }
    let steps = (turn.abs() / (2.0 * PI) * CIRCLE).ceil().max(2.0) as usize;
    line.extend((1..steps).map(|step| {
        let at = first + turn * step as f32 / steps as f32;
        (middle.0 + rx * at.cos(), middle.1 + ry * at.sin())
    }));
}

/// What's left of a path.
struct Numbers<'a>(&'a [u8]);

impl Numbers<'_> {
    fn skip(&mut self) {
        while let [b' ' | b',' | b'\n' | b'\t' | b'\r', rest @ ..] = self.0 {
            self.0 = rest;
        }
    }

    /// The next command: the one before again, if there are only numbers.
    fn command(&mut self, before: u8) -> Option<u8> {
        self.skip();
        let (first, rest) = self.0.split_first()?;
        if first.is_ascii_alphabetic() {
            self.0 = rest;
            return Some(*first);
        }
        // Nothing follows an end but another command.
        (!matches!(before, b' ' | b'z' | b'Z')).then_some(before)
    }

    fn number(&mut self) -> Option<f32> {
        self.skip();
        let mut has_dot = false;
        let is_part = |(index, byte): (usize, &u8)| match byte {
            b'0'..=b'9' => true,
            b'-' | b'+' => index == 0,
            // A second one begins the next number.
            b'.' => !std::mem::replace(&mut has_dot, true),
            _ => false,
        };
        let length = self.0.iter().enumerate().map(is_part).take_while(|is_part| *is_part).count();
        let (number, rest) = self.0.split_at(length);
        self.0 = rest;
        std::str::from_utf8(number).ok()?.parse().ok()
    }

    /// 0 or 1, which nothing need follow.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        match first {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }

    fn point(&mut self, from: Point) -> Option<Point> {
        Some((from.0 + self.number()?, from.1 + self.number()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 0.02 && (a.1 - b.1).abs() < 0.02
    }

    /// The box around all of it.
    fn bounds(lines: &[Vec<Point>]) -> [f32; 4] {
        let all = lines.iter().flatten();
        all.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], (x, y)| {
            [l.min(*x), t.min(*y), r.max(*x), b.max(*y)]
        })
    }

    #[test]
    fn lines_go_where_the_path_says() {
        let square = lines("M2 2h4v4H2zM10,10 12-3.5.5");
        assert_eq!(square[0], [(2.0, 2.0), (6.0, 2.0), (6.0, 6.0), (2.0, 6.0), (2.0, 2.0)]);
        assert_eq!(square[1], [(10.0, 10.0), (12.0, -3.5)], "what's left over is no point");
        assert_eq!(lines("m1 1 2 0l0 2"), [[(1.0, 1.0), (3.0, 1.0), (3.0, 3.0)]]);
    }

    #[test]
    fn arcs_and_curves_are_round() {
        // A circle of two halves, without spaces around the flags.
        let circle = lines("M12 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8z");
        assert!(circle[0].iter().all(|(x, y)| ((x - 12.0).hypot(y - 7.0) - 4.0).abs() < 0.01), "{circle:?}");
        let [left, top, right, bottom] = bounds(&circle);
        assert!(is_near((left, top), (8.0, 3.0)) && is_near((right, bottom), (16.0, 11.0)));
        // Too small for its ends: a half circle then.
        assert!(is_near((bounds(&lines("M0 0a1 1 0 0 1 10 0"))[1], 0.0), (-5.0, 0.0)));
        let curve = lines("M0 0C0 4 4 8 8 8S16 4 16 0");
        assert!(curve[0].contains(&(8.0, 8.0)) && curve[0].len() == 25);
        assert!(is_near((bounds(&curve)[3], 0.0), (8.0, 0.0)), "it goes on without a corner");
    }

    #[test]
    fn what_is_no_path_does_no_harm() {
        for broken in
            ["", "z", "5 5", "M", "M1", "L5 5", "M1 1A", "M1 1a1 1 5 0 1 2 2", "M1 1q2 2 3 3", "M1 1zz5"]
        {
            assert!(lines(broken).iter().all(|line| line.len() <= 3), "{broken}");
        }
    }
}
