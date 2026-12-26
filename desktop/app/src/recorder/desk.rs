// SPDX-License-Identifier: GPL-3.0-or-later
//! This computer, for `control`: its screen, its sounds, its Videos folder,
//! and what the user is shown.

use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use g7link_core::PcCaptureError;

use crate::sys::{self, mp4::local_timestamp_filename, picture::Area};

use super::{
    choose::Picker,
    control::{Desk, Opened, Outcome, View},
    lock,
    locked::Lock,
    options::{self, Measured, Options},
    quality::{Encoders, Shape, chosen, pick, settle},
    session::Phase,
    sound::{self, Ears, Wanted},
    source::{self, Ask, Chosen, Screen, What},
    take::{SOUND_BITRATE, screen_encoder},
};

/// The portal's token for the screen the user chose, apart from the phone's.
const TOKEN: &str = "recorder-screen-token";

/// Where recordings are saved: the user's Videos folder.
pub(crate) fn videos() -> PathBuf {
    dirs::video_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Videos")))
        .unwrap_or_else(crate::core_host::downloads_dir)
}

/// Bytes free where recordings go, also before the folder is there.
pub(crate) fn free(videos: &Path) -> Option<u64> {
    videos.ancestors().find_map(sys::free_space)
}

/// Whether a screen was chosen before, and is used again without asking.
pub(crate) fn screen_remembered(data: &Path, monitor: Option<Area>) -> bool {
    data.join(TOKEN).exists() || monitor.is_some_and(source::has_monitor)
}

/// The next recording asks which screen.
pub(crate) fn forget_screen(data: &Path) {
    super::change_options(|o| o.monitor = None);
    if let Err(error) = fs::remove_file(data.join(TOKEN))
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "can't forget the screen to record");
    }
}

/// What this PC keeps up with on a screen of this size, measured and kept.
/// Measured `again` it's the best of a few times: it may have been busy.
pub(super) fn measured(width: u32, height: u32, again: bool) -> Option<Shape> {
    static MEASURING: Mutex<()> = Mutex::new(());
    let _one = lock(&MEASURING);
    let options = super::options();
    let known = options.measured_for(width, height).filter(|m| !again || m.stands());
    if let Some(known) = known {
        return Some(known.shape);
    }
    let mut encoders = Encoders::default();
    let shape = pick(width, height, options.format, &mut encoders);
    if let (Some(shape), Some(encoder)) = (shape, encoders.name()) {
        let measured = Measured::new(width, height, options.format, encoder, shape);
        super::change_options(|o| o.remember(measured));
    }
    super::options().measured_for(width, height).map(|m| m.shape)
}

/// The same for a window or a part of a screen, which has another size each
/// time: nothing is kept.
fn measured_once(width: u32, height: u32) -> Option<Shape> {
    let options = super::options();
    let best = Shape::best(width, height);
    // A larger screen went well.
    let known = options.measured.iter().filter(|m| m.format == options.format).any(|m| {
        let whole = Shape::best(m.width, m.height).rank();
        m.shape.rank() >= whole && whole >= best.rank()
    });
    if known { Some(best) } else { pick(width, height, options.format, &mut Encoders::default()) }
}

/// Shorter recordings say nothing about what this PC keeps up with.
const TELLING: Duration = Duration::from_secs(10);

/// What the user should know about a recording that went well.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Notes {
    /// Sound was wanted, and this PC can't record it.
    pub(super) silent: bool,
    /// Nothing came from the microphone.
    pub(super) unheard: bool,
    /// The fewest pictures a second, if it had to be slowed down.
    pub(super) slowest: Option<u32>,
}

pub(super) struct Here {
    options: Options,
    data: PathBuf,
    videos: PathBuf,
    lock: Lock,
    /// The size of the screen being recorded.
    screen: (u32, u32),
    /// It's still slowed down.
    slowed: bool,
    pub(super) notes: Notes,
}

impl Here {
    pub(super) fn new(options: Options, data: PathBuf, videos: PathBuf) -> Self {
        let (lock, notes) = (Lock::default(), Notes::default());
        Self { options, data, videos, lock, screen: (0, 0), slowed: false, notes }
    }

