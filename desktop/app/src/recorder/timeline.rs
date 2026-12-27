// SPDX-License-Identifier: GPL-3.0-or-later
//! The recording's one clock. Time is cut into blocks of 10 ms from the moment
//! it starts; a block is recorded, or it fell in a pause. Pictures get their
//! time from here and exactly one block of sound is written for each recorded
//! one, so sound and picture can't drift apart and a pause leaves no gap.

/// One block of time.
pub(crate) const BLOCK_US: u64 = 10_000;

/// A stretch that is recorded, in blocks since the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    from: u64,
    /// The first block that isn't; `None` while it's still recording.
    to: Option<u64>,
    /// Blocks recorded in the spans before.
    before: u64,
}

impl Span {
    fn has(&self, block: u64) -> bool {
        block >= self.from && self.to.is_none_or(|to| block < to)
    }

    fn len_at(&self, now: u64) -> u64 {
        self.to.unwrap_or(now).saturating_sub(self.from)
    }
}

/// What a block of sound is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Block {
    /// Written; `first` after silence or a pause, `last` before one.
    Recorded { first: bool, last: bool },
    /// It fell in a pause.
    Skipped,
    /// Nothing is recorded from here on.
    Over,
}

/// The recorder's own windows may still be on the screen.
#[derive(Debug, Clone, Copy)]
struct Hidden {
    /// When they were closed, and by when the desktop has taken them away.
    closed: Option<(u64, u64)>,
    /// Pictures come from here on whatever happens.
    until_us: u64,
}

/// Times are microseconds of the monotonic clock.
#[derive(Debug, Default)]
pub(crate) struct Timeline {
    origin_us: Option<u64>,
    spans: Vec<Span>,
    over: bool,
    hidden: Option<Hidden>,
}

impl Timeline {
    pub(crate) fn start(&mut self, now_us: u64) {
        let spans = vec![Span { from: 0, to: None, before: 0 }];
        *self = Self { origin_us: Some(now_us), spans, ..Self::default() };
    }

    /// Records sound, but no pictures until the recorder's own windows are
    /// gone, or `until_us`.
    pub(crate) fn hide(&mut self, until_us: u64) {
        self.hidden = Some(Hidden { closed: None, until_us });
    }

    /// The windows are closed, and off the screen `settle_us` later.
    pub(crate) fn clear(&mut self, now_us: u64, settle_us: u64) {
        if let Some(hidden) = &mut self.hidden {
            hidden.closed.get_or_insert((now_us, now_us + settle_us));
        }
    }

    pub(crate) fn is_hidden(&self) -> bool {
        self.hidden.is_some()
    }

    /// Whether pictures are recorded by now. The newest one is from
    /// `newest_us` and took `took_us` to read: on a slow computer it can be
    /// from before the windows were gone.
    pub(crate) fn shows(&mut self, now_us: u64, newest_us: u64, took_us: u64) -> bool {
        let gone = |(closed, settled): (u64, u64)| {
            // A desktop that stands still sends nothing after they went.
            newest_us >= settled || (newest_us >= closed && now_us >= settled + 2 * took_us)
        };
        let ends = |hidden: &mut Hidden| now_us >= hidden.until_us || hidden.closed.is_some_and(gone);
        self.hidden.take_if(ends);
        self.hidden.is_none()
    }

    /// When block 0 began.
    pub(crate) fn origin_us(&self) -> Option<u64> {
        self.origin_us
    }

    /// The first block that begins at `now_us` or later.
    fn next_block(&self, now_us: u64) -> u64 {
        now_us.saturating_sub(self.origin_us.unwrap_or(now_us)).div_ceil(BLOCK_US)
    }

    pub(crate) fn pause(&mut self, now_us: u64) {
        let at = self.next_block(now_us);
        if let Some(span) = self.spans.last_mut().filter(|s| s.to.is_none()) {
            span.to = Some(at.max(span.from));
        }
    }

    pub(crate) fn resume(&mut self, now_us: u64) {
        let Some(last) = self.spans.last().copied() else { return };
        let Some(ended) = last.to else { return };
        if self.over {
            return;
        }
        let from = self.next_block(now_us).max(ended);
        self.spans.push(Span { from, to: None, before: last.before + last.len_at(ended) });
    }

    /// Ends the recording: nothing after `now_us` belongs to it.
    pub(crate) fn stop(&mut self, now_us: u64) {
        self.pause(now_us);
        self.over = true;
    }

    pub(crate) fn is_over(&self) -> bool {
        self.over
    }

    /// Where in the recording a picture taken at `at_us` goes, in
    /// microseconds; `None` when it isn't recorded.
    pub(crate) fn time_of(&self, at_us: u64) -> Option<u64> {
        let (span, since) = self.span_at(at_us)?;
        Some(span.before * BLOCK_US + (since - span.from * BLOCK_US))
    }

