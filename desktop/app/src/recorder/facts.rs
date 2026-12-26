// SPDX-License-Identifier: GPL-3.0-or-later
//! What the recorder's window says before a recording: what this PC has, the
//! sizes its screen can be recorded at, and how long the disk has room for.
//! Found on a thread, as it asks the sound server and the disk.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use super::{
    Options, State, changed, data_dir, desk, lock, options,
    quality::{Level, Shape, chosen, sizes},
    sound, source,
    take::SOUND_BITRATE,
};
use crate::pc_mirror;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Facts {
    /// Whether this desktop lets the screen be recorded.
    pub(crate) available: bool,
    /// Whether sound can be recorded at all, and whether there's a microphone.
    pub(crate) sound: bool,
    pub(crate) microphone: bool,
    /// The desktop asks which screen, or did and the answer is kept.
    pub(crate) asks: bool,
    pub(crate) remembered: bool,
    /// The screen's own size first.
    pub(crate) sizes: Vec<(u32, u32)>,
    /// What "Automatic" stands for, once that was measured.
    pub(crate) automatic: Option<Shape>,
    /// The most a minute takes at each [`Level`], in bytes.
    pub(crate) minute: [u64; 3],
    pub(crate) room_secs: Option<u64>,
}

/// The size in pixels of the largest screen, from the window.
static SCREEN: Mutex<(u32, u32)> = Mutex::new((0, 0));

/// The shape a recording of a `width` x `height` screen gets. One that wasn't
/// measured yet counts as the most it could be.
fn expected(options: &Options, width: u32, height: u32) -> Shape {
    let measured = options.measured_for(width, height).map(|m| m.shape);
    let own = sizes(width, height)[0];
    let most = Shape { width: own.0, height: own.1, fps: 60 };
    chosen(width, height, options.side, options.fps, Some(measured.unwrap_or(most)))
}

/// The most bytes a second takes.
fn a_second(options: &Options, shape: Shape, level: Level) -> u64 {
    let sound = if options.pc_sound || options.microphone { SOUND_BITRATE } else { 0 };
    u64::from((shape.bitrate(level) + sound) / 8).max(1)
}

fn find((width, height): (u32, u32)) -> Facts {
    let options = options();
    let mut facts = Facts {
        available: source::available(),
        sound: sound::available(),
        microphone: sound::has_microphone(),
        asks: pc_mirror::uses_screencast(),
        remembered: desk::screen_remembered(data_dir()),
        ..Facts::default()
    };
    if width > 1 && height > 1 {
        let shape = expected(&options, width, height);
        facts.sizes = sizes(width, height);
        facts.automatic = options.measured_for(width, height).map(|m| m.shape);
        facts.minute =
            [Level::Low, Level::Standard, Level::High].map(|level| 60 * a_second(&options, shape, level));
        facts.room_secs =
            desk::free(&desk::videos()).map(|free| free / a_second(&options, shape, options.level));
    }
    facts
}

/// Finds everything again, for a screen of this size.
pub(crate) fn look_at(width: u32, height: u32) {
    *lock(&SCREEN) = (width, height);
    look();
}

/// Finds everything again, and keeps the choices as they are now.
pub(super) fn look() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let number = LAST.fetch_add(1, Ordering::AcqRel) + 1;
    let look = move || {
        super::save_options();
        let screen = *lock(&SCREEN);
        // Nobody looks yet, or something changed again meanwhile.
        if screen == (0, 0) || LAST.load(Ordering::Acquire) != number {
            return;
        }
        let facts = find(screen);
        let state = &mut *lock(&super::STATE);
        let state = state.get_or_insert_with(State::default);
        if LAST.load(Ordering::Acquire) == number && state.facts != facts {
            state.facts = facts;
            changed();
        }
    };
    if let Err(error) = std::thread::Builder::new().name("recorder-look".into()).spawn(look) {
        tracing::warn!(%error, "can't look at what can be recorded");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::options::Measured;

    #[test]
    fn the_room_is_counted_at_the_most_a_recording_can_take() {
        let mut options = Options::default();
        assert_eq!(expected(&options, 3440, 1440), Shape { width: 3440, height: 1440, fps: 60 });
        let shape = Shape { width: 1720, height: 720, fps: 30 };
        options.remember(Measured::new(3440, 1440, "test".into(), shape));
        assert_eq!(expected(&options, 3440, 1440), shape);
        options.fps = Some(60);
        assert_eq!(expected(&options, 3440, 1440), Shape { fps: 60, ..shape });

        let with_sound = a_second(&options, shape, Level::Low);
        (options.pc_sound, options.microphone) = (false, false);
        assert_eq!(with_sound - a_second(&options, shape, Level::Low), u64::from(SOUND_BITRATE / 8));
        assert!(a_second(&options, shape, Level::High) > a_second(&options, shape, Level::Standard));
    }
}