    /// Remembers whether this PC kept up, for what "Automatic" is.
    pub(super) fn learn(&self, outcome: &Outcome) {
        let long = matches!(outcome, Outcome::Saved { file, .. } if file.duration >= TELLING);
        if long
            && self.options.what == What::Screen
            && self.options.side.is_none()
            && self.options.fps.is_none()
        {
            let (width, height) = self.screen;
            super::change_options(|o| o.lived_through(width, height, self.slowed));
        }
    }
}

impl Desk for Here {
    fn open(&mut self) -> Result<Opened, PcCaptureError> {
        self.lock = Lock::find();
        if self.lock.is_locked() {
            return Err(PcCaptureError::Locked);
        }
        let can = source::can_record();
        if can.is_empty() {
            return Err(PcCaptureError::Unsupported);
        }
        self.options.what = self.options.what.among(&can);
        let Options { what, pointer, part, monitor, .. } = self.options;
        let remember = self.data.join(TOKEN);
        let ask = Ask { what, pointer, remember, part, monitor, choose: &Picker };
        let (screen, now) = Screen::open(&ask)?;
        match now {
            Some(Chosen::Part(part)) => super::change_options(|o| o.part = Some(part)),
            Some(Chosen::Monitor(monitor)) => super::change_options(|o| o.monitor = Some(monitor)),
            None => {}
        }
        let (width, height) = screen.size();
        self.screen = (width, height);
        let Options { side, fps, level, format, pc_sound, microphone, .. } = self.options;
        let automatic = side.is_none() || fps.is_none();
        let picked = match what {
            _ if !automatic => None,
            What::Screen => measured(width, height, false),
            What::Window | What::Area => measured_once(width, height),
        };
        let mut shape = chosen(width, height, side, fps, picked);
        if side.is_some() || picked.is_none() {
            shape = settle((width, height), shape, format, &mut Encoders::default());
        }
        let video = shape.bitrate(level);
        let hears = sound::available();
        self.notes.silent = !hears && (pc_sound || microphone);
        let device = self.options.microphone_device.clone();
        let ears = if hears {
            Ears::open(Wanted { pc: pc_sound, microphone, device, only_level: false })
        } else {
            None
        };
        let bitrate = video + if ears.is_some() { SOUND_BITRATE } else { 0 };
        let source = screen.start(shape.width, shape.height, shape.fps).map_err(PcCaptureError::Failed)?;
        let encoder = move || {
            screen_encoder(shape, video, move |name| {
                // Another graphics card or driver: what was measured no longer counts.
                super::change_options(|o| {
                    let known = o.measured_for(width, height);
                    if known.is_some_and(|m| !Encoders::same(&m.encoder, name)) {
                        o.forget(width, height);
                    }
                });
            })
        };
        Ok(Opened { source, shape, bitrate, encoder: Box::new(encoder), ears })
    }

    fn locked(&self) -> bool {
        self.lock.is_locked()
    }

    fn free(&self) -> Option<u64> {
        free(&self.videos)
    }

    fn new_file(&mut self) -> io::Result<PathBuf> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.videos)?;
        let name = local_timestamp_filename("Screen recording", "mp4");
        let path = crate::photos::free_path(&self.videos, &name);
        options::note(&self.data, &path)?;
        Ok(path)
    }

    fn finished(&mut self, path: &Path) {
        options::strike(&self.data, path);
    }

    fn show(&mut self, view: &View) {
        // Begun over, what was wrong with the one before doesn't count.
        if view.recorded_secs == 0 {
            self.notes = Notes { silent: self.notes.silent, ..Notes::default() };
        }
        self.slowed = view.slowed.is_some();
        self.notes.unheard = view.unheard;
        self.notes.slowest = view.slowed.into_iter().chain(self.notes.slowest).min();
        // What follows is shown together with how it ended.
        if view.phase != Phase::Idle {
            super::publish(view.clone());
        }
    }
}
