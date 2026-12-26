// SPDX-License-Identifier: GPL-3.0-or-later
//! What a recording does on a computer that can't keep up: fewer pictures a
//! second. Never less sound, and never another size, which one file can't
//! change. When the computer has time again the pictures come back.

/// It never goes below this.
const LEAST_FPS: u32 = 15;
/// How long the work is watched before anything changes.
const WATCH_US: u64 = 2_000_000;
/// The part of the time that work may take. Above it pictures are late.
const FULL: f64 = 0.9;
/// Below this there's time for twice as many.
const EASY: f64 = 0.35;
/// How long it must be easy, the first time.
const PATIENCE_US: u64 = 20_000_000;

#[derive(Debug)]
pub(crate) struct Effort {
    wanted: u32,
    fps: u32,
    /// The stretch being watched: since when, and how much of it was work.
    since_us: Option<u64>,
    busy_us: u64,
    easy_us: u64,
    /// Longer after each time it didn't last.
    patience_us: u64,
}

impl Effort {
    pub(crate) fn new(fps: u32) -> Self {
        let fps = fps.max(1);
        Self { wanted: fps, fps, since_us: None, busy_us: 0, easy_us: 0, patience_us: PATIENCE_US }
    }

    /// The recording before this one, of the same screen, ended at `fps`.
    pub(crate) fn go_on_at(&mut self, fps: Option<u32>) {
        if let Some(fps) = fps.filter(|fps| (1..self.wanted).contains(fps)) {
            self.fps = fps;
        }
    }

    pub(crate) fn interval_us(&self) -> u64 {
        1_000_000 / u64::from(self.fps)
    }

    /// Nothing is recorded now: this time doesn't count.
    pub(crate) fn rest(&mut self) {
        self.since_us = None;
        self.busy_us = 0;
    }

    /// A picture took `took_us` until it was with the file, at `now_us`.
    /// Gives the pictures a second from now on, when that changes.
    pub(crate) fn worked(&mut self, took_us: u64, now_us: u64) -> Option<u32> {
        let since = *self.since_us.get_or_insert(now_us.saturating_sub(took_us));
        self.busy_us += took_us;
        let watched = now_us.saturating_sub(since);
        if watched < WATCH_US {
            return None;
        }
        let share = self.busy_us as f64 / watched as f64;
        self.since_us = Some(now_us);
        self.busy_us = 0;
        self.easy_us = if share < EASY { self.easy_us + watched } else { 0 };
        if share > FULL && self.fps > LEAST_FPS {
            if self.fps < self.wanted {
                self.patience_us = self.patience_us.saturating_mul(2);
            }
            self.fps = (self.fps / 2).max(LEAST_FPS);
            self.easy_us = 0;
            return Some(self.fps);
        }
        if self.fps < self.wanted && self.easy_us >= self.patience_us {
            self.fps = (self.fps * 2).min(self.wanted);
            self.easy_us = 0;
            self.patience_us = self.patience_us.saturating_mul(2);
            return Some(self.fps);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes for `seconds`, each picture taking `cost_us`: every rate it had.
    fn work(effort: &mut Effort, now_us: &mut u64, seconds: u64, cost_us: u64) -> Vec<u32> {
        let mut rates = Vec::new();
        let end = *now_us + seconds * 1_000_000;
        while *now_us < end {
            let next = *now_us + effort.interval_us();
            let done = *now_us + cost_us;
            rates.extend(effort.worked(cost_us, done));
            *now_us = next.max(done);
        }
        rates
    }

    #[test]
    fn it_slows_down_until_the_computer_keeps_up() {
        let (mut effort, mut now) = (Effort::new(60), 5_000_000);
        assert!(work(&mut effort, &mut now, 30, 12_000).is_empty(), "70 % is all right");
        assert_eq!(work(&mut effort, &mut now, 30, 25_000), [30], "40 a second is what it can do");
        assert_eq!(effort.interval_us(), 33_333);
        let mut effort = Effort::new(60);
        assert_eq!(work(&mut effort, &mut now, 30, 50_000), [30, 15]);
        assert!(work(&mut effort, &mut now, 30, 500_000).is_empty(), "never below 15");
        let mut effort = Effort::new(30);
        assert_eq!(work(&mut effort, &mut now, 30, 40_000), [15]);
    }

    #[test]
    fn a_busy_moment_passes() {
        let (mut effort, mut now) = (Effort::new(60), 5_000_000);
        assert_eq!(work(&mut effort, &mut now, 4, 20_000), [30]);
        assert!(work(&mut effort, &mut now, 18, 3_000).is_empty(), "not at once");
        assert_eq!(work(&mut effort, &mut now, 10, 3_000), [60]);
        assert_eq!(work(&mut effort, &mut now, 4, 20_000), [30]);
        assert!(work(&mut effort, &mut now, 35, 3_000).is_empty(), "it waits longer the next time");
        assert_eq!(work(&mut effort, &mut now, 50, 3_000), [60]);
        assert!(work(&mut effort, &mut now, 200, 3_000).is_empty(), "never more than was asked for");
    }

    #[test]
    fn a_pause_and_a_still_screen_say_nothing() {
        let mut effort = Effort::new(60);
        let mut now = 5_000_000;
        assert!(work(&mut effort, &mut now, 1, 20_000).is_empty());
        effort.rest();
        now += 600_000_000;
        assert_eq!(work(&mut effort, &mut now, 3, 20_000), [30], "judged from after the pause");
        // One picture every half second, each a slow one.
        let mut effort = Effort::new(60);
        for n in 0..100u64 {
            assert_eq!(effort.worked(60_000, now + n * 500_000), None);
        }
    }
}
