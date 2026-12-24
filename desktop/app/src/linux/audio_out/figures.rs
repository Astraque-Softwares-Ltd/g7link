// SPDX-License-Identifier: GPL-3.0-or-later
//! Counting how a phone's sound plays, to tell from the log what went wrong
//! when it sounded poor: late packets, sound lost before it was sent, or this
//! PC. Numbers only, in fixed space, and none of the sound.

use std::{fmt, time::Duration};

use super::media::{TURN_MS, Turn};

/// Waits for a packet longer than each of these are counted.
pub const GAPS_MS: [u64; 5] = [30, 60, 120, 250, 500];
/// Writes that began later than each of these are counted.
pub const LATE_MS: [u64; 3] = [10, 20, 50];

/// The most a phone's clock counts for: it can say anything.
const LAG_MAX_MS: i64 = 10_000;
/// Bad playing is said at most this often, and this many times.
const REPORT_EVERY_MS: u64 = 60_000;
const REPORTS_MAX: u32 = 20;

/// The program that plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    #[default]
    None,
    Pacat,
    PwPlay,
    Aplay,
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Backend::None => "none",
            Backend::Pacat => "pacat",
            Backend::PwPlay => "pw-play",
            Backend::Aplay => "aplay",
        })
    }
}

/// Why it's told how playing went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportWhy {
    /// It was poor in the last ten seconds.
    Bad,
    /// It's over.
    Ended,
}

/// How a phone's sound played, since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayFigures {
    pub secs: u32,
    pub rate: u32,
    pub channels: u16,
    pub backend: Backend,
    pub packets: u32,
    pub bytes: u64,
    /// Packets the player's thread was too busy to take.
    pub refused: u32,
    /// Packets longer than a second, shortened.
    pub cut: u32,
    /// Waits for a packet by [`GAPS_MS`], and the longest.
    pub gaps: [u32; 5],
    pub gap_max_ms: u32,
    /// The furthest a packet was behind the fastest one of the last minute, by
    /// the phone's clock.
    pub lag_max_ms: u32,
    /// Sound that was missing before it was sent: the phone's clock went on
    /// this much further than its sound.
    pub src_short_ms: u32,
    /// The buffer before each write, and the most it was asked to hold.
    pub level_min_ms: u32,
    pub level_avg_ms: u32,
    pub level_max_ms: u32,
    pub hold_max_ms: u32,
    /// Times it ran dry while there was sound, and how much silence that made.
    pub underruns: u32,
    pub silence_ms: u32,
    /// Times it ran dry while what played was silence.
    pub underruns_quiet: u32,
    /// Times old sound was given up for being too far behind, and how much.
    pub trims: u32,
    pub trimmed_ms: u32,
    /// Frames added and taken out to keep the level.
    pub stretched: u32,
    pub squeezed: u32,
    /// Writes that began late by [`LATE_MS`], and the latest.
    pub late: [u32; 3],
    pub late_max_ms: u32,
    /// The longest a write took, and the most sound seen waiting in the pipe.
    pub write_max_ms: u32,
    pub pipe_max_ms: u32,
    /// Times the program was started again.
    pub restarts: u32,
}

/// Counts while it plays. Nothing here waits or allocates.
#[derive(Debug)]
pub(super) struct Meter {
    /// What needs no more than counting.
    counted: PlayFigures,
    last_arrival_us: Option<u64>,
    lag: Lag,
    short: Short,
    /// In frames.
    level_min: Option<usize>,
    level_max: usize,
    level_sum: u64,
    levels: u64,
    silence: u64,
    trimmed: u64,
    /// The last full turn had sound in it, not only silence.
    sounding: bool,
    /// It ran dry while there was sound, and hasn't started again: the silence
    /// is counted up to here.
    silent_to_ms: Option<u64>,
    /// [`Marks`] of the last ten seconds.
    marks: [Marks; 10],
    next_mark: usize,
    reports: u32,
    reported_ms: Option<u64>,
}

/// What tells whether the last ten seconds were bad.
#[derive(Debug, Clone, Copy, Default)]
struct Marks {
    underruns: u32,
    silence_ms: u32,
    trims: u32,
    late: u32,
    src_short_ms: u32,
}

