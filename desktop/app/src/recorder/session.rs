// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of a recording, and what each event does in them. Only the
//! rules: `control` carries them out.

/// Where a recording is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Phase {
    #[default]
    Idle,
    /// The desktop asks which screen, and the encoder is made ready.
    Arming,
    /// This many seconds to go.
    Countdown(u8),
    Recording,
    Paused {
        /// By the lock screen, not the user.
        locked: bool,
    },
    Saving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// The screen is there and everything is ready.
    Ready,
    /// It can't be recorded, or the user chose no screen.
    Refused,
    /// A second of the countdown passed.
    Second,
    Pause,
    Resume,
    Stop,
    /// Throw it away.
    Cancel,
    /// Throw it away and count down again.
    Restart,
    /// The PC was locked.
    Locked,
    /// The screen went away: its sharing was ended, or its monitor unplugged.
    ScreenGone,
    /// The disk is almost full.
    NoRoom,
    /// The file, the picture or the sound can't be written.
    Broken,
    Saved,
}

/// What to do, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    /// Open a file and have everything run, without recording yet.
    Prepare,
    /// The first moment of the recording.
    Begin,
    Pause,
    Resume,
    /// End the file and keep it.
    Save,
    /// End the file and delete it.
    Discard,
    /// Let the screen and the microphone go.
    Release,
}

/// `event` in `phase`: the phase after it and what to do. `countdown` is how
/// many seconds are counted before recording.
pub(crate) fn step(phase: Phase, event: Event, countdown: u8) -> (Phase, &'static [Act]) {
    use Act as A;
    use Event as E;
    use Phase as P;
    let begin = |throw_away: bool| match (countdown, throw_away) {
        (0, false) => (P::Recording, [A::Prepare, A::Begin].as_slice()),
        (0, true) => (P::Recording, [A::Discard, A::Prepare, A::Begin].as_slice()),
        (seconds, false) => (P::Countdown(seconds), [A::Prepare].as_slice()),
        (seconds, true) => (P::Countdown(seconds), [A::Discard, A::Prepare].as_slice()),
    };
    match (phase, event) {
        (P::Idle, _) => (P::Idle, &[]),

        (P::Arming, E::Ready) => begin(false),
        (P::Arming, E::Refused | E::Stop | E::Cancel | E::Locked | E::ScreenGone | E::NoRoom | E::Broken) => {
            (P::Idle, &[A::Release])
        }

        (P::Countdown(left), E::Second) if left > 1 => (P::Countdown(left - 1), &[]),
        (P::Countdown(_), E::Second) => (P::Recording, &[A::Begin]),
        // Nothing is recorded yet, so there's nothing to keep.
        (P::Countdown(_), E::Stop | E::Cancel | E::Locked | E::ScreenGone | E::NoRoom | E::Broken) => {
            (P::Idle, &[A::Discard, A::Release])
        }

        (P::Recording, E::Pause) => (P::Paused { locked: false }, &[A::Pause]),
        (P::Recording, E::Locked) => (P::Paused { locked: true }, &[A::Pause]),
        (P::Paused { .. }, E::Resume) => (P::Recording, &[A::Resume]),
        (P::Paused { .. }, E::Locked) => (P::Paused { locked: true }, &[]),

        (P::Countdown(_) | P::Recording | P::Paused { .. }, E::Restart) => begin(true),
        (P::Recording | P::Paused { .. }, E::Cancel) => (P::Idle, &[A::Discard, A::Release]),
        (P::Recording | P::Paused { .. }, E::Stop | E::ScreenGone | E::NoRoom | E::Broken) => {
            (P::Saving, &[A::Save])
        }

        (P::Saving, E::Saved) => (P::Idle, &[A::Release]),

        // Too late, or twice.
        (same, _) => (same, &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENTS: [Event; 13] = [
        Event::Ready,
        Event::Refused,
        Event::Second,
        Event::Pause,
        Event::Resume,
        Event::Stop,
        Event::Cancel,
        Event::Restart,
        Event::Locked,
        Event::ScreenGone,
        Event::NoRoom,
        Event::Broken,
        Event::Saved,
    ];

    /// What a run leaves open: a file, whether it's recording, the screen.
    #[derive(Debug, Default, PartialEq)]
    struct World {
        file: bool,
        recording: bool,
        screen: bool,
    }

    impl World {
        fn act(&mut self, act: Act) {
            match act {
                Act::Prepare => {
                    assert!(!self.file && self.screen, "one file at a time, with a screen to fill it");
                    self.file = true;
                }
                Act::Begin | Act::Resume => {
                    assert!(self.file && !self.recording);
                    self.recording = true;
                }
                Act::Pause => {
                    assert!(self.recording);
                    self.recording = false;
                }
                Act::Save | Act::Discard => {
                    assert!(self.file);
                    *self = World { screen: self.screen, ..World::default() };
                }
                Act::Release => {
                    assert!(!self.file, "the file is dealt with first");
                    self.screen = false;
                }
            }
        }
    }

    fn run(countdown: u8, events: &[Event]) -> Phase {
        events.iter().fold(Phase::Arming, |phase, event| step(phase, *event, countdown).0)
    }

    #[test]
    fn a_recording_from_start_to_file() {
        use Event::*;
        assert_eq!(run(3, &[Ready]), Phase::Countdown(3));
        assert_eq!(run(3, &[Ready, Second, Second]), Phase::Countdown(1));
        assert_eq!(run(3, &[Ready, Second, Second, Second]), Phase::Recording);
        assert_eq!(run(0, &[Ready]), Phase::Recording);
        assert_eq!(run(0, &[Ready, Pause, Resume, Stop]), Phase::Saving);
        assert_eq!(run(0, &[Ready, Pause, Resume, Stop, Saved]), Phase::Idle);
    }

    #[test]
    fn a_lock_pauses_and_never_records_on() {
        use Event::*;
        assert_eq!(run(0, &[Ready, Locked]), Phase::Paused { locked: true });
        assert_eq!(run(0, &[Ready, Pause, Locked]), Phase::Paused { locked: true });
        assert_eq!(run(3, &[Ready, Locked]), Phase::Idle, "nothing recorded yet");
        assert_eq!(run(3, &[Locked]), Phase::Idle);
    }

    #[test]
    fn whatever_ends_a_recording_keeps_it() {
        use Event::*;
        for end in [Stop, ScreenGone, NoRoom, Broken] {
            assert_eq!(step(Phase::Recording, end, 3), (Phase::Saving, [Act::Save].as_slice()));
            let paused = Phase::Paused { locked: false };
            assert_eq!(step(paused, end, 3), (Phase::Saving, [Act::Save].as_slice()));
        }
        assert_eq!(step(Phase::Recording, Cancel, 3).1, [Act::Discard, Act::Release]);
    }

    #[test]
    fn no_order_of_events_leaves_anything_open() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for countdown in [0, 1, 3] {
            for _ in 0..20_000 {
                let mut world = World { screen: true, ..World::default() };
                let mut phase = Phase::Arming;
                for _ in 0..24 {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let event = EVENTS[(seed % EVENTS.len() as u64) as usize];
                    let (next, acts) = step(phase, event, countdown);
                    acts.iter().for_each(|act| world.act(*act));
                    phase = next;
                    assert_eq!(world.recording, phase == Phase::Recording, "{event:?}");
                    let open = matches!(phase, Phase::Countdown(_) | Phase::Recording | Phase::Paused { .. });
                    assert_eq!(world.file, open, "{event:?}");
                    if phase == Phase::Idle {
                        assert_eq!(world, World::default(), "{event:?}");
                    }
                }
            }
        }
    }
}
