// SPDX-License-Identifier: GPL-3.0-or-later
//! A tone sent through the buffer on one schedule or another, by a clock of the
//! tests' own. Nothing is played.

use std::iter::Peekable;

use super::super::figures::{Backend, PlayFigures};
use super::*;

/// Frames in a packet, and in a turn.
const FRAMES: u64 = 480;
/// The tone moves by at most 943 from one sample to the next. Fading adds a
/// little to that; anything that breaks off, thousands.
const STEP_MAX: i32 = 1_100;

/// 440 Hz at half scale, which comes around every 1,200 frames.
struct Tone(Vec<i16>);

impl Tone {
    fn new() -> Tone {
        let turn = std::f64::consts::TAU * 440.0 / 48_000.0;
        Tone((0..1_200).map(|i| (16_384.0 * (turn * f64::from(i)).sin()).round() as i16).collect())
    }

    fn at(&self, frame: u64) -> i16 {
        self.0[(frame % 1_200) as usize]
    }

    fn pcm(&self, from: u64, frames: u64, channels: usize) -> Vec<u8> {
        (from..from + frames)
            .flat_map(|frame| std::iter::repeat_n(self.at(frame).to_le_bytes(), channels))
            .flatten()
            .collect()
    }
}

struct Packet {
    at_us: u64,
    time_us: u64,
    pcm: Vec<u8>,
}

/// 10 ms packets of the tone without end, each arriving when `at_us` says for
/// the time it's due.
fn packets(tone: &Tone, channels: usize, at_us: impl Fn(u64) -> u64) -> impl Iterator<Item = Packet> {
    (0..).map(move |packet: u64| Packet {
        at_us: at_us((packet + 1) * 10_000),
        time_us: packet * 10_000,
        pcm: tone.pcm(packet * FRAMES, FRAMES, channels),
    })
}

/// Nothing arrives for some time from each start, and then all of it (ms).
fn waits(starts: impl Iterator<Item = u64> + Clone, length: u64) -> impl Fn(u64) -> u64 {
    move |due_us| {
        let ends = |start: u64| (start + length) * 1_000;
        starts.clone().find(|start| (start * 1_000 + 1..ends(*start)).contains(&due_us)).map_or(due_us, ends)
    }
}

/// Plays, and listens to what comes out.
struct Listener {
    deck: Deck,
    now_ms: u64,
    pcm: Vec<u8>,
    /// The left channel, in the last [`play`](Self::play).
    heard: Vec<i16>,
    last: i16,
    /// The largest step from one sample to the next.
    step: i32,
}

impl Listener {
    fn new(channels: u16) -> Listener {
        let pcm = vec![0; FRAMES as usize * usize::from(channels) * 2];
        Listener {
            deck: Deck::new(48_000, channels, START_MS),
            now_ms: 0,
            pcm,
            heard: Vec::new(),
            last: 0,
            step: 0,
        }
    }

    fn play(&mut self, packets: &mut Peekable<impl Iterator<Item = Packet>>, until_ms: u64) {
        self.heard.clear();
        while self.now_ms < until_ms {
            while let Some(packet) = packets.next_if(|packet| packet.at_us <= self.now_ms * 1_000) {
                self.deck.arrived(packet.at_us, packet.time_us, false, &packet.pcm);
            }
            if !self.deck.turn(self.now_ms, false, &mut self.pcm) {
                self.pcm.fill(0);
            }
            self.listen();
            self.now_ms += 10;
        }
    }

    /// Plays as the thread does, whose turns stop while there's nothing to
    /// play. When each of them was (µs), and whether something played.
    fn play_and_wait(
        &mut self,
        packets: &mut Peekable<impl Iterator<Item = Packet>>,
        until_us: u64,
    ) -> Vec<(u64, bool)> {
        let begin = Instant::now();
        let at = |us: u64| begin + Duration::from_micros(us);
        let mut turns = Vec::new();
        let mut now_us = 0;
        let mut pace = Pace::new(begin);
        while now_us < until_us {
            assert_eq!(pace.late(at(now_us)), Duration::ZERO);
            while let Some(packet) = packets.next_if(|packet| packet.at_us <= now_us) {
                self.deck.arrived(packet.at_us, packet.time_us, false, &packet.pcm);
            }
            let playing = self.deck.turn(now_us / 1_000, false, &mut self.pcm);
            turns.push((now_us, playing));
            if playing {
                self.listen();
                now_us += pace.rest(at(now_us)).as_micros() as u64;
            } else {
                let idle_until = now_us + IDLE.as_micros() as u64;
                now_us = packets.peek().map_or(idle_until, |packet| packet.at_us.min(idle_until));
                pace.start_over(at(now_us));
            }
        }
        turns
    }

