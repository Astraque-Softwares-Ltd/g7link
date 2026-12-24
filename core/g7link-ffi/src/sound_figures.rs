// SPDX-License-Identifier: MPL-2.0
//! What the app counts while it captures the phone's sound
//! (`docs/protocol/mirror.md` §5.1): numbers only, for the log here and for
//! the PC that plays the sound.

use g7link_core as core;

use crate::MirrorStream;

/// How the phone's sound is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SoundVia {
    /// Android's playback capture.
    Playback,
    /// The Elevated helper, all of the phone's sound.
    HelperAll,
    /// The Elevated helper, only what the apps in windows on the PC play.
    HelperApps,
}

/// What was counted since the capture started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct SoundCaptureFigures {
    pub via: SoundVia,
    pub packets: u32,
    /// Packets that took more than 30 ms to read, and the longest.
    pub read_gaps: u32,
    pub read_gap_max_ms: u32,
    /// The highest sample, without its sign.
    pub peak: u16,
    /// Samples at the top of the range, or next to it.
    pub full_scale: u32,
}

impl From<SoundCaptureFigures> for core::SoundCaptureFigures {
    fn from(figures: SoundCaptureFigures) -> Self {
        Self {
            via: match figures.via {
                SoundVia::Playback => core::SOUND_VIA_PLAYBACK,
                SoundVia::HelperAll => core::SOUND_VIA_HELPER_ALL,
                SoundVia::HelperApps => core::SOUND_VIA_HELPER_APPS,
            },
            packets: figures.packets,
            read_gaps: figures.read_gaps,
            read_gap_max_ms: figures.read_gap_max_ms,
            peak: figures.peak,
            full_scale: figures.full_scale,
        }
    }
}

#[uniffi::export]
impl MirrorStream {
    /// The newest figures of a sound stream's capture, in place of the ones
    /// before. Never waits; does nothing on a video stream.
    pub fn sound_figures(&self, figures: SoundCaptureFigures) {
        self.0.sound_figures(figures.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_figures_reach_the_core_as_they_are() {
        for (via, wire) in [(SoundVia::Playback, 1), (SoundVia::HelperAll, 2), (SoundVia::HelperApps, 3)] {
            let figures = SoundCaptureFigures {
                via,
                packets: 500,
                read_gaps: 2,
                read_gap_max_ms: 45,
                peak: 32_768,
                full_scale: 9,
            };
            assert_eq!(
                core::SoundCaptureFigures::from(figures),
                core::SoundCaptureFigures {
                    via: wire,
                    packets: 500,
                    read_gaps: 2,
                    read_gap_max_ms: 45,
                    peak: 32_768,
                    full_scale: 9,
                }
            );
        }
    }
}
