// SPDX-License-Identifier: MPL-2.0

use std::time::Duration;

use super::clock::{CLOCK_SAMPLES, ClockEstimate, MAX_CLOCK_TRIP_US, monotonic_us};

pub(super) const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn the_clock_estimate_takes_the_shortest_round_trip() {
    let mut clock = ClockEstimate::default();
    // The PC's clock is 1 s ahead; this exchange took 10 ms, evenly.
    assert_eq!(clock.add(5_000_000, 6_005_000, 5_010_000), Some((1_000_000, 10_000)));
    // A slower one, skewed by a queue on the way back: the faster stands.
    assert_eq!(clock.add(6_000_000, 7_001_000, 6_050_000), Some((1_000_000, 10_000)));
    // A faster one replaces it.
    assert_eq!(clock.add(7_000_000, 8_000_500, 7_002_000), Some((999_500, 2_000)));
    // An answer from before the question, or one that took too long, is no measure.
    assert_eq!(clock.add(9_000_000, 1, 8_000_000), Some((999_500, 2_000)));
    assert_eq!(clock.add(9_000_000, 1, 9_000_000 + MAX_CLOCK_TRIP_US + 1), Some((999_500, 2_000)));
    // A PC whose clock is behind the phone's.
    let mut behind = ClockEstimate::default();
    assert_eq!(behind.add(9_000_000_000, 4_000, 9_000_000_400), Some((-8_999_996_200, 400)));
    // Only the last few count: the old fast one ages out.
    for i in 0..CLOCK_SAMPLES as u64 {
        clock.add(10_000_000 + i, 11_000_000 + i + 2_500, 10_000_000 + i + 5_000);
    }
    assert_eq!(clock.add(20_000_000, 21_002_500, 20_005_000), Some((1_000_000, 5_000)));
    assert_eq!(clock.samples.len(), CLOCK_SAMPLES);
}

#[test]
fn the_monotonic_clock_goes_forward_in_microseconds() {
    let first = monotonic_us();
    std::thread::sleep(ms(2));
    let second = monotonic_us();
    assert!(first > 0 && second >= first + 2_000, "{first} {second}");
}