    fn listen(&mut self) {
        for frame in self.pcm.chunks_exact(self.deck.buffer.channels * 2) {
            let sample = i16::from_le_bytes([frame[0], frame[1]]);
            self.step = self.step.max((i32::from(sample) - i32::from(self.last)).abs());
            self.last = sample;
            self.heard.push(sample);
        }
    }

    fn level_ms(&self) -> usize {
        self.deck.buffer.level() / 48
    }

    fn figures(&self) -> PlayFigures {
        self.deck.meter.figures(Duration::from_millis(self.now_ms), Backend::None, 0, 0)
    }
}

#[test]
fn sound_that_comes_on_time_plays_as_it_is() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    listener.play(&mut packets(&tone, 2, |due| due).peekable(), 60_000);
    let figures = listener.figures();
    assert_eq!((figures.underruns, figures.underruns_quiet, figures.trims), (0, 0, 0));
    assert_eq!((figures.stretched, figures.squeezed), (0, 0));
    assert_eq!((figures.level_min_ms, figures.level_avg_ms, figures.level_max_ms), (40, 40, 40));
    assert!(listener.step < STEP_MAX, "{}", listener.step);
    // It starts at 40 ms, and is the same sound once it has faded in.
    let starts = 4 * FRAMES as usize;
    assert!(listener.heard[..starts].iter().all(|sample| *sample == 0));
    for (at, heard) in listener.heard.iter().enumerate().skip(starts + 240) {
        assert_eq!(*heard, tone.at((at - starts) as u64), "frame {at}");
    }
}

#[test]
fn the_same_wait_is_heard_only_once() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    let mut packets = packets(&tone, 2, waits([1_000, 6_120].into_iter(), 120)).peekable();
    listener.play(&mut packets, 6_000);
    let first = listener.figures();
    assert_eq!((first.underruns, first.silence_ms), (1, 80));
    assert_eq!((first.gaps, first.gap_max_ms, first.hold_max_ms), ([1, 1, 0, 0, 0], 120, 140));
    listener.play(&mut packets, 12_000);
    let second = listener.figures();
    assert_eq!((second.underruns, second.silence_ms, second.trims), (1, 80, 0));
    assert_eq!(second.gaps, [2, 2, 0, 0, 0]);
    assert!(listener.step < STEP_MAX, "{}", listener.step);
}

#[test]
fn a_phone_that_sends_in_bursts_plays_through() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    let bursts = waits((300..30_000).step_by(300), 100);
    listener.play(&mut packets(&tone, 2, bursts).peekable(), 30_000);
    let figures = listener.figures();
    assert_eq!((figures.underruns, figures.trims), (1, 0), "only the first one");
    assert!(listener.step < STEP_MAX, "{}", listener.step);
}

/// 200 millionths fast or slow: 120 ms in ten minutes, or 5,760 frames.
#[test]
fn clocks_that_drift_apart_are_followed() {
    let tone = Tone::new();
    for fast in [true, false] {
        let mut listener = Listener::new(1);
        let millionths = if fast { 999_800 } else { 1_000_200 };
        let drifting = move |due_us: u64| due_us * millionths / 1_000_000;
        let mut packets = packets(&tone, 1, drifting).peekable();
        for until_ms in (10_000..=600_000).step_by(10_000) {
            listener.play(&mut packets, until_ms);
        }
        let figures = listener.figures();
        assert_eq!((figures.underruns, figures.trims, figures.hold_max_ms), (0, 0, 40));
        let (followed, other) = match fast {
            true => (figures.squeezed, figures.stretched),
            false => (figures.stretched, figures.squeezed),
        };
        // All of it but the 20 ms the level may be off.
        assert!((4_760..=5_760).contains(&followed), "{followed}");
        assert_eq!(other, 0);
        assert!(figures.level_min_ms >= 20 && figures.level_max_ms <= 60, "{figures:?}");
        assert!(listener.step < STEP_MAX, "{}", listener.step);
    }
}

