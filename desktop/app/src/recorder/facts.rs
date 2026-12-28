// SPDX-License-Identifier: GPL-3.0-or-later
//! What the recorder's window says before a recording: what this PC has, the
//! sizes its screen can be recorded at, and how long the disk has room for.
//! Found on a thread, as it asks the sound server and the disk.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use crate::sys::camera::Device;

use super::{
    Options, Phase, State, camera, changed, data_dir, desk,
    devices::Microphones,
    lock, options,
    quality::{self, Level, Shape, chosen, sizes},
    sound,
    source::{self, What},
    take::SOUND_BITRATE,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Facts {
    /// What this desktop lets be recorded.
    pub(crate) can: Vec<What>,
    /// Whether sound can be recorded at all.
    pub(crate) sound: bool,
    pub(crate) microphones: Microphones,
    pub(crate) cameras: Vec<Device>,
    /// There's a question which screen, or there was and the answer is kept.
    pub(crate) asks: bool,
    pub(crate) remembered: bool,
    /// The screen's own size first, or that of a camera alone.
    pub(crate) sizes: Vec<(u32, u32)>,
    /// What "Automatic" stands for, once that was measured.
    pub(crate) automatic: Option<Shape>,
    /// What can show where the mouse is clicked.
    pub(crate) clicks: Vec<What>,
    /// Recordings can zoom in by themselves.
    pub(crate) zooms: bool,
    /// Notifications can be hidden meanwhile.
    pub(crate) quiet: bool,
    /// This PC can make HEVC as well.
    pub(crate) hevc: bool,
    /// The most a minute takes at each [`Level`], in bytes.
    pub(crate) minute: [u64; 3],
    pub(crate) room_secs: Option<u64>,
}

impl Facts {
    /// The size of the camera's picture, if it's to be recorded alone. Known
    /// as soon as that's chosen, before everything is found again.
    pub(crate) fn filmed(&self, options: &Options) -> Option<(u32, u32)> {
        filmed(options, &self.cameras)
    }
}

/// The size in pixels of the largest screen, from the window.
static SCREEN: Mutex<(u32, u32)> = Mutex::new((0, 0));

/// The shape a recording of a `width` x `height` screen gets. One that wasn't
/// measured yet counts as the most it could be.
fn expected(options: &Options, width: u32, height: u32) -> Shape {
    let measured = options.measured_for(width, height).map(|m| m.shape);
    let own = sizes(width, height)[0];
    let most = Shape::new(own.0, own.1, 60);
    chosen(width, height, options.side, options.fps, Some(measured.unwrap_or(most)))
}

/// The most bytes a second takes.
fn a_second(options: &Options, shape: Shape, level: Level) -> u64 {
    let sound = if options.pc_sound || options.microphone { SOUND_BITRATE } else { 0 };
    u64::from((shape.bitrate(level) + sound) / 8).max(1)
}

/// The size of the picture of the camera that's to be recorded alone.
fn filmed(options: &Options, cameras: &[Device]) -> Option<(u32, u32)> {
    let wish = options.wish().filter(|_| options.what == What::Camera)?;
    let mode = camera::chosen(cameras, &wish)?.mode(wish.height)?;
    Some((mode.width, mode.height))
}

fn find(screen: (u32, u32)) -> Facts {
    let options = options();
    let cameras = camera::cameras();
    let (width, height) = filmed(&options, &cameras).unwrap_or(screen);
    let mut facts = Facts {
        can: source::can_record(),
        sound: sound::available(),
        microphones: Microphones::find(),
        cameras,
        clicks: source::can_show_clicks(),
        zooms: source::can_zoom(),
        quiet: crate::sys::quiet::possible(),
        hevc: quality::has_hevc(),
        asks: source::asks_for_screen(),
        remembered: desk::screen_remembered(data_dir(), options.monitor),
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
    measure(width, height);
}

/// Tries the encoders, once each time the window is opened, so that
/// "Automatic" says what it is and the recording starts at once.
fn measure(width: u32, height: u32) {
    static DONE: Mutex<Option<(i32, u32, u32)>> = Mutex::new(None);
    let state = super::state();
    let this = Some((state.asked, width, height));
    if width < 2 || height < 2 || state.view.phase != Phase::Idle || *lock(&DONE) == this {
        return;
    }
    *lock(&DONE) = this;
    let measure = move || {
        if quality::try_hevc() && !super::state().facts.hevc {
            look();
        }
        desk::measured(width, height, true);
    };
    if let Err(error) = std::thread::Builder::new().name("recorder-measure".into()).spawn(measure) {
        tracing::warn!(%error, "can't measure what this PC keeps up with");
    }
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
    use crate::{
        recorder::{options::Measured, quality::Format},
        sys::camera::tests::camera,
    };

    #[test]
    fn the_room_is_counted_at_the_most_a_recording_can_take() {
        let mut options = Options::default();
        assert_eq!(expected(&options, 3440, 1440), Shape::new(3440, 1440, 60));
        let shape = Shape::new(1720, 720, 30);
        options.remember(Measured::new(3440, 1440, Format::Automatic, "test".into(), shape));
        assert_eq!(expected(&options, 3440, 1440), shape);
        options.fps = Some(60);
        assert_eq!(expected(&options, 3440, 1440), Shape { fps: 60, ..shape });

        let with_sound = a_second(&options, shape, Level::Low);
        (options.pc_sound, options.microphone) = (false, false);
        assert_eq!(with_sound - a_second(&options, shape, Level::Low), u64::from(SOUND_BITRATE / 8));
        assert!(a_second(&options, shape, Level::High) > a_second(&options, shape, Level::Standard));
    }

    #[test]
    fn a_camera_alone_has_its_own_size_as_soon_as_its_chosen() {
        let modes: &[(&[u8; 4], u32, u32, u32)] = &[(b"YUYV", 640, 480, 30), (b"MJPG", 1920, 1080, 30)];
        let facts = Facts { cameras: vec![camera(modes)], sizes: sizes(1366, 768), ..Facts::default() };
        let options = Options { what: What::Camera, ..Options::default() };
        assert_eq!(facts.filmed(&options), Some((1920, 1080)));
        assert_eq!(facts.filmed(&Options { camera: true, ..Options::default() }), None);
        assert_eq!(Facts::default().filmed(&options), None);
    }
}
