// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera alone, as large as it is.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    recorder::{camera::On, canvas::Canvas},
    sys::{
        camera::Trouble,
        picture::{Area, Still},
    },
};

use super::{Frame, Reader, Slot, Source};

/// How long the first picture may take. Some cameras need a few seconds.
const FIRST: Duration = Duration::from_secs(8);
/// How often a camera that sends nothing is asked whether to stop.
const LOOK_EVERY: Duration = Duration::from_millis(100);

pub(super) fn first(on: &On) -> Result<Arc<Still>, Trouble> {
    let eye = on.eye();
    let picture = eye.newest().map(|(_, picture)| picture).or_else(|| eye.next(0, FIRST).1);
    picture.ok_or_else(|| eye.trouble().unwrap_or_else(|| Trouble::Failed("no picture came".into())))
}

/// Dropping it ends the reading first, and lets go of the camera then.
pub(super) struct Filmed {
    reader: Reader,
    _on: Arc<On>,
}

impl Filmed {
    pub(super) fn start(on: Arc<On>, (width, height): (u32, u32), fps: u32) -> Result<Self, String> {
        let eye = Arc::clone(on.eye());
        let (mut canvas, mut nv12) = (Canvas::new(width, height), Vec::new());
        let read = move |stop: &AtomicBool, slot: &Slot| {
            let mut seen = 0;
            while !stop.load(Ordering::Relaxed) {
                let began = Instant::now();
                let (number, picture) = eye.next(seen, LOOK_EVERY);
                let Some(picture) = picture else {
                    if number != seen {
                        tracing::info!(why = ?eye.trouble(), "the camera ended");
                        return;
                    }
                    continue;
                };
                seen = number;
                let drawing = Instant::now();
                let area = Area::whole(picture.width, picture.height);
                if canvas.draw(&picture.picture(), area, &mut nv12) {
                    let took_us = drawing.elapsed().as_micros() as u64;
                    nv12 = slot.put(Frame { nv12: std::mem::take(&mut nv12), at_us: picture.at_us, took_us });
                }
                // The newest waits meanwhile. A little early is on time.
                let interval = Duration::from_secs(1) / slot.fps().unwrap_or(fps).max(1);
                std::thread::sleep((interval * 3 / 4).saturating_sub(began.elapsed()));
            }
        };
        Ok(Self { reader: Reader::start(read)?, _on: on })
    }
}

impl Source for Filmed {
    fn slot(&self) -> Arc<Slot> {
        Arc::clone(&self.reader.slot)
    }

    fn allowed(&self) -> bool {
        true
    }
}