#[test]
fn too_much_at_once_is_cut_without_a_click() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    // 400 ms in one packet, 10 ms after the hundredth.
    let burst = Packet { at_us: 1_010_000, time_us: 1_000_000, pcm: tone.pcm(100 * FRAMES, 40 * FRAMES, 2) };
    let after = packets(&tone, 2, |due| due.saturating_sub(390_000)).skip(140);
    let mut packets = packets(&tone, 2, |due| due).take(100).chain([burst]).chain(after).peekable();
    listener.play(&mut packets, 2_000);
    let figures = listener.figures();
    assert_eq!((figures.trims, figures.trimmed_ms, figures.underruns), (1, 350, 0));
    assert_eq!(figures.level_max_ms, 80);
    assert!(listener.step < STEP_MAX, "{}", listener.step);
}

#[test]
fn a_wait_long_ago_leaves_no_delay() {
    let tone = Tone::new();
    let mut listener = Listener::new(1);
    let mut packets = packets(&tone, 1, waits([1_000].into_iter(), 120)).peekable();
    listener.play(&mut packets, 100_000);
    assert!(listener.level_ms() > 100, "it could come again: {}", listener.level_ms());
    listener.play(&mut packets, 220_000);
    assert!(listener.level_ms() < 70, "{}", listener.level_ms());
    let figures = listener.figures();
    assert_eq!((figures.underruns, figures.trims), (1, 0));
    assert!(listener.step < STEP_MAX, "{}", listener.step);
}

/// A second of sound, a minute of none, and sound again at some odd moment.
#[test]
fn turns_stop_while_nothing_plays() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    let with_a_break = |due_us: u64| if due_us <= 1_000_000 { due_us } else { due_us + 60_003_700 };
    let mut packets = packets(&tone, 2, with_a_break).peekable();
    let turns = listener.play_and_wait(&mut packets, 62_000_000);
    // Once a second in the break.
    let looks = turns.iter().filter(|(at, _)| (1_050_000..61_000_000).contains(at));
    assert_eq!(looks.count(), 60);
    // Then from the packet that makes 40 ms on, one every 10 ms and none at once.
    let again: Vec<u64> =
        turns.iter().filter(|(at, playing)| *playing && *at > 2_000_000).map(|(at, _)| *at).collect();
    assert_eq!(again[0], 61_043_700);
    assert!(again.windows(2).all(|two| two[1] - two[0] == 10_000), "{again:?}");
    let figures = listener.figures();
    // From 1,040 ms on.
    assert_eq!((figures.underruns, figures.silence_ms), (1, 60_003));
    assert_eq!((figures.trims, figures.hold_max_ms, figures.level_max_ms), (0, 40, 40));
    assert!(listener.step < STEP_MAX, "{}", listener.step);
}

#[test]
fn late_turns_catch_up_unless_they_are_far_behind() {
    let begin = Instant::now();
    let ms = Duration::from_millis;
    let mut pace = Pace::new(begin);
    assert_eq!(pace.rest(begin + ms(3)), ms(7));
    assert_eq!(pace.late(begin + ms(12)), ms(2));
    // It took until 35: the ones of 20 and 30 follow at once.
    assert_eq!(pace.rest(begin + ms(35)), ms(0));
    assert_eq!(pace.late(begin + ms(35)), ms(15));
    assert_eq!(pace.rest(begin + ms(36)), ms(0));
    assert_eq!(pace.late(begin + ms(36)), ms(6));
    assert_eq!(pace.rest(begin + ms(37)), ms(3));
    // Until 120: the one of 50 is 70 late, and the next one comes 10 after it.
    assert_eq!(pace.rest(begin + ms(120)), ms(0));
    assert_eq!(pace.late(begin + ms(120)), ms(70));
    assert_eq!(pace.rest(begin + ms(121)), ms(9));
    pace.start_over(begin + ms(5_000));
    assert_eq!(pace.late(begin + ms(5_000)), ms(0));
    assert_eq!(pace.rest(begin + ms(5_001)), ms(9));
}

#[test]
fn stopping_fades_out() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    assert!(!listener.deck.stop(&mut listener.pcm), "nothing plays yet");
    listener.play(&mut packets(&tone, 2, |due| due).peekable(), 1_000);
    assert!(listener.deck.stop(&mut listener.pcm));
    listener.listen();
    assert_eq!(listener.heard.last(), Some(&0));
    assert!(listener.step < STEP_MAX, "{}", listener.step);
    assert!(!listener.deck.stop(&mut listener.pcm), "once");
}

#[test]
fn a_program_started_again_starts_from_silence() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    let mut packets = packets(&tone, 2, |due| due).peekable();
    listener.play(&mut packets, 1_000);
    listener.deck.restarted();
    listener.last = 0;
    listener.play(&mut packets, 1_100);
    assert!(listener.step < STEP_MAX, "{}", listener.step);
    assert_eq!(listener.figures().restarts, 1);
}

