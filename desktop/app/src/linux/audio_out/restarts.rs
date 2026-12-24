// SPDX-License-Identifier: GPL-3.0-or-later
//! When to start a program again that ended: soon the first time, and less and
//! less often while it keeps ending right away, as it does without a sound
//! server. Trying a hundred times a second would only use up the battery.

use std::time::{Duration, Instant};

/// The waits before one start after another. The last one goes on.
const WAITS: [Duration; 5] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
];
/// One that ran this long worked, so the waits begin anew.
const WORKED: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(super) struct Restarts {
    started: Instant,
    next: Instant,
    in_a_row: usize,
}

impl Restarts {
    /// For a program that starts `now`.
    pub(super) fn new(now: Instant) -> Restarts {
        Restarts { started: now, next: now, in_a_row: 0 }
    }

    /// The program ended, or couldn't start.
    pub(super) fn ended(&mut self, now: Instant) {
        if now.saturating_duration_since(self.started) >= WORKED {
            self.in_a_row = 0;
        }
        self.next = now + WAITS[self.in_a_row.min(WAITS.len() - 1)];
        self.in_a_row += 1;
    }

    /// Whether to start it again `now`, after it ended.
    pub(super) fn start(&mut self, now: Instant) -> bool {
        let due = now >= self.next;
        if due {
            self.started = now;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_worked_is_soon_back() {
        let begin = Instant::now();
        let at = |ms| begin + Duration::from_millis(ms);
        let mut restarts = Restarts::new(begin);
        // It ends at once three times.
        restarts.ended(at(10));
        assert!(!restarts.start(at(259)));
        assert!(restarts.start(at(260)));
        restarts.ended(at(270));
        assert!(!restarts.start(at(769)));
        assert!(restarts.start(at(770)));
        restarts.ended(at(780));
        assert!(!restarts.start(at(1_779)));
        assert!(restarts.start(at(1_780)));
        // Nearly five seconds aren't enough.
        restarts.ended(at(6_779));
        assert!(!restarts.start(at(8_778)));
        assert!(restarts.start(at(8_779)));
        // Five are.
        restarts.ended(at(13_779));
        assert!(!restarts.start(at(14_028)));
        assert!(restarts.start(at(14_029)));
    }
}