impl Meter {
    pub(super) fn new(rate: u32, channels: u16) -> Meter {
        Meter {
            counted: PlayFigures { rate, channels, ..PlayFigures::default() },
            last_arrival_us: None,
            lag: Lag::default(),
            short: Short::default(),
            level_min: None,
            level_max: 0,
            level_sum: 0,
            levels: 0,
            silence: 0,
            trimmed: 0,
            sounding: false,
            silent_to_ms: None,
            marks: [Marks::default(); 10],
            next_mark: 0,
            reports: 0,
            reported_ms: None,
        }
    }

    fn frame_bytes(&self) -> usize {
        usize::from(self.counted.channels) * 2
    }

    fn ms(&self, frames: u64) -> u32 {
        fit(frames * 1_000 / u64::from(self.counted.rate))
    }

    /// A packet arrived. How long it was waited for, unless it's the first or
    /// follows sound that was left out here.
    pub(super) fn arrived(&mut self, at_us: u64, time_us: u64, after_mute: bool, data: &[u8]) -> Option<u64> {
        self.counted.packets = self.counted.packets.saturating_add(1);
        self.counted.bytes = self.counted.bytes.saturating_add(data.len() as u64);
        self.lag.arrived(at_us, time_us);
        if after_mute {
            self.short.start_over();
        }
        let frames = (data.len() / self.frame_bytes()) as u64;
        let silent = data.iter().all(|byte| *byte == 0);
        self.short.arrived(at_us, time_us, frames, u64::from(self.counted.rate), silent);

        let before = self.last_arrival_us.replace(at_us).filter(|_| !after_mute)?;
        let waited_us = at_us.saturating_sub(before);
        count_over(&mut self.counted.gaps, &GAPS_MS, waited_us);
        self.counted.gap_max_ms = self.counted.gap_max_ms.max(fit(waited_us / 1_000));
        Some(waited_us / 1_000)
    }

    /// The buffer's turn, or its look for something to play. `sound` is whether
    /// there was any but silence in what it wrote; `muted`, whether sound is
    /// being left out here.
    pub(super) fn turned(&mut self, now_ms: u64, turn: &Turn, sound: bool, muted: bool) {
        self.counted.trims += turn.trims;
        self.trimmed += turn.trimmed as u64;
        self.counted.stretched += turn.stretched;
        self.counted.squeezed += turn.squeezed;
        self.counted.hold_max_ms = self.counted.hold_max_ms.max(fit(turn.hold_ms));
        if turn.wrote {
            self.level_min = Some(self.level_min.map_or(turn.level, |least| least.min(turn.level)));
            self.level_max = self.level_max.max(turn.level);
            self.level_sum += turn.level as u64;
            self.levels += 1;
        }
        if muted {
            self.silent_to_ms = None;
        } else if let Some(to) = self.silent_to_ms {
            let more_ms = now_ms.saturating_sub(to);
            self.silence += more_ms * u64::from(self.counted.rate) / 1_000;
            self.silent_to_ms = (!turn.wrote).then_some(to + more_ms);
        }
        if !turn.dry {
            if turn.wrote {
                self.sounding = sound;
            }
        } else if self.sounding && !muted {
            self.counted.underruns += 1;
            self.silence += turn.missing as u64;
            self.silent_to_ms = Some(now_ms + TURN_MS);
        } else if !muted {
            self.counted.underruns_quiet += 1;
        }
    }

    /// A write that began `late` and took `took`.
    pub(super) fn wrote(&mut self, late: Duration, took: Duration) {
        count_over(&mut self.counted.late, &LATE_MS, late.as_micros() as u64);
        self.counted.late_max_ms = self.counted.late_max_ms.max(fit(late.as_millis() as u64));
        self.counted.write_max_ms = self.counted.write_max_ms.max(fit(took.as_millis() as u64));
    }

    /// How many bytes wait in the pipe now.
    pub(super) fn piped(&mut self, bytes: usize) {
        let ms = self.ms((bytes / self.frame_bytes()) as u64);
        self.counted.pipe_max_ms = self.counted.pipe_max_ms.max(ms);
    }