/// A second on time, 300 ms of nothing, and on time again.
#[test]
fn every_figure_is_what_happened() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    listener.play(&mut packets(&tone, 2, waits([1_000].into_iter(), 300)).peekable(), 2_010);
    let meter = &mut listener.deck.meter;
    meter.wrote(Duration::from_millis(25), Duration::from_millis(3));
    meter.piped(3_840);
    meter.piped(1_920);
    meter.restarted();
    let figures = meter.figures(Duration::from_millis(2_010), Backend::Pacat, 6, 7);
    let expected = PlayFigures {
        secs: 2,
        rate: 48_000,
        channels: 2,
        backend: Backend::Pacat,
        packets: 200,
        bytes: 200 * 1_920,
        refused: 6,
        cut: 7,
        gaps: [1, 1, 1, 1, 0],
        gap_max_ms: 300,
        // The first of the 30 packets was due 290 ms before it came.
        lag_max_ms: 290,
        src_short_ms: 0,
        // 97 turns at 40 ms, four that emptied it, 71 at 160 ms.
        level_min_ms: 0,
        level_avg_ms: 88,
        level_max_ms: 160,
        hold_max_ms: 160,
        // From 1,040 to 1,300 ms.
        underruns: 1,
        silence_ms: 260,
        underruns_quiet: 0,
        // 300 ms came at once.
        trims: 1,
        trimmed_ms: 140,
        stretched: 0,
        squeezed: 0,
        late: [1, 1, 0],
        late_max_ms: 25,
        write_max_ms: 3,
        pipe_max_ms: 20,
        restarts: 1,
    };
    assert_eq!(figures, expected);
}

#[test]
fn odd_packets_do_no_harm() {
    let mut deck = Deck::new(48_000, 2, START_MS);
    let mut out = vec![0; 1_920];
    for (packet, length) in [0, 1, 3, 1_919, 0, 7, 1_921].into_iter().cycle().take(700).enumerate() {
        deck.arrived(packet as u64 * 1_000, 0, false, &vec![1; length]);
        deck.turn(packet as u64, false, &mut out);
    }
    // Seconds of sound before the next turn.
    for _ in 0..100 {
        deck.arrived(1_000_000, 0, false, &vec![1; 48_000 * 4]);
        assert!(deck.buffer.level() <= 48_000);
    }
    assert!(deck.turn(1_000, false, &mut out));
    assert!(deck.buffer.level() < 48 * TRIM_OVER_MS as usize);
}

/// While its apps are quiet, the phone's helper makes silence 5 % too slowly.
#[test]
fn an_app_that_is_quiet_is_no_fault() {
    let tone = Tone::new();
    let mut listener = Listener::new(2);
    let quiet = (1..=476).map(|packet| {
        let now_us = packet * 10_500;
        Packet { at_us: now_us, time_us: now_us, pcm: vec![0; 1_920] }
    });
    let sound = (0..).map(|packet| {
        let now_us = 476 * 10_500 + (packet + 1) * 10_000;
        Packet { at_us: now_us, time_us: now_us, pcm: tone.pcm(packet * FRAMES, FRAMES, 2) }
    });
    listener.play(&mut quiet.chain(sound).peekable(), 14_500);
    let figures = listener.figures();
    assert!(figures.underruns_quiet > 0);
    assert_eq!((figures.underruns, figures.silence_ms, figures.src_short_ms), (0, 0, 0));
    assert!(listener.step < STEP_MAX, "{}", listener.step);
}

#[test]
fn what_is_held_follows_the_last_two_minutes() {
    let mut hold = Hold::new(START_MS);
    hold.waited(15);
    assert_eq!(hold.ms, 40);
    hold.waited(70);
    assert_eq!(hold.ms, 90, "at once");
    hold.waited(5_000);
    assert_eq!(hold.ms, 90, "it had stopped");
    hold.waited(400);
    assert_eq!(hold.ms, 160, "at most");
    hold.at(15_000);
    hold.waited(50);
    hold.at(129_990);
    assert_eq!(hold.ms, 160);
    hold.at(130_000);
    assert_eq!(hold.ms, 70, "the wait after it");
    hold.at(140_000);
    assert_eq!(hold.ms, 40);
    // What the last player held counts as a wait at the start.
    let mut hold = Hold::new(120);
    assert_eq!(hold.ms, 120);
    hold.at(129_990);
    assert_eq!(hold.ms, 120);
    hold.at(130_000);
    assert_eq!(hold.ms, 40);
}
