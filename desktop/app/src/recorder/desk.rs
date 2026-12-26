// SPDX-License-Identifier: GPL-3.0-or-later
//! This computer, for `control`: its screen, its sounds, its Videos folder,
//! and what the user is shown.

use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use g7link_core::PcCaptureError;

use crate::sys::{self, mp4::local_timestamp_filename};

use super::{
    control::{Desk, Opened, View},
    locked::Lock,
    options::{self, Measured, Options},
    quality::{Encoders, Shape, chosen, pick},
    session::Phase,
    sound::{self, Ears},
    source::Screen,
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
pub(crate) fn screen_remembered(data: &Path) -> bool {
    data.join(TOKEN).exists()
}

/// The next recording asks which screen.
pub(crate) fn forget_screen(data: &Path) {
    if let Err(error) = fs::remove_file(data.join(TOKEN))
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "can't forget the screen to record");
    }
}

pub(super) struct Here {
    options: Options,
    data: PathBuf,
    videos: PathBuf,
    lock: Lock,
    /// Sound was wanted, and this PC can't record it.
    pub(super) silent: bool,
}

impl Here {
    pub(super) fn new(options: Options, data: PathBuf, videos: PathBuf) -> Self {
        Self { options, data, videos, lock: Lock::default(), silent: false }
    }

    /// What this PC keeps up with at this size, measured and kept.
    fn measured(&mut self, width: u32, height: u32) -> Option<Shape> {
        let before = self.options.measured_for(width, height);
        if let Some(measured) = before.filter(|m| m.stands()) {
            return Some(measured.shape);
        }
        let mut encoders = Encoders::default();
        let shape = pick(width, height, &mut encoders);
        if let (Some(shape), Some(encoder)) = (shape, encoders.name()) {
            let measured = Measured::new(width, height, encoder, shape);
            self.options.remember(measured.clone());
            super::change_options(|o| o.remember(measured));
        }
        self.options.measured_for(width, height).map(|m| m.shape)
    }
}

impl Desk for Here {
    fn open(&mut self) -> Result<Opened, PcCaptureError> {
        self.lock = Lock::find();
        if self.lock.is_locked() {
            return Err(PcCaptureError::Locked);
        }
        let screen = Screen::open(self.options.pointer, self.data.join(TOKEN))?;
        let (width, height) = screen.size();
        let Options { side, fps, level, pc_sound, microphone, .. } = self.options;
        let automatic = side.is_none() || fps.is_none();
        let picked = if automatic { self.measured(width, height) } else { None };
        let shape = chosen(width, height, side, fps, picked);
        let video = shape.bitrate(level);
        let hears = sound::available();
        self.silent = !hears && (pc_sound || microphone);
        let ears = if hears { Ears::open(pc_sound, microphone) } else { None };
        let bitrate = video + if ears.is_some() { SOUND_BITRATE } else { 0 };
        let source = screen.start(shape.width, shape.height, shape.fps).map_err(PcCaptureError::Failed)?;
        let encoder = move || {
            screen_encoder(shape, video, move |name| {
                // Another graphics card or driver: what was measured no longer counts.
                super::change_options(|o| {
                    if o.measured_for(width, height).is_some_and(|m| m.encoder != name) {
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
        // What follows is shown together with how it ended.
        if view.phase != Phase::Idle {
            super::publish(view.clone());
        }
    }
}