    pub(super) fn restarted(&mut self) {
        self.counted.restarts = self.counted.restarts.saturating_add(1);
    }

    /// Asked once a second: whether the last ten were bad and it's time to say so.
    pub(super) fn is_bad(&mut self, now_ms: u64) -> bool {
        let now = Marks {
            underruns: self.counted.underruns,
            silence_ms: self.ms(self.silence),
            trims: self.counted.trims,
            late: self.counted.late[1],
            src_short_ms: fit(self.short.total_ms),
        };
        let then = std::mem::replace(&mut self.marks[self.next_mark], now);
        self.next_mark = (self.next_mark + 1) % self.marks.len();
        let bad = now.underruns - then.underruns >= 2
            || now.silence_ms - then.silence_ms >= 150
            || now.trims - then.trims >= 2
            || now.late - then.late >= 3
            || now.src_short_ms - then.src_short_ms >= 30;
        let due = self.reports < REPORTS_MAX
            && self.reported_ms.is_none_or(|at| now_ms.saturating_sub(at) >= REPORT_EVERY_MS);
        if bad && due {
            self.reports += 1;
            self.reported_ms = Some(now_ms);
        }
        bad && due
    }

    pub(super) fn figures(&self, ran: Duration, backend: Backend, refused: u32, cut: u32) -> PlayFigures {
        PlayFigures {
            secs: fit(ran.as_secs()),
            backend,
            refused,
            cut,
            lag_max_ms: self.lag.most_ms,
            src_short_ms: fit(self.short.total_ms),
            level_min_ms: self.ms(self.level_min.unwrap_or(0) as u64),
            level_avg_ms: self.ms(self.level_sum / self.levels.max(1)),
            level_max_ms: self.ms(self.level_max as u64),
            silence_ms: self.ms(self.silence),
            trimmed_ms: self.ms(self.trimmed),
            ..self.counted
        }
    }
}

/// How far packets come behind the phone's own clock. The two clocks have
/// nothing in common, so only the difference to the fastest packet counts.
#[derive(Debug, Default)]
struct Lag {
    /// The least in this half minute, and in the one before.
    least: Option<i64>,
    before: Option<i64>,
    half_minute: u64,
    most_ms: u32,
}

impl Lag {
    fn arrived(&mut self, at_us: u64, time_us: u64) {
        let half_minute = at_us / 30_000_000;
        if half_minute != self.half_minute {
            self.half_minute = half_minute;
            self.before = self.least.take();
        }
        let signed = |us: u64| i64::try_from(us).unwrap_or(i64::MAX);
        let took = signed(at_us).saturating_sub(signed(time_us));
        let least = self.least.map_or(took, |least| least.min(took));
        self.least = Some(least);
        let fastest = self.before.map_or(least, |before| before.min(least));
        let lag_ms = (took.saturating_sub(fastest) / 1_000).clamp(0, LAG_MAX_MS);
        self.most_ms = self.most_ms.max(lag_ms as u32);
    }
}

/// Sound that was gone before it was sent: the phone's clock moves on with
/// each packet, and its sound should as much. A packet read late is ahead for a
/// moment, so the least of five seconds counts, which lost sound raises for good.
#[derive(Debug, Default)]
struct Short {
    /// Frames that came.
    received: u64,
    /// The least the clock was ahead in this second and in the last five.
    least_ms: Option<i64>,
    recent_ms: [Option<i64>; 5],
    second: u64,
    /// The least counted so far.
    base_ms: Option<i64>,
    /// Packets of nothing but silence in a row.
    silent: u32,
    total_ms: u64,
}

impl Short {
    fn arrived(&mut self, at_us: u64, time_us: u64, frames: u64, rate: u64, silent: bool) {
        let received_ms = (self.received * 1_000 / rate) as i64;
        self.received += frames;
        self.silent = if silent { self.silent.saturating_add(1) } else { 0 };
        // The phone's helper makes silence slower than time goes by.
        if self.silent >= 20 {
            self.start_over();
            return;
        }
        let second = at_us / 1_000_000;
        if second != self.second {
            self.second = second;
            self.second_ended();
        }
        let ahead_ms = ((time_us / 1_000) as i64).saturating_sub(received_ms);
        self.least_ms = Some(self.least_ms.map_or(ahead_ms, |least| least.min(ahead_ms)));
    }