    /// Where in the recording the stretch begins that `at_us` is in.
    pub(crate) fn stretch_at(&self, at_us: u64) -> Option<u64> {
        self.span_at(at_us).map(|(span, _)| span.before * BLOCK_US)
    }

    fn span_at(&self, at_us: u64) -> Option<(&Span, u64)> {
        let since = at_us.checked_sub(self.origin_us?)?;
        let span = self.spans.iter().rev().find(|s| s.has(since / BLOCK_US))?;
        Some((span, since))
    }

    pub(crate) fn block(&self, block: u64) -> Block {
        if let Some(span) = self.spans.iter().rev().find(|s| s.has(block)) {
            return Block::Recorded { first: block == span.from, last: span.to == Some(block + 1) };
        }
        let ended = self.spans.last().and_then(|s| s.to);
        if self.over && ended.is_none_or(|to| block >= to) { Block::Over } else { Block::Skipped }
    }

    /// How much is recorded up to `now_us`, in microseconds.
    pub(crate) fn recorded_us(&self, now_us: u64) -> u64 {
        let Some(last) = self.spans.last() else { return 0 };
        let since = now_us.saturating_sub(self.origin_us.unwrap_or(now_us));
        match last.to {
            Some(to) => (last.before + last.len_at(to)) * BLOCK_US,
            None => last.before * BLOCK_US + since.saturating_sub(last.from * BLOCK_US),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small generator, so that a failure can be repeated.
    fn rng(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn a_pause_leaves_no_gap() {
        let mut t = Timeline::default();
        assert_eq!(t.time_of(5), None);
        t.start(1_000_000);
        assert_eq!(t.time_of(999_999), None, "before it started");
        assert_eq!(t.time_of(1_000_000), Some(0));
        assert_eq!(t.time_of(1_123_456), Some(123_456));
        t.pause(1_500_000);
        assert_eq!(t.time_of(1_499_999), Some(499_999));
        assert_eq!(t.time_of(1_500_000), None);
        assert_eq!(t.recorded_us(9_000_000), 500_000);
        t.resume(3_000_000);
        assert_eq!(t.time_of(2_999_999), None);
        assert_eq!(t.time_of(3_000_000), Some(500_000));
        assert_eq!(t.recorded_us(3_100_000), 600_000);
        t.stop(4_000_000);
        assert_eq!(t.recorded_us(9_000_000), 1_500_000);
        t.resume(5_000_000);
        assert_eq!(t.time_of(5_000_000), None, "it's over");
        assert_eq!(t.block(1000), Block::Over);
    }

    #[test]
    fn blocks_know_the_edges_they_fade_at() {
        let mut t = Timeline::default();
        t.start(0);
        assert_eq!(t.block(0), Block::Recorded { first: true, last: false });
        assert_eq!(t.block(1), Block::Recorded { first: false, last: false });
        t.pause(25_000);
        assert_eq!(t.block(2), Block::Recorded { first: false, last: true });
        assert_eq!(t.block(3), Block::Skipped);
        t.resume(100_000);
        assert_eq!(t.block(10), Block::Recorded { first: true, last: false });
        t.stop(105_000);
        assert_eq!(t.block(10), Block::Recorded { first: true, last: true });
        assert_eq!(t.block(5), Block::Skipped);
        assert_eq!(t.block(11), Block::Over);
    }

    #[test]
    fn stopped_while_paused_is_over_at_the_pause() {
        let mut t = Timeline::default();
        t.start(0);
        t.pause(20_000);
        t.stop(5_000_000);
        assert_eq!(t.block(1), Block::Recorded { first: false, last: true });
        assert_eq!(t.block(2), Block::Over);
        assert_eq!(t.recorded_us(5_000_000), 20_000);
    }

    #[test]
    fn stamps_only_go_forward_and_equal_the_sound_written() {
        for start in 1..200u64 {
            let mut seed = start * 0x9e37_79b9;
            let mut t = Timeline::default();
            let mut now = rng(&mut seed) % 1_000_000;
            let origin = now;
            t.start(now);
            let mut last = None;
            for _ in 0..60 {
                for _ in 0..rng(&mut seed) % 8 {
                    now += 1 + rng(&mut seed) % 40_000;
                    if let Some(time) = t.time_of(now) {
                        assert!(last.is_none_or(|last| time > last), "seed {start}");
                        last = Some(time);
                    }
                }
                match rng(&mut seed) % 3 {
                    0 => t.pause(now),
                    1 => t.resume(now),
                    _ => now += rng(&mut seed) % 300_000,
                }
            }
            t.stop(now);
            let blocks = (0..(now - origin) / BLOCK_US + 2)
                .filter(|b| matches!(t.block(*b), Block::Recorded { .. }))
                .count() as u64;
            assert_eq!(blocks * BLOCK_US, t.recorded_us(now), "seed {start}");
            assert!(last.is_none_or(|last| last < blocks * BLOCK_US), "seed {start}");
        }
    }
}
