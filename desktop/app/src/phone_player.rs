// SPDX-License-Identifier: GPL-3.0-or-later
//! The player of one of a phone's sound streams. The phone says the format,
//! and may say it again or change it, but not make this PC start one player
//! after another.

use std::time::{Duration, Instant};

use g7link_core::{DeviceId, MirrorAudioConfig};

use crate::{sound_figures::report_for, sys::audio_out::Player};

/// A changed format starts a player at most this often.
const START_EVERY: Duration = Duration::from_secs(1);

/// Rate and channels.
type Format = (u32, u8);

/// Which format to start a player for, and when.
#[derive(Debug, Default)]
struct Formats {
    /// The last one the phone said.
    said: Option<Format>,
    /// The one there's a player for.
    playing: Option<Format>,
    started: Option<Instant>,
}

impl Formats {
    /// Whether the format changed, so that what plays must end.
    fn say(&mut self, format: Format) -> bool {
        self.said = Some(format);
        if self.playing == self.said {
            return false;
        }
        self.playing.take().is_some()
    }

    /// The format to start a player for now, if it's time.
    fn due(&mut self) -> Option<Format> {
        if self.playing == self.said {
            return None;
        }
        self.due_at(Instant::now())
    }

    fn due_at(&mut self, now: Instant) -> Option<Format> {
        let format = self.said.filter(|said| self.playing != Some(*said))?;
        if self.started.is_some_and(|at| now.saturating_duration_since(at) < START_EVERY) {
            return None;
        }
        self.playing = Some(format);
        self.started = Some(now);
        Some(format)
    }

    /// Nothing plays until the phone says a format again.
    fn forget(&mut self) {
        self.said = None;
        self.playing = None;
    }
}

#[derive(Debug)]
pub struct PhonePlayer {
    device: DeviceId,
    /// Which sound it is, for the log.
    label: &'static str,
    formats: Formats,
    player: Option<Player>,
}

impl PhonePlayer {
    pub fn new(label: &'static str, device: DeviceId) -> PhonePlayer {
        PhonePlayer { device, label, formats: Formats::default(), player: None }
    }

    /// The phone says what its sound is like. The same as before goes on in the
    /// same player. Whether its sound can be heard here.
    pub fn format(&mut self, config: &MirrorAudioConfig) -> bool {
        if self.formats.say((config.rate, config.channels)) {
            self.player = None;
        }
        self.start_if_due();
        // One that waits its turn will be heard too.
        self.formats.said.is_some()
    }

    pub fn sound(&mut self, time_us: u64, data: Vec<u8>) {
        self.start_if_due();
        if let Some(player) = &self.player {
            player.push_at(time_us, data);
        }
    }

    /// Sound came while it's muted here.
    pub fn muted(&mut self) {
        if let Some(player) = &self.player {
            player.leave_out();
        }
    }

    pub fn end(&mut self) {
        self.formats.forget();
        self.player = None;
    }

    fn start_if_due(&mut self) {
        let Some((rate, channels)) = self.formats.due() else { return };
        let report = report_for(self.label, self.device);
        match Player::start_reporting(rate, u16::from(channels), report) {
            Ok(player) => self.player = Some(player),
            Err(e) => {
                tracing::warn!(error = %e, "can't play the phone's sound");
                self.formats.forget();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CD: Format = (44_100, 2);
    const PHONE: Format = (48_000, 2);

    #[test]
    fn the_same_format_keeps_the_player() {
        let start = Instant::now();
        let mut formats = Formats::default();
        let mut started = 0;
        for packet in 0..50 {
            assert!(!formats.say(PHONE));
            started += u32::from(formats.due_at(start + Duration::from_millis(packet * 100)).is_some());
        }
        assert_eq!(started, 1);
    }

    #[test]
    fn a_format_that_keeps_changing_starts_a_player_once_a_second() {
        let start = Instant::now();
        let mut formats = Formats::default();
        let mut started = Vec::new();
        for ms in 0..5_000 {
            formats.say(if ms % 2 == 0 { PHONE } else { CD });
            if formats.due_at(start + Duration::from_millis(ms)).is_some() {
                started.push(ms);
            }
        }
        assert_eq!(started, [0, 1_000, 2_000, 3_000, 4_000]);
    }

    #[test]
    fn a_changed_format_waits_its_turn_and_isnt_forgotten() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut formats = Formats::default();
        formats.say(PHONE);
        assert_eq!(formats.due_at(at(0)), Some(PHONE));
        assert!(formats.say(CD), "what played ends");
        assert_eq!(formats.due_at(at(10)), None);
        assert_eq!(formats.due_at(at(999)), None);
        assert_eq!(formats.due_at(at(1_000)), Some(CD));
        assert_eq!(formats.due_at(at(5_000)), None);
        // It ended, and starts again only when the phone says a format.
        formats.forget();
        assert_eq!(formats.due_at(at(9_000)), None);
        assert!(!formats.say(CD));
        assert_eq!(formats.due_at(at(9_001)), Some(CD));
    }
}