    fn second_ended(&mut self) {
        let Some(least) = self.least_ms.take() else { return };
        self.recent_ms.rotate_right(1);
        self.recent_ms[0] = Some(least);
        let floor = self.recent_ms.iter().flatten().fold(least, |floor, ms| floor.min(*ms));
        let base = *self.base_ms.get_or_insert(floor);
        if floor > base {
            self.total_ms = self.total_ms.saturating_add(floor.saturating_sub(base) as u64);
            self.base_ms = Some(floor);
        }
    }

    /// The clock and the sound have nothing to do with each other from here on.
    fn start_over(&mut self) {
        self.least_ms = None;
        self.recent_ms = [None; 5];
        self.base_ms = None;
    }
}

/// Counts `us` for each limit it's over.
fn count_over(counts: &mut [u32], limits_ms: &[u64], us: u64) {
    for (count, limit) in counts.iter_mut().zip(limits_ms) {
        *count += u32::from(us > limit * 1_000);
    }
}

fn fit(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOUND: [u8; 1_920] = [1; 1_920];

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn figures(meter: &Meter) -> PlayFigures {
        meter.figures(ms(0), Backend::None, 0, 0)
    }

    #[test]
    fn late_writes_are_counted_by_how_late_they_were() {
        let mut meter = Meter::new(48_000, 2);
        for late in [5, 15, 25, 60] {
            meter.wrote(ms(late), ms(late / 5));
        }
        let figures = figures(&meter);
        assert_eq!((figures.late, figures.late_max_ms, figures.write_max_ms), ([3, 2, 1], 60, 12));
    }

    /// A phone's clock may say anything.
    #[test]
    fn a_senseless_clock_does_no_harm() {
        let hour = 3_600_000_000;
        for times in [
            [5 * hour, 4 * hour, hour, 0, 0],
            [0, 100 * hour, 0, 200 * hour, 10_000],
            [u64::MAX, 0, u64::MAX, 0, u64::MAX],
            [0, u64::MAX, u64::MAX - 1, 1, i64::MAX as u64],
        ] {
            let mut meter = Meter::new(48_000, 2);
            for round in 0..2_000 {
                meter.arrived(round * 40_000, times[round as usize % times.len()], false, &SOUND);
                meter.is_bad(round * 1_000);
            }
            assert!(figures(&meter).lag_max_ms <= 10_000);
        }
    }

    #[test]
    fn a_packet_behind_the_fastest_one_shows_as_lag() {
        let mut meter = Meter::new(48_000, 2);
        let offset = 7_000_000_000;
        for packet in 0..100 {
            let late = if packet == 60 { 85_000 } else { 0 };
            meter.arrived(packet * 100_000 + late, offset + packet * 100_000, false, &SOUND);
        }
        assert_eq!(figures(&meter).lag_max_ms, 85);
    }

    /// Packets of sound, but not at `lost`: the clock goes on without them.
    fn with_lost(lost: std::ops::Range<u64>, after_mute: bool) -> PlayFigures {
        let mut meter = Meter::new(48_000, 2);
        for packet in (0..1_500).filter(|packet| !lost.contains(packet)) {
            meter.arrived(packet * 10_000, packet * 10_000, after_mute && packet == lost.end, &SOUND);
        }
        figures(&meter)
    }

    #[test]
    fn sound_lost_before_it_was_sent_is_noticed() {
        assert_eq!(with_lost(0..0, false).src_short_ms, 0);
        let lost = with_lost(300..303, false);
        assert_eq!((lost.src_short_ms, lost.gap_max_ms, lost.gaps), (30, 40, [1, 0, 0, 0, 0]));
        // Left out here, it isn't lost and wasn't waited for.
        let muted = with_lost(300..500, true);
        assert_eq!((muted.src_short_ms, muted.gap_max_ms, muted.gaps), (0, 10, [0; 5]));
    }

    #[test]
    fn silence_made_too_slowly_is_not_lost_sound() {
        let mut meter = Meter::new(48_000, 2);
        let mut now_us = 0;
        for packet in 0..1_500 {
            let silent = (200..900).contains(&packet);
            now_us += if silent { 10_500 } else { 10_000 };
            meter.arrived(now_us, now_us, false, if silent { &[0; 1_920] } else { &SOUND });
        }
        assert_eq!(figures(&meter).src_short_ms, 0);
    }

    const FULL: Turn = Turn { wrote: true, level: 480, ..NOTHING };
    const DRY: Turn = Turn { wrote: true, dry: true, missing: 480, ..NOTHING };
    const NOTHING: Turn = Turn {
        wrote: false,
        level: 0,
        dry: false,
        missing: 0,
        trims: 0,
        trimmed: 0,
        stretched: 0,
        squeezed: 0,
        hold_ms: 40,
    };

    /// One turn that ran dry in the middle of sound.
    fn run_dry(meter: &mut Meter, now_ms: u64) {
        meter.turned(now_ms, &FULL, true, false);
        meter.turned(now_ms + 10, &DRY, true, false);
        meter.turned(now_ms + 20, &FULL, true, false);
    }

    #[test]
    fn bad_playing_is_said_once_a_minute_and_not_forever() {
        let mut meter = Meter::new(48_000, 2);
        let mut said = Vec::new();
        for second in 1..=3_600 {
            run_dry(&mut meter, second * 1_000 - 500);
            if meter.is_bad(second * 1_000) {
                said.push(second);
            }
        }
        assert_eq!(said.len(), 20);
        assert_eq!(said[0], 2, "one isn't bad yet");
        assert!(said.windows(2).all(|two| two[1] - two[0] == 60), "{said:?}");
    }

    #[test]
    fn what_was_bad_is_over_after_ten_seconds() {
        let mut meter = Meter::new(48_000, 2);
        assert!(!meter.is_bad(1_000));
        run_dry(&mut meter, 1_500);
        for second in 2..12 {
            assert!(!meter.is_bad(second * 1_000));
        }
        // The one before is more than ten seconds ago.
        run_dry(&mut meter, 11_500);
        assert!(!meter.is_bad(12_000));
        run_dry(&mut meter, 12_500);
        assert!(meter.is_bad(13_000));
    }

    #[test]
    fn silence_that_is_meant_is_no_fault() {
        let mut meter = Meter::new(48_000, 2);
        // Muted here.
        meter.turned(0, &FULL, true, true);
        meter.turned(10, &DRY, true, true);
        meter.turned(20, &NOTHING, false, true);
        // Heard again, once enough is there.
        meter.turned(1_000, &NOTHING, false, false);
        // Nothing was playing on the phone.
        meter.turned(1_030, &FULL, false, false);
        meter.turned(1_040, &DRY, false, false);
        meter.turned(2_050, &NOTHING, false, false);
        let quiet = figures(&meter);
        assert_eq!((quiet.underruns, quiet.underruns_quiet, quiet.silence_ms), (0, 1, 0));
        // This was a fault, until there's sound again. How often it's looked at
        // in between makes no difference.
        meter.turned(3_000, &FULL, true, false);
        meter.turned(3_010, &DRY, true, false);
        meter.turned(3_020, &NOTHING, false, false);
        meter.turned(4_020, &NOTHING, false, false);
        assert_eq!(figures(&meter).silence_ms, 1_010);
        meter.turned(4_133, &FULL, true, false);
        meter.turned(4_143, &FULL, true, false);
        let heard = figures(&meter);
        assert_eq!((heard.underruns, heard.underruns_quiet, heard.silence_ms), (1, 1, 1_123));
        // Muted while it was silent, it stops counting.
        meter.turned(4_153, &DRY, true, false);
        meter.turned(5_163, &NOTHING, false, true);
        meter.turned(6_163, &NOTHING, false, false);
        assert_eq!(figures(&meter).silence_ms, 1_133);
    }
}
