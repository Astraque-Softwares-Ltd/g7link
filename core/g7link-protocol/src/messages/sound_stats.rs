// SPDX-License-Identifier: MPL-2.0
//! What a phone says about the sound it sends to a PC (`mirror.sound_stats`,
//! `docs/protocol/mirror.md` §5.1), so poor sound can be told apart: lost on
//! the phone, held up on the way, or late on the PC. Numbers only, never the
//! sound.

use serde::{Deserialize, Serialize};

/// Offered by PCs that take a phone's figures about the sound it sends
/// (`mirror.sound_stats`).
pub const SOUND_STATS: &str = "mirror.sound.stats";
/// The most sound one packet may hold, in bytes (Android sends 1,920).
pub const MAX_SOUND_PACKET: usize = 64 * 1024;

/// `via`: how the phone gets the sound. Any other number is unknown.
pub const VIA_UNKNOWN: u8 = 0;
/// Android's playback capture.
pub const VIA_PLAYBACK: u8 = 1;
/// The Elevated helper, all of the phone's sound.
pub const VIA_HELPER_ALL: u8 = 2;
/// The Elevated helper, only what the apps in windows on the PC play.
pub const VIA_HELPER_APPS: u8 = 3;

/// Body of `mirror.sound_stats` (phone → PC). Everything counts from when the
/// sound stream opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorSoundStats {
    /// The stream ended: nothing follows.
    pub last: bool,
    pub secs: u32,
    /// `VIA_*`.
    pub via: u8,
    /// Packets captured.
    pub packets: u32,
    /// Packets that took more than 30 ms to capture, and the longest.
    pub read_gaps: u32,
    pub read_gap_max_ms: u32,
    /// The highest sample, without its sign.
    pub peak: u16,
    /// Samples at the top of the range, or next to it.
    pub full_scale: u32,
    /// Packets thrown away because too many were waiting to go out.
    pub dropped: u32,
    /// The most that waited at once.
    pub queue_max: u8,
    /// Packets that took more than 20 ms to hand to the connection, and the longest.
    pub write_slow: u32,
    pub write_max_ms: u32,
    /// Packets the connection lost, and how often it slowed down for that.
    pub lost: u32,
    pub congestion: u32,
    /// The least the connection let out before it waited for an answer, in bytes.
    pub cwnd_min: u32,
    pub rtt_min_ms: u16,
    pub rtt_max_ms: u16,
    /// It went through a relay at some point.
    pub relay: bool,
}

impl MirrorSoundStats {
    /// `via` as a word for the log.
    pub fn via_name(&self) -> &'static str {
        match self.via {
            VIA_PLAYBACK => "playback",
            VIA_HELPER_ALL => "helper-all",
            VIA_HELPER_APPS => "helper-apps",
            _ => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Envelope, messages::types};

    #[test]
    fn figures_round_trip() {
        let stats = MirrorSoundStats {
            last: true,
            secs: 93,
            via: VIA_HELPER_APPS,
            packets: 9_300,
            read_gaps: 2,
            read_gap_max_ms: 45,
            peak: 32_768,
            full_scale: 7,
            dropped: 3,
            queue_max: 24,
            write_slow: 1,
            write_max_ms: 31,
            lost: 4,
            congestion: 2,
            cwnd_min: 14_520,
            rtt_min_ms: 2,
            rtt_max_ms: 120,
            relay: true,
        };
        let sent = Envelope::new(types::MIRROR_SOUND_STATS, &stats).unwrap().to_cbor();
        assert_eq!(Envelope::from_cbor(&sent).unwrap().body::<MirrorSoundStats>().unwrap(), stats);
    }

    #[test]
    fn newer_and_older_phones_figures_read_too() {
        #[derive(Serialize)]
        struct Newer {
            packets: u32,
            mood: &'static str,
        }
        let newer = Envelope::new(types::MIRROR_SOUND_STATS, &Newer { packets: 5, mood: "fine" }).unwrap();
        let read: MirrorSoundStats = Envelope::from_cbor(&newer.to_cbor()).unwrap().body().unwrap();
        assert_eq!(read, MirrorSoundStats { packets: 5, ..MirrorSoundStats::default() });

        #[derive(Serialize)]
        struct Nothing {}
        let nothing = Envelope::new(types::MIRROR_SOUND_STATS, &Nothing {}).unwrap();
        let read: MirrorSoundStats = Envelope::from_cbor(&nothing.to_cbor()).unwrap().body().unwrap();
        assert_eq!(read, MirrorSoundStats::default());
    }

    #[test]
    fn a_way_of_capturing_this_build_does_not_know_is_unknown() {
        let name = |via| MirrorSoundStats { via, ..MirrorSoundStats::default() }.via_name();
        assert_eq!(name(VIA_PLAYBACK), "playback");
        assert_eq!(name(VIA_HELPER_ALL), "helper-all");
        assert_eq!(name(VIA_HELPER_APPS), "helper-apps");
        assert_eq!(name(VIA_UNKNOWN), "unknown");
        assert_eq!(name(200), "unknown");
    }
}
